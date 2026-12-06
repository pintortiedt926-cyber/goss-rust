//! `goss-rs` — native Rust implementation of Goss for server validation.
//!
//! Reference upstream contract: Goss `v0.4.10` (`3ff92c1224f06c3ee08a17bd58f03948d798b392`).
//!
//! # Security notice
//! Goss configuration files (`goss.yaml` / `goss.json`) and template expressions (`readFile`,
//! `getEnv`, `command`) are **trusted inputs** because `command` intentionally executes
//! configured shell commands. Do not validate untrusted gossfiles.
//!
//! # Example
//! ```
//! use goss_rs::config::{GossConfig, StoreFormat};
//! use goss_rs::error::SafetyLimits;
//!
//! let yaml = "matching:\n  hello:\n    content: world\n    matches: world\n";
//! let cfg = GossConfig::parse(yaml, StoreFormat::Yaml, &SafetyLimits::default()).unwrap();
//! assert_eq!(cfg.test_resource_count(), 1);
//! ```

pub mod cli;
pub mod config;
pub mod duration;
pub mod engine;
pub mod error;
pub mod format;
pub mod generate;
pub mod logging;
pub mod matcher;
pub mod platform;
pub mod resources;
pub mod server;
pub mod template;

use std::io::Write;

use crate::config::loader::{load_goss_config, render_goss_config};
use crate::engine::{ValidateOptions, error_exit_code, validate_with_retry};
use crate::error::{EXIT_CONFIG_ERROR, Result, SafetyLimits};
use crate::resources::AddOptions;
use crate::server::ServeOptions;

/// Compatible upstream version identifier reported by `goss --version` and `User-Agent`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// High-level validation entry point returning `(exit_code, optional_error)`.
///
/// Matches upstream `goss.Validate` exit codes:
/// - `0`: all checks passed or skipped (or `prometheus`/`structured` format)
/// - `1`: one or more checks failed, or invalid log-level/format
/// - `2`: one or more checks failed with `nagios` format
/// - `3`: `--retry-timeout` reached before checks passed
/// - `78`: configuration load/parse/template/import/0-tests error
pub fn validate_file<W: Write>(
    spec_file: &str,
    vars_file: &str,
    vars_inline: &str,
    log_level: &str,
    opts: &ValidateOptions,
    writer: &mut W,
) -> (i32, Option<error::GossError>) {
    if let Err(e) = logging::set_log_level(log_level) {
        return (1, Some(e));
    }
    let (cfg, _fmt) = match load_goss_config(spec_file, vars_file, vars_inline, false, &opts.limits)
    {
        Ok(v) => v,
        Err(e) => return (EXIT_CONFIG_ERROR, Some(e)),
    };
    match validate_with_retry(&cfg, opts, writer) {
        Ok(code) => (code, None),
        Err(e) => (error_exit_code(&e), Some(e)),
    }
}

/// Renders templates and recursive `gossfile` imports into canonical YAML or JSON.
pub fn render_file(
    spec_file: &str,
    vars_file: &str,
    vars_inline: &str,
    debug: bool,
    limits: &SafetyLimits,
) -> Result<String> {
    render_goss_config(spec_file, vars_file, vars_inline, debug, limits)
}

/// Starts the HTTP health endpoint server.
pub fn serve_file(
    spec_file: &str,
    vars_file: &str,
    vars_inline: &str,
    log_level: &str,
    opts: ServeOptions,
) -> Result<()> {
    logging::set_log_level(log_level)?;
    let (cfg, _fmt) = load_goss_config(spec_file, vars_file, vars_inline, false, &opts.limits)?;
    server::serve(cfg, opts)
}

/// Adds resources of `resource_type` probed from the live host to `spec_file`.
#[allow(clippy::too_many_arguments)]
pub fn add_to_file(
    spec_file: &str,
    resource_type: &str,
    keys: &[String],
    log_level: &str,
    package_manager: &str,
    opts: &AddOptions,
    announce: bool,
    limits: &SafetyLimits,
) -> Result<()> {
    logging::set_log_level(log_level)?;
    generate::add_resources(
        spec_file,
        resource_type,
        keys,
        opts,
        package_manager,
        announce,
        limits,
    )
}

/// Auto-detects matching resources on the live host and adds them to `spec_file`.
pub fn autoadd_to_file(
    spec_file: &str,
    keys: &[String],
    package_manager: &str,
    announce: bool,
    limits: &SafetyLimits,
) -> Result<()> {
    generate::autoadd_resources(spec_file, keys, package_manager, announce, limits)
}
