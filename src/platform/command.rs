use std::io::{Cursor, Read};
use std::sync::OnceLock;
use std::time::Duration;

use crate::error::SafetyLimits;
use crate::logging::{LogLevel, enabled, log_msg};
use crate::platform::exec::run_shell;
use crate::platform::{CommandProvider, SysResult};

struct CmdState {
    exit_status: i64,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    err: Option<String>,
}

pub struct DefCommand {
    command: String,
    timeout_ms: u64,
    limits: SafetyLimits,
    state: OnceLock<CmdState>,
}

impl DefCommand {
    pub fn new(command: &str, timeout_ms: u64, limits: SafetyLimits) -> Self {
        Self {
            command: command.to_string(),
            timeout_ms,
            limits,
            state: OnceLock::new(),
        }
    }

    fn setup(&self) -> &CmdState {
        self.state.get_or_init(|| {
            let timeout = Duration::from_millis(self.timeout_ms);
            match run_shell(&self.command, timeout, self.limits.max_command_output_bytes) {
                Ok(out) => {
                    if enabled(LogLevel::Debug) {
                        log_bytes(&out.stdout, "[Command][stdout]");
                        log_bytes(&out.stderr, "[Command][stderr]");
                    }
                    CmdState {
                        exit_status: i64::from(out.status),
                        stdout: out.stdout,
                        stderr: out.stderr,
                        err: None,
                    }
                }
                Err(e) => CmdState {
                    exit_status: 0,
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                    err: Some(e.to_string()),
                },
            }
        })
    }
}

fn log_bytes(bytes: &[u8], prefix: &str) {
    if bytes.is_empty() {
        return;
    }
    for line in String::from_utf8_lossy(bytes).split('\n') {
        log_msg(LogLevel::Debug, &format!("{prefix} {line}"));
    }
}

impl CommandProvider for DefCommand {
    fn command(&self) -> String {
        self.command.clone()
    }

    fn exit_status(&self) -> SysResult<i64> {
        let st = self.setup();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        Ok(st.exit_status)
    }

    fn stdout(&self) -> SysResult<Box<dyn Read>> {
        let st = self.setup();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        Ok(Box::new(Cursor::new(st.stdout.clone())))
    }

    fn stderr(&self) -> SysResult<Box<dyn Read>> {
        let st = self.setup();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        Ok(Box::new(Cursor::new(st.stderr.clone())))
    }
}
