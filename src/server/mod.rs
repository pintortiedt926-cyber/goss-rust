use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;
use tokio::net::TcpListener;

use crate::config::GossConfig;
use crate::engine::run_validation_cancellable;
use crate::error::{GossError, Result, SafetyLimits};
use crate::format::prometheus::PrometheusRegistry;
use crate::format::{OutputConfig, get_formatter_with_prom, is_valid_format};
use crate::logging::{LogLevel, log_msg, log_plain};
use crate::platform::{RealSystem, SystemProvider};
use crate::resources::TestResult;

const MEDIA_TYPE_PREFIX: &str = "application/vnd.goss-";

#[derive(Debug, Clone)]
pub struct ServeOptions {
    pub listen_addr: String,
    pub endpoint: String,
    pub output_format: String,
    pub format_options: Vec<String>,
    pub cache: Duration,
    pub max_concurrent: usize,
    pub package_manager: String,
    pub disabled_resource_types: Vec<String>,
    pub limits: SafetyLimits,
}

impl Default for ServeOptions {
    fn default() -> Self {
        Self {
            listen_addr: ":8080".into(),
            endpoint: "/healthz".into(),
            output_format: "rspecish".into(),
            format_options: Vec::new(),
            cache: Duration::from_secs(5),
            max_concurrent: 50,
            package_manager: String::new(),
            disabled_resource_types: Vec::new(),
            limits: SafetyLimits::default(),
        }
    }
}

struct CachedResults {
    groups: Vec<Vec<TestResult>>,
    expires_at: Instant,
}

type SysFactory = Arc<dyn Fn() -> Box<dyn SystemProvider> + Send + Sync>;

struct ServerState {
    config: GossConfig,
    opts: ServeOptions,
    cache: Mutex<Option<CachedResults>>,
    /// Singleflight lock ensuring concurrent requests on a cold/expired cache share one validation run.
    eval_lock: tokio::sync::Mutex<()>,
    prom_registry: Arc<PrometheusRegistry>,
    sys_factory: SysFactory,
    cancel: Arc<AtomicBool>,
    requests_total: AtomicU64,
    cache_hits_total: AtomicU64,
    runs_total: AtomicU64,
}

/// Starts the HTTP health endpoint server and blocks until Ctrl-C / SIGTERM.
pub fn serve(config: GossConfig, opts: ServeOptions) -> Result<()> {
    // Validate default output format before binding socket (matches upstream `newHealthHandler`).
    let _ = get_formatter_with_prom(&opts.output_format, None)?;

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| GossError::Server(format!("failed to start runtime: {e}")))?;

    rt.block_on(async move {
        let bind_addr = normalize_listen_addr(&opts.listen_addr);
        let listener = TcpListener::bind(&bind_addr)
            .await
            .map_err(|e| GossError::Server(format!("listen {bind_addr}: {e}")))?;
        log_msg(
            LogLevel::Info,
            &format!("Starting to listen on: {}", opts.listen_addr),
        );

        let cancel = Arc::new(AtomicBool::new(false));
        let pkg_mgr = opts.package_manager.clone();
        let limits = opts.limits;
        let factory: SysFactory = Arc::new(move || Box::new(RealSystem::new(&pkg_mgr, limits)));
        let router = build_router(config, opts, factory, Arc::clone(&cancel));

        let shutdown_cancel = Arc::clone(&cancel);
        axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                shutdown_signal().await;
                shutdown_cancel.store(true, Ordering::Relaxed);
                log_msg(LogLevel::Info, "Shutting down health endpoint server");
            })
            .await
            .map_err(|e| GossError::Server(e.to_string()))
    })
}

