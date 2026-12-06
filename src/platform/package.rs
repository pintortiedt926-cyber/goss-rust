use std::fs;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use crate::error::SafetyLimits;
use crate::platform::exec::{ExecError, run_program};
use crate::platform::{PackageProvider, SysResult, has_command};

const ERR_NULL_PACKAGE: &str =
    "Could not detect Package type on this system, please use --package flag to explicitly set it";
const ERR_VERSION_NOT_FOUND: &str = "Package version not found";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageManagerKind {
    Dpkg,
    Rpm,
    Apk,
    Pacman,
    None,
}

pub fn detect_distro() -> &'static str {
    if let Ok(b) = fs::read("/etc/lsb-release")
        && String::from_utf8_lossy(&b).contains("Ubuntu")
    {
        return "ubuntu";
    }
    if Path::new("/etc/redhat-release").exists() || Path::new("/etc/system-release").exists() {
        return "redhat";
    }
    if Path::new("/etc/alpine-release").exists() {
        return "alpine";
    }
    if Path::new("/etc/arch-release").exists() {
        return "arch";
    }
    if Path::new("/etc/debian_version").exists() {
        return "debian";
    }
    ""
}

pub fn detect_package_manager() -> &'static str {
    match detect_distro() {
        "ubuntu" | "debian" => return "dpkg",
        "redhat" => return "rpm",
        "alpine" => return "apk",
        "arch" => return "pacman",
        _ => {}
    }
    for mgr in ["dpkg", "rpm", "apk", "pacman"] {
        if has_command(mgr) {
            return mgr;
        }
    }
    ""
}

pub fn select_package_manager(override_name: &str) -> PackageManagerKind {
    let chosen = match override_name {
        "dpkg" | "apk" | "pacman" | "rpm" => override_name,
        _ => detect_package_manager(),
    };
    match chosen {
        "dpkg" => PackageManagerKind::Dpkg,
        "apk" => PackageManagerKind::Apk,
        "pacman" => PackageManagerKind::Pacman,
        "rpm" => PackageManagerKind::Rpm,
        _ => PackageManagerKind::None,
    }
}

#[derive(Debug, Clone)]
struct PkgState {
    installed: bool,
    versions: Vec<String>,
    err: Option<String>,
}

pub struct DefPackage {
    name: String,
    kind: PackageManagerKind,
    limits: SafetyLimits,
    state: OnceLock<PkgState>,
}

impl DefPackage {
    pub fn new(name: &str, kind: PackageManagerKind, limits: SafetyLimits) -> Self {
        Self {
            name: name.to_string(),
            kind,
            limits,
            state: OnceLock::new(),
        }
    }

    fn load(&self) -> &PkgState {
        self.state.get_or_init(|| self.query())
    }

