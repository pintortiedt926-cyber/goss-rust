use std::collections::VecDeque;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::GossConfig;
use crate::duration::format_go_duration;
use crate::error::{EXIT_RETRY_TIMEOUT, GossError, Result, SafetyLimits};
use crate::format::{ColorMode, OutputConfig, get_formatter, paint_red};
use crate::platform::{RealSystem, SystemProvider};
use crate::resources::{ExecutableResource, TestResult};

/// Runs all executable resources in `config` using a bounded worker thread pool,
/// matching upstream `validate.go:validate` (`min(cpus * 5, max_concurrent)`).
pub fn run_validation(
    sys: &dyn SystemProvider,
    config: &GossConfig,
    disabled_types: &[String],
    max_concurrent: usize,
) -> Vec<Vec<TestResult>> {
    run_validation_cancellable(sys, config, disabled_types, max_concurrent, None)
}

/// Runs validation with optional cancellation flag so long runs terminate promptly on shutdown.
pub fn run_validation_cancellable(
    sys: &dyn SystemProvider,
    config: &GossConfig,
    disabled_types: &[String],
    max_concurrent: usize,
    cancel: Option<&Arc<AtomicBool>>,
) -> Vec<Vec<TestResult>> {
    let mut resources = config.executable_resources();
    if resources.is_empty() {
        return Vec::new();
    }

    for r in &mut resources {
        if disabled_types
            .iter()
            .any(|d| d.eq_ignore_ascii_case(r.type_name()) || d.eq_ignore_ascii_case(r.type_key()))
        {
            r.set_skip();
        }
    }

    let cpus = thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1);
    let max_c = max_concurrent.max(1);
    let worker_count = (cpus.saturating_mul(5))
        .min(max_c)
        .min(resources.len())
        .max(1);

    if worker_count == 1 {
        let mut results = Vec::with_capacity(resources.len());
        for r in resources {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                break;
            }
            let group = r.validate(sys);
            if !group.is_empty() {
                results.push(group);
            }
        }
        return results;
    }

    let queue: Mutex<VecDeque<Box<dyn ExecutableResource>>> = Mutex::new(resources.into());
    let collected: Mutex<Vec<Vec<TestResult>>> = Mutex::new(Vec::new());

    thread::scope(|scope| {
        for _ in 0..worker_count {
            let q = &queue;
            let out = &collected;
            scope.spawn(move || {
                loop {
                    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                        break;
                    }
                    let next = {
                        let mut guard = q.lock().unwrap_or_else(|e| e.into_inner());
                        guard.pop_front()
                    };
                    let Some(res) = next else {
                        break;
                    };
                    let group = res.validate(sys);
                    if !group.is_empty() {
                        let mut guard = out.lock().unwrap_or_else(|e| e.into_inner());
                        guard.push(group);
                    }
                }
            });
        }
    });

    collected.into_inner().unwrap_or_else(|e| e.into_inner())
}

/// Configuration for `validate_with_retry`.
#[derive(Debug, Clone)]
pub struct ValidateOptions {
    pub output_format: String,
    pub format_options: Vec<String>,
    pub color: ColorMode,
    pub sleep: Duration,
    pub retry_timeout: Duration,
    pub max_concurrent: usize,
    pub package_manager: String,
    pub disabled_resource_types: Vec<String>,
    pub limits: SafetyLimits,
}

impl Default for ValidateOptions {
    fn default() -> Self {
        Self {
            output_format: "rspecish".into(),
            format_options: Vec::new(),
            color: ColorMode::Auto,
            sleep: Duration::from_secs(1),
            retry_timeout: Duration::ZERO,
            max_concurrent: 50,
            package_manager: String::new(),
            disabled_resource_types: Vec::new(),
            limits: SafetyLimits::default(),
        }
    }
}

/// Validates `config`, renders formatted output to `writer`, and retries until passing
/// or `elapsed + sleep > retry_timeout` (returning exit code 3 on timeout, matching `validate.go`).
pub fn validate_with_retry<W: Write>(
    config: &GossConfig,
    opts: &ValidateOptions,
    writer: &mut W,
) -> Result<i32> {
    validate_with_factory(config, opts, writer, || {
        Box::new(RealSystem::new(&opts.package_manager, opts.limits))
    })
}

/// Same as `validate_with_retry` with an injectable `SystemProvider` factory for testing.
pub fn validate_with_factory<W, F>(
    config: &GossConfig,
    opts: &ValidateOptions,
    writer: &mut W,
    mut make_sys: F,
) -> Result<i32>
where
    W: Write,
    F: FnMut() -> Box<dyn SystemProvider>,
{
    let formatter = get_formatter(&opts.output_format)?;
    let out_cfg = OutputConfig {
        format_options: opts.format_options.clone(),
        use_color: opts.color.resolve_for_stdout(),
    };

    let start = Instant::now();
    let mut attempt = 1usize;

    loop {
        let sys = make_sys();
        let groups = run_validation(
            sys.as_ref(),
            config,
            &opts.disabled_resource_types,
            opts.max_concurrent,
        );
        let code = formatter.output(writer, groups, &out_cfg);
        let _ = writer.flush();

        if opts.retry_timeout.is_zero() || code == 0 {
            return Ok(code);
        }

        let elapsed = start.elapsed();
        if elapsed + opts.sleep > opts.retry_timeout {
            return Err(GossError::RetryTimeout(format_go_duration(
                opts.retry_timeout,
            )));
        }

        let msg = format!(
            "Retrying in {} (elapsed/timeout time: {:.3}s/{})\n\n\n",
            format_go_duration(opts.sleep),
            elapsed.as_secs_f64(),
            format_go_duration(opts.retry_timeout),
        );
        let _ = write!(writer, "{}", paint_red(&msg, out_cfg.use_color));
        let _ = writer.flush();

        thread::sleep(opts.sleep);
        attempt += 1;
        let _ = writeln!(writer, "Attempt #{attempt}:");
    }
}

/// Maps `GossError` returned by `validate_with_retry` to Goss exit codes (`3` for timeout, `1` otherwise).
pub fn error_exit_code(err: &GossError) -> i32 {
    match err {
        GossError::RetryTimeout(_) => EXIT_RETRY_TIMEOUT,
        _ => 1,
    }
}
