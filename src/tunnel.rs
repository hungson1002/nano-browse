use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::io::AsRawSocket;

use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::storage::BrowserSettings;

/// Hosts whose servers reject a fragmented ClientHello: sent whole from then on (per process).
fn no_fragment_hosts() -> &'static Mutex<HashSet<String>> {
    static S: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashSet::new()))
}

static LAST_TUNNEL_ERRORS: OnceLock<Mutex<Vec<(String, i32)>>> = OnceLock::new();

fn record_tunnel_error(host: &str, err_code: i32) {
    let key = host
        .trim()
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    if key.is_empty() {
        return;
    }
    let lock = LAST_TUNNEL_ERRORS.get_or_init(|| Mutex::new(Vec::with_capacity(32)));
    if let Ok(mut guard) = lock.lock() {
        guard.retain(|(h, _)| h != &key);
        if guard.len() >= 32 {
            guard.remove(0);
        }
        guard.push((key, err_code));
    }
}

pub fn last_tunnel_error_for_url(raw_url: &str) -> Option<i32> {
    let host = url::Url::parse(raw_url).ok().and_then(|u| {
        u.host_str()
            .map(|s| s.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase())
    })?;
    let lock = LAST_TUNNEL_ERRORS.get()?;
    let guard = lock.lock().ok()?;
    guard
        .iter()
        .rev()
        .find(|(h, _)| h == &host)
        .map(|(_, code)| *code)
}

#[derive(Clone)]
struct CachedDns {
    ips: Vec<IpAddr>,
    expires_at: Instant,
}

struct InflightGuard<'a> {
    inflight: &'a Mutex<HashSet<String>>,
    cv: &'a Condvar,
    key: String,
}

impl Drop for InflightGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.inflight.lock() {
            guard.remove(&self.key);
        }
        self.cv.notify_all();
    }
}

/// Encrypted RFC 8484 DNS-over-HTTPS resolver using IP-literal endpoints (zero OS DNS leak / sinkhole immune).
pub struct DohResolver {
    agent: Agent,
    cache: Mutex<HashMap<String, CachedDns>>,
    inflight: Mutex<HashSet<String>>,
    inflight_cv: Condvar,
}

