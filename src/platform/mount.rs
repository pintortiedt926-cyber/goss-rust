use std::collections::HashSet;
use std::sync::OnceLock;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crate::duration::format_go_duration;
use crate::platform::{MountProvider, SysResult};

#[derive(Debug, Clone)]
pub struct MountInfo {
    pub mountpoint: String,
    pub options: String,
    pub fstype: String,
    pub source: String,
    pub vfs_options: String,
}

struct MountState {
    exists: bool,
    info: Option<MountInfo>,
    usage: i64,
    err: Option<String>,
}

pub struct DefMount {
    mountpoint: String,
    timeout_ms: u64,
    state: OnceLock<MountState>,
}

impl DefMount {
    pub fn new(mountpoint: &str, timeout_ms: u64) -> Self {
        Self {
            mountpoint: mountpoint.to_string(),
            timeout_ms,
            state: OnceLock::new(),
        }
    }

    fn setup(&self) -> &MountState {
        self.state.get_or_init(|| {
            let timeout = Duration::from_millis(self.timeout_ms.max(1));
            match get_mount_with_timeout(&self.mountpoint, timeout) {
                Ok(info) => match get_usage(&self.mountpoint) {
                    Ok(usage) => MountState {
                        exists: true,
                        info: Some(info),
                        usage,
                        err: None,
                    },
                    Err(e) => MountState {
                        exists: true,
                        info: Some(info),
                        usage: -1,
                        err: Some(e),
                    },
                },
                Err(MountError::NotFound) => MountState {
                    exists: false,
                    info: None,
                    usage: -1,
                    err: Some("Mountpoint not found".into()),
                },
                Err(MountError::Other(e)) => MountState {
                    exists: false,
                    info: None,
                    usage: -1,
                    err: Some(e),
                },
            }
        })
    }
}

impl MountProvider for DefMount {
    fn mountpoint(&self) -> String {
        self.mountpoint.clone()
    }

    fn exists(&self) -> SysResult<bool> {
        let st = self.setup();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        Ok(st.exists)
    }

    fn opts(&self) -> SysResult<Vec<String>> {
        let st = self.setup();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        let Some(ref info) = st.info else {
            return Err("Mountpoint not found".into());
        };
        let mut seen = HashSet::new();
        let mut uniq = Vec::new();
        for opt in split_mount_info(&info.options) {
            if seen.insert(opt.clone()) {
                uniq.push(opt);
            }
        }
        Ok(uniq)
    }

    fn vfs_opts(&self) -> SysResult<Vec<String>> {
        let st = self.setup();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        let Some(ref info) = st.info else {
            return Err("Mountpoint not found".into());
        };
        Ok(split_mount_info(&info.vfs_options))
    }

    fn source(&self) -> SysResult<String> {
        let st = self.setup();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        st.info
            .as_ref()
            .map(|i| i.source.clone())
            .ok_or_else(|| "Mountpoint not found".into())
    }

    fn filesystem(&self) -> SysResult<String> {
        let st = self.setup();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        st.info
            .as_ref()
            .map(|i| i.fstype.clone())
            .ok_or_else(|| "Mountpoint not found".into())
    }

    fn usage(&self) -> SysResult<i64> {
        let st = self.setup();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        Ok(st.usage)
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
enum MountError {
    NotFound,
    Other(String),
}

fn get_mount_with_timeout(mountpoint: &str, timeout: Duration) -> Result<MountInfo, MountError> {
    let mp = mountpoint.to_string();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(read_mount(&mp));
    });
    match rx.recv_timeout(timeout) {
        Ok(res) => res,
        Err(_) => Err(MountError::Other(format!(
            "getMount operation timed out after {} milliseconds",
            format_go_duration(timeout)
        ))),
    }
}

#[cfg(target_os = "linux")]
fn read_mount(mountpoint: &str) -> Result<MountInfo, MountError> {
    let content = std::fs::read_to_string("/proc/self/mountinfo")
        .map_err(|e| MountError::Other(format!("open /proc/self/mountinfo: {e}")))?;
    parse_mountinfo(&content)
        .into_iter()
        .find(|m| m.mountpoint == mountpoint)
        .ok_or(MountError::NotFound)
}

#[cfg(not(target_os = "linux"))]
fn read_mount(_mountpoint: &str) -> Result<MountInfo, MountError> {
    Err(MountError::Other(
        "mount resource is only supported on Linux (/proc/self/mountinfo)".into(),
    ))
}

#[cfg(target_os = "linux")]
fn get_usage(mountpoint: &str) -> SysResult<i64> {
    use std::ffi::CString;
    let cpath = CString::new(mountpoint).map_err(|_| "invalid mountpoint path".to_string())?;
    let mut stat = std::mem::MaybeUninit::<libc::statfs>::zeroed();
    // SAFETY: `cpath` is NUL-terminated and `stat` points to valid writable storage.
    let rc = unsafe { libc::statfs(cpath.as_ptr(), stat.as_mut_ptr()) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: `statfs` succeeded and initialized `stat`.
    let st = unsafe { stat.assume_init() };
    if st.f_blocks == 0 {
        return Ok(0);
    }
    let pct_free = (st.f_bfree as f64) / (st.f_blocks as f64);
    let usage = ((1.0 - pct_free) * 100.0).round();
    Ok(usage as i64)
}

#[cfg(not(target_os = "linux"))]
fn get_usage(_mountpoint: &str) -> SysResult<i64> {
    Err("Not implemented".into())
}

/// Parses Linux `/proc/self/mountinfo` entries matching `github.com/moby/sys/mountinfo`.
pub fn parse_mountinfo(content: &str) -> Vec<MountInfo> {
    let mut out = Vec::new();
    for line in content.lines() {
        let fields: Vec<&str> = line.split(' ').collect();
        if fields.len() < 10 {
            continue;
        }
        let Some(sep_idx) = fields.iter().position(|&f| f == "-") else {
            continue;
        };
        if sep_idx < 6 || sep_idx + 3 >= fields.len() {
            continue;
        }
        out.push(MountInfo {
            mountpoint: unescape_mountinfo(fields[4]),
            options: unescape_mountinfo(fields[5]),
            fstype: unescape_mountinfo(fields[sep_idx + 1]),
            source: unescape_mountinfo(fields[sep_idx + 2]),
            vfs_options: unescape_mountinfo(fields[sep_idx + 3]),
        });
    }
    out
}

fn unescape_mountinfo(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && bytes[i + 1..i + 4]
                .iter()
                .all(|b| (b'0'..=b'7').contains(b))
        {
            let oct = &s[i + 1..i + 4];
            if let Ok(v) = u8::from_str_radix(oct, 8) {
                out.push(v);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Splits comma-separated mount options ignoring commas inside double quotes.
pub fn split_mount_info(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for ch in s.chars() {
        if ch == '"' {
            quoted = !quoted;
            cur.push(ch);
        } else if ch == ',' && !quoted {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mountinfo_with_escapes_and_quoted_opts() {
        let sample = "29 1 0:5 / /dev\\040tmp rw,nosuid,rw shared:2 - tmpfs tmpfs rw,mode=755,context=\"a,b\"\n";
        let infos = parse_mountinfo(sample);
        assert_eq!(infos.len(), 1);
        assert_eq!(infos[0].mountpoint, "/dev tmp");
        assert_eq!(infos[0].fstype, "tmpfs");
        assert_eq!(infos[0].source, "tmpfs");
        assert_eq!(
            split_mount_info(&infos[0].vfs_options),
            vec!["rw", "mode=755", "context=\"a,b\""]
        );
    }
}