/// Starts a server bound to a caller-supplied `TcpListener` (useful for integration tests with ephemeral ports).
pub async fn serve_with_listener(
    listener: TcpListener,
    config: GossConfig,
    opts: ServeOptions,
    sys_factory: Option<SysFactory>,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> Result<SocketAddr> {
    let _ = get_formatter_with_prom(&opts.output_format, None)?;
    let addr = listener
        .local_addr()
        .map_err(|e| GossError::Server(e.to_string()))?;
    let cancel = Arc::new(AtomicBool::new(false));
    let pkg_mgr = opts.package_manager.clone();
    let limits = opts.limits;
    let factory = sys_factory
        .unwrap_or_else(|| Arc::new(move || Box::new(RealSystem::new(&pkg_mgr, limits))));
    let router = build_router(config, opts, factory, Arc::clone(&cancel));

    let shutdown_cancel = Arc::clone(&cancel);
    tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                shutdown.await;
                shutdown_cancel.store(true, Ordering::Relaxed);
            })
            .await;
    });
    Ok(addr)
}

fn build_router(
    config: GossConfig,
    opts: ServeOptions,
    sys_factory: SysFactory,
    cancel: Arc<AtomicBool>,
) -> Router {
    let endpoint = if opts.endpoint.starts_with('/') {
        opts.endpoint.clone()
    } else {
        format!("/{}", opts.endpoint)
    };
    let state = Arc::new(ServerState {
        config,
        opts,
        cache: Mutex::new(None),
        eval_lock: tokio::sync::Mutex::new(()),
        prom_registry: Arc::new(PrometheusRegistry::new()),
        sys_factory,
        cancel,
        requests_total: AtomicU64::new(0),
        cache_hits_total: AtomicU64::new(0),
        runs_total: AtomicU64::new(0),
    });

    let mut router = Router::new().route(&endpoint, get(handle_health));
    if endpoint != "/metrics" {
        router = router.route("/metrics", get(handle_metrics));
    }
    router.with_state(state)
}

async fn handle_health(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    state.requests_total.fetch_add(1, Ordering::Relaxed);

    let output_format = match negotiate_format(&headers) {
        Ok(fmt) => fmt,
        Err(msg) => {
            log_msg(
                LogLevel::Debug,
                &format!("Warn: Using process-level output-format. {msg}"),
            );
            state.opts.output_format.clone()
        }
    };
    let content_type = response_content_type(&output_format);

    let groups = get_or_refresh_results(&state).await;

    let formatter =
        match get_formatter_with_prom(&output_format, Some(Arc::clone(&state.prom_registry))) {
            Ok(f) => f,
            Err(_) => get_formatter_with_prom(
                &state.opts.output_format,
                Some(Arc::clone(&state.prom_registry)),
            )
            .expect("default output format validated at startup"),
        };

    let out_cfg = OutputConfig {
        format_options: state.opts.format_options.clone(),
        use_color: false, // Matches upstream `serve.go:38`: `color.NoColor = true`.
    };
    let mut body = Vec::new();
    let exit_code = formatter.output(&mut body, groups, &out_cfg);
    let status = if exit_code == 0 {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };

    let mut resp_headers = HeaderMap::new();
    if let Ok(hv) = HeaderValue::from_str(&content_type) {
        resp_headers.insert(header::CONTENT_TYPE, hv);
    }

    (status, resp_headers, body)
}

async fn handle_metrics(State(state): State<Arc<ServerState>>) -> impl IntoResponse {
    let reqs = state.requests_total.load(Ordering::Relaxed);
    let hits = state.cache_hits_total.load(Ordering::Relaxed);
    let runs = state.runs_total.load(Ordering::Relaxed);
    let body = format!(
        "# HELP goss_serve_requests_total Total health probe HTTP requests handled.\n\
         # TYPE goss_serve_requests_total counter\n\
         goss_serve_requests_total {reqs}\n\
         # HELP goss_serve_cache_hits_total Total health probe responses served from cache.\n\
         # TYPE goss_serve_cache_hits_total counter\n\
         goss_serve_cache_hits_total {hits}\n\
         # HELP goss_serve_validation_runs_total Total uncached validation executions.\n\
         # TYPE goss_serve_validation_runs_total counter\n\
         goss_serve_validation_runs_total {runs}\n"
    );
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
    );
    (StatusCode::OK, headers, body)
}