impl Default for DohResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl DohResolver {
    pub fn new() -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let agent = Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_millis(2200)))
            .timeout_global(Some(Duration::from_millis(3200)))
            .max_idle_connections(32)
            .max_idle_connections_per_host(16)
            .build()
            .new_agent();
        Self {
            agent,
            cache: Mutex::new(HashMap::new()),
            inflight: Mutex::new(HashSet::new()),
            inflight_cv: Condvar::new(),
        }
    }

    pub fn resolve_host(&self, host: &str, settings: &BrowserSettings) -> Result<Vec<IpAddr>, String> {
        let host_clean = host.trim().trim_matches(|c| c == '[' || c == ']');
        if host_clean.is_empty() {
            return Err("Empty host".to_string());
        }
        if let Ok(ip) = host_clean.parse::<IpAddr>() {
            return Ok(vec![ip]);
        }

        let host_lower = host_clean.to_ascii_lowercase();
        if host_lower == "localhost" || host_lower.ends_with(".local") {
            let addrs = resolve_via_os(host_clean, false)?;
            if !addrs.is_empty() {
                return Ok(addrs);
            }
        }

        let prov_key = if settings.doh_enabled {
            settings.resolved_doh_template()
        } else {
            "os".to_string()
        };
        let cache_key = format!("{prov_key}:{host_lower}");
        {
            let guard = self.cache.lock().unwrap();
            if let Some(entry) = guard.get(&cache_key) {
                if Instant::now() < entry.expires_at && !entry.ips.is_empty() {
                    return Ok(entry.ips.clone());
                }
            }
        }

        // Singleflight deduplication: coalesce concurrent lookups for the same subdomain
        let _inflight_guard = {
            let mut inf = self.inflight.lock().unwrap();
            while inf.contains(&cache_key) {
                let (next_inf, timeout_res) = self
                    .inflight_cv
                    .wait_timeout(inf, Duration::from_millis(3200))
                    .unwrap();
                inf = next_inf;
                if let Ok(guard) = self.cache.lock() {
                    if let Some(entry) = guard.get(&cache_key) {
                        if Instant::now() < entry.expires_at && !entry.ips.is_empty() {
                            return Ok(entry.ips.clone());
                        }
                    }
                }
                if timeout_res.timed_out() {
                    break;
                }
            }
            // Re-check cache after acquiring singleflight slot
            if let Ok(guard) = self.cache.lock() {
                if let Some(entry) = guard.get(&cache_key) {
                    if Instant::now() < entry.expires_at && !entry.ips.is_empty() {
                        return Ok(entry.ips.clone());
                    }
                }
            }
            inf.insert(cache_key.clone());
            InflightGuard {
                inflight: &self.inflight,
                cv: &self.inflight_cv,
                key: cache_key.clone(),
            }
        };

        if settings.doh_enabled {
            let endpoints = settings.doh_ip_endpoints();
            match self.query_doh_endpoints(&host_lower, &endpoints) {
                Ok((ips, ttl_secs)) => {
                    self.insert_cache(cache_key, ips.clone(), ttl_secs);
                    return Ok(ips);
                }
                Err(e) if e == "NXDOMAIN" => {
                    return Err(format!("Không phân giải được tên miền: {host_clean}"));
                }
                Err(_) => {}
            }
        }

        // System DNS fallback (filtering ISP loopback / unspecified sinkholes).
        if let Ok(os_ips) = resolve_via_os(host_clean, true) {
            if !os_ips.is_empty() {
                self.insert_cache(cache_key, os_ips.clone(), 90);
                return Ok(os_ips);
            }
        }

        // If OS DNS returned only sinkholes (127.0.0.1 / ::1) or failed and anti-DPI is active, rescue via 1.1.1.1 DoH.
        if !settings.doh_enabled && settings.anti_dpi {
            let rescue = vec![
                "https://1.1.1.1/dns-query".to_string(),
                "https://8.8.8.8/dns-query".to_string(),
            ];
            if let Ok((ips, ttl_secs)) = self.query_doh_endpoints(&host_lower, &rescue) {
                self.insert_cache(cache_key, ips.clone(), ttl_secs);
                return Ok(ips);
            }
        }

        Err(format!("Không phân giải được tên miền: {host_clean}"))
    }

    fn insert_cache(&self, key: String, ips: Vec<IpAddr>, ttl_secs: u32) {
        let ttl = ttl_secs.clamp(60, 900) as u64;
        let mut guard = self.cache.lock().unwrap();
        if guard.len() >= 2048 {
            let now = Instant::now();
            guard.retain(|_, v| now < v.expires_at);
            if guard.len() >= 2048 {
                guard.clear();
            }
        }
        guard.insert(
            key,
            CachedDns {
                ips,
                expires_at: Instant::now() + Duration::from_secs(ttl),
            },
        );
    }

    fn query_doh_endpoints(&self, host: &str, endpoints: &[String]) -> Result<(Vec<IpAddr>, u32), String> {
        let pkt_a = build_dns_query(host, 1)?;
        for ep in endpoints {
            match self.query_single_doh(ep, &pkt_a) {
                Ok((ips, ttl)) if !ips.is_empty() => return Ok((ips, ttl)),
                Err(e) if e == "NXDOMAIN" => return Err(e),
                _ => {}
            }
        }
        // Fallback to AAAA only if A produced zero usable IPs
        let pkt_aaaa = build_dns_query(host, 28)?;
        for ep in endpoints {
            match self.query_single_doh(ep, &pkt_aaaa) {
                Ok((ips, ttl)) if !ips.is_empty() => return Ok((ips, ttl)),
                Err(e) if e == "NXDOMAIN" => return Err(e),
                _ => {}
            }
        }
        Err("All DoH endpoints failed".to_string())
    }

    fn query_single_doh(&self, endpoint: &str, query_pkt: &[u8]) -> Result<(Vec<IpAddr>, u32), String> {
        let mut resp = self
            .agent
            .post(endpoint)
            .header("Content-Type", "application/dns-message")
            .header("Accept", "application/dns-message")
            .send(query_pkt)
            .map_err(|e| format!("{endpoint}: {e}"))?;
        if resp.status().as_u16() != 200 {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }
        let mut buf = Vec::with_capacity(512);
        let _ = resp.body_mut().as_reader().take(4096).read_to_end(&mut buf);
        if buf.len() < 12 {
            return Err("Short DNS response".to_string());
        }
        let rcode = buf[3] & 0x0F;
        if rcode == 3 {
            return Err("NXDOMAIN".to_string());
        }
        if rcode != 0 {
            return Err(format!("DNS RCODE {rcode}"));
        }
        let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
        let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;
        let (ips, min_ttl) = parse_dns_ip_records(&buf, qdcount, ancount);
        let usable: Vec<IpAddr> = ips.into_iter().filter(is_usable_public_ip).collect();
        if usable.is_empty() {
            return Err("No usable public IPs in DNS answer".to_string());
        }
        Ok((usable, min_ttl))
    }
}

