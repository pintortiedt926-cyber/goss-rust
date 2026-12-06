use std::collections::HashMap;

use crate::platform::{ProcessProvider, SysResult};

pub struct DefProcess {
    executable: String,
    procs: SysResult<HashMap<String, Vec<i32>>>,
}

impl DefProcess {
    pub fn new(executable: &str, procs: SysResult<HashMap<String, Vec<i32>>>) -> Self {
        Self {
            executable: executable.to_string(),
            procs,
        }
    }
}

impl ProcessProvider for DefProcess {
    fn executable(&self) -> String {
        self.executable.clone()
    }

    fn running(&self) -> SysResult<bool> {
        let map = self.procs.as_ref().map_err(Clone::clone)?;
        Ok(map.contains_key(&self.executable))
    }

    fn pids(&self) -> SysResult<Vec<i32>> {
        let map = self.procs.as_ref().map_err(Clone::clone)?;
        Ok(map.get(&self.executable).cloned().unwrap_or_default())
    }
}

/// Extracts process executable name (`comm`) from Linux `/proc/<pid>/stat`,
/// matching `goss-org/go-ps` (handles spaces and parentheses inside process names).
pub fn parse_proc_stat_comm(stat: &str) -> Option<String> {
    let start = stat.find('(')?;
    let end = stat.rfind(')')?;
    if end <= start {
        return None;
    }
    Some(stat[start + 1..end].to_string())
}

#[cfg(target_os = "linux")]
pub fn get_procs() -> SysResult<HashMap<String, Vec<i32>>> {
    let mut map: HashMap<String, Vec<i32>> = HashMap::new();
    let entries = std::fs::read_dir("/proc").map_err(|e| format!("open /proc: {e}"))?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_s) = name.to_str() else {
            continue;
        };
        let Ok(pid) = name_s.parse::<i32>() else {
            continue;
        };
        // Disappearing processes (`ENOENT`/`ESRCH`) are skipped cleanly.
        let stat_path = entry.path().join("stat");
        let Ok(stat) = std::fs::read_to_string(stat_path) else {
            continue;
        };
        if let Some(comm) = parse_proc_stat_comm(&stat) {
            map.entry(comm).or_default().push(pid);
        }
    }
    Ok(map)
}

#[cfg(target_os = "windows")]
pub fn get_procs() -> SysResult<HashMap<String, Vec<i32>>> {
    use std::mem;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };

    let mut map: HashMap<String, Vec<i32>> = HashMap::new();
    // SAFETY: Standard Win32 Toolhelp32 snapshot iteration; handle is always closed.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return Err("CreateToolhelp32Snapshot failed".into());
        }
        let mut entry: PROCESSENTRY32W = mem::zeroed();
        entry.dwSize = mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let exe = String::from_utf16_lossy(&entry.szExeFile[..end]);
                map.entry(exe).or_default().push(entry.th32ProcessID as i32);
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    Ok(map)
}

#[cfg(all(unix, not(target_os = "linux")))]
pub fn get_procs() -> SysResult<HashMap<String, Vec<i32>>> {
    use std::time::Duration;
    let out = crate::platform::exec::run_program(
        "ps",
        &["-ax", "-o", "pid=,comm="],
        Duration::from_secs(10),
        16 * 1024 * 1024,
    )
    .map_err(|e| e.to_string())?;
    let mut map: HashMap<String, Vec<i32>> = HashMap::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let trimmed = line.trim();
        let Some((pid_s, comm_raw)) = trimmed.split_once(char::is_whitespace) else {
            continue;
        };
        let Ok(pid) = pid_s.parse::<i32>() else {
            continue;
        };
        let comm = comm_raw.trim();
        let base = comm.rsplit('/').next().unwrap_or(comm).to_string();
        map.entry(base).or_default().push(pid);
    }
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_stat_with_parens_and_spaces() {
        assert_eq!(
            parse_proc_stat_comm("1234 (my (weird) proc) S 1 1234"),
            Some("my (weird) proc".into())
        );
        assert_eq!(
            parse_proc_stat_comm("1 (systemd) S 0 1"),
            Some("systemd".into())
        );
    }
}