    fn query(&self) -> PkgState {
        let timeout = Duration::from_millis(self.limits.system_command_timeout_ms);
        let cap = self.limits.max_command_output_bytes;
        match self.kind {
            PackageManagerKind::None => PkgState {
                installed: false,
                versions: Vec::new(),
                err: Some(ERR_NULL_PACKAGE.into()),
            },
            PackageManagerKind::Dpkg => match run_program(
                "dpkg-query",
                &["-f", "${Status} ${Version}\n", "-W", &self.name],
                timeout,
                cap,
            ) {
                Ok(out) if out.status == 0 => {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    let versions = parse_dpkg_output(&stdout);
                    PkgState {
                        installed: !versions.is_empty(),
                        versions,
                        err: None,
                    }
                }
                Ok(_) => PkgState {
                    installed: false,
                    versions: Vec::new(),
                    err: None,
                },
                Err(ExecError::NotFound(e)) => PkgState {
                    installed: false,
                    versions: Vec::new(),
                    err: Some(e),
                },
                Err(e) => PkgState {
                    installed: false,
                    versions: Vec::new(),
                    err: Some(e.to_string()),
                },
            },
            PackageManagerKind::Rpm => match run_program(
                "rpm",
                &[
                    "-q",
                    "--nosignature",
                    "--nohdrchk",
                    "--nodigest",
                    "--qf",
                    "%|EPOCH?{%{EPOCH}:}:{}|%{VERSION}-%{RELEASE}\n",
                    &self.name,
                ],
                timeout,
                cap,
            ) {
                Ok(out) if out.status == 0 => {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    let versions = parse_rpm_output(&stdout);
                    PkgState {
                        installed: !versions.is_empty(),
                        versions,
                        err: None,
                    }
                }
                Ok(_) => PkgState {
                    installed: false,
                    versions: Vec::new(),
                    err: None,
                },
                Err(ExecError::NotFound(e)) => PkgState {
                    installed: false,
                    versions: Vec::new(),
                    err: Some(e),
                },
                Err(e) => PkgState {
                    installed: false,
                    versions: Vec::new(),
                    err: Some(e.to_string()),
                },
            },
            PackageManagerKind::Apk => {
                match run_program("apk", &["version", &self.name], timeout, cap) {
                    Ok(out) if out.status == 0 => {
                        let stdout = String::from_utf8_lossy(&out.stdout);
                        let versions = parse_apk_output(&stdout, &self.name);
                        PkgState {
                            installed: !versions.is_empty(),
                            versions,
                            err: None,
                        }
                    }
                    Ok(_) => PkgState {
                        installed: false,
                        versions: Vec::new(),
                        err: None,
                    },
                    Err(ExecError::NotFound(e)) => PkgState {
                        installed: false,
                        versions: Vec::new(),
                        err: Some(e),
                    },
                    Err(e) => PkgState {
                        installed: false,
                        versions: Vec::new(),
                        err: Some(e.to_string()),
                    },
                }
            }
            PackageManagerKind::Pacman => match run_program(
                "pacman",
                &["-Q", "--color", "never", "--noconfirm", &self.name],
                timeout,
                cap,
            ) {
                Ok(out) if out.status == 0 => {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    let versions = parse_pacman_output(&stdout);
                    PkgState {
                        installed: !versions.is_empty(),
                        versions,
                        err: None,
                    }
                }
                Ok(_) => PkgState {
                    installed: false,
                    versions: Vec::new(),
                    err: None,
                },
                Err(ExecError::NotFound(e)) => PkgState {
                    installed: false,
                    versions: Vec::new(),
                    err: Some(e),
                },
                Err(e) => PkgState {
                    installed: false,
                    versions: Vec::new(),
                    err: Some(e.to_string()),
                },
            },
        }
    }
}

impl PackageProvider for DefPackage {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn installed(&self) -> SysResult<bool> {
        let st = self.load();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        Ok(st.installed)
    }

    fn versions(&self) -> SysResult<Vec<String>> {
        let st = self.load();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        if st.versions.is_empty() {
            return Err(ERR_VERSION_NOT_FOUND.into());
        }
        Ok(st.versions.clone())
    }
}

pub fn parse_dpkg_output(stdout: &str) -> Vec<String> {
    let mut versions = Vec::new();
    for line in stdout.trim().lines() {
        if !line.starts_with("install ok installed") && !line.starts_with("hold ok installed") {
            continue;
        }
        if let Some(ver) = line.split_whitespace().nth(3) {
            versions.push(ver.to_string());
        }
    }
    versions
}

pub fn parse_rpm_output(stdout: &str) -> Vec<String> {
    stdout
        .trim()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

pub fn parse_apk_output(stdout: &str, pkg_name: &str) -> Vec<String> {
    let prefix = format!("{pkg_name}-");
    let mut versions = Vec::new();
    for line in stdout.trim().lines() {
        if line.starts_with("Installed:") || line.starts_with("WARNING") || line.trim().is_empty() {
            continue;
        }
        if let Some(first) = line.split_whitespace().next() {
            versions.push(first.strip_prefix(&prefix).unwrap_or(first).to_string());
        }
    }
    versions
}

pub fn parse_pacman_output(stdout: &str) -> Vec<String> {
    stdout
        .split_whitespace()
        .nth(1)
        .map(|v| vec![v.to_string()])
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_four_package_managers() {
        assert_eq!(
            parse_dpkg_output(
                "install ok installed 1.2.3-1\nhold ok installed 2.0.0\ndeinstall ok config-files 0.9\n"
            ),
            vec!["1.2.3-1", "2.0.0"]
        );
        assert_eq!(
            parse_rpm_output("1:2.4.62-13.el9\n"),
            vec!["1:2.4.62-13.el9"]
        );
        assert_eq!(
            parse_apk_output(
                "WARNING: ignoring repo\nInstalled:                                Available:\napache2-2.4.67-r0                         = 2.4.67-r0\n",
                "apache2"
            ),
            vec!["2.4.67-r0"]
        );
        assert_eq!(parse_pacman_output("bash 5.2.037-1\n"), vec!["5.2.037-1"]);
    }
}
