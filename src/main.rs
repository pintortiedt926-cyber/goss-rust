use std::io;
use std::process::ExitCode;

use clap::{CommandFactory, Parser};

use goss_rs::cli::{AddSubcommand, Cli, Commands, parse_env_bool};
use goss_rs::engine::ValidateOptions;
use goss_rs::error::SafetyLimits;
use goss_rs::format::{ColorMode, paint_red};
use goss_rs::resources::AddOptions;
use goss_rs::server::ServeOptions;

fn main() -> ExitCode {
    let raw_args: Vec<String> = rewrite_help_alias(std::env::args().collect());
    let cli = match Cli::try_parse_from(&raw_args) {
        Ok(c) => c,
        Err(e) => {
            let code = if e.use_stderr() { 1 } else { 0 };
            let _ = e.print();
            return ExitCode::from(code);
        }
    };

    if cli.version {
        println!("goss version {}", goss_rs::VERSION);
        return ExitCode::SUCCESS;
    }

    let alpha_ok = check_alpha_gate_value(&cli);
    let Some(cmd) = cli.command else {
        let mut c = Cli::command();
        let _ = c.print_help();
        println!();
        return ExitCode::SUCCESS;
    };

    if let Commands::Completion { shell } = cmd {
        let mut c = Cli::command();
        clap_complete::generate(shell, &mut c, "goss", &mut io::stdout());
        return ExitCode::SUCCESS;
    }

    if !alpha_ok {
        print_alpha_message();
        return ExitCode::from(1);
    }

    let limits = SafetyLimits::default();

    match cmd {
        Commands::Validate(args) => {
            let env_no_color = parse_env_bool("GOSS_NOCOLOR");
            let env_color = parse_env_bool("GOSS_COLOR");
            // Matches upstream `cmd/goss/goss.go:50-56`: `--color` wins if both are set.
            let color_mode = if args.color || env_color {
                ColorMode::Always
            } else if args.no_color || env_no_color {
                ColorMode::Never
            } else {
                ColorMode::Auto
            };
            let opts = ValidateOptions {
                output_format: args.format,
                format_options: args.format_options,
                color: color_mode,
                sleep: args.sleep,
                retry_timeout: args.retry_timeout,
                max_concurrent: args.max_concurrent.max(1) as usize,
                package_manager: cli.package,
                disabled_resource_types: Vec::new(),
                limits,
            };
            let mut stdout = io::stdout().lock();
            let (code, err) = goss_rs::validate_file(
                &cli.gossfile,
                &cli.vars,
                &cli.vars_inline,
                &cli.log_level,
                &opts,
                &mut stdout,
            );
            if let Some(e) = err {
                let use_color = color_mode.resolve_for_stdout();
                let msg = format!("Error: {e}\n");
                print!("{}", paint_red(&msg, use_color));
            }
            ExitCode::from((code & 0xff) as u8)
        }
        Commands::Serve(args) => {
            let opts = ServeOptions {
                listen_addr: args.listen_addr,
                endpoint: args.endpoint,
                output_format: args.format,
                format_options: args.format_options,
                cache: args.cache,
                max_concurrent: args.max_concurrent.max(1) as usize,
                package_manager: cli.package,
                disabled_resource_types: Vec::new(),
                limits,
            };
            if let Err(e) = goss_rs::serve_file(
                &cli.gossfile,
                &cli.vars,
                &cli.vars_inline,
                &cli.log_level,
                opts,
            ) {
                goss_rs::logging::log_plain(&e.to_string());
                return ExitCode::from(1);
            }
            ExitCode::SUCCESS
        }
        Commands::Render(args) => {
            match goss_rs::render_file(
                &cli.gossfile,
                &cli.vars,
                &cli.vars_inline,
                args.debug,
                &limits,
            ) {
                Ok(rendered) => {
                    print!("{rendered}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    goss_rs::logging::log_plain(&e.to_string());
                    ExitCode::from(1)
                }
            }
        }
        Commands::Autoadd(args) => {
            if let Err(e) = goss_rs::autoadd_to_file(
                &cli.gossfile,
                &args.resources,
                &cli.package,
                true,
                &limits,
            ) {
                goss_rs::logging::log_plain(&e.to_string());
                return ExitCode::from(1);
            }
            ExitCode::SUCCESS
        }
        Commands::Add(args) => {
            let base_excludes = args.exclude_attr;
            let (res_type, keys, opts) = match args.resource {
                AddSubcommand::Package { keys } => (
                    "Package",
                    keys,
                    AddOptions {
                        exclude_attrs: base_excludes,
                        ..Default::default()
                    },
                ),
                AddSubcommand::File { keys } => (
                    "File",
                    keys,
                    AddOptions {
                        exclude_attrs: base_excludes,
                        ..Default::default()
                    },
                ),
                AddSubcommand::Addr { timeout, keys } => (
                    "Addr",
                    keys,
                    AddOptions {
                        exclude_attrs: base_excludes,
                        timeout_ms: timeout.as_millis() as u64,
                        ..Default::default()
                    },
                ),
                AddSubcommand::Port { keys } => (
                    "Port",
                    keys,
                    AddOptions {
                        exclude_attrs: base_excludes,
                        ..Default::default()
                    },
                ),
                AddSubcommand::Service { keys } => (
                    "Service",
                    keys,
                    AddOptions {
                        exclude_attrs: base_excludes,
                        ..Default::default()
                    },
                ),
                AddSubcommand::User { keys } => (
                    "User",
                    keys,
                    AddOptions {
                        exclude_attrs: base_excludes,
                        ..Default::default()
                    },
                ),
                AddSubcommand::Group { keys } => (
                    "Group",
                    keys,
                    AddOptions {
                        exclude_attrs: base_excludes,
                        ..Default::default()
                    },
                ),
                AddSubcommand::Command { timeout, keys } => (
                    "Command",
                    keys,
                    AddOptions {
                        exclude_attrs: base_excludes,
                        timeout_ms: timeout.as_millis() as u64,
                        ..Default::default()
                    },
                ),
                AddSubcommand::Dns {
                    timeout,
                    server,
                    keys,
                } => (
                    "DNS",
                    keys,
                    AddOptions {
                        exclude_attrs: base_excludes,
                        timeout_ms: timeout.as_millis() as u64,
                        server,
                        ..Default::default()
                    },
                ),
                AddSubcommand::Process { keys } => (
                    "Process",
                    keys,
                    AddOptions {
                        exclude_attrs: base_excludes,
                        ..Default::default()
                    },
                ),
                AddSubcommand::Http {
                    insecure,
                    no_follow_redirects,
                    timeout,
                    username,
                    password,
                    proxy,
                    keys,
                } => (
                    "HTTP",
                    keys,
                    AddOptions {
                        exclude_attrs: base_excludes,
                        timeout_ms: timeout.as_millis() as u64,
                        allow_insecure: insecure,
                        no_follow_redirects,
                        username,
                        password,
                        proxy,
                        ..Default::default()
                    },
                ),
                AddSubcommand::Goss { keys } => (
                    "Gossfile",
                    keys,
                    AddOptions {
                        exclude_attrs: base_excludes,
                        ..Default::default()
                    },
                ),
                AddSubcommand::KernelParam { keys } => (
                    "KernelParam",
                    keys,
                    AddOptions {
                        exclude_attrs: base_excludes,
                        ..Default::default()
                    },
                ),
                AddSubcommand::Mount { timeout, keys } => (
                    "Mount",
                    keys,
                    AddOptions {
                        exclude_attrs: base_excludes,
                        timeout_ms: timeout.as_millis() as u64,
                        ..Default::default()
                    },
                ),
                AddSubcommand::Interface { keys } => (
                    "Interface",
                    keys,
                    AddOptions {
                        exclude_attrs: base_excludes,
                        ..Default::default()
                    },
                ),
            };
            if let Err(e) = goss_rs::add_to_file(
                &cli.gossfile,
                res_type,
                &keys,
                &cli.log_level,
                &cli.package,
                &opts,
                true,
                &limits,
            ) {
                goss_rs::logging::log_plain(&e.to_string());
                return ExitCode::from(1);
            }
            ExitCode::SUCCESS
        }
        Commands::Completion { .. } => unreachable!(),
    }
}

/// Supports upstream's `goss h [subcommand]` alias for `help`.
fn rewrite_help_alias(mut args: Vec<String>) -> Vec<String> {
    if args.get(1).is_some_and(|a| a == "h") {
        args[1] = "help".to_string();
    }
    args
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn check_alpha_gate_value(cli: &Cli) -> bool {
    cli.use_alpha == "1"
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn check_alpha_gate_value(_cli: &Cli) -> bool {
    true
}

#[cfg(target_os = "windows")]
fn print_alpha_message() {
    goss_rs::logging::log_plain(
        "Terminating.\n\nTo bypass this and use the binary anyway:\n\nIn cmd:        set GOSS_USE_ALPHA=1\nIn powershell: $env:GOSS_USE_ALPHA=1\nIn bash:       export GOSS_USE_ALPHA=1",
    );
}

#[cfg(target_os = "macos")]
fn print_alpha_message() {
    goss_rs::logging::log_plain(
        "Terminating.\n\nTo bypass this and use the binary anyway:\n\nexport GOSS_USE_ALPHA=1",
    );
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn print_alpha_message() {}
