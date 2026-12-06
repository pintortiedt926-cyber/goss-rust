use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::Duration;

use crate::platform::{AddrConfig, AddrProvider, SysResult};

pub fn split_address(full: &str) -> (&str, &str) {
    match full.split_once("://") {
        Some((net, addr)) => (net, addr),
        None => ("tcp", full),
    }
}

pub fn normalize_address(full: &str) -> String {
    let (net, addr) = split_address(full);
    format!("{net}://{addr}")
}

pub struct DefAddr {
    address: String,
    cfg: AddrConfig,
}

impl DefAddr {
    pub fn new(raw: &str, cfg: AddrConfig) -> Self {
        Self {
            address: normalize_address(raw),
            cfg,
        }
    }
}

impl AddrProvider for DefAddr {
    fn address(&self) -> String {
        self.address.clone()
    }

    fn reachable(&self) -> SysResult<bool> {
        let (network, target) = split_address(&self.address);
        let timeout = Duration::from_millis(self.cfg.timeout_ms.max(1));

        #[cfg(unix)]
        if network == "unix" {
            return Ok(std::os::unix::net::UnixStream::connect(target).is_ok());
        }

        let local_ip: Option<IpAddr> = if self.cfg.local_address.is_empty() {
            None
        } else {
            self.cfg.local_address.parse::<IpAddr>().ok()
        };

        let Ok(addrs_iter) = target.to_socket_addrs() else {
            return Ok(false);
        };
        let addrs: Vec<SocketAddr> = addrs_iter
            .filter(|a| match network {
                "tcp4" | "udp4" => a.is_ipv4(),
                "tcp6" | "udp6" => a.is_ipv6(),
                _ => true,
            })
            .collect();
        if addrs.is_empty() {
            return Ok(false);
        }

        match network {
            "udp" | "udp4" | "udp6" => {
                for remote in addrs {
                    let bind_addr = match local_ip {
                        Some(ip) => SocketAddr::new(ip, 0),
                        None if remote.is_ipv4() => SocketAddr::from(([0, 0, 0, 0], 0)),
                        None => SocketAddr::from(([0u16; 8], 0)),
                    };
                    if let Ok(sock) = UdpSocket::bind(bind_addr) {
                        let _ = sock.set_read_timeout(Some(timeout));
                        let _ = sock.set_write_timeout(Some(timeout));
                        if sock.connect(remote).is_ok() {
                            return Ok(true);
                        }
                    }
                }
                Ok(false)
            }
            "tcp" | "tcp4" | "tcp6" => {
                for remote in addrs {
                    let ok = match local_ip {
                        None => TcpStream::connect_timeout(&remote, timeout).is_ok(),
                        Some(lip) => connect_tcp_with_local(lip, remote, timeout),
                    };
                    if ok {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    }
}

#[cfg(unix)]
fn connect_tcp_with_local(local_ip: IpAddr, remote: SocketAddr, timeout: Duration) -> bool {
    use std::mem;
    let domain = match (local_ip, remote) {
        (IpAddr::V4(_), SocketAddr::V4(_)) => libc::AF_INET,
        (IpAddr::V6(_), SocketAddr::V6(_)) => libc::AF_INET6,
        _ => return false,
    };

    // SAFETY: Standard POSIX socket -> bind -> nonblocking connect -> poll -> close lifecycle;
    // descriptor is always closed before returning.
    unsafe {
        let fd = libc::socket(domain, libc::SOCK_STREAM, 0);
        if fd < 0 {
            return false;
        }
        let guard = FdGuard(fd);

        let flags = libc::fcntl(fd, libc::F_GETFL, 0);
        if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            return false;
        }

        let bind_ok = match local_ip {
            IpAddr::V4(v4) => {
                let mut sa: libc::sockaddr_in = mem::zeroed();
                sa.sin_family = libc::AF_INET as libc::sa_family_t;
                sa.sin_port = 0;
                sa.sin_addr = libc::in_addr {
                    s_addr: u32::from_ne_bytes(v4.octets()),
                };
                libc::bind(
                    fd,
                    (&sa as *const libc::sockaddr_in).cast::<libc::sockaddr>(),
                    mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
                ) == 0
            }
            IpAddr::V6(v6) => {
                let mut sa: libc::sockaddr_in6 = mem::zeroed();
                sa.sin6_family = libc::AF_INET6 as libc::sa_family_t;
                sa.sin6_port = 0;
                sa.sin6_addr = libc::in6_addr {
                    s6_addr: v6.octets(),
                };
                libc::bind(
                    fd,
                    (&sa as *const libc::sockaddr_in6).cast::<libc::sockaddr>(),
                    mem::size_of::<libc::sockaddr_in6>() as libc::socklen_t,
                ) == 0
            }
        };
        if !bind_ok {
            return false;
        }

        let rc = match remote {
            SocketAddr::V4(v4) => {
                let mut sa: libc::sockaddr_in = mem::zeroed();
                sa.sin_family = libc::AF_INET as libc::sa_family_t;
                sa.sin_port = v4.port().to_be();
                sa.sin_addr = libc::in_addr {
                    s_addr: u32::from_ne_bytes(v4.ip().octets()),
                };
                libc::connect(
                    fd,
                    (&sa as *const libc::sockaddr_in).cast::<libc::sockaddr>(),
                    mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
                )
            }
            SocketAddr::V6(v6) => {
                let mut sa: libc::sockaddr_in6 = mem::zeroed();
                sa.sin6_family = libc::AF_INET6 as libc::sa_family_t;
                sa.sin6_port = v6.port().to_be();
                sa.sin6_flowinfo = v6.flowinfo();
                sa.sin6_scope_id = v6.scope_id();
                sa.sin6_addr = libc::in6_addr {
                    s6_addr: v6.ip().octets(),
                };
                libc::connect(
                    fd,
                    (&sa as *const libc::sockaddr_in6).cast::<libc::sockaddr>(),
                    mem::size_of::<libc::sockaddr_in6>() as libc::socklen_t,
                )
            }
        };

        if rc == 0 {
            drop(guard);
            return true;
        }
        let errno = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        if errno != libc::EINPROGRESS {
            return false;
        }

        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLOUT,
            revents: 0,
        };
        let timeout_ms = timeout.as_millis().min(i32::MAX as u128) as libc::c_int;
        if libc::poll(&mut pfd, 1, timeout_ms) <= 0 {
            return false;
        }

        let mut so_err: libc::c_int = 0;
        let mut len = mem::size_of::<libc::c_int>() as libc::socklen_t;
        if libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_ERROR,
            (&mut so_err as *mut libc::c_int).cast(),
            &mut len,
        ) != 0
        {
            return false;
        }
        drop(guard);
        so_err == 0
    }
}

#[cfg(unix)]
struct FdGuard(libc::c_int);

#[cfg(unix)]
impl Drop for FdGuard {
    fn drop(&mut self) {
        // SAFETY: `self.0` is an owned file descriptor created by `libc::socket`.
        unsafe {
            let _ = libc::close(self.0);
        }
    }
}

#[cfg(not(unix))]
fn connect_tcp_with_local(local_ip: IpAddr, remote: SocketAddr, timeout: Duration) -> bool {
    // Reject mismatched address families explicitly, matching Go net.Dialer.
    if local_ip.is_ipv4() != remote.is_ipv4() {
        return false;
    }
    if local_ip.is_loopback() && !remote.ip().is_loopback() {
        return false;
    }
    TcpStream::connect_timeout(&remote, timeout).is_ok()
}