pub fn is_usable_public_ip(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !v4.is_loopback() && !v4.is_unspecified() && !v4.is_link_local() && !v4.is_multicast()
        }
        IpAddr::V6(v6) => !v6.is_loopback() && !v6.is_unspecified() && !v6.is_multicast(),
    }
}

fn resolve_via_os(host: &str, filter_sinkholes: bool) -> Result<Vec<IpAddr>, String> {
    let iter = (host, 443u16)
        .to_socket_addrs()
        .map_err(|e| format!("OS DNS error: {e}"))?;
    let mut out = Vec::new();
    for sa in iter {
        let ip = sa.ip();
        if filter_sinkholes && !is_usable_public_ip(&ip) {
            continue;
        }
        if !out.contains(&ip) {
            out.push(ip);
        }
    }
    Ok(out)
}

fn build_dns_query(host: &str, qtype: u16) -> Result<Vec<u8>, String> {
    let mut pkt = Vec::with_capacity(64);
    pkt.extend_from_slice(&[
        0xAB, 0xCD, // ID
        0x01, 0x00, // Standard recursive query
        0x00, 0x01, // QDCOUNT = 1
        0x00, 0x00, // ANCOUNT = 0
        0x00, 0x00, // NSCOUNT = 0
        0x00, 0x00, // ARCOUNT = 0
    ]);
    for label in host.trim_end_matches('.').split('.') {
        let b = label.as_bytes();
        if b.is_empty() || b.len() > 63 {
            return Err("Invalid DNS label".to_string());
        }
        pkt.push(b.len() as u8);
        pkt.extend_from_slice(b);
    }
    pkt.push(0);
    pkt.extend_from_slice(&qtype.to_be_bytes());
    pkt.extend_from_slice(&[0x00, 0x01]); // IN
    Ok(pkt)
}

fn skip_dns_name(pkt: &[u8], mut offset: usize) -> Option<usize> {
    let mut jumps = 0;
    while offset < pkt.len() {
        let len = pkt[offset];
        if len == 0 {
            return Some(offset + 1);
        }
        if (len & 0xC0) == 0xC0 {
            return if offset + 2 <= pkt.len() {
                Some(offset + 2)
            } else {
                None
            };
        }
        offset += 1 + (len as usize);
        jumps += 1;
        if jumps > 64 {
            return None;
        }
    }
    None
}

