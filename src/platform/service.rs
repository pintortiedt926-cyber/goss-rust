use std::fs;
use std::path::Path;
use std::time::Duration;

use regex::Regex;

use crate::error::SafetyLimits;
use crate::platform::exec::run_program;
#[cfg(unix)]
use crate::platform::has_command;
#[cfg(unix)]
use crate::platform::package::detect_distro;
use crate::platform::{ServiceProvider, SysResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceManagerKind {
    Systemd,
    SystemdLegacy,
    Upstart,
    AlpineInit,
    SysVInit,
    Unsupported,
}

pub fn detect_service_manager() -> ServiceManagerKind {
    #[cfg(not(unix))]
    {
        ServiceManagerKind::Unsupported
    }
    #[cfg(unix)]
    {
        if has_command("systemctl") {
            if is_legacy_systemd() {
                return ServiceManagerKind::SystemdLegacy;
            }
            return ServiceManagerKind::Systemd;
        }
        match detect_distro() {
            "ubuntu" => ServiceManagerKind::Upstart,
            "alpine" => ServiceManagerKind::AlpineInit,
            "arch" => ServiceManagerKind::Systemd,
            _ => ServiceManagerKind::SysVInit,
        }
    }
}

#[cfg(unix)]
fn is_legacy_systemd() -> bool {
    if let Ok(text) = fs::read_to_string("/etc/debian_version")
        && let Some((major_s, _)) = text.split_once('.')
        && let Ok(major) = major_s.trim().parse::<u32>()
    {
        return major < 9;
    }
    false
}

fn invalid_service(name: &str) -> bool {
    name.contains('/') || name.contains("..")
}

pub struct DefService {
    name: String,
    kind: ServiceManagerKind,
    limits: SafetyLimits,
}

impl DefService {
    pub fn new(name: &str, kind: ServiceManagerKind, limits: SafetyLimits) -> Self {
        Self {
            name: name.to_string(),
            kind,
            limits,
        }
    }

    fn timeout(&self) -> Duration {
        Duration::from_millis(self.limits.system_command_timeout_ms)
    }

    fn sysv_exists(&self) -> bool {
        Path::new(&format!("/etc/init.d/{}", self.name)).exists()
    }

    fn sysv_runlevels(&self) -> SysResult<Vec<String>> {
        let pattern = format!("/etc/rc*.d/S[0-9][0-9]{}", self.name);
        let paths = glob::glob(&pattern).map_err(|e| e.to_string())?;
        let re = Regex::new(r"/etc/rc([0-9]+)\.d/").expect("valid static regex");
        let mut out = Vec::new();
        for entry in paths.flatten() {
            let s = entry.to_string_lossy();
            if let Some(cap) = re.captures(&s)
                && let Some(m) = cap.get(1)
            {
                out.push(m.as_str().to_string());
            }
        }
        Ok(out)
    }

    fn alpine_runlevels(&self) -> SysResult<Vec<String>> {
        let pattern = format!("/etc/runlevels/*/{}", self.name);
        let paths = glob::glob(&pattern).map_err(|e| e.to_string())?;
        let re = Regex::new(r"/etc/runlevels/([^/]+)").expect("valid static regex");
        let mut out = Vec::new();
        for entry in paths.flatten() {
            let s = entry.to_string_lossy();
            if let Some(cap) = re.captures(&s)
                && let Some(m) = cap.get(1)
            {
                out.push(m.as_str().to_string());
            }
        }
        Ok(out)
    }

    fn sysv_running(&self) -> bool {
        matches!(
            run_program(
                "service",
                &[&self.name, "status"],
                self.timeout(),
                self.limits.max_command_output_bytes,
            ),
            Ok(out) if out.status == 0
        )
    }
}

impl ServiceProvider for DefService {
    fn service(&self) -> String {
        self.name.clone()
    }

    fn exists(&self) -> SysResult<bool> {
        if self.kind == ServiceManagerKind::Unsupported {
            return Err("service resource is not supported on this platform".into());
        }
        if invalid_service(&self.name) {
            return Ok(false);
        }
        match self.kind {
            ServiceManagerKind::Systemd | ServiceManagerKind::SystemdLegacy => {
                if let Ok(out) = run_program(
                    "systemctl",
                    &["-q", "list-unit-files", "--type=service"],
                    self.timeout(),
                    self.limits.max_command_output_bytes,
                ) && String::from_utf8_lossy(&out.stdout)
                    .contains(&format!("{}.service", self.name))
                {
                    return Ok(true);
                }
                if self.kind == ServiceManagerKind::SystemdLegacy && self.sysv_exists() {
                    return Ok(true);
                }
                Ok(false)
            }
            ServiceManagerKind::Upstart => {
                if Path::new(&format!("/etc/init/{}.conf", self.name)).exists() {
                    return Ok(true);
                }
                Ok(self.sysv_exists())
            }
            ServiceManagerKind::AlpineInit | ServiceManagerKind::SysVInit => Ok(self.sysv_exists()),
            ServiceManagerKind::Unsupported => unreachable!(),
        }
    }

    fn enabled(&self) -> SysResult<bool> {
        if self.kind == ServiceManagerKind::Unsupported {
            return Err("service resource is not supported on this platform".into());
        }
        if invalid_service(&self.name) {
            return Ok(false);
        }
        match self.kind {
            ServiceManagerKind::Systemd | ServiceManagerKind::SystemdLegacy => {
                if let Ok(out) = run_program(
                    "systemctl",
                    &["-q", "is-enabled", &self.name],
                    self.timeout(),
                    self.limits.max_command_output_bytes,
                ) && out.status == 0
                {
                    return Ok(true);
                }
                if self.kind == ServiceManagerKind::SystemdLegacy
                    && let Ok(rls) = self.sysv_runlevels()
                    && !rls.is_empty()
                {
                    return Ok(true);
                }
                Ok(false)
            }
            ServiceManagerKind::Upstart => {
                if let Ok(override_txt) =
                    fs::read_to_string(format!("/etc/init/{}.override", self.name))
                    && override_txt.lines().any(|l| l.starts_with("manual"))
                {
                    return Ok(false);
                }
                if let Ok(conf_txt) = fs::read_to_string(format!("/etc/init/{}.conf", self.name))
                    && conf_txt
                        .lines()
                        .any(|l| l.trim_start().starts_with("start on"))
                {
                    return Ok(true);
                }
                Ok(!self.sysv_runlevels().unwrap_or_default().is_empty())
            }
            ServiceManagerKind::AlpineInit => Ok(!self.alpine_runlevels()?.is_empty()),
            ServiceManagerKind::SysVInit => Ok(!self.sysv_runlevels()?.is_empty()),
            ServiceManagerKind::Unsupported => unreachable!(),
        }
    }

    fn running(&self) -> SysResult<bool> {
        if self.kind == ServiceManagerKind::Unsupported {
            return Err("service resource is not supported on this platform".into());
        }
        if invalid_service(&self.name) {
            return Ok(false);
        }
        match self.kind {
            ServiceManagerKind::Systemd | ServiceManagerKind::SystemdLegacy => {
                if let Ok(out) = run_program(
                    "systemctl",
                    &["-q", "is-active", &self.name],
                    self.timeout(),
                    self.limits.max_command_output_bytes,
                ) && out.status == 0
                {
                    return Ok(true);
                }
                if self.kind == ServiceManagerKind::SystemdLegacy && self.sysv_running() {
                    return Ok(true);
                }
                Ok(false)
            }
            ServiceManagerKind::Upstart => {
                if let Ok(out) = run_program(
                    "service",
                    &[&self.name, "status"],
                    self.timeout(),
                    self.limits.max_command_output_bytes,
                ) {
                    let s = String::from_utf8_lossy(&out.stdout);
                    return Ok(out.status == 0 && (s.contains("running") || s.contains("online")));
                }
                Ok(false)
            }
            ServiceManagerKind::AlpineInit | ServiceManagerKind::SysVInit => {
                Ok(self.sysv_running())
            }
            ServiceManagerKind::Unsupported => unreachable!(),
        }
    }

    fn runlevels(&self) -> SysResult<Vec<String>> {
        if self.kind == ServiceManagerKind::Unsupported {
            return Err("service resource is not supported on this platform".into());
        }
        if invalid_service(&self.name) {
            return Ok(Vec::new());
        }
        match self.kind {
            ServiceManagerKind::Systemd | ServiceManagerKind::SystemdLegacy => Ok(Vec::new()),
            ServiceManagerKind::AlpineInit => self.alpine_runlevels(),
            ServiceManagerKind::Upstart | ServiceManagerKind::SysVInit => self.sysv_runlevels(),
            ServiceManagerKind::Unsupported => unreachable!(),
        }
    }
}