async fn get_or_refresh_results(state: &Arc<ServerState>) -> Vec<Vec<TestResult>> {
    if !state.opts.cache.is_zero() {
        let guard = state.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ref cached) = *guard
            && Instant::now() < cached.expires_at
        {
            state.cache_hits_total.fetch_add(1, Ordering::Relaxed);
            log_msg(LogLevel::Trace, "Returning cached[res].");
            return cached.groups.clone();
        }
    }

    // Coordinate concurrent callers on cold/expired cache with a singleflight mutex.
    let _eval_guard = state.eval_lock.lock().await;

    if !state.opts.cache.is_zero() {
        let guard = state.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ref cached) = *guard
            && Instant::now() < cached.expires_at
        {
            state.cache_hits_total.fetch_add(1, Ordering::Relaxed);
            log_msg(LogLevel::Trace, "Returning cached[res].");
            return cached.groups.clone();
        }
    }

    log_plain("Stale cache[res], running tests");
    state.runs_total.fetch_add(1, Ordering::Relaxed);
    let st = Arc::clone(state);
    let groups = tokio::task::spawn_blocking(move || {
        let sys = (st.sys_factory)();
        run_validation_cancellable(
            sys.as_ref(),
            &st.config,
            &st.opts.disabled_resource_types,
            st.opts.max_concurrent,
            Some(&st.cancel),
        )
    })
    .await
    .unwrap_or_default();

    if !state.opts.cache.is_zero() {
        let mut guard = state.cache.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(CachedResults {
            groups: groups.clone(),
            expires_at: Instant::now() + state.opts.cache,
        });
    }

    groups
}

/// Content negotiation matching upstream `serve.go:negotiateResponseContentType`.
pub fn negotiate_format(headers: &HeaderMap) -> std::result::Result<String, String> {
    let mut chosen: Option<String> = None;
    let all_values: Vec<&str> = headers
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect();

    for raw in &all_values {
        let cand = raw.trim();
        let name = if let Some(rest) = cand.strip_prefix(MEDIA_TYPE_PREFIX) {
            rest
        } else if cand.eq_ignore_ascii_case("application/json")
            || cand.eq_ignore_ascii_case("text/json")
        {
            "json"
        } else {
            ""
        };
        if !name.is_empty() && is_valid_format(name) {
            chosen = Some(name.to_string());
        }
    }

    chosen.ok_or_else(|| {
        format!("Accept header on request missing or invalid. Accept header: {all_values:?}")
    })
}

/// Response `Content-Type` matching upstream `serve.go:responseContentType`.
pub fn response_content_type(output_name: &str) -> String {
    match output_name {
        "json" => "application/json".into(),
        "prometheus" => "text/plain; version=0.0.4".into(),
        other => format!("{MEDIA_TYPE_PREFIX}{other}"),
    }
}

/// Converts Go-style `:8080` listen addresses to `0.0.0.0:8080`.
pub fn normalize_listen_addr(addr: &str) -> String {
    if let Some(port) = addr.strip_prefix(':') {
        format!("0.0.0.0:{port}")
    } else {
        addr.to_string()
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiates_content_type_like_upstream() {
        let mut h = HeaderMap::new();
        h.insert(
            header::ACCEPT,
            HeaderValue::from_static("application/vnd.goss-rspecish"),
        );
        assert_eq!(negotiate_format(&h).unwrap(), "rspecish");
        assert_eq!(
            response_content_type("rspecish"),
            "application/vnd.goss-rspecish"
        );

        h.insert(header::ACCEPT, HeaderValue::from_static("application/json"));
        assert_eq!(negotiate_format(&h).unwrap(), "json");
        assert_eq!(response_content_type("json"), "application/json");

        assert_eq!(
            response_content_type("prometheus"),
            "text/plain; version=0.0.4"
        );
    }
}