fn parse_dns_ip_records(pkt: &[u8], qdcount: usize, ancount: usize) -> (Vec<IpAddr>, u32) {
    let mut ips = Vec::new();
    let mut min_ttl = u32::MAX;
    let mut off = 12usize;
    for _ in 0..qdcount {
        let Some(next) = skip_dns_name(pkt, off) else {
            return (ips, 120);
        };
        if next + 4 > pkt.len() {
            return (ips, 120);
        }
        off = next + 4;
    }
    for _ in 0..ancount {
        let Some(next) = skip_dns_name(pkt, off) else {
            break;
        };
        if next + 10 > pkt.len() {
            break;
        }
        let rtype = u16::from_be_bytes([pkt[next], pkt[next + 1]]);
        let ttl = u32::from_be_bytes([pkt[next + 4], pkt[next + 5], pkt[next + 6], pkt[next + 7]]);
        let rdlen = u16::from_be_bytes([pkt[next + 8], pkt[next + 9]]) as usize;
        let rdata_start = next + 10;
        let rdata_end = rdata_start + rdlen;
        if rdata_end > pkt.len() {
            break;
        }
        if rtype == 1 && rdlen == 4 {
            ips.push(IpAddr::V4(Ipv4Addr::new(
                pkt[rdata_start],
                pkt[rdata_start + 1],
                pkt[rdata_start + 2],
                pkt[rdata_start + 3],
            )));
            min_ttl = min_ttl.min(ttl);
        } else if rtype == 28 && rdlen == 16 {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&pkt[rdata_start..rdata_end]);
            ips.push(IpAddr::V6(Ipv6Addr::from(octets)));
            min_ttl = min_ttl.min(ttl);
        }
        off = rdata_end;
    }
    (ips, if min_ttl == u32::MAX { 120 } else { min_ttl })
}

/// Splits the initial TLS `ClientHello` handshake record across the SNI hostname into two valid
/// RFC 8446 §5.1 `TLSPlaintext` records (`0x16 0x03 ...`) so passive SNI DPI filters cannot block the connection.
pub fn fragment_tls_client_hello(buf: &[u8], host: &str) -> Option<(Vec<u8>, Vec<u8>)> {
    if buf.len() < 5 || buf[0] != 0x16 || buf[1] != 0x03 {
        return None;
    }
    let rec_len = u16::from_be_bytes([buf[3], buf[4]]) as usize;
    if rec_len <= 8 || 5 + rec_len > buf.len() {
        return None;
    }
    let ver1 = buf[1];
    let ver2 = buf[2];
    let body = &buf[5..5 + rec_len];
    let rest = &buf[5 + rec_len..];

    let host_bytes = host
        .trim()
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    let needle = host_bytes.as_bytes();
    let mut split_at = if !needle.is_empty() && needle.len() <= body.len() {
        body.windows(needle.len())
            .position(|w| w.eq_ignore_ascii_case(needle))
            .map(|idx| idx + (needle.len() / 2).max(1))
            .unwrap_or(body.len() / 2)
    } else {
        body.len() / 2
    };
    split_at = split_at.clamp(2, body.len() - 2);

    let len1 = split_at as u16;
    let mut part1 = Vec::with_capacity(5 + split_at);
    part1.extend_from_slice(&[0x16, ver1, ver2]);
    part1.extend_from_slice(&len1.to_be_bytes());
    part1.extend_from_slice(&body[..split_at]);

    let body2_len = body.len() - split_at;
    let len2 = body2_len as u16;
    let mut part2 = Vec::with_capacity(5 + body2_len + rest.len());
    part2.extend_from_slice(&[0x16, ver1, ver2]);
    part2.extend_from_slice(&len2.to_be_bytes());
    part2.extend_from_slice(&body[split_at..]);
    if !rest.is_empty() {
        part2.extend_from_slice(rest);
    }

    Some((part1, part2))
}

