use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crate::duration::format_go_duration;
use crate::platform::{DnsConfig, DnsProvider, SysResult};

const TYPE_A: u16 = 1;
const TYPE_NS: u16 = 2;
const TYPE_CNAME: u16 = 5;
const TYPE_PTR: u16 = 12;
const TYPE_MX: u16 = 15;
const TYPE_TXT: u16 = 16;
const TYPE_AAAA: u16 = 28;
const TYPE_SRV: u16 = 33;
const TYPE_CAA: u16 = 257;

static TX_ID: AtomicU16 = AtomicU16::new(0x1337);

struct DnsState {
    resolvable: bool,
    addrs: Vec<String>,
    err: Option<String>,
}

pub struct DefDns {
    host: String,
    qtype: String,
    cfg: DnsConfig,
    state: OnceLock<DnsState>,
}

impl DefDns {
    pub fn new(raw_host: &str, cfg: DnsConfig) -> Self {
        let (qtype, host) = match raw_host.split_once(':') {
            Some((prefix, rest))
                if !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_uppercase()) =>
            {
                (prefix.to_string(), rest.to_string())
            }
            _ => (String::new(), raw_host.to_string()),
        };
        Self {
            host,
            qtype,
            cfg,
            state: OnceLock::new(),
        }
    }

    fn setup(&self) -> &DnsState {
        self.state.get_or_init(|| {
            let mut last_err: Option<String> = None;
            let timeout = Duration::from_millis(self.cfg.timeout_ms.max(1));
            for _ in 0..3 {
                match dns_lookup(&self.host, &self.cfg.server, &self.qtype, timeout) {
                    Ok(mut addrs) if !addrs.is_empty() => {
                        addrs.sort();
                        return DnsState {
                            resolvable: true,
                            addrs,
                            err: None,
                        };
                    }
                    Ok(_) => {
                        last_err = None;
                    }
                    Err(LookupError::NotFound) => {
                        return DnsState {
                            resolvable: false,
                            addrs: Vec::new(),
                            err: None,
                        };
                    }
                    Err(LookupError::Fatal(e)) => {
                        last_err = Some(e);
                    }
                }
            }
            DnsState {
                resolvable: false,
                addrs: Vec::new(),
                err: last_err,
            }
        })
    }
}

impl DnsProvider for DefDns {
    fn host(&self) -> String {
        self.host.clone()
    }

    fn qtype(&self) -> String {
        self.qtype.clone()
    }

    fn server(&self) -> String {
        self.cfg.server.clone()
    }

    fn resolvable(&self) -> SysResult<bool> {
        let st = self.setup();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        Ok(st.resolvable)
    }

    fn addrs(&self) -> SysResult<Vec<String>> {
        let st = self.setup();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        Ok(st.addrs.clone())
    }
}

enum LookupError {
    NotFound,
    Fatal(String),
}

fn dns_lookup(
    host: &str,
    server: &str,
    qtype: &str,
    timeout: Duration,
) -> Result<Vec<String>, LookupError> {
    if !server.is_empty() {
        let srv = parse_server_string(server);
        return match qtype {
            "A" => query_rr(host, &srv, TYPE_A, timeout),
            "AAAA" => query_rr(host, &srv, TYPE_AAAA, timeout),
            "PTR" => {
                let rev = reverse_addr(host).map_err(LookupError::Fatal)?;
                query_rr(&rev, &srv, TYPE_PTR, timeout)
            }
            "CNAME" => query_rr(host, &srv, TYPE_CNAME, timeout),
            "MX" => query_rr(host, &srv, TYPE_MX, timeout),
            "NS" => query_rr(host, &srv, TYPE_NS, timeout),
            "SRV" => query_rr(host, &srv, TYPE_SRV, timeout),
            "TXT" => query_rr(host, &srv, TYPE_TXT, timeout),
            "CAA" => query_rr(host, &srv, TYPE_CAA, timeout),
            _ => {
                let mut all = query_rr(host, &srv, TYPE_A, timeout).unwrap_or_default();
                let aaaa = query_rr(host, &srv, TYPE_AAAA, timeout).unwrap_or_default();
                all.extend(aaaa);
                Ok(all)
            }
        };
    }

    let host_owned = host.to_string();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let res = (host_owned.as_str(), 0u16)
            .to_socket_addrs()
            .map(|iter| {
                let mut ips: Vec<String> = iter.map(|sa| sa.ip().to_string()).collect();
                ips.sort();
                ips.dedup();
                ips
            })
            .map_err(|_| LookupError::NotFound);
        let _ = tx.send(res);
    });

    match rx.recv_timeout(timeout) {
        Ok(res) => res,
        Err(_) => Err(LookupError::Fatal(format!(
            "DNS lookup timed out ({})",
            format_go_duration(timeout)
        ))),
    }
}

