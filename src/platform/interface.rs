use std::sync::OnceLock;

use crate::platform::{InterfaceProvider, SysResult};

struct IfaceState {
    exists: bool,
    addrs: Vec<String>,
    mtu: i64,
    err: Option<String>,
}

pub struct DefInterface {
    name: String,
    state: OnceLock<IfaceState>,
}

impl DefInterface {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            state: OnceLock::new(),
        }
    }

    fn setup(&self) -> &IfaceState {
        self.state.get_or_init(|| query_interface(&self.name))
    }
}

impl InterfaceProvider for DefInterface {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn exists(&self) -> SysResult<bool> {
        let st = self.setup();
        #[cfg(not(unix))]
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        Ok(st.exists)
    }

    fn addrs(&self) -> SysResult<Vec<String>> {
        let st = self.setup();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        Ok(st.addrs.clone())
    }

    fn mtu(&self) -> SysResult<i64> {
        let st = self.setup();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        Ok(st.mtu)
    }
}

#[cfg(unix)]
fn query_interface(name: &str) -> IfaceState {
    use std::ffi::CStr;
    use std::net::{Ipv4Addr, Ipv6Addr};

    let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `getifaddrs` initializes `ifap`, which is always released via `freeifaddrs`.
    let rc = unsafe { libc::getifaddrs(&mut ifap) };
    if rc != 0 {
        return IfaceState {
            exists: false,
            addrs: Vec::new(),
            mtu: 0,
            err: Some(std::io::Error::last_os_error().to_string()),
        };
    }

    let mut found = false;
    let mut addrs = Vec::new();
    let mut cur = ifap;
    while !cur.is_null() {
        // SAFETY: `cur` walks a valid linked list returned by `getifaddrs`.
        let ifa = unsafe { &*cur };
        if !ifa.ifa_name.is_null() {
            // SAFETY: `ifa_name` is a NUL-terminated string owned by `ifap`.
            let ifname = unsafe { CStr::from_ptr(ifa.ifa_name) }.to_string_lossy();
            if ifname == name {
                found = true;
                if !ifa.ifa_addr.is_null() {
                    // SAFETY: Family tag read from valid `sockaddr`.
                    let family = i32::from(unsafe { (*ifa.ifa_addr).sa_family });
                    if family == libc::AF_INET {
                        // SAFETY: Family checked as `AF_INET`.
                        let sa = unsafe { &*(ifa.ifa_addr.cast::<libc::sockaddr_in>()) };
                        let ip = Ipv4Addr::from(sa.sin_addr.s_addr.to_ne_bytes());
                        let prefix = if !ifa.ifa_netmask.is_null() {
                            // SAFETY: Netmask matches `AF_INET` interface address.
                            let nm = unsafe { &*(ifa.ifa_netmask.cast::<libc::sockaddr_in>()) };
                            u32::from_be_bytes(nm.sin_addr.s_addr.to_ne_bytes()).leading_ones()
                        } else {
                            32
                        };
                        addrs.push(format!("{ip}/{prefix}"));
                    } else if family == libc::AF_INET6 {
                        // SAFETY: Family checked as `AF_INET6`.
                        let sa = unsafe { &*(ifa.ifa_addr.cast::<libc::sockaddr_in6>()) };
                        let ip = Ipv6Addr::from(sa.sin6_addr.s6_addr);
                        let prefix = if !ifa.ifa_netmask.is_null() {
                            // SAFETY: Netmask matches `AF_INET6` interface address.
                            let nm = unsafe { &*(ifa.ifa_netmask.cast::<libc::sockaddr_in6>()) };
                            u128::from_be_bytes(nm.sin6_addr.s6_addr).leading_ones()
                        } else {
                            128
                        };
                        addrs.push(format!("{ip}/{prefix}"));
                    }
                }
            }
        }
        cur = ifa.ifa_next;
    }

    // SAFETY: `ifap` was returned by a successful `getifaddrs` call.
    unsafe { libc::freeifaddrs(ifap) };

    if !found {
        return IfaceState {
            exists: false,
            addrs: Vec::new(),
            mtu: 0,
            err: Some(format!("route ip+net: no such network interface {name}")),
        };
    }

    let mtu = read_mtu(name).unwrap_or(0);
    IfaceState {
        exists: true,
        addrs,
        mtu,
        err: None,
    }
}

#[cfg(target_os = "linux")]
fn read_mtu(name: &str) -> Option<i64> {
    if name.contains('/') || name.contains("..") {
        return None;
    }
    let s = std::fs::read_to_string(format!("/sys/class/net/{name}/mtu")).ok()?;
    s.trim().parse::<i64>().ok()
}

#[cfg(all(unix, not(target_os = "linux")))]
fn read_mtu(name: &str) -> Option<i64> {
    let out = crate::platform::exec::run_program(
        "ifconfig",
        &[name],
        std::time::Duration::from_secs(2),
        65_536,
    )
    .ok()?;
    let txt = String::from_utf8_lossy(&out.stdout);
    let idx = txt.find("mtu ")?;
    txt[idx + 4..]
        .split_whitespace()
        .next()?
        .parse::<i64>()
        .ok()
}

#[cfg(not(unix))]
fn query_interface(_name: &str) -> IfaceState {
    IfaceState {
        exists: false,
        addrs: Vec::new(),
        mtu: 0,
        err: Some("interface resource is not supported on this platform".into()),
    }
}