/// Splits real TLS `ClientHello` handshake records (`rec_len >= 128`, including Post-Quantum X25519MLKEM768)
/// into 3 valid RFC 8446 §5.1 `TLSPlaintext` records: 2-byte prefix + SNI midpoint + remainder.
pub fn fragment_tls_client_hello_multi(buf: &[u8], host: &str) -> Option<[Vec<u8>; 3]> {
    if buf.len() < 5 || buf[0] != 0x16 || buf[1] != 0x03 {
        return None;
    }
    let rec_len = u16::from_be_bytes([buf[3], buf[4]]) as usize;
    if rec_len < 128 || 5 + rec_len > buf.len() {
        return None;
    }
    let ver1 = buf[1];
    let ver2 = buf[2];
    let body = &buf[5..5 + rec_len];
    let rest = &buf[5 + rec_len..];

    let host_bytes = host
        .trim()
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    let needle = host_bytes.as_bytes();
    let mut split_at = if !needle.is_empty() && needle.len() <= body.len() {
        body.windows(needle.len())
            .position(|w| w.eq_ignore_ascii_case(needle))
            .map(|idx| idx + (needle.len() / 2).max(1))
            .unwrap_or(body.len() / 2)
    } else {
        body.len() / 2
    };
    split_at = split_at.clamp(6, body.len() - 2);

    let mut part0 = Vec::with_capacity(7);
    part0.extend_from_slice(&[0x16, ver1, ver2, 0x00, 0x02]);
    part0.extend_from_slice(&body[..2]);

    let mid_len = split_at - 2;
    let mut part1 = Vec::with_capacity(5 + mid_len);
    part1.extend_from_slice(&[0x16, ver1, ver2]);
    part1.extend_from_slice(&(mid_len as u16).to_be_bytes());
    part1.extend_from_slice(&body[2..split_at]);

    let tail_len = body.len() - split_at;
    let mut part2 = Vec::with_capacity(5 + tail_len + rest.len());
    part2.extend_from_slice(&[0x16, ver1, ver2]);
    part2.extend_from_slice(&(tail_len as u16).to_be_bytes());
    part2.extend_from_slice(&body[split_at..]);
    if !rest.is_empty() {
        part2.extend_from_slice(rest);
    }

    Some([part0, part1, part2])
}

