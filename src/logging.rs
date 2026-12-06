use std::io::Write;
use std::sync::atomic::{AtomicU8, Ordering};

use chrono::SecondsFormat;

use crate::error::{GossError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum LogLevel {
    Trace = 0,
    Debug = 1,
    Info = 2,
    Warn = 3,
    Error = 4,
}

impl LogLevel {
    pub fn parse(s: &str) -> Result<Self> {
        match s.to_ascii_uppercase().as_str() {
            "TRACE" => Ok(Self::Trace),
            "DEBUG" => Ok(Self::Debug),
            "INFO" => Ok(Self::Info),
            "WARN" => Ok(Self::Warn),
            "ERROR" => Ok(Self::Error),
            _ => Err(GossError::UnsupportedLogLevel(s.to_string())),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Trace => "TRACE",
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

static MIN_LEVEL: AtomicU8 = AtomicU8::new(LogLevel::Info as u8);

pub fn set_log_level(level: &str) -> Result<LogLevel> {
    let parsed = LogLevel::parse(level)?;
    MIN_LEVEL.store(parsed as u8, Ordering::Relaxed);
    log_msg(
        LogLevel::Debug,
        &format!("Setting log level to {}", parsed.as_str()),
    );
    Ok(parsed)
}

pub fn set_level_direct(level: LogLevel) {
    MIN_LEVEL.store(level as u8, Ordering::Relaxed);
}

pub fn enabled(level: LogLevel) -> bool {
    (level as u8) >= MIN_LEVEL.load(Ordering::Relaxed)
}

pub fn log_msg(level: LogLevel, msg: &str) {
    if !enabled(level) {
        return;
    }
    let ts = chrono::Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "{ts} [{}] {msg}", level.as_str());
}

pub fn log_plain(msg: &str) {
    let ts = chrono::Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "{ts} {msg}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_levels_case_insensitively() {
        assert_eq!(LogLevel::parse("trace").unwrap(), LogLevel::Trace);
        assert_eq!(LogLevel::parse("DEBUG").unwrap(), LogLevel::Debug);
        assert_eq!(LogLevel::parse("Info").unwrap(), LogLevel::Info);
        assert_eq!(LogLevel::parse("WARN").unwrap(), LogLevel::Warn);
        assert_eq!(LogLevel::parse("error").unwrap(), LogLevel::Error);
        assert!(LogLevel::parse("verbose").is_err());
    }
}