pub fn parse_server_string(server: &str) -> String {
    if server.parse::<SocketAddr>().is_ok() {
        return server.to_string();
    }
    if let Ok(ip) = server.parse::<IpAddr>() {
        return SocketAddr::new(ip, 53).to_string();
    }
    if server.starts_with('[') && server.contains("]:") {
        return server.to_string();
    }
    if let Some((h, p)) = server.rsplit_once(':')
        && !h.contains(':')
        && p.parse::<u16>().is_ok()
    {
        return format!("{h}:{p}");
    }
    format!("{server}:53")
}

pub fn reverse_addr(addr: &str) -> Result<String, String> {
    let ip: IpAddr = addr
        .parse()
        .map_err(|_| format!("unrecognized address: {addr}"))?;
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, d] = v4.octets();
            Ok(format!("{d}.{c}.{b}.{a}.in-addr.arpa."))
        }
        IpAddr::V6(v6) => {
            let mut out = String::with_capacity(73);
            for byte in v6.octets().iter().rev() {
                out.push_str(&format!("{:x}.{:x}.", byte & 0x0f, byte >> 4));
            }
            out.push_str("ip6.arpa.");
            Ok(out)
        }
    }
}

fn query_rr(
    name: &str,
    server: &str,
    qtype: u16,
    timeout: Duration,
) -> Result<Vec<String>, LookupError> {
    let tx_id = TX_ID.fetch_add(1, Ordering::Relaxed);
    let packet = encode_query(tx_id, name, qtype).map_err(LookupError::Fatal)?;

    let server_addr = server
        .to_socket_addrs()
        .map_err(|e| LookupError::Fatal(e.to_string()))?
        .next()
        .ok_or_else(|| LookupError::Fatal(format!("cannot resolve DNS server {server:?}")))?;

    let bind_addr: SocketAddr = if server_addr.is_ipv4() {
        SocketAddr::from(([0, 0, 0, 0], 0))
    } else {
        SocketAddr::from(([0u16; 8], 0))
    };

    let sock = UdpSocket::bind(bind_addr).map_err(|e| LookupError::Fatal(e.to_string()))?;
    sock.set_read_timeout(Some(timeout))
        .map_err(|e| LookupError::Fatal(e.to_string()))?;
    sock.set_write_timeout(Some(timeout))
        .map_err(|e| LookupError::Fatal(e.to_string()))?;
    sock.send_to(&packet, server_addr)
        .map_err(|e| LookupError::Fatal(e.to_string()))?;

    let mut resp = vec![0u8; 4096];
    let n = sock.recv(&mut resp).map_err(|e| {
        if matches!(
            e.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ) {
            LookupError::Fatal(format!(
                "DNS lookup timed out ({})",
                format_go_duration(timeout)
            ))
        } else {
            LookupError::Fatal(e.to_string())
        }
    })?;
    resp.truncate(n);

    // Retry over TCP if TC (truncated) flag is set.
    if resp.len() >= 4 && (resp[2] & 0x02) != 0 {
        resp = exchange_tcp(server_addr, &packet, timeout).map_err(LookupError::Fatal)?;
    }

    decode_answers(&resp, tx_id, qtype).map_err(LookupError::Fatal)
}