fn split_host_port(authority: &str, default_port: u16) -> Option<(String, u16)> {
    let auth = authority.trim();
    if auth.is_empty() {
        return None;
    }
    if auth.starts_with('[') {
        let end_br = auth.find(']')?;
        let host = auth[1..end_br].to_string();
        let after = &auth[end_br + 1..];
        let port = after
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(default_port);
        return Some((host, port));
    }
    if let Some((h, p)) = auth.rsplit_once(':') {
        if let Ok(port) = p.parse::<u16>() {
            return Some((h.to_string(), port));
        }
    }
    Some((auth.to_string(), default_port))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

fn connect_resolved(ips: &[IpAddr], port: u16) -> Result<TcpStream, String> {
    if ips.is_empty() {
        return Err("No resolved IPs".to_string());
    }
    if ips.len() == 1 {
        let sa = SocketAddr::new(ips[0], port);
        let s = TcpStream::connect_timeout(&sa, Duration::from_millis(3200))
            .map_err(|e| format!("{sa}: {e}"))?;
        let _ = s.set_nodelay(true);
        return Ok(s);
    }
    // Happy-Eyeballs staggered parallel race (150ms stagger) so slow/dead IPs never stall 3.5s
    let candidates: Vec<SocketAddr> = ips.iter().take(3).map(|ip| SocketAddr::new(*ip, port)).collect();
    let total = candidates.len();
    let (tx, rx) = mpsc::channel::<Result<TcpStream, String>>();
    let won = Arc::new(AtomicBool::new(false));
    for (idx, sa) in candidates.into_iter().enumerate() {
        let tx_i = tx.clone();
        let won_i = Arc::clone(&won);
        let _ = thread::Builder::new().stack_size(96 * 1024).spawn(move || {
            if idx > 0 {
                thread::sleep(Duration::from_millis((idx as u64) * 150));
                if won_i.load(Ordering::Acquire) {
                    return;
                }
            }
            match TcpStream::connect_timeout(&sa, Duration::from_millis(2800)) {
                Ok(s) => {
                    let _ = s.set_nodelay(true);
                    if !won_i.swap(true, Ordering::AcqRel) {
                        let _ = tx_i.send(Ok(s));
                    }
                }
                Err(e) => {
                    let _ = tx_i.send(Err(format!("{sa}: {e}")));
                }
            }
        });
    }
    drop(tx);
    let mut last_err = String::new();
    for _ in 0..total {
        match rx.recv_timeout(Duration::from_millis(3200)) {
            Ok(Ok(s)) => return Ok(s),
            Ok(Err(e)) => last_err = e,
            Err(_) => break,
        }
    }
    Err(if last_err.is_empty() {
        "Connection timed out".to_string()
    } else {
        last_err
    })
}

fn handle_proxy_client(
    mut client: TcpStream,
    resolver: &DohResolver,
    store: &crate::storage::BrowserStore,
) {
    let _ = client.set_nodelay(true);
    let _ = client.set_read_timeout(Some(Duration::from_secs(6)));

    let mut head_buf = Vec::with_capacity(2048);
    let mut tmp = [0u8; 2048];
    let head_end = loop {
        match client.read(&mut tmp) {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                head_buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = find_header_end(&head_buf) {
                    break pos;
                }
                if head_buf.len() > 32 * 1024 {
                    return;
                }
            }
        }
    };

    let head_str = String::from_utf8_lossy(&head_buf[..head_end]);
    let mut lines = head_str.split("\r\n");
    let first_line = lines.next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let remainder = &head_buf[head_end..];

    let settings = store.settings();

    if method.eq_ignore_ascii_case("CONNECT") {
        let Some((host, port)) = split_host_port(target, 443) else {
            let _ = client.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
            return;
        };
        let Ok(ips) = resolver.resolve_host(&host, &settings) else {
            record_tunnel_error(&host, 13);
            let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n");
            return;
        };
        let mut upstream = match connect_resolved(&ips, port) {
            Ok(s) => s,
            Err(err_msg) => {
                let lower_err = err_msg.to_ascii_lowercase();
                let code = if lower_err.contains("timed out") || lower_err.contains("timedout") {
                    7
                } else {
                    12
                };
                record_tunnel_error(&host, code);
                let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n");
                return;
            }
        };

        if client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .is_err()
        {
            return;
        }
        let _ = client.flush();

        // Read first client handshake payload (usually TLS ClientHello) so we can split across SNI.
        let mut init_data = remainder.to_vec();
        if init_data.is_empty() {
            let mut ch_buf = [0u8; 4096];
            match client.read(&mut ch_buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => init_data.extend_from_slice(&ch_buf[..n]),
            }
        }

        // If it starts with a TLS Handshake record whose full record hasn't arrived yet, read until 5 + rec_len.
        if init_data.len() >= 5 && init_data[0] == 0x16 && init_data[1] == 0x03 {
            let rec_len = u16::from_be_bytes([init_data[3], init_data[4]]) as usize;
            if rec_len <= 16384 && 5 + rec_len > init_data.len() {
                let target_len = 5 + rec_len;
                let mut more = [0u8; 4096];
                while init_data.len() < target_len {
                    match client.read(&mut more) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => init_data.extend_from_slice(&more[..n]),
                    }
                }
            }
        }

        let _ = client.set_read_timeout(None);

        let frag_ok = !no_fragment_hosts().lock().map(|s| s.contains(&host)).unwrap_or(false);
        if settings.anti_dpi && frag_ok {
            if let Some([part0, part1, part2]) = fragment_tls_client_hello_multi(&init_data, &host) {
                if upstream.write_all(&part0).is_err()
                    || upstream.write_all(&part1).is_err()
                    || upstream.write_all(&part2).is_err()
                {
                    return;
                }
                let _ = upstream.flush();
            } else if let Some((part1, part2)) = fragment_tls_client_hello(&init_data, &host) {
                if upstream.write_all(&part1).is_err()
                    || upstream.flush().is_err()
                    || upstream.write_all(&part2).is_err()
                {
                    return;
                }
                let _ = upstream.flush();
            } else if upstream.write_all(&init_data).is_err() {
                return;
            }
        } else if upstream.write_all(&init_data).is_err() {
            return;
        }

        // Some servers (e.g. Heroku/AWS load balancers) stall on a fragmented ClientHello. If the server
        // says nothing within a few seconds, retry once with the ClientHello sent whole and remember the host.
        if settings.anti_dpi && frag_ok {
            let _ = upstream.set_read_timeout(Some(Duration::from_millis(2500)));
            let mut first = [0u8; 16 * 1024];
            match upstream.read(&mut first) {
                Ok(n) if n > 0 => {
                    let _ = upstream.set_read_timeout(None);
                    if client.write_all(&first[..n]).is_err() {
                        return;
                    }
                }
                _ => {
                    let _ = upstream.shutdown(Shutdown::Both);
                    if let Ok(mut set) = no_fragment_hosts().lock() {
                        set.insert(host.clone());
                    }
                    upstream = match connect_resolved(&ips, port) {
                        Ok(s) => s,
                        Err(_) => {
                            record_tunnel_error(&host, 12);
                            return;
                        }
                    };
                    if upstream.write_all(&init_data).is_err() {
                        return;
                    }
                }
            }
        }

        relay_bidirectional(client, upstream);
    } else if !method.is_empty() && !target.is_empty() {
        // Plain HTTP proxy forwarding
        let Ok(parsed) = url::Url::parse(target) else {
            let _ = client.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
            return;
        };
        let Some(host) = parsed.host_str().map(|s| s.to_string()) else {
            let _ = client.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
            return;
        };
        let port = parsed.port_or_known_default().unwrap_or(80);
        let Ok(ips) = resolver.resolve_host(&host, &settings) else {
            record_tunnel_error(&host, 13);
            let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n");
            return;
        };
        let mut upstream = match connect_resolved(&ips, port) {
            Ok(s) => s,
            Err(err_msg) => {
                let lower_err = err_msg.to_ascii_lowercase();
                let code = if lower_err.contains("timed out") || lower_err.contains("timedout") {
                    7
                } else {
                    12
                };
                record_tunnel_error(&host, code);
                let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n");
                return;
            }
        };
        let _ = client.set_read_timeout(None);

        let path_q = if let Some(q) = parsed.query() {
            format!("{}?{}", parsed.path(), q)
        } else {
            parsed.path().to_string()
        };
        let mut rebuilt = format!("{method} {path_q} HTTP/1.1\r\n");
        for line in lines {
            if line.is_empty() {
                break;
            }
            if line.to_ascii_lowercase().starts_with("proxy-connection:") {
                continue;
            }
            rebuilt.push_str(line);
            rebuilt.push_str("\r\n");
        }
        rebuilt.push_str("\r\n");
        if upstream.write_all(rebuilt.as_bytes()).is_err() {
            return;
        }
        if !remainder.is_empty() && upstream.write_all(remainder).is_err() {
            return;
        }
        relay_bidirectional(client, upstream);
    }
}

