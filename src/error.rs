use thiserror::Error;

/// Exit code used by upstream Goss for configuration loading and parsing errors (`EX_CONFIG`).
pub const EXIT_CONFIG_ERROR: i32 = 78;
/// Exit code used by upstream Goss when `validate --retry-timeout` expires.
pub const EXIT_RETRY_TIMEOUT: i32 = 3;
/// Exit code used by the Nagios formatter when one or more checks fail.
pub const EXIT_NAGIOS_CRITICAL: i32 = 2;

/// Configurable resource limits preventing pathological inputs from exhausting memory or time.
#[derive(Debug, Clone, Copy)]
pub struct SafetyLimits {
    /// Maximum size of a single gossfile, vars file, or `readFile` input in bytes.
    pub max_config_file_bytes: usize,
    /// Maximum recursive `gossfile` import depth (matches upstream limit of 50).
    pub max_import_depth: usize,
    /// Maximum total imported gossfiles per validation/render run.
    pub max_total_imports: usize,
    /// Maximum files matched by a single glob pattern in `gossfile`.
    pub max_glob_matches: usize,
    /// Maximum YAML alias tokens (`*name`) permitted in a single input document.
    pub max_yaml_aliases: usize,
    /// Maximum total iterations across loops in a single template execution.
    pub max_template_iterations: usize,
    /// Maximum nested `template` / `block` call depth.
    pub max_template_depth: usize,
    /// Maximum bytes captured from a subprocess `stdout` or `stderr`.
    pub max_command_output_bytes: usize,
    /// Maximum bytes read from an HTTP response body.
    pub max_http_body_bytes: usize,
    /// Maximum bytes read per line by the `have-patterns` scanner (matches upstream 1 MiB).
    pub max_scan_line_bytes: usize,
    /// Maximum timeout for internal system utility queries (package/service managers).
    pub system_command_timeout_ms: u64,
}

impl Default for SafetyLimits {
    fn default() -> Self {
        Self {
            max_config_file_bytes: 16 * 1024 * 1024,
            max_import_depth: 50,
            max_total_imports: 1024,
            max_glob_matches: 1024,
            max_yaml_aliases: 256,
            max_template_iterations: 1_000_000,
            max_template_depth: 64,
            max_command_output_bytes: 32 * 1024 * 1024,
            max_http_body_bytes: 64 * 1024 * 1024,
            max_scan_line_bytes: 1024 * 1024,
            system_command_timeout_ms: 30_000,
        }
    }
}

/// Library-level errors produced by `goss-rs`.
#[derive(Debug, Error)]
pub enum GossError {
    #[error("file error: {0}")]
    File(String),

    #[error("unknown file extension: {0}")]
    UnknownExtension(String),

    #[error("unable to determine format from content")]
    CannotDetermineFormat,

    #[error("max depth of {0} reached, possibly due to dependency loop in goss file")]
    MaxDepth(usize),

    #[error("import limit of {0} files exceeded")]
    MaxImports(usize),

    #[error("file size limit of {limit} bytes exceeded for {path}")]
    FileTooLarge { path: String, limit: usize },

    #[error("YAML alias limit of {0} exceeded")]
    YamlAliasLimit(usize),

    #[error("error in expanding glob pattern: {0}")]
    GlobPattern(String),

    #[error("no matched files were found: {0:?}")]
    GlobNoMatch(String),

    #[error("glob pattern matched more than {0} files")]
    GlobLimit(usize),

    #[error("failed while loading vars file {file:?}: {source}")]
    VarsLoad {
        file: String,
        #[source]
        source: Box<GossError>,
    },

    #[error("loading vars file '{file}'\n{message}")]
    VarsFile { file: String, message: String },

    #[error("loading inline vars\n{0}")]
    VarsInline(String),

    #[error("template error: {0}")]
    Template(String),

    #[error("parse error: {0}")]
    Parse(String),

    #[error("invalid Attribute for {resource_type}:{id}: {attribute}")]
    InvalidAttribute {
        resource_type: String,
        id: String,
        attribute: String,
    },

    #[error("Could not parse resource {resource_type}:{id}")]
    NullResource { resource_type: String, id: String },

    #[error("found 0 tests, source: {0}")]
    NoTests(String),

    #[error("bad output format: {0}")]
    BadOutputFormat(String),

    #[error("Unsupported log level: {0}")]
    UnsupportedLogLevel(String),

    #[error("invalid duration {0:?}: {1}")]
    InvalidDuration(String, String),

    #[error("timeout of {0} reached before tests entered a passing state")]
    RetryTimeout(String),

    #[error("undefined resource name: {0}")]
    UndefinedResource(String),

    #[error("failed to write {path}: {message}")]
    Write { path: String, message: String },

    #[error("rendering failed: {0}")]
    Render(String),

    #[error("server error: {0}")]
    Server(String),

    #[error("system error: {0}")]
    System(String),

    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, GossError>;