fn exchange_tcp(server: SocketAddr, packet: &[u8], timeout: Duration) -> Result<Vec<u8>, String> {
    let mut stream = TcpStream::connect_timeout(&server, timeout).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let len_be = u16::try_from(packet.len())
        .map_err(|_| "DNS query too large".to_string())?
        .to_be_bytes();
    stream.write_all(&len_be).map_err(|e| e.to_string())?;
    stream.write_all(packet).map_err(|e| e.to_string())?;
    let mut rlen_buf = [0u8; 2];
    stream
        .read_exact(&mut rlen_buf)
        .map_err(|e| e.to_string())?;
    let rlen = u16::from_be_bytes(rlen_buf) as usize;
    let mut buf = vec![0u8; rlen];
    stream.read_exact(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

pub fn encode_query(id: u16, name: &str, qtype: u16) -> Result<Vec<u8>, String> {
    let mut buf = Vec::with_capacity(64);
    buf.extend_from_slice(&id.to_be_bytes());
    buf.extend_from_slice(&0x0100u16.to_be_bytes()); // standard query, RD=1
    buf.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT=1
    buf.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT
    buf.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT
    buf.extend_from_slice(&1u16.to_be_bytes()); // ARCOUNT=1 (EDNS0 OPT for 4096 UDP payload)

    let trimmed = name.trim_end_matches('.');
    if !trimmed.is_empty() {
        for label in trimmed.split('.') {
            if label.is_empty() || label.len() > 63 {
                return Err(format!("invalid DNS label in {name:?}"));
            }
            buf.push(label.len() as u8);
            buf.extend_from_slice(label.as_bytes());
        }
    }
    buf.push(0); // root label
    buf.extend_from_slice(&qtype.to_be_bytes());
    buf.extend_from_slice(&1u16.to_be_bytes()); // QCLASS=IN

    // EDNS0 OPT RR (RFC 6891)
    buf.push(0); // root
    buf.extend_from_slice(&41u16.to_be_bytes()); // OPT
    buf.extend_from_slice(&4096u16.to_be_bytes()); // UDP payload size
    buf.extend_from_slice(&0u32.to_be_bytes()); // extended RCODE & flags
    buf.extend_from_slice(&0u16.to_be_bytes()); // RDLENGTH
    Ok(buf)
}

pub fn decode_answers(pkt: &[u8], expected_id: u16, want_type: u16) -> Result<Vec<String>, String> {
    if pkt.len() < 12 {
        return Err("DNS response too short".into());
    }
    let id = u16::from_be_bytes([pkt[0], pkt[1]]);
    if id != expected_id {
        return Err(format!(
            "DNS transaction ID mismatch: got {id}, want {expected_id}"
        ));
    }
    let qdcount = u16::from_be_bytes([pkt[4], pkt[5]]) as usize;
    let ancount = u16::from_be_bytes([pkt[6], pkt[7]]) as usize;

    let mut pos = 12usize;
    for _ in 0..qdcount {
        let _ = read_name(pkt, &mut pos)?;
        if pos + 4 > pkt.len() {
            return Err("truncated DNS question".into());
        }
        pos += 4;
    }

    let mut out = Vec::new();
    for _ in 0..ancount {
        let _ = read_name(pkt, &mut pos)?;
        if pos + 10 > pkt.len() {
            return Err("truncated DNS answer header".into());
        }
        let rtype = u16::from_be_bytes([pkt[pos], pkt[pos + 1]]);
        let rdlen = u16::from_be_bytes([pkt[pos + 8], pkt[pos + 9]]) as usize;
        pos += 10;
        if pos + rdlen > pkt.len() {
            return Err("truncated DNS answer rdata".into());
        }
        let rdata_start = pos;
        let rdata_end = pos + rdlen;
        pos = rdata_end;

        if rtype != want_type {
            continue;
        }
        match rtype {
            TYPE_A if rdlen == 4 => {
                let ip = Ipv4Addr::new(
                    pkt[rdata_start],
                    pkt[rdata_start + 1],
                    pkt[rdata_start + 2],
                    pkt[rdata_start + 3],
                );
                out.push(ip.to_string());
            }
            TYPE_AAAA if rdlen == 16 => {
                let mut b = [0u8; 16];
                b.copy_from_slice(&pkt[rdata_start..rdata_end]);
                out.push(Ipv6Addr::from(b).to_string());
            }
            TYPE_CNAME | TYPE_NS | TYPE_PTR => {
                let mut cur = rdata_start;
                out.push(read_name(pkt, &mut cur)?);
            }
            TYPE_MX if rdlen >= 3 => {
                let pref = u16::from_be_bytes([pkt[rdata_start], pkt[rdata_start + 1]]);
                let mut cur = rdata_start + 2;
                let mx = read_name(pkt, &mut cur)?;
                out.push(format!("{pref} {mx}"));
            }
            TYPE_SRV if rdlen >= 7 => {
                let prio = u16::from_be_bytes([pkt[rdata_start], pkt[rdata_start + 1]]);
                let weight = u16::from_be_bytes([pkt[rdata_start + 2], pkt[rdata_start + 3]]);
                let port = u16::from_be_bytes([pkt[rdata_start + 4], pkt[rdata_start + 5]]);
                let mut cur = rdata_start + 6;
                let target = read_name(pkt, &mut cur)?;
                out.push(format!("{prio} {weight} {port} {target}"));
            }
            TYPE_TXT => {
                let mut cur = rdata_start;
                while cur < rdata_end {
                    let slen = pkt[cur] as usize;
                    cur += 1;
                    if cur + slen > rdata_end {
                        return Err("truncated TXT string".into());
                    }
                    out.push(String::from_utf8_lossy(&pkt[cur..cur + slen]).into_owned());
                    cur += slen;
                }
            }
            TYPE_CAA if rdlen >= 2 => {
                let flag = pkt[rdata_start];
                let tag_len = pkt[rdata_start + 1] as usize;
                let tag_start = rdata_start + 2;
                if tag_start + tag_len > rdata_end {
                    return Err("truncated CAA tag".into());
                }
                let tag = String::from_utf8_lossy(&pkt[tag_start..tag_start + tag_len]);
                let val = String::from_utf8_lossy(&pkt[tag_start + tag_len..rdata_end]);
                out.push(format!("{flag} {tag} {val}"));
            }
            _ => {}
        }
    }
    Ok(out)
}

fn read_name(pkt: &[u8], pos: &mut usize) -> Result<String, String> {
    let mut labels = Vec::new();
    let mut cur = *pos;
    let mut jumped = false;
    let mut jumps = 0usize;

    loop {
        if cur >= pkt.len() {
            return Err("DNS name pointer out of bounds".into());
        }
        let len = pkt[cur];
        if len == 0 {
            if !jumped {
                *pos = cur + 1;
            }
            break;
        }
        if (len & 0xC0) == 0xC0 {
            if cur + 1 >= pkt.len() {
                return Err("truncated DNS compression pointer".into());
            }
            jumps += 1;
            if jumps > 64 {
                return Err("DNS name compression pointer loop".into());
            }
            let offset = (((len & 0x3F) as usize) << 8) | (pkt[cur + 1] as usize);
            if !jumped {
                *pos = cur + 2;
                jumped = true;
            }
            cur = offset;
            continue;
        }
        if (len & 0xC0) != 0 {
            return Err("unsupported DNS label type".into());
        }
        cur += 1;
        let l = len as usize;
        if cur + l > pkt.len() {
            return Err("truncated DNS label".into());
        }
        labels.push(String::from_utf8_lossy(&pkt[cur..cur + l]).into_owned());
        cur += l;
    }

    if labels.is_empty() {
        Ok(".".into())
    } else {
        Ok(format!("{}.", labels.join(".")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_server_and_reverse_addrs() {
        assert_eq!(parse_server_string("127.0.0.1"), "127.0.0.1:53");
        assert_eq!(parse_server_string("127.0.0.1:8053"), "127.0.0.1:8053");
        assert_eq!(parse_server_string("::1"), "[::1]:53");
        assert_eq!(
            reverse_addr("192.0.2.1").unwrap(),
            "1.2.0.192.in-addr.arpa."
        );
        assert!(reverse_addr("::1").unwrap().ends_with(".ip6.arpa."));
    }
}