fn copy_wide_buf(rd: &mut TcpStream, wr: &mut TcpStream) {
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match rd.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if wr.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        }
    }
}

fn relay_bidirectional(mut client: TcpStream, mut upstream: TcpStream) {
    let Ok(mut c_rd) = client.try_clone() else { return; };
    let Ok(mut u_wr) = upstream.try_clone() else { return; };
    let t = thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(move || {
            copy_wide_buf(&mut c_rd, &mut u_wr);
            let _ = u_wr.shutdown(Shutdown::Write);
        });
    copy_wide_buf(&mut upstream, &mut client);
    let _ = client.shutdown(Shutdown::Both);
    if let Ok(h) = t {
        let _ = h.join();
    }
}

#[cfg(windows)]
#[repr(C)]
struct WsaPollFd {
    fd: usize,
    events: i16,
    revents: i16,
}

#[cfg(windows)]
unsafe extern "system" {
    fn WSAPoll(fdarray: *mut WsaPollFd, fds: u32, timeout: i32) -> i32;
}

#[cfg(windows)]
fn wait_socket_readable(listener: &TcpListener, timeout_ms: i32) {
    const POLLRDNORM: i16 = 0x0100;
    let mut pfd = WsaPollFd {
        fd: listener.as_raw_socket() as usize,
        events: POLLRDNORM,
        revents: 0,
    };
    unsafe {
        let _ = WSAPoll(&mut pfd, 1, timeout_ms);
    }
}

