use std::time::Duration;

use clap::{Args, Parser, Subcommand};
use clap_complete::Shell;

use crate::duration::parse_go_duration;

#[derive(Debug, Parser)]
#[command(
    name = "goss",
    about = "Quick and Easy server validation",
    version = crate::VERSION,
    disable_version_flag = true,
    subcommand_negates_reqs = false,
    arg_required_else_help = false
)]
pub struct Cli {
    /// Print the version
    #[arg(short = 'v', long = "version", action = clap::ArgAction::SetTrue)]
    pub version: bool,

    /// Goss log verbosity level [TRACE, DEBUG, INFO, WARN, ERROR]
    #[arg(
        long = "log-level",
        visible_alias = "loglevel",
        short = 'L',
        short_alias = 'l',
        default_value = "INFO",
        env = "GOSS_LOGLEVEL"
    )]
    pub log_level: String,

    /// Goss file to read from / write to (use '-' for stdin)
    #[arg(
        short = 'g',
        long = "gossfile",
        global = true,
        default_value = "./goss.yaml",
        env = "GOSS_FILE"
    )]
    pub gossfile: String,

    /// json/yaml file containing variables for template
    #[arg(long = "vars", global = true, default_value = "", env = "GOSS_VARS")]
    pub vars: String,

    /// json/yaml string containing variables for template (overwrites vars)
    #[arg(
        long = "vars-inline",
        global = true,
        default_value = "",
        env = "GOSS_VARS_INLINE"
    )]
    pub vars_inline: String,

    /// Package type to use [apk, dpkg, pacman, rpm]
    #[arg(long = "package", global = true, default_value = "")]
    pub package: String,

    /// goss on macOS/Windows is alpha-quality. Set to 1 to use anyway.
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    #[arg(
        long = "use-alpha",
        global = true,
        default_value = "0",
        env = "GOSS_USE_ALPHA"
    )]
    pub use_alpha: String,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Validate system
    #[command(visible_alias = "v")]
    Validate(ValidateArgs),

    /// Serve a health endpoint
    #[command(visible_alias = "s")]
    Serve(ServeArgs),

    /// render gossfile after imports
    #[command(visible_alias = "r")]
    Render(RenderArgs),

    /// automatically add all matching resource to the test suite
    #[command(visible_alias = "aa")]
    Autoadd(AutoaddArgs),

    /// add a resource to the test suite
    #[command(visible_alias = "a")]
    Add(AddArgs),

    /// Generate shell completion script
    Completion {
        #[arg(value_enum)]
        shell: Shell,
    },
}

#[derive(Debug, Args)]
pub struct ValidateArgs {
    /// Format to output in, valid options: [documentation json junit nagios prometheus rspecish silent structured tap]
    #[arg(
        short = 'f',
        long = "format",
        default_value = "rspecish",
        env = "GOSS_FMT"
    )]
    pub format: String,

    /// Extra options passed to the formatter, valid options: [perfdata pretty sort verbose] (also exclude_raw)
    #[arg(
        short = 'o',
        long = "format-options",
        value_delimiter = ',',
        env = "GOSS_FMT_OPTIONS"
    )]
    pub format_options: Vec<String>,

    /// Force color on
    #[arg(long = "color", action = clap::ArgAction::SetTrue)]
    pub color: bool,

    /// Force color off
    #[arg(long = "no-color", action = clap::ArgAction::SetTrue)]
    pub no_color: bool,

    /// Time to sleep between retries, only active when -r is set
    #[arg(
        short = 's',
        long = "sleep",
        default_value = "1s",
        value_parser = parse_dur_arg,
        env = "GOSS_SLEEP"
    )]
    pub sleep: Duration,

    /// Retry on failure so long as elapsed + sleep time is less than this
    #[arg(
        short = 'r',
        long = "retry-timeout",
        default_value = "0",
        value_parser = parse_dur_arg,
        env = "GOSS_RETRY_TIMEOUT"
    )]
    pub retry_timeout: Duration,

    /// Max number of tests to run concurrently
    #[arg(
        long = "max-concurrent",
        default_value_t = 50,
        env = "GOSS_MAX_CONCURRENT"
    )]
    pub max_concurrent: i64,
}

