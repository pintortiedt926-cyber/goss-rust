use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};

use crate::platform::{PortEntry, PortProvider, SysResult};

pub fn normalize_port(fullport: &str) -> String {
    if let Some((net, port)) = fullport.split_once(':') {
        format!("{net}:{port}")
    } else {
        format!("tcp:{fullport}")
    }
}

pub struct DefPort {
    port: String,
    ports: SysResult<HashMap<String, Vec<PortEntry>>>,
}

impl DefPort {
    pub fn new(raw_port: &str, ports: SysResult<HashMap<String, Vec<PortEntry>>>) -> Self {
        Self {
            port: normalize_port(raw_port),
            ports,
        }
    }
}

impl PortProvider for DefPort {
    fn port(&self) -> String {
        self.port.clone()
    }

    fn listening(&self) -> SysResult<bool> {
        let map = self.ports.as_ref().map_err(Clone::clone)?;
        Ok(map.contains_key(&self.port))
    }

    fn ip(&self) -> SysResult<Vec<String>> {
        let map = self.ports.as_ref().map_err(Clone::clone)?;
        Ok(map
            .get(&self.port)
            .map(|entries| entries.iter().map(|e| e.ip.clone()).collect())
            .unwrap_or_default())
    }
}

#[cfg(target_os = "linux")]
pub fn get_ports(lookup_pids: bool) -> SysResult<HashMap<String, Vec<PortEntry>>> {
    let inode_pids = if lookup_pids {
        build_inode_pid_map()
    } else {
        HashMap::new()
    };

    let mut ports: HashMap<String, Vec<PortEntry>> = HashMap::new();
    for (proto, path, is_v6, listen_only) in [
        ("tcp", "/proc/net/tcp", false, true),
        ("tcp6", "/proc/net/tcp6", true, true),
        ("udp", "/proc/net/udp", false, false),
        ("udp6", "/proc/net/udp6", true, false),
    ] {
        let Ok(content) = std::fs::read_to_string(path) else {
            continue;
        };
        parse_proc_net(&content, proto, is_v6, listen_only, &inode_pids, &mut ports);
    }
    Ok(ports)
}

#[cfg(not(target_os = "linux"))]
pub fn get_ports(_lookup_pids: bool) -> SysResult<HashMap<String, Vec<PortEntry>>> {
    Err("port resource is only supported on Linux (/proc/net)".into())
}

#[cfg(target_os = "linux")]
fn build_inode_pid_map() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(proc_dir) = std::fs::read_dir("/proc") else {
        return map;
    };
    for entry in proc_dir.flatten() {
        let pid = entry.file_name().to_string_lossy().into_owned();
        if !pid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let fd_dir = entry.path().join("fd");
        let Ok(fds) = std::fs::read_dir(fd_dir) else {
            continue;
        };
        for fd in fds.flatten() {
            if let Ok(target) = std::fs::read_link(fd.path()) {
                let s = target.to_string_lossy();
                if let Some(inner) = s.strip_prefix("socket:[").and_then(|t| t.strip_suffix(']')) {
                    map.entry(inner.to_string()).or_insert_with(|| pid.clone());
                }
            }
        }
    }
    map
}

pub fn parse_proc_net(
    content: &str,
    proto: &str,
    is_v6: bool,
    listen_only: bool,
    inode_pids: &HashMap<String, String>,
    out: &mut HashMap<String, Vec<PortEntry>>,
) {
    for line in content.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 10 {
            continue;
        }
        if listen_only && fields[3] != "0A" {
            continue;
        }
        let Some((ip_hex, port_hex)) = fields[1].split_once(':') else {
            continue;
        };
        let Ok(port_num) = u16::from_str_radix(port_hex, 16) else {
            continue;
        };
        let Some(ip) = (if is_v6 {
            parse_hex_ipv6(ip_hex)
        } else {
            parse_hex_ipv4(ip_hex)
        }) else {
            continue;
        };
        let inode = fields[9];
        let pid = inode_pids.get(inode).cloned().unwrap_or_default();
        out.entry(format!("{proto}:{port_num}"))
            .or_default()
            .push(PortEntry { ip, pid });
    }
}

pub fn parse_hex_ipv4(hex: &str) -> Option<String> {
    if hex.len() != 8 {
        return None;
    }
    let raw = u32::from_str_radix(hex, 16).ok()?;
    let bytes = raw.to_le_bytes();
    Some(Ipv4Addr::from(bytes).to_string())
}

pub fn parse_hex_ipv6(hex: &str) -> Option<String> {
    if hex.len() != 32 {
        return None;
    }
    let mut bytes = [0u8; 16];
    for i in 0..4 {
        let word = u32::from_str_radix(&hex[i * 8..(i + 1) * 8], 16).ok()?;
        let le = word.to_le_bytes();
        bytes[i * 4..i * 4 + 4].copy_from_slice(&le);
    }
    let addr = Ipv6Addr::from(bytes);
    if let Some(v4) = addr.to_ipv4_mapped() {
        return Some(v4.to_string());
    }
    Some(addr.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_net_tcp_and_tcp6() {
        let tcp = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 12345 1
   1: 00000000:0050 0100007F:C350 01 00000000:00000000 00:00000000 00000000     0        0 99999 1
";
        let mut map = HashMap::new();
        let inodes = HashMap::from([("12345".into(), "42".into())]);
        parse_proc_net(tcp, "tcp", false, true, &inodes, &mut map);
        assert_eq!(map.len(), 1);
        let e = &map["tcp:8080"][0];
        assert_eq!(e.ip, "127.0.0.1");
        assert_eq!(e.pid, "42");

        assert_eq!(
            parse_hex_ipv6("00000000000000000000000001000000").unwrap(),
            "::1"
        );
        assert_eq!(
            parse_hex_ipv6("00000000000000000000000000000000").unwrap(),
            "::"
        );
    }
}
