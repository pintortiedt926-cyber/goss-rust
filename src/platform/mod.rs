pub mod addr;
pub mod command;
pub mod dns;
pub mod exec;
pub mod file;
pub mod http;
pub mod interface;
pub mod kernel_param;
pub mod mount;
pub mod package;
pub mod port;
pub mod process;
pub mod service;
pub mod user_group;

use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;

use crate::error::SafetyLimits;

pub type SysResult<T> = std::result::Result<T, String>;

#[derive(Debug, Clone)]
pub struct PortEntry {
    pub ip: String,
    pub pid: String,
}

#[derive(Debug, Clone, Default)]
pub struct AddrConfig {
    pub timeout_ms: u64,
    pub local_address: String,
}

#[derive(Debug, Clone, Default)]
pub struct DnsConfig {
    pub timeout_ms: u64,
    pub server: String,
}

#[derive(Debug, Clone, Default)]
pub struct HttpConfig {
    pub method: String,
    pub timeout_ms: u64,
    pub allow_insecure: bool,
    pub no_follow_redirects: bool,
    pub request_headers: Vec<String>,
    pub request_body: String,
    pub username: String,
    pub password: String,
    pub ca_file: String,
    pub cert_file: String,
    pub key_file: String,
    pub proxy: String,
}

pub trait FileProvider {
    fn path(&self) -> String;
    fn exists(&self) -> SysResult<bool>;
    fn contents(&self) -> SysResult<Box<dyn Read>>;
    fn mode(&self) -> SysResult<String>;
    fn size(&self) -> SysResult<i64>;
    fn filetype(&self) -> SysResult<String>;
    fn owner(&self) -> SysResult<String>;
    fn uid(&self) -> SysResult<i64>;
    fn group(&self) -> SysResult<String>;
    fn gid(&self) -> SysResult<i64>;
    fn linked_to(&self) -> SysResult<String>;
    fn md5(&self) -> SysResult<String>;
    fn sha256(&self) -> SysResult<String>;
    fn sha512(&self) -> SysResult<String>;
}

pub trait PackageProvider {
    fn name(&self) -> String;
    fn exists(&self) -> SysResult<bool> {
        self.installed()
    }
    fn installed(&self) -> SysResult<bool>;
    fn versions(&self) -> SysResult<Vec<String>>;
}

pub trait ServiceProvider {
    fn service(&self) -> String;
    fn exists(&self) -> SysResult<bool>;
    fn enabled(&self) -> SysResult<bool>;
    fn running(&self) -> SysResult<bool>;
    fn runlevels(&self) -> SysResult<Vec<String>>;
}

pub trait PortProvider {
    fn port(&self) -> String;
    fn exists(&self) -> SysResult<bool> {
        self.listening()
    }
    fn listening(&self) -> SysResult<bool>;
    fn ip(&self) -> SysResult<Vec<String>>;
}

pub trait AddrProvider {
    fn address(&self) -> String;
    fn exists(&self) -> SysResult<bool> {
        self.reachable()
    }
    fn reachable(&self) -> SysResult<bool>;
}

pub trait UserProvider {
    fn username(&self) -> String;
    fn exists(&self) -> SysResult<bool>;
    fn uid(&self) -> SysResult<i64>;
    fn gid(&self) -> SysResult<i64>;
    fn groups(&self) -> SysResult<Vec<String>>;
    fn home(&self) -> SysResult<String>;
    fn shell(&self) -> SysResult<String>;
}

pub trait GroupProvider {
    fn groupname(&self) -> String;
    fn exists(&self) -> SysResult<bool>;
    fn gid(&self) -> SysResult<i64>;
}

pub trait CommandProvider {
    fn command(&self) -> String;
    fn exit_status(&self) -> SysResult<i64>;
    fn stdout(&self) -> SysResult<Box<dyn Read>>;
    fn stderr(&self) -> SysResult<Box<dyn Read>>;
}

pub trait DnsProvider {
    fn host(&self) -> String;
    fn qtype(&self) -> String;
    fn server(&self) -> String;
    fn resolvable(&self) -> SysResult<bool>;
    fn addrs(&self) -> SysResult<Vec<String>>;
}

pub trait ProcessProvider {
    fn executable(&self) -> String;
    fn exists(&self) -> SysResult<bool> {
        self.running()
    }
    fn running(&self) -> SysResult<bool>;
    fn pids(&self) -> SysResult<Vec<i32>>;
}

pub trait KernelParamProvider {
    fn key(&self) -> String;
    fn exists(&self) -> SysResult<bool> {
        Ok(self.value().is_ok())
    }
    fn value(&self) -> SysResult<String>;
}

pub trait MountProvider {
    fn mountpoint(&self) -> String;
    fn exists(&self) -> SysResult<bool>;
    fn opts(&self) -> SysResult<Vec<String>>;
    fn vfs_opts(&self) -> SysResult<Vec<String>>;
    fn source(&self) -> SysResult<String>;
    fn filesystem(&self) -> SysResult<String>;
    fn usage(&self) -> SysResult<i64>;
}

pub trait InterfaceProvider {
    fn name(&self) -> String;
    fn exists(&self) -> SysResult<bool>;
    fn addrs(&self) -> SysResult<Vec<String>>;
    fn mtu(&self) -> SysResult<i64>;
}

pub trait HttpProvider {
    fn url(&self) -> String;
    fn status(&self) -> SysResult<i64>;
    fn headers(&self) -> SysResult<Box<dyn Read>>;
    fn body(&self) -> SysResult<Box<dyn Read>>;
}