#[derive(Debug, Args)]
pub struct ServeArgs {
    /// Format to output in, valid options: [documentation json junit nagios prometheus rspecish silent structured tap]
    #[arg(
        short = 'f',
        long = "format",
        default_value = "rspecish",
        env = "GOSS_FMT"
    )]
    pub format: String,

    /// Extra options passed to the formatter, valid options: [perfdata pretty sort verbose] (also exclude_raw)
    #[arg(
        short = 'o',
        long = "format-options",
        value_delimiter = ',',
        env = "GOSS_FMT_OPTIONS"
    )]
    pub format_options: Vec<String>,

    /// Time to cache the results
    #[arg(
        short = 'c',
        long = "cache",
        default_value = "5s",
        value_parser = parse_dur_arg,
        env = "GOSS_CACHE"
    )]
    pub cache: Duration,

    /// Address to listen on [ip]:port
    #[arg(
        short = 'l',
        long = "listen-addr",
        default_value = ":8080",
        env = "GOSS_LISTEN"
    )]
    pub listen_addr: String,

    /// Endpoint to expose
    #[arg(
        short = 'e',
        long = "endpoint",
        default_value = "/healthz",
        env = "GOSS_ENDPOINT"
    )]
    pub endpoint: String,

    /// Max number of tests to run concurrently
    #[arg(
        long = "max-concurrent",
        default_value_t = 50,
        env = "GOSS_MAX_CONCURRENT"
    )]
    pub max_concurrent: i64,
}

#[derive(Debug, Args)]
pub struct RenderArgs {
    /// Print debugging info when rendering
    #[arg(short = 'd', long = "debug", action = clap::ArgAction::SetTrue)]
    pub debug: bool,
}

#[derive(Debug, Args)]
pub struct AutoaddArgs {
    /// Resource names or paths to auto-detect and add
    pub resources: Vec<String>,
}

#[derive(Debug, Args)]
pub struct AddArgs {
    /// Exclude the following attributes when adding a new resource
    #[arg(long = "exclude-attr", global = true, value_delimiter = ',')]
    pub exclude_attr: Vec<String>,

    #[command(subcommand)]
    pub resource: AddSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum AddSubcommand {
    /// add new package
    Package { keys: Vec<String> },
    /// add new file
    File { keys: Vec<String> },
    /// add new remote address:port - ex: example.com:80
    Addr {
        #[arg(long = "timeout", default_value = "500ms", value_parser = parse_dur_arg)]
        timeout: Duration,
        keys: Vec<String>,
    },
    /// add new listening [protocol]:port - ex: 80 or udp:123
    Port { keys: Vec<String> },
    /// add new service
    Service { keys: Vec<String> },
    /// add new user
    User { keys: Vec<String> },
    /// add new group
    Group { keys: Vec<String> },
    /// add new command
    Command {
        #[arg(long = "timeout", default_value = "10s", value_parser = parse_dur_arg)]
        timeout: Duration,
        keys: Vec<String>,
    },
    /// add new dns
    Dns {
        #[arg(long = "timeout", default_value = "500ms", value_parser = parse_dur_arg)]
        timeout: Duration,
        /// The IP address of a DNS server to query
        #[arg(long = "server", default_value = "")]
        server: String,
        keys: Vec<String>,
    },
    /// add new process name
    Process { keys: Vec<String> },
    /// add new http
    Http {
        #[arg(short = 'k', long = "insecure", action = clap::ArgAction::SetTrue)]
        insecure: bool,
        #[arg(
            short = 'r',
            long = "no-follow-redirects",
            action = clap::ArgAction::SetTrue
        )]
        no_follow_redirects: bool,
        #[arg(long = "timeout", default_value = "5s", value_parser = parse_dur_arg)]
        timeout: Duration,
        /// Username for basic auth
        #[arg(short = 'u', long = "username", default_value = "")]
        username: String,
        /// Password for basic auth
        #[arg(short = 'p', long = "password", default_value = "")]
        password: String,
        /// Proxy server to use. e.g. http://192.0.2.1:8080
        #[arg(short = 'x', long = "proxy", default_value = "")]
        proxy: String,
        keys: Vec<String>,
    },
    /// add new goss file, it will be imported from this one
    Goss { keys: Vec<String> },
    /// add new goss kernel param
    #[command(name = "kernel-param")]
    KernelParam { keys: Vec<String> },
    /// add new mount
    Mount {
        #[arg(long = "timeout", default_value = "1000ms", value_parser = parse_dur_arg)]
        timeout: Duration,
        keys: Vec<String>,
    },
    /// add new interface
    Interface { keys: Vec<String> },
}

fn parse_dur_arg(s: &str) -> std::result::Result<Duration, String> {
    parse_go_duration(s).map_err(|e| e.to_string())
}

/// Parses Go `strconv.ParseBool`-compatible boolean environment variables (empty -> `false`).
pub fn parse_env_bool(var_name: &str) -> bool {
    let Ok(raw) = std::env::var(var_name) else {
        return false;
    };
    matches!(raw.trim(), "1" | "t" | "T" | "true" | "TRUE" | "True")
}
