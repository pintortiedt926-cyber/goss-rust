use std::io::{self, Read};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::duration::format_go_duration;

#[derive(Debug)]
pub struct ExecOutput {
    pub status: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

#[derive(Debug)]
pub enum ExecError {
    NotFound(String),
    TimedOut(Duration),
    Io(String),
}

impl std::fmt::Display for ExecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound(msg) => f.write_str(msg),
            Self::TimedOut(d) => write!(
                f,
                "Command execution timed out ({})",
                format_go_duration(*d)
            ),
            Self::Io(msg) => f.write_str(msg),
        }
    }
}

/// Runs an external program directly with explicit arguments (no shell invocation),
/// bounded output capture, timeout enforcement, and process-group cleanup on timeout.
pub fn run_program(
    program: &str,
    args: &[&str],
    timeout: Duration,
    max_output_bytes: usize,
) -> Result<ExecOutput, ExecError> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_process_group(&mut cmd);
    spawn_and_wait(cmd, program, timeout, max_output_bytes)
}

/// Runs a trusted user-configured shell command matching upstream `system/command_{posix,windows}.go`.
pub fn run_shell(
    command_str: &str,
    timeout: Duration,
    max_output_bytes: usize,
) -> Result<ExecOutput, ExecError> {
    #[cfg(unix)]
    let (mut cmd, prog) = {
        let mut c = Command::new("sh");
        c.arg("-c").arg(command_str);
        (c, "sh")
    };

    #[cfg(windows)]
    let (mut cmd, prog) = {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd");
        c.raw_arg("/c").raw_arg(command_str);
        (c, "cmd")
    };

    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_process_group(&mut cmd);
    spawn_and_wait(cmd, prog, timeout, max_output_bytes)
}

#[cfg(unix)]
fn configure_process_group(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: `setpgid(0, 0)` is async-signal-safe per POSIX and places the child in its own
    // process group so timeouts can kill the entire child subtree cleanly.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setpgid(0, 0) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

#[cfg(not(unix))]
fn configure_process_group(_cmd: &mut Command) {}

fn kill_child_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        let pid = child.id() as libc::pid_t;
        if pid > 0 {
            // SAFETY: The child called `setpgid(0, 0)` before exec, so `-pid` targets only
            // the child's own process group.
            unsafe {
                let _ = libc::kill(-pid, libc::SIGKILL);
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn spawn_and_wait(
    mut cmd: Command,
    program: &str,
    timeout: Duration,
    max_output_bytes: usize,
) -> Result<ExecOutput, ExecError> {
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            ExecError::NotFound(format!(
                "exec: {program:?}: executable file not found in $PATH"
            ))
        } else {
            ExecError::Io(format!("exec {program}: {e}"))
        }
    })?;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let out_handle = thread::spawn(move || read_bounded(stdout_pipe, max_output_bytes));
    let err_handle = thread::spawn(move || read_bounded(stderr_pipe, max_output_bytes));

    let deadline = if timeout.is_zero() {
        None
    } else {
        Some(Instant::now() + timeout)
    };

    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if let Some(dl) = deadline
                    && Instant::now() >= dl
                {
                    kill_child_tree(&mut child);
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err(ExecError::TimedOut(timeout));
                }
                thread::sleep(Duration::from_millis(2));
            }
            Err(e) => {
                kill_child_tree(&mut child);
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(ExecError::Io(format!("wait {program}: {e}")));
            }
        }
    };

    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();

    let code = status.code().unwrap_or(-1);
    Ok(ExecOutput {
        status: code,
        stdout,
        stderr,
    })
}

fn read_bounded<R: Read>(pipe: Option<R>, max_bytes: usize) -> Vec<u8> {
    let Some(mut reader) = pipe else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let remaining = max_bytes.saturating_sub(out.len());
                if remaining > 0 {
                    out.extend_from_slice(&buf[..n.min(remaining)]);
                }
                // Keep draining to prevent SIGPIPE/deadlock if command writes beyond cap.
            }
            Err(_) => break,
        }
    }
    out
}