/// Abstracts all host inspection so resource validators can be unit-tested with mocks
/// and run natively against Linux/Unix/Windows in production.
pub trait SystemProvider: Send + Sync {
    fn limits(&self) -> &SafetyLimits;
    fn file(&self, path: &str) -> Box<dyn FileProvider>;
    fn package(&self, name: &str) -> Box<dyn PackageProvider>;
    fn service(&self, name: &str) -> Box<dyn ServiceProvider>;
    fn port(&self, port: &str) -> Box<dyn PortProvider>;
    fn addr(&self, address: &str, cfg: AddrConfig) -> Box<dyn AddrProvider>;
    fn user(&self, username: &str) -> Box<dyn UserProvider>;
    fn group(&self, groupname: &str) -> Box<dyn GroupProvider>;
    fn command(&self, cmd: &str, timeout_ms: u64) -> Box<dyn CommandProvider>;
    fn dns(&self, host: &str, cfg: DnsConfig) -> Box<dyn DnsProvider>;
    fn process(&self, comm: &str) -> Box<dyn ProcessProvider>;
    fn kernel_param(&self, key: &str) -> Box<dyn KernelParamProvider>;
    fn mount(&self, mountpoint: &str, timeout_ms: u64) -> Box<dyn MountProvider>;
    fn interface(&self, name: &str) -> Box<dyn InterfaceProvider>;
    fn http(&self, url: &str, cfg: HttpConfig) -> Box<dyn HttpProvider>;
    fn ports_with_pids(&self) -> HashMap<String, Vec<PortEntry>>;
}

pub struct RealSystem {
    package_manager: package::PackageManagerKind,
    service_manager: service::ServiceManagerKind,
    limits: SafetyLimits,
    ports_cache: OnceLock<SysResult<HashMap<String, Vec<PortEntry>>>>,
    procs_cache: OnceLock<SysResult<HashMap<String, Vec<i32>>>>,
}

impl RealSystem {
    pub fn new(package_manager_override: &str, limits: SafetyLimits) -> Self {
        Self {
            package_manager: package::select_package_manager(package_manager_override),
            service_manager: service::detect_service_manager(),
            limits,
            ports_cache: OnceLock::new(),
            procs_cache: OnceLock::new(),
        }
    }

    fn cached_ports(&self) -> &SysResult<HashMap<String, Vec<PortEntry>>> {
        self.ports_cache.get_or_init(|| port::get_ports(false))
    }

    fn cached_procs(&self) -> &SysResult<HashMap<String, Vec<i32>>> {
        self.procs_cache.get_or_init(process::get_procs)
    }
}

impl SystemProvider for RealSystem {
    fn limits(&self) -> &SafetyLimits {
        &self.limits
    }

    fn file(&self, path: &str) -> Box<dyn FileProvider> {
        Box::new(file::DefFile::new(
            path,
            self.limits.system_command_timeout_ms,
        ))
    }

    fn package(&self, name: &str) -> Box<dyn PackageProvider> {
        Box::new(package::DefPackage::new(
            name,
            self.package_manager,
            self.limits,
        ))
    }

    fn service(&self, name: &str) -> Box<dyn ServiceProvider> {
        Box::new(service::DefService::new(
            name,
            self.service_manager,
            self.limits,
        ))
    }

    fn port(&self, p: &str) -> Box<dyn PortProvider> {
        Box::new(port::DefPort::new(p, self.cached_ports().clone()))
    }

    fn addr(&self, address: &str, cfg: AddrConfig) -> Box<dyn AddrProvider> {
        Box::new(addr::DefAddr::new(address, cfg))
    }

    fn user(&self, username: &str) -> Box<dyn UserProvider> {
        Box::new(user_group::DefUser::new(username))
    }

    fn group(&self, groupname: &str) -> Box<dyn GroupProvider> {
        Box::new(user_group::DefGroup::new(groupname))
    }

    fn command(&self, cmd: &str, timeout_ms: u64) -> Box<dyn CommandProvider> {
        Box::new(command::DefCommand::new(cmd, timeout_ms, self.limits))
    }

    fn dns(&self, host: &str, cfg: DnsConfig) -> Box<dyn DnsProvider> {
        Box::new(dns::DefDns::new(host, cfg))
    }

    fn process(&self, comm: &str) -> Box<dyn ProcessProvider> {
        Box::new(process::DefProcess::new(comm, self.cached_procs().clone()))
    }

    fn kernel_param(&self, key: &str) -> Box<dyn KernelParamProvider> {
        Box::new(kernel_param::DefKernelParam::new(key))
    }

    fn mount(&self, mountpoint: &str, timeout_ms: u64) -> Box<dyn MountProvider> {
        Box::new(mount::DefMount::new(mountpoint, timeout_ms))
    }

    fn interface(&self, name: &str) -> Box<dyn InterfaceProvider> {
        Box::new(interface::DefInterface::new(name))
    }

    fn http(&self, url: &str, cfg: HttpConfig) -> Box<dyn HttpProvider> {
        Box::new(http::DefHttp::new(url, cfg, self.limits))
    }

    fn ports_with_pids(&self) -> HashMap<String, Vec<PortEntry>> {
        port::get_ports(true).unwrap_or_default()
    }
}

/// Checks whether an executable name can be resolved on `PATH`.
pub fn has_command(name: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if is_executable_file(&candidate) {
            return true;
        }
        #[cfg(windows)]
        {
            for ext in ["exe", "cmd", "bat"] {
                let with_ext = dir.join(format!("{name}.{ext}"));
                if with_ext.is_file() {
                    return true;
                }
            }
        }
    }
    false
}

fn is_executable_file(path: &std::path::Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub fn supported_package_managers() -> &'static [&'static str] {
    &["apk", "dpkg", "pacman", "rpm"]
}