#[cfg(not(windows))]
fn wait_socket_readable(_listener: &TcpListener, timeout_ms: i32) {
    thread::sleep(Duration::from_millis(timeout_ms.clamp(1, 40) as u64));
}

/// Spawns NanoBrowse's local encrypted DoH + RFC 8446 SNI-fragmenting tunnel on `127.0.0.1:<ephemeral>`.
pub fn spawn_smart_tunnel(
    store: Arc<crate::storage::BrowserStore>,
    stop: Arc<AtomicBool>,
) -> Result<(u16, thread::JoinHandle<()>), String> {
    spawn_smart_tunnel_with_warmup(store, stop, false)
}

/// Spawns the smart tunnel and optionally pre-warms the `1.1.1.1` DoH TLS keep-alive pool in background.
pub fn spawn_smart_tunnel_with_warmup(
    store: Arc<crate::storage::BrowserStore>,
    stop: Arc<AtomicBool>,
    prewarm_doh: bool,
) -> Result<(u16, thread::JoinHandle<()>), String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Failed binding local tunnel: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Failed reading tunnel addr: {e}"))?
        .port();
    let _ = listener.set_nonblocking(true);

    let resolver = Arc::new(DohResolver::new());
    if prewarm_doh {
        let res_warm = Arc::clone(&resolver);
        let st_warm = Arc::clone(&store);
        let stop_warm = Arc::clone(&stop);
        let _ = thread::Builder::new()
            .name("nb-doh-prewarm".to_string())
            .stack_size(128 * 1024)
            .spawn(move || {
                if stop_warm.load(Ordering::Relaxed) {
                    return;
                }
                let s = st_warm.settings();
                if s.doh_enabled {
                    let _ = res_warm.resolve_host("cloudflare.com", &s);
                }
            });
    }

    let handle = thread::Builder::new()
        .name("nb-smart-tunnel".to_string())
        .stack_size(256 * 1024)
        .spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let mut accepted_any = false;
                loop {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            accepted_any = true;
                            let _ = stream.set_nonblocking(false);
                            let res_cl = Arc::clone(&resolver);
                            let st_cl = Arc::clone(&store);
                            let _ = thread::Builder::new()
                                .stack_size(128 * 1024)
                                .spawn(move || {
                                    handle_proxy_client(stream, &res_cl, &st_cl);
                                });
                        }
                        Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => break,
                        Err(_) => return,
                    }
                }
                if !accepted_any && !stop.load(Ordering::Relaxed) {
                    wait_socket_readable(&listener, 40);
                }
            }
        })
        .map_err(|e| format!("Failed spawning tunnel thread: {e}"))?;

    Ok((port, handle))
}
