//! Network checks for hosting a Minecraft server at home:
//! - this computer's address on the home network and the router's (gateway) address,
//! - whether the router answers UPnP (searched on the right network card, several times, for
//!   every kind of internet service a router can have), its internet (WAN) address and the
//!   public address the internet sees,
//! - CGNAT, from the router's WAN address or, when UPnP is off, from the second stop on the way
//!   to the internet (a public address there means the provider gives the router its own),
//! - what listens on the server's port on this computer (Java directly, or Docker),
//! - which Windows firewall rules already cover the port, for which network profiles,
//! - opening the port on the router through UPnP, the firewall rule, and an outside test that
//!   asks a public Minecraft status service whether the server answers.
//!
//! Every step is written to a log (shown under "Detalhes técnicos" and saved in logs/rede.log).
//! The checks only read: nothing on the router or the firewall changes unless the person presses
//! "Abrir porta automaticamente" or "Liberar no firewall".

pub mod v2;
use crate::http;
use serde_json::{json, Value};
use std::io::Write as _;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

/// Public "is this Minecraft server reachable?" services (they ping the server from the
/// internet). mcstatus.io keeps an answer for 60 s, mcsrvstat.us for about 5 minutes.
pub const MC_STATUS_API_FAST: &str = "https://api.mcstatus.io/v2/status/java";
pub const MC_STATUS_API: &str = "https://api.mcsrvstat.us/3";
/// Public "what is my address" service.
pub const PUBLIC_IP_API: &str = "https://api.ipify.org";

/// SSDP (UPnP discovery) multicast group and port.
const SSDP_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const SSDP_PORT: u16 = 1900;
/// What we ask for: the internet-gateway device (both versions), its WAN services directly (some
/// routers only answer those), and any UPnP device as a last resort.
const SEARCH_TARGETS: [&str; 6] = [
    "urn:schemas-upnp-org:device:InternetGatewayDevice:1",
    "urn:schemas-upnp-org:device:InternetGatewayDevice:2",
    "urn:schemas-upnp-org:service:WANIPConnection:1",
    "urn:schemas-upnp-org:service:WANIPConnection:2",
    "urn:schemas-upnp-org:service:WANPPPConnection:1",
    "upnp:rootdevice",
];
/// Search rounds and the wait after each (the router may drop the first packets).
const SSDP_ROUNDS: u32 = 3;
const SSDP_ROUND_WAIT: Duration = Duration::from_millis(1200);
/// Address pinged to find the way out to the internet.
const TRACE_TARGET: &str = "8.8.8.8";

// ------------------------------------------------------------------ log

/// A step-by-step log with times, for the "Detalhes técnicos" panel and logs/rede.log.
pub struct NetLog {
    start: Instant,
    lines: Vec<String>,
}

impl NetLog {
    pub fn new() -> Self {
        NetLog { start: Instant::now(), lines: Vec::new() }
    }
    pub fn add(&mut self, s: impl AsRef<str>) {
        self.lines.push(format!("[{:>5} ms] {}", self.start.elapsed().as_millis(), s.as_ref()));
    }
    pub fn lines(&self) -> Vec<String> {
        self.lines.clone()
    }
    /// Append to logs/rede.log in the app's data folder (kept under 512 KB).
    pub fn save(&self, title: &str) {
        let dir = crate::storage::data_dir().join("logs");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("rede.log");
        if std::fs::metadata(&path).map(|m| m.len() > 512 * 1024).unwrap_or(false) {
            let _ = std::fs::rename(&path, dir.join("rede.old.log"));
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(f, "=== {title} (unix {}) ===", crate::storage::now_secs());
            for l in &self.lines {
                let _ = writeln!(f, "{l}");
            }
        }
    }
}

// ------------------------------------------------------------------ addresses

/// The address this computer uses on the home network (the one the router forwards to).
pub fn local_ip() -> Option<Ipv4Addr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    // No packet is sent: connecting a UDP socket only picks the outgoing interface.
    sock.connect("8.8.8.8:80").ok()?;
    match sock.local_addr().ok()?.ip() {
        IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_unspecified() => Some(v4),
        _ => None,
    }
}

/// The address of this computer on the network card that reaches `gateway` (so a VPN such as
/// Tailscale or the WSL/Docker virtual card isn't picked by mistake).
fn local_ip_toward(gateway: Ipv4Addr) -> Option<Ipv4Addr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect(SocketAddrV4::new(gateway, SSDP_PORT)).ok()?;
    match sock.local_addr().ok()?.ip() {
        IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_unspecified() => Some(v4),
        _ => None,
    }
}

/// The address the rest of the internet sees.
pub fn public_ip() -> Option<Ipv4Addr> {
    let text = http::agent(15).get(PUBLIC_IP_API).call().ok()?.into_string().ok()?;
    text.trim().parse().ok()
}

/// Private (home network) ranges plus the carrier-grade NAT range 100.64.0.0/10.
pub fn is_private_or_cgnat(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local() || ip.is_loopback() || is_cgnat_range(ip)
}

/// The shared range providers use for CGNAT (RFC 6598).
pub fn is_cgnat_range(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

#[cfg(target_os = "windows")]
fn hidden(cmd: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000)
}
#[cfg(not(target_os = "windows"))]
fn hidden(cmd: &mut std::process::Command) -> &mut std::process::Command {
    cmd
}

/// Run a short PowerShell script (read-only queries) and return what it printed.
#[cfg(target_os = "windows")]
fn powershell(script: &str) -> Option<String> {
    let out = hidden(std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", script])).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// One active IPv4 network interface on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetInterface {
    pub alias: String,
    pub ip: Ipv4Addr,
    pub metric: u32,
}

/// One default route (`0.0.0.0/0`) from the OS routing table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewayRoute {
    pub gateway: Ipv4Addr,
    pub local_ip: Ipv4Addr,
    pub alias: String,
    pub metric: u32,
}

/// Snapshot of the machine's default routes and active IPv4 interfaces.
#[derive(Debug, Clone, Default)]
pub struct NetworkTopology {
    pub routes: Vec<GatewayRoute>,
    pub interfaces: Vec<NetInterface>,
}

/// Virtual, VPN, or loopback interfaces that must be ignored for LAN UPnP discovery
/// (Tailscale, ZeroTier, vEthernet/WSL, Docker, WireGuard, loopback, CGNAT/APIPA IPs).
pub fn is_ignored_interface(alias: &str, ip: Ipv4Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_link_local() || is_cgnat_range(ip) {
        return true;
    }
    ignored_adapter(alias)
}

fn ignored_adapter(alias: &str) -> bool {
    let a = alias.trim().to_ascii_lowercase();
    if a == "lo" || a.starts_with("lo:") || a.starts_with("utun") || a.starts_with("wg") || a.starts_with("tun") || a.starts_with("tap") {
        return true;
    }
    if v2::vpn(&a) { return true; }
    const IGNORED: &[&str] = &[
        "vethernet",
        "wsl",
        "hyper-v",
        "loopback",
        "docker",
        "virtualbox",
        "vmware",
        "npcap",
    ];
    IGNORED.iter().any(|k| a.contains(k))
}

/// Pick the best default-gateway route: lowest total metric with a private LAN IP and
/// non-VPN/non-virtual interface first, falling back cleanly if none matches.
pub fn select_gateway_route(routes: &[GatewayRoute]) -> Option<GatewayRoute> {
    let valid: Vec<&GatewayRoute> = routes.iter().filter(|r| !r.gateway.is_unspecified()).collect();
    if valid.is_empty() {
        return None;
    }
    // Tier 1: non-ignored interface with an RFC 1918 private LAN IP, lowest metric.
    if let Some(best) = valid.iter().filter(|r| !is_ignored_interface(&r.alias, r.local_ip) && r.local_ip.is_private()).min_by_key(|r| r.metric) {
        return Some((*best).clone());
    }
    // Tier 2: any non-ignored interface, lowest metric.
    if let Some(best) = valid.iter().filter(|r| !is_ignored_interface(&r.alias, r.local_ip)).min_by_key(|r| r.metric) {
        return Some((*best).clone());
    }
    // Tier 3: lowest metric overall.
    valid.into_iter().min_by_key(|r| r.metric).cloned()
}

/// Active IPv4 interfaces suitable for LAN SSDP discovery (ignoring VPNs, WSL/vEthernet,
/// loopback and non-routable link-local/CGNAT addresses), ordered by lowest metric.
pub fn eligible_lan_interfaces(interfaces: &[NetInterface]) -> Vec<NetInterface> {
    let mut out: Vec<NetInterface> = interfaces.iter().filter(|i| !is_ignored_interface(&i.alias, i.ip)).cloned().collect();
    out.sort_by_key(|i| (if i.ip.is_private() { 0u8 } else { 1u8 }, i.metric));
    let mut deduped: Vec<NetInterface> = Vec::new();
    for iface in out {
        if !deduped.iter().any(|x| x.ip == iface.ip) {
            deduped.push(iface);
        }
    }
    deduped
}

/// Read default routes (`0.0.0.0/0`) and active IPv4 interfaces from the OS in one query.
pub fn network_topology() -> NetworkTopology {
    #[cfg(target_os = "windows")]
    {
        let script = r#"$ErrorActionPreference='SilentlyContinue'
$ifMap = @{}
foreach ($i in @(Get-NetIPInterface -AddressFamily IPv4)) { $ifMap[[int]$i.InterfaceIndex] = $i }
$ipList = @()
$ipByIf = @{}
foreach ($a in @(Get-NetIPAddress -AddressFamily IPv4)) {
  $idx = [int]$a.InterfaceIndex
  $ifObj = $ifMap[$idx]
  $conn = if ($ifObj) { [string]$ifObj.ConnectionState } else { '' }
  $metric = if ($ifObj) { [int]$ifObj.InterfaceMetric } else { 9999 }
  $alias = [string]$a.InterfaceAlias
  $ip = [string]$a.IPAddress
  if (-not $ipByIf.ContainsKey($idx) -or ([string]$a.AddressState -eq 'Preferred' -and $ip -match '^(10\.|192\.168\.|172\.(1[6-9]|2[0-9]|3[0-1])\.)')) { $ipByIf[$idx] = $ip }
  if ($conn -eq 'Connected' -or [string]$a.AddressState -eq 'Preferred') {
    $ipList += [pscustomobject]@{alias=$alias; ip=$ip; metric=$metric}
  }
}
$routes = @()
foreach ($r in @(Get-NetRoute -DestinationPrefix '0.0.0.0/0')) {
  $idx = [int]$r.InterfaceIndex
  $ifObj = $ifMap[$idx]
  $m = [int]$r.RouteMetric + $(if ($ifObj) { [int]$ifObj.InterfaceMetric } else { 0 })
  $routes += [pscustomobject]@{alias=$(if ($ifObj) { [string]$ifObj.InterfaceAlias } else { '' }); nextHop=[string]$r.NextHop; localIp=[string]$ipByIf[$idx]; metric=$m}
}
[pscustomobject]@{routes=$routes; interfaces=$ipList} | ConvertTo-Json -Compress -Depth 3"#;
        let Some(text) = powershell(script) else { return NetworkTopology::default() };
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let interfaces: Vec<NetInterface> = as_list(&v["interfaces"])
            .into_iter()
            .filter_map(|x| {
                let ip: Ipv4Addr = x["ip"].as_str()?.trim().parse().ok()?;
                Some(NetInterface {
                    alias: x["alias"].as_str().unwrap_or("").to_string(),
                    ip,
                    metric: x["metric"].as_u64().unwrap_or(9999) as u32,
                })
            })
            .collect();
        let routes: Vec<GatewayRoute> = as_list(&v["routes"])
            .into_iter()
            .filter_map(|x| {
                let gateway: Ipv4Addr = x["nextHop"].as_str()?.trim().parse().ok()?;
                let local_ip = x["localIp"]
                    .as_str()
                    .and_then(|s| s.trim().parse::<Ipv4Addr>().ok())
                    .or_else(|| local_ip_toward(gateway))
                    .unwrap_or(Ipv4Addr::UNSPECIFIED);
                Some(GatewayRoute {
                    gateway,
                    local_ip,
                    alias: x["alias"].as_str().unwrap_or("").to_string(),
                    metric: x["metric"].as_u64().unwrap_or(9999) as u32,
                })
            })
            .collect();
        return NetworkTopology { routes, interfaces };
    }
    #[cfg(target_os = "macos")]
    {
        let mut topo = NetworkTopology::default();
        if let Ok(out) = std::process::Command::new("route").args(["-n", "get", "default"]).output() {
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            let gw = text.lines().find_map(|l| l.trim().strip_prefix("gateway:").and_then(|g| g.trim().parse::<Ipv4Addr>().ok()));
            let alias = text.lines().find_map(|l| l.trim().strip_prefix("interface:").map(|s| s.trim().to_string())).unwrap_or_default();
            if let Some(gateway) = gw {
                if let Some(local_ip) = local_ip_toward(gateway).or_else(local_ip) {
                    topo.routes.push(GatewayRoute { gateway, local_ip, alias, metric: 0 });
                }
            }
        }
        if let Ok(out) = std::process::Command::new("ifconfig").output() {
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            let mut cur = String::new();
            let mut up = false;
            for line in text.lines() {
                if !line.starts_with('\t') && !line.starts_with(' ') {
                    if let Some((name, rest)) = line.split_once(':') {
                        cur = name.trim().to_string();
                        up = rest.contains("UP") && rest.contains("RUNNING");
                    }
                } else if up {
                    let t = line.trim();
                    if let Some(rest) = t.strip_prefix("inet ") {
                        if let Some(ip) = rest.split_whitespace().next().and_then(|s| s.parse::<Ipv4Addr>().ok()) {
                            topo.interfaces.push(NetInterface { alias: cur.clone(), ip, metric: 0 });
                        }
                    }
                }
            }
        }
        return topo;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut topo = NetworkTopology::default();
        if let Ok(text) = std::fs::read_to_string("/proc/net/route") {
            for line in text.lines().skip(1) {
                let f: Vec<&str> = line.split_whitespace().collect();
                if f.len() > 6 && f[1] == "00000000" {
                    if let Ok(g) = u32::from_str_radix(f[2], 16) {
                        let gateway = Ipv4Addr::from(g.to_le_bytes());
                        let metric = f[6].parse::<u32>().unwrap_or(0);
                        let local_ip = local_ip_toward(gateway).or_else(local_ip).unwrap_or(Ipv4Addr::UNSPECIFIED);
                        topo.routes.push(GatewayRoute { gateway, local_ip, alias: f[0].to_string(), metric });
                    }
                }
            }
        }
        if let Ok(out) = std::process::Command::new("ip").args(["-4", "-o", "addr", "show", "up"]).output() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let f: Vec<&str> = line.split_whitespace().collect();
                if f.len() >= 4 {
                    if let Some(ip) = f[3].split('/').next().and_then(|s| s.parse::<Ipv4Addr>().ok()) {
                        topo.interfaces.push(NetInterface { alias: f[1].to_string(), ip, metric: 0 });
                    }
                }
            }
        }
        topo
    }
}

/// The router's address read from the system's routing table (preferring the lowest-metric
/// private LAN route over VPNs).
#[allow(dead_code)]
pub fn default_gateway() -> Option<Ipv4Addr> {
    select_gateway_route(&network_topology().routes).map(|r| r.gateway)
}

// ------------------------------------------------------------------ UPnP discovery (SSDP)

/// One answer to an M-SEARCH.
#[derive(Debug, Clone, PartialEq)]
pub struct SsdpReply {
    pub from: Ipv4Addr,
    pub st: String,
    pub location: String,
    pub server: String,
}

fn msearch(st: &str) -> String {
    format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {st}\r\n\r\n")
}

/// Read the headers of an SSDP answer (`HTTP/1.1 200 OK` or a `NOTIFY`): (ST or NT, LOCATION, SERVER).
pub fn parse_ssdp_reply(text: &str) -> Option<(String, String, String)> {
    let first = text.lines().next()?.to_ascii_uppercase();
    if !(first.starts_with("HTTP/1.1 200") || first.starts_with("HTTP/1.0 200") || first.starts_with("NOTIFY")) {
        return None;
    }
    let (mut st, mut loc, mut server) = (String::new(), String::new(), String::new());
    for line in text.lines().skip(1) {
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.trim().to_string();
        match k.trim().to_ascii_uppercase().as_str() {
            "ST" | "NT" => st = v,
            "LOCATION" => loc = v,
            "SERVER" => server = v,
            _ => {}
        }
    }
    (!loc.is_empty()).then_some((st, loc, server))
}

fn ssdp_socket(local: Option<Ipv4Addr>, iface_label: &str, log: &mut NetLog) -> Option<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = match Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)) {
        Ok(s) => s,
        Err(e) => {
            log.add(format!("SSDP [{iface_label}]: não consegui criar o socket UDP: {e}"));
            return None;
        }
    };
    let bind_ip = local.unwrap_or(Ipv4Addr::UNSPECIFIED);
    if let Err(e) = s.bind(&SocketAddr::V4(SocketAddrV4::new(bind_ip, 0)).into()) {
        log.add(format!("SSDP [{iface_label}]: bind em {bind_ip} falhou ({e})"));
        return None;
    }
    if let Some(ip) = local {
        // Send the multicast out of the chosen LAN card, never Tailscale/WSL/VPN.
        match s.set_multicast_if_v4(&ip) {
            Ok(()) => log.add(format!("SSDP [{iface_label}]: bind={ip} e IP_MULTICAST_IF={ip}")),
            Err(e) => log.add(format!("SSDP [{iface_label}]: bind={ip}, IP_MULTICAST_IF falhou ({e})")),
        }
    }
    let _ = s.set_multicast_ttl_v4(2);
    let _ = s.set_read_timeout(Some(Duration::from_millis(120)));
    let sock: UdpSocket = s.into();
    if let Ok(a) = sock.local_addr() {
        log.add(format!("SSDP [{iface_label}]: socket escutando em {a}"));
    }
    Some(sock)
}

/// Result of looking for the router's UPnP.
pub struct Discovery {
    pub replies: Vec<SsdpReply>,
    /// The router sent back "nothing listens on port 1900" (Windows error 10054).
    pub refused: bool,
    /// Interface that received the router's reply (if any).
    pub used_interface: Option<NetInterface>,
}

/// Run M-SEARCH on a single local interface (unicast to gateway + multicast 239.255.255.250:1900).
fn ssdp_search_on_interface(
    iface: Option<&NetInterface>,
    gateway: Option<Ipv4Addr>,
    rounds: u32,
    out: &mut Discovery,
    log: &mut NetLog,
) -> bool {
    let label = match iface {
        Some(i) if !i.alias.is_empty() => format!("{} ({})", i.alias, i.ip),
        Some(i) => i.ip.to_string(),
        None => "0.0.0.0".into(),
    };
    let Some(sock) = ssdp_socket(iface.map(|i| i.ip), &label, log) else { return false };
    let mut buf = [0u8; 2048];
    let mut got_gateway_reply = false;
    for round in 1..=rounds {
        let mut sent = 0;
        for st in SEARCH_TARGETS {
            let msg = msearch(st);
            if let Some(gw) = gateway {
                if sock.send_to(msg.as_bytes(), SocketAddrV4::new(gw, SSDP_PORT)).is_ok() {
                    sent += 1;
                }
            }
            match sock.send_to(msg.as_bytes(), SocketAddrV4::new(SSDP_GROUP, SSDP_PORT)) {
                Ok(_) => sent += 1,
                Err(e) if round == 1 => log.add(format!("SSDP [{label}]: envio multicast falhou ({e})")),
                Err(_) => {}
            }
        }
        log.add(format!(
            "SSDP [{label}] rodada {round}/{rounds}: {sent} pedidos M-SEARCH ({} alvos; unicast {} + multicast 239.255.255.250:1900)",
            SEARCH_TARGETS.len(),
            gateway.map(|g| g.to_string()).unwrap_or_else(|| "?".into())
        ));
        let deadline = Instant::now() + SSDP_ROUND_WAIT;
        let mut grace_until: Option<Instant> = None;
        while Instant::now() < deadline {
            if let Some(g) = grace_until {
                if Instant::now() >= g {
                    break;
                }
            }
            match sock.recv_from(&mut buf) {
                Ok((n, SocketAddr::V4(from))) => {
                    let text = String::from_utf8_lossy(&buf[..n]);
                    match parse_ssdp_reply(&text) {
                        Some((st, location, server)) => {
                            let r = SsdpReply { from: *from.ip(), st, location, server };
                            let from_gateway = Some(r.from) == gateway || (gateway.is_none() && is_gateway_st(&r.st));
                            if !out.replies.iter().any(|x| x.location == r.location && x.st == r.st) {
                                log.add(format!(
                                    "SSDP [{label}]: resposta de {} ST={} LOCATION={} SERVER={}",
                                    r.from, r.st, r.location, r.server
                                ));
                                out.replies.push(r);
                            }
                            if from_gateway {
                                got_gateway_reply = true;
                                if out.used_interface.is_none() {
                                    out.used_interface = iface.cloned();
                                }
                                // Short grace period so the router's remaining ST replies in the
                                // same burst are also collected before we move on.
                                grace_until = Some(Instant::now() + Duration::from_millis(250));
                            }
                        }
                        None => log.add(format!("SSDP [{label}]: pacote de {} ignorado (não é resposta SSDP)", from.ip())),
                    }
                }
                Ok(_) => {}
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset || e.raw_os_error() == Some(10054) => {
                    // Windows reports an ICMP "port unreachable" from the unicast search here:
                    // the router has nothing on port 1900, so its UPnP is off.
                    if !out.refused {
                        log.add(format!(
                            "SSDP [{label}]: o roteador respondeu \"porta 1900 fechada\" (ICMP port unreachable / erro 10054): UPnP desligado no roteador"
                        ));
                    }
                    out.refused = true;
                }
                Err(e) => {
                    log.add(format!("SSDP [{label}]: erro ao receber ({e}); continuando"));
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
        if got_gateway_reply {
            break;
        }
    }
    got_gateway_reply
}

/// Search the network for UPnP devices:
/// 1) Primary: bind + `IP_MULTICAST_IF` on the default-gateway LAN interface.
/// 2) Plan B: if no reply came from the gateway, send M-SEARCH across ALL active IPv4 LAN
///    interfaces (ignoring Tailscale, ZeroTier, vEthernet/WSL, and loopback) and stop on the
///    first reply coming from the gateway IP.
pub fn ssdp_discover(
    primary: Option<&NetInterface>,
    gateway: Option<Ipv4Addr>,
    all_interfaces: &[NetInterface],
    log: &mut NetLog,
) -> Discovery {
    let mut out = Discovery { replies: Vec::new(), refused: false, used_interface: None };
    let mut tried_ips: Vec<Ipv4Addr> = Vec::new();
    let mut found_gateway = false;

    if let Some(p) = primary {
        log.add(format!(
            "SSDP: interface principal escolhida '{}' ({}, métrica {}), gateway {}",
            if p.alias.is_empty() { "?" } else { &p.alias },
            p.ip,
            p.metric,
            fmt_ip(gateway)
        ));
        tried_ips.push(p.ip);
        found_gateway = ssdp_search_on_interface(Some(p), gateway, SSDP_ROUNDS, &mut out, log);
    } else {
        log.add("SSDP: nenhuma interface principal de gateway encontrada; indo direto para o Plano B");
    }

    if !found_gateway {
        let ignored: Vec<String> = all_interfaces
            .iter()
            .filter(|i| is_ignored_interface(&i.alias, i.ip))
            .map(|i| format!("'{}' ({})", i.alias, i.ip))
            .collect();
        if !ignored.is_empty() {
            log.add(format!("SSDP Plano B: ignorando interfaces VPN/virtuais/loopback: {}", ignored.join(", ")));
        }
        let candidates: Vec<NetInterface> = eligible_lan_interfaces(all_interfaces)
            .into_iter()
            .filter(|i| !tried_ips.contains(&i.ip))
            .collect();
        if candidates.is_empty() {
            log.add("SSDP Plano B: nenhuma outra interface IPv4 LAN ativa disponível para tentar");
        } else {
            let names: Vec<String> = candidates.iter().map(|i| format!("'{}' ({}, métrica {})", i.alias, i.ip, i.metric)).collect();
            log.add(format!("SSDP Plano B: enviando M-SEARCH em {} interface(s) IPv4 ativa(s): {}", candidates.len(), names.join(", ")));
            for iface in &candidates {
                if ssdp_search_on_interface(Some(iface), gateway, 2, &mut out, log) {
                    log.add(format!(
                        "SSDP Plano B: gateway {} respondeu pela interface '{}' ({})",
                        fmt_ip(gateway),
                        iface.alias,
                        iface.ip
                    ));
                    break;
                }
            }
        }
    }

    log.add(format!("SSDP: {} resposta(s) no total", out.replies.len()));
    out
}

fn is_gateway_st(st: &str) -> bool {
    st.contains("InternetGatewayDevice") || st.contains("WANIPConnection") || st.contains("WANPPPConnection")
}

// ------------------------------------------------------------------ UPnP description and SOAP

/// A WAN service of the router (WANIPConnection:1/2 or WANPPPConnection:1, the latter on PPPoE
/// fibre/DSL modems).
#[derive(Debug, Clone, PartialEq)]
pub struct WanService {
    pub service_type: String,
    pub control_url: String,
}

/// Text inside the first `<name>…</name>` (tags may carry a namespace prefix).
fn tag<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = s[from..].find('<') {
        let start = from + i + 1;
        let rest = &s[start..];
        let Some(end_name) = rest.find(|c: char| c == '>' || c.is_whitespace() || c == '/') else { return None };
        let full = &rest[..end_name];
        let local = full.rsplit(':').next().unwrap_or(full);
        if end_name > 0 && local == name {
            let open_end = start + rest.find('>')? + 1;
            if s[..open_end].ends_with("/>") {
                return Some("");
            }
            let close = format!("</{full}>");
            let close_at = s[open_end..].find(&close)?;
            return Some(s[open_end..open_end + close_at].trim());
        }
        from = start;
    }
    None
}

/// Every `<name>…</name>` block.
fn blocks<'a>(s: &'a str, name: &str) -> Vec<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find(&open) {
        let after = &rest[i + open.len()..];
        let Some(j) = after.find(&close) else { break };
        out.push(&after[..j]);
        rest = &after[j + close.len()..];
    }
    out
}

/// Turn a control URL from the description into a full address.
pub fn join_url(base: &str, rel: &str) -> String {
    let rel = rel.trim();
    if rel.starts_with("http://") || rel.starts_with("https://") {
        return rel.to_string();
    }
    let scheme_end = base.find("://").map(|i| i + 3).unwrap_or(0);
    let host_end = base[scheme_end..].find('/').map(|i| scheme_end + i).unwrap_or(base.len());
    let origin = &base[..host_end];
    if rel.starts_with('/') {
        format!("{origin}{rel}")
    } else {
        let path = &base[host_end..];
        let dir = path.rfind('/').map(|i| &path[..=i]).unwrap_or("/");
        format!("{origin}{dir}{rel}")
    }
}

/// The router's name and its WAN services, from its description XML.
pub fn parse_description(xml: &str, location: &str) -> (Option<String>, Vec<WanService>) {
    let base = tag(xml, "URLBase").filter(|b| !b.is_empty()).unwrap_or(location).to_string();
    let name = tag(xml, "friendlyName").map(|s| s.to_string());
    let mut services = Vec::new();
    for b in blocks(xml, "service") {
        let (Some(t), Some(c)) = (tag(b, "serviceType"), tag(b, "controlURL")) else { continue };
        if t.contains(":WANIPConnection:") || t.contains(":WANPPPConnection:") {
            let s = WanService { service_type: t.to_string(), control_url: join_url(&base, c) };
            if !services.contains(&s) {
                services.push(s);
            }
        }
    }
    (name, services)
}

fn lan_agent() -> ureq::Agent {
    // No proxy for the router; short timeouts.
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(3)).timeout(Duration::from_secs(5)).user_agent(http::USER_AGENT).build()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SoapError {
    /// The router answered with a UPnP error code (718 conflict, 725 only permanent, 606 not
    /// authorised, 714 no such entry, 401 invalid action, 501 action failed...).
    Upnp { http: u16, code: u16, desc: String },
    /// Non-2xx HTTP status without a UPnP `<errorCode>` element.
    Http { http: u16, body: String },
    Other(String),
}

impl std::fmt::Display for SoapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SoapError::Upnp { http, code, desc } => {
                if desc.is_empty() {
                    write!(f, "HTTP {http} / erro SOAP {code}")
                } else {
                    write!(f, "HTTP {http} / erro SOAP {code} ({desc})")
                }
            }
            SoapError::Http { http, .. } => write!(f, "HTTP {http}"),
            SoapError::Other(s) => write!(f, "{s}"),
        }
    }
}

/// Whether an `AddPortMapping` SOAP error indicates that a port mapping (typically a manual
/// rule on the router) already exists for this port — not that UPnP is unsupported.
pub fn is_port_mapping_conflict(err: &SoapError) -> bool {
    match err {
        SoapError::Upnp { code: 718, .. } => true,
        SoapError::Upnp { desc, .. } => {
            let d = desc.to_ascii_lowercase();
            ["conflict", "already", "exist", "in use", "inuse", "duplicate", "static", "manual", "reserved"]
                .iter()
                .any(|k| d.contains(k))
        }
        SoapError::Http { body, .. } => {
            let b = body.to_ascii_lowercase();
            b.contains("conflictinmappingentry") || b.contains("718") || b.contains("conflict")
        }
        SoapError::Other(_) => false,
    }
}

/// Call one UPnP action on the router with the service type the router really has (the
/// SOAPAction must match it; WANPPPConnection routers refuse WANIPConnection calls).
/// Logs every HTTP and SOAP status code.
fn soap(svc: &WanService, action: &str, args: &[(&str, String)], log: &mut NetLog) -> Result<String, SoapError> {
    let st = &svc.service_type;
    let short = short_service(svc);
    let mut body = format!(
        "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{st}\">"
    );
    for (k, v) in args {
        body.push_str(&format!("<{k}>{v}</{k}>"));
    }
    body.push_str(&format!("</u:{action}></s:Body></s:Envelope>"));
    let res = lan_agent()
        .post(&svc.control_url)
        .set("Content-Type", "text/xml; charset=\"utf-8\"")
        .set("SOAPAction", &format!("\"{st}#{action}\""))
        .send_string(&body);
    match res {
        Ok(r) => {
            let status = r.status();
            match r.into_string() {
                Ok(text) => {
                    log.add(format!("SOAP: {short}#{action} ({}) -> HTTP {status} OK", svc.control_url));
                    Ok(text)
                }
                Err(e) => {
                    log.add(format!("SOAP: {short}#{action} ({}) -> HTTP {status}, erro ao ler corpo ({e})", svc.control_url));
                    Err(SoapError::Other(e.to_string()))
                }
            }
        }
        Err(ureq::Error::Status(http, r)) => {
            let text = r.into_string().unwrap_or_default();
            match tag(&text, "errorCode").and_then(|c| c.parse::<u16>().ok()) {
                Some(code) => {
                    let desc = tag(&text, "errorDescription").unwrap_or("").to_string();
                    log.add(format!("SOAP: {short}#{action} ({}) -> HTTP {http}, erro SOAP {code} ({desc})", svc.control_url));
                    Err(SoapError::Upnp { http, code, desc })
                }
                None => {
                    log.add(format!("SOAP: {short}#{action} ({}) -> HTTP {http} (sem errorCode XML)", svc.control_url));
                    Err(SoapError::Http { http, body: text })
                }
            }
        }
        Err(e) => {
            log.add(format!("SOAP: {short}#{action} ({}) -> falha de conexão ({e})", svc.control_url));
            Err(SoapError::Other(e.to_string()))
        }
    }
}

/// The router as found over UPnP.
pub struct Router {
    pub ip: Ipv4Addr,
    pub location: String,
    pub name: Option<String>,
    pub services: Vec<WanService>,
    /// The service that answered with a valid internet address (else the first).
    pub service: WanService,
    pub wan_ip: Option<Ipv4Addr>,
    pub connection_status: Option<String>,
    pub interface: Option<NetInterface>,
}

/// What happened while looking for the router's UPnP.
pub struct UpnpProbe {
    /// ok, refused (router said port 1900 is closed: UPnP off), no_reply (nobody answered),
    /// not_gateway (only other devices answered), description_failed, no_service.
    pub state: &'static str,
    pub router: Option<Router>,
    pub responders: Vec<String>,
}

impl UpnpProbe {
    /// The reason in plain words.
    pub fn text(&self) -> String {
        match self.state {
            "ok" => "o roteador aceita pedidos automáticos (UPnP ligado)".into(),
            "refused" => "o roteador recusou o pedido: o UPnP está desligado nele".into(),
            "no_reply" => "ninguém respondeu à busca UPnP (UPnP desligado no roteador, ou ele não responde a buscas)".into(),
            "not_gateway" => format!("só outros aparelhos responderam ({}); o roteador não", self.responders.join(", ")),
            "description_failed" => "o roteador respondeu, mas não consegui ler a descrição dele".into(),
            "no_service" => "o roteador respondeu, mas não oferece o serviço de abrir portas".into(),
            _ => self.state.into(),
        }
    }
}

/// Find the router's UPnP, read its rootDesc and services, and query `GetStatusInfo` +
/// `GetExternalIPAddress`. Read-only.
pub fn find_router(
    primary: Option<&NetInterface>,
    gateway: Option<Ipv4Addr>,
    all_interfaces: &[NetInterface],
    log: &mut NetLog,
) -> UpnpProbe {
    let d = ssdp_discover(primary, gateway, all_interfaces, log);
    let mut responders: Vec<String> = d.replies.iter().map(|r| r.from.to_string()).collect();
    responders.sort();
    responders.dedup();
    if d.replies.is_empty() {
        let state = if d.refused { "refused" } else { "no_reply" };
        return UpnpProbe { state, router: None, responders };
    }
    // Candidates: the router's own answers first, gateway-type answers before root devices.
    let mut cands: Vec<&SsdpReply> = d.replies.iter().collect();
    cands.sort_by_key(|r| (Some(r.from) != gateway, !is_gateway_st(&r.st)));
    let mut locations: Vec<(Ipv4Addr, String)> = Vec::new();
    for r in cands {
        if !locations.iter().any(|(_, l)| l == &r.location) {
            locations.push((r.from, r.location.clone()));
        }
    }
    let gateway_answered = d.replies.iter().any(|r| Some(r.from) == gateway);
    let mut any_description = false;
    for (ip, loc) in locations.iter().take(4) {
        log.add(format!("UPnP: baixando rootDesc {loc}"));
        let xml = match lan_agent().get(loc).call() {
            Ok(r) => {
                let status = r.status();
                let body = r.into_string().unwrap_or_default();
                log.add(format!("UPnP: rootDesc {loc} -> HTTP {status} ({} bytes)", body.len()));
                body
            }
            Err(ureq::Error::Status(code, _)) => {
                log.add(format!("UPnP: rootDesc {loc} -> HTTP {code}"));
                continue;
            }
            Err(e) => {
                log.add(format!("UPnP: não consegui ler o rootDesc {loc} ({e})"));
                continue;
            }
        };
        any_description = true;
        let (name, services) = parse_description(&xml, loc);
        let listed: Vec<String> = services.iter().map(|s| format!("{} {}", short_service(s), s.control_url)).collect();
        log.add(format!(
            "UPnP: rootDesc de {ip} ({}) tem {} serviço(s) WAN: {}",
            name.clone().unwrap_or_default(),
            services.len(),
            listed.join(", ")
        ));
        if services.is_empty() {
            continue;
        }
        let mut chosen: Option<(WanService, Option<Ipv4Addr>, Option<String>)> = None;
        for s in &services {
            let mut conn_status: Option<String> = None;
            if let Ok(st_xml) = soap(s, "GetStatusInfo", &[], log) {
                let status = tag(&st_xml, "NewConnectionStatus").unwrap_or("").to_string();
                let last_err = tag(&st_xml, "NewLastConnectionError").unwrap_or("");
                log.add(format!("UPnP: {} GetStatusInfo -> Status={}, LastError={}", short_service(s), status, last_err));
                if !status.is_empty() {
                    conn_status = Some(status);
                }
            }
            match soap(s, "GetExternalIPAddress", &[], log) {
                Ok(text) => {
                    let wan = tag(&text, "NewExternalIPAddress").and_then(|t| t.parse::<Ipv4Addr>().ok()).filter(|i| !i.is_unspecified());
                    log.add(format!(
                        "UPnP: {} GetExternalIPAddress = {}",
                        short_service(s),
                        wan.map(|i| i.to_string()).unwrap_or_else(|| "(vazio)".into())
                    ));
                    if wan.is_some() {
                        chosen = Some((s.clone(), wan, conn_status));
                        break;
                    }
                    if chosen.is_none() {
                        chosen = Some((s.clone(), None, conn_status));
                    }
                }
                Err(e) => log.add(format!("UPnP: {} GetExternalIPAddress falhou ({e})", short_service(s))),
            }
        }
        let (service, wan_ip, connection_status) = chosen.unwrap_or_else(|| (services[0].clone(), None, None));
        log.add(format!("UPnP: serviço selecionado {} ({})", short_service(&service), service.control_url));
        return UpnpProbe {
            state: "ok",
            router: Some(Router {
                ip: *ip,
                location: loc.clone(),
                name,
                services,
                service,
                wan_ip,
                connection_status,
                interface: d.used_interface.or_else(|| primary.cloned()),
            }),
            responders,
        };
    }
    let state = if !gateway_answered && !d.replies.iter().any(|r| is_gateway_st(&r.st)) {
        "not_gateway"
    } else if !any_description {
        "description_failed"
    } else {
        "no_service"
    };
    UpnpProbe { state, router: None, responders }
}

fn short_service(s: &WanService) -> String {
    s.service_type.trim_start_matches("urn:schemas-upnp-org:service:").to_string()
}

/// A port forward the router reports (only ones made through UPnP on many routers; manual rules
/// made on the router page are often not listed here).
fn mapping_entry(r: &Router, port: u16, log: &mut NetLog) -> Option<Value> {
    let args = [("NewRemoteHost", String::new()), ("NewExternalPort", port.to_string()), ("NewProtocol", "TCP".to_string())];
    match soap(&r.service, "GetSpecificPortMappingEntry", &args, log) {
        Ok(text) => {
            let v = json!({
                "internalClient": tag(&text, "NewInternalClient").unwrap_or(""),
                "internalPort": tag(&text, "NewInternalPort").and_then(|p| p.parse::<u16>().ok()),
                "enabled": tag(&text, "NewEnabled").map(|e| e == "1" || e.eq_ignore_ascii_case("true")),
                "description": tag(&text, "NewPortMappingDescription").unwrap_or(""),
                "leaseSeconds": tag(&text, "NewLeaseDuration").and_then(|p| p.parse::<u64>().ok()),
            });
            log.add(format!("UPnP: porta {port}/TCP já redirecionada via UPnP para {}:{}", v["internalClient"].as_str().unwrap_or("?"), v["internalPort"]));
            Some(v)
        }
        Err(SoapError::Upnp { code: 714, .. }) => {
            log.add(format!("UPnP: o roteador não lista regra UPnP para a porta {port}/TCP (SOAP 714 NoSuchEntryInArray; regras manuais costumam não aparecer aqui)"));
            None
        }
        Err(e) => {
            log.add(format!("UPnP: consulta da porta {port}/TCP não retornou regra UPnP ({e}; regras manuais costumam não aparecer pelo UPnP)"));
            None
        }
    }
}

// ------------------------------------------------------------------ second hop (CGNAT without UPnP)

/// Every IPv4 address written in a command's output.
pub fn ipv4s_in(text: &str) -> Vec<Ipv4Addr> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.')).filter_map(|t| t.trim_matches('.').parse::<Ipv4Addr>().ok()).collect()
}

/// The machine that answers a ping limited to `ttl` hops (the `ttl`-th stop on the way out).
fn hop_via_ping(ttl: u32, local: Option<Ipv4Addr>) -> Option<Ipv4Addr> {
    let mut cmd = std::process::Command::new("ping");
    #[cfg(target_os = "windows")]
    {
        cmd.args(["-n", "1", "-w", "1000", "-i", &ttl.to_string()]);
        if let Some(l) = local {
            cmd.args(["-S", &l.to_string()]);
        }
    }
    #[cfg(target_os = "macos")]
    {
        cmd.args(["-c", "1", "-t", "2", "-m", &ttl.to_string()]);
        if let Some(l) = local {
            cmd.args(["-S", &l.to_string()]);
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        cmd.args(["-c", "1", "-W", "1", "-t", &ttl.to_string()]);
    }
    cmd.arg(TRACE_TARGET);
    let out = hidden(&mut cmd).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let target: Ipv4Addr = TRACE_TARGET.parse().ok()?;
    ipv4s_in(&text).into_iter().find(|ip| *ip != target && Some(*ip) != local && !ip.is_unspecified())
}

/// Read hop `n` from `tracert -d` / `traceroute -n` output.
pub fn hop_from_trace(text: &str, n: u32) -> Option<Ipv4Addr> {
    let target: Ipv4Addr = TRACE_TARGET.parse().ok()?;
    text.lines().find_map(|l| {
        let t = l.trim_start();
        let first = t.split_whitespace().next()?;
        if first == n.to_string() {
            ipv4s_in(t).into_iter().find(|ip| *ip != target)
        } else {
            None
        }
    })
}

fn hop_via_trace(n: u32) -> Option<Ipv4Addr> {
    #[cfg(target_os = "windows")]
    let out = hidden(std::process::Command::new("tracert").args(["-d", "-h", &n.to_string(), "-w", "800", TRACE_TARGET])).output().ok()?;
    #[cfg(not(target_os = "windows"))]
    let out = std::process::Command::new("traceroute").args(["-n", "-m", &n.to_string(), "-q", "1", "-w", "1", TRACE_TARGET]).output().ok()?;
    hop_from_trace(&String::from_utf8_lossy(&out.stdout), n)
}

/// What the second stop says about the internet connection.
pub fn classify_hop2(ip: Ipv4Addr) -> &'static str {
    if is_cgnat_range(ip) {
        "cgnat"
    } else if ip.is_private() || ip.is_link_local() {
        "private"
    } else {
        "public"
    }
}

/// The first two stops on the way to the internet (hop 1 should be the router).
pub fn first_hops(local: Option<Ipv4Addr>, log: &mut NetLog) -> (Option<Ipv4Addr>, Option<Ipv4Addr>, &'static str) {
    let mut hop1 = hop_via_ping(1, local);
    let mut hop2 = hop_via_ping(2, local).or_else(|| hop_via_ping(2, local));
    let mut method = "ping";
    log.add(format!("Rota: ping com TTL 1 -> {}, TTL 2 -> {}", fmt_ip(hop1), fmt_ip(hop2)));
    if hop2.is_none() {
        method = "traceroute";
        hop2 = hop_via_trace(2);
        if hop1.is_none() {
            hop1 = hop_via_trace(1);
        }
        log.add(format!("Rota (traceroute): salto 1 -> {}, salto 2 -> {}", fmt_ip(hop1), fmt_ip(hop2)));
    }
    (hop1, hop2, method)
}

fn fmt_ip(ip: Option<Ipv4Addr>) -> String {
    ip.map(|i| i.to_string()).unwrap_or_else(|| "sem resposta".into())
}

// ------------------------------------------------------------------ what listens on the port

/// A program listening on a TCP port.
#[derive(Debug, Clone)]
pub struct Listener {
    pub address: String,
    pub pid: u32,
    pub process: String,
    pub path: String,
}

/// java -> "java"; Docker Desktop's port relays -> "docker"; anything else -> "other".
pub fn listener_kind(process: &str) -> &'static str {
    let p = process.to_ascii_lowercase();
    let p = p.trim_end_matches(".exe");
    if p == "java" || p == "javaw" {
        "java"
    } else if p.contains("docker") || p.contains("vpnkit") || p == "wslrelay" {
        "docker"
    } else if p.is_empty() {
        "unknown"
    } else {
        "other"
    }
}

/// Programs listening on `port` (TCP).
pub fn port_listeners(port: u16) -> Vec<Listener> {
    #[cfg(target_os = "windows")]
    {
        let script = format!(
            "$r = @(); foreach ($x in @(Get-NetTCPConnection -LocalPort {port} -State Listen -ErrorAction SilentlyContinue)) {{ $p = Get-Process -Id $x.OwningProcess -ErrorAction SilentlyContinue; $r += [pscustomobject]@{{address=[string]$x.LocalAddress; pid=[int]$x.OwningProcess; process=[string]$p.ProcessName; path=[string]$p.Path}} }}; ConvertTo-Json -Compress -InputObject @($r)"
        );
        let text = powershell(&script).unwrap_or_default();
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        return as_list(&v)
            .iter()
            .map(|x| Listener {
                address: x["address"].as_str().unwrap_or("").to_string(),
                pid: x["pid"].as_u64().unwrap_or(0) as u32,
                process: x["process"].as_str().unwrap_or("").to_string(),
                path: x["path"].as_str().unwrap_or("").to_string(),
            })
            .collect();
    }
    #[allow(unreachable_code)]
    {
        // lsof -F prints p<pid>, c<command>, n<address> lines.
        let out = match std::process::Command::new("lsof").args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-Fpcn"]).output() {
            Ok(o) => String::from_utf8_lossy(&o.stdout).to_string(),
            Err(_) => return vec![],
        };
        let mut v = Vec::new();
        let (mut pid, mut cmd) = (0u32, String::new());
        for l in out.lines() {
            let (k, rest) = l.split_at(l.len().min(1));
            match k {
                "p" => pid = rest.parse().unwrap_or(0),
                "c" => cmd = rest.to_string(),
                "n" => v.push(Listener { address: rest.rsplit_once(':').map(|(a, _)| a.to_string()).unwrap_or_default(), pid, process: cmd.clone(), path: String::new() }),
                _ => {}
            }
        }
        v
    }
}

/// Whether something accepts a connection on 127.0.0.1:`port` right now.
fn answers_locally(port: u16) -> bool {
    TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(800)).is_ok()
}

/// What runs on the server's port on this computer, in plain words.
pub fn listener_report(port: u16) -> Value {
    let list = port_listeners(port);
    let answers = answers_locally(port);
    let main = list.iter().find(|l| listener_kind(&l.process) == "java").or_else(|| list.iter().find(|l| listener_kind(&l.process) == "docker")).or(list.first());
    let kind = main.map(|l| listener_kind(&l.process)).unwrap_or(if answers { "unknown" } else { "none" });
    let only_loopback = !list.is_empty() && list.iter().all(|l| l.address.starts_with("127.") || l.address == "::1" || l.address == "[::1]");
    let mut text = match (kind, main) {
        ("none", _) => format!("Nada está usando a porta {port} neste computador: o servidor está desligado."),
        ("docker", Some(l)) => format!("Servidor rodando via Docker (o Docker Desktop recebe a porta {port} com {}; o Java fica dentro do contêiner).", l.process),
        ("java", Some(l)) => format!("Servidor Java ligado neste computador (java, PID {}).", l.pid),
        ("other", Some(l)) => format!("A porta {port} está em uso por {} (PID {}).", l.process, l.pid),
        _ => format!("Algo responde na porta {port} (não consegui ver qual programa)."),
    };
    if only_loopback {
        text.push_str(" Atenção: só aceita conexões deste próprio computador (127.0.0.1), então ninguém de fora entra. No Docker use \"25565:25565\" sem 127.0.0.1 na frente.");
    }
    json!({
        "port": port,
        "listening": !list.is_empty() || answers,
        "answersLocally": answers,
        "kind": kind,
        "viaDocker": kind == "docker",
        "process": main.map(|l| l.process.clone()),
        "pid": main.map(|l| l.pid),
        "path": main.map(|l| l.path.clone()).filter(|p| !p.is_empty()),
        "onlyLoopback": only_loopback,
        "addresses": list.iter().map(|l| l.address.clone()).collect::<Vec<_>>(),
        "processes": list.iter().map(|l| json!({"process": l.process, "pid": l.pid, "address": l.address, "path": l.path})).collect::<Vec<_>>(),
        "text": text,
    })
}

// ------------------------------------------------------------------ diagnosis

/// This computer's address on the router's network (not a VPN's).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn home_ip() -> Option<Ipv4Addr> {
    let topo = network_topology();
    if let Some(r) = select_gateway_route(&topo.routes) {
        if !r.local_ip.is_unspecified() {
            return Some(r.local_ip);
        }
        if let Some(ip) = local_ip_toward(r.gateway) {
            return Some(ip);
        }
    }
    eligible_lan_interfaces(&topo.interfaces).first().map(|i| i.ip).or_else(local_ip)
}

/// Resolve the gateway, primary LAN interface and log all discovered routes/interfaces.
fn resolve_lan_context(log: &mut NetLog) -> (NetworkTopology, Option<Ipv4Addr>, Option<NetInterface>) {
    let topo = network_topology();
    if !topo.routes.is_empty() {
        let rs: Vec<String> = topo
            .routes
            .iter()
            .map(|r| format!("'{}' IP={} gw={} métrica={}", r.alias, r.local_ip, r.gateway, r.metric))
            .collect();
        log.add(format!("Rotas 0.0.0.0/0: {}", rs.join(" | ")));
    }
    if !topo.interfaces.is_empty() {
        let ifs: Vec<String> = topo
            .interfaces
            .iter()
            .map(|i| {
                let tag = if is_ignored_interface(&i.alias, i.ip) { " [ignorada]" } else { "" };
                format!("'{}' {} (métrica {}){tag}", i.alias, i.ip, i.metric)
            })
            .collect();
        log.add(format!("Interfaces IPv4 ativas: {}", ifs.join(" | ")));
    }
    let chosen_route = select_gateway_route(&topo.routes);
    let gateway = chosen_route.as_ref().map(|r| r.gateway);
    let primary = chosen_route
        .as_ref()
        .and_then(|r| {
            let ip = if !r.local_ip.is_unspecified() {
                Some(r.local_ip)
            } else {
                local_ip_toward(r.gateway)
            }?;
            Some(NetInterface { alias: r.alias.clone(), ip, metric: r.metric })
        })
        .or_else(|| eligible_lan_interfaces(&topo.interfaces).into_iter().next())
        .or_else(|| local_ip().map(|ip| NetInterface { alias: String::new(), ip, metric: 0 }));
    let local = primary.as_ref().map(|p| p.ip);
    log.add(format!(
        "Roteador (gateway padrão): {}; interface LAN escolhida: {} ({})",
        fmt_ip(gateway),
        primary.as_ref().map(|p| if p.alias.is_empty() { "?" } else { p.alias.as_str() }).unwrap_or("?"),
        fmt_ip(local)
    ));
    if let (Some(a), Some(b)) = (local, local_ip()) {
        if a != b {
            log.add(format!("Aviso: a saída padrão para a internet usa {b}, não {a} (VPN como Tailscale ligada?)"));
        }
    }
    (topo, gateway, primary)
}

/// Everything about the connection in one go. `port` is the server's port (25565 by default).
/// Read-only: nothing on the router or the firewall changes.
pub fn diagnose(port: u16) -> Value {
    let mut log = NetLog::new();
    log.add(format!("Diagnóstico da porta {port} (só leitura)"));
    let (topo, gateway, primary) = resolve_lan_context(&mut log);
    let local = primary.as_ref().map(|p| p.ip);
    let public = public_ip();
    log.add(format!("Endereço público (ipify): {}", fmt_ip(public)));
    let probe = find_router(primary.as_ref(), gateway, &topo.interfaces, &mut log);
    log.add(format!("UPnP: {} — {}", probe.state, probe.text()));
    let router_wan = probe.router.as_ref().and_then(|r| r.wan_ip);
    let mapping = probe.router.as_ref().and_then(|r| mapping_entry(r, port, &mut log));
    // Second stop on the way out: tells CGNAT apart when UPnP gives no WAN address.
    let (hop1, hop2, hop_method) = if router_wan.is_none() { first_hops(local, &mut log) } else { (None, None, "") };
    let hop2_kind = hop2.map(classify_hop2);
    let hop_path_odd = hop1.is_some() && gateway.is_some() && hop1 != gateway;
    let (verdict, cgnat_source) = match (router_wan, public, hop2_kind) {
        (Some(w), _, _) if is_private_or_cgnat(w) => ("cgnat", "upnp"),
        (Some(w), Some(p), _) if w != p => ("cgnat", "upnp"),
        (Some(_), _, _) => ("router_ok", "upnp"),
        (None, _, Some(_)) if hop_path_odd => ("unknown", "hop2_unreliable"),
        (None, _, Some("cgnat")) => ("cgnat", "hop2"),
        (None, _, Some("private")) => ("double_nat", "hop2"),
        (None, _, Some(_)) => ("router_ok", "hop2"),
        (None, _, None) => ("unknown", "none"),
    };
    if let Some(w) = router_wan {
        let cmp = match public {
            Some(p) if !is_private_or_cgnat(w) && w == p => format!("igual ao IP público {p} -> sem CGNAT"),
            Some(p) if is_cgnat_range(w) => format!("faixa CGNAT 100.64.0.0/10 (público {p}) -> CGNAT"),
            Some(p) if w != p => format!("diferente do IP público {p} -> CGNAT"),
            _ if is_private_or_cgnat(w) => "faixa privada/CGNAT -> CGNAT".into(),
            _ => "IP público no roteador -> sem CGNAT".into(),
        };
        log.add(format!("CGNAT: WAN do roteador (GetExternalIPAddress) = {w} ({cmp})"));
    }
    if hop_path_odd {
        log.add(format!("Aviso: o 1º salto ({}) não é o roteador ({}): a rota passa por outra placa (VPN?), então o 2º salto não vale para o roteador", fmt_ip(hop1), fmt_ip(gateway)));
    }
    log.add(format!("Conclusão: {verdict} (fonte: {cgnat_source})"));
    let local_s = local.map(|i| i.to_string()).unwrap_or_else(|| "o IP deste computador".into());
    let manual_ok = format!("Se você já criou o redirecionamento manual no roteador (\"Redirecionar Portas\" / \"Port Forwarding\": TCP {port} -> {local_s}:{port}), não precisa de UPnP: basta deixar o servidor ligado e liberado no firewall, e testar de fora.");
    let upnp_ok = probe.state == "ok";
    let advice = match verdict {
        "cgnat" => "Sua operadora usa CGNAT (o roteador não tem um endereço próprio na internet). Abrir porta no roteador não vai funcionar: use o Playit (túnel grátis), ou peça à operadora um IP público.".to_string(),
        "double_nat" => format!("Há outro roteador (ou a operadora) entre você e a internet: o 2º salto ({}) é um endereço privado. Abra a porta nos dois aparelhos, ou peça para pôr o modem da operadora em modo bridge, ou use o Playit.", fmt_ip(hop2)),
        "router_ok" if upnp_ok => "Seu roteador tem endereço próprio na internet (sem CGNAT) e aceita pedidos automáticos (UPnP): use \"Abrir porta automaticamente\" (ou mantenha sua regra manual).".to_string(),
        "router_ok" => format!("Sua internet não usa CGNAT (o 2º salto, {}, é um endereço público): dá para abrir a porta no roteador. O pedido automático não funcionou porque {}. {manual_ok}", fmt_ip(hop2), probe.text()),
        _ => format!("Não deu para confirmar o tipo de conexão ({}). {manual_ok} Se o IP WAN que aparece na página do roteador for diferente do seu IP público, use o Playit.", probe.text()),
    };
    let router_wan_text = match (router_wan, public, hop2, hop2_kind) {
        (Some(w), Some(p), _, _) if !is_private_or_cgnat(w) && w == p => format!("{w} (igual ao IP público — sem CGNAT)"),
        (Some(w), Some(p), _, _) if is_cgnat_range(w) => format!("{w} (faixa CGNAT, diferente do IP público {p})"),
        (Some(w), Some(p), _, _) if w.is_private() => format!("{w} (IP privado, diferente do IP público {p} — CGNAT/duplo NAT)"),
        (Some(w), Some(p), _, _) if w != p => format!("{w} (diferente do IP público {p} — CGNAT)"),
        (Some(w), None, _, _) if is_private_or_cgnat(w) => format!("{w} (IP privado/CGNAT)"),
        (Some(w), _, _, _) => w.to_string(),
        (None, _, Some(h), Some(_)) if hop_path_odd => format!("não informado — o caminho testado não passa pelo roteador (2º salto {h})"),
        (None, _, Some(h), Some("public")) => format!("não informado (UPnP {}) — sem CGNAT: o 2º salto {h} é público", if upnp_ok { "sem resposta" } else { "desligado" }),
        (None, _, Some(h), Some("cgnat")) => format!("não informado — CGNAT: o 2º salto {h} é da faixa 100.64.0.0/10"),
        (None, _, Some(h), Some(_)) => format!("não informado — o 2º salto {h} é um endereço privado (outro roteador ou CGNAT)"),
        _ => "não informado (UPnP desligado e o caminho até a internet não respondeu)".to_string(),
    };
    let router_ip = probe.router.as_ref().map(|r| r.ip).or(gateway);
    let local_str = local.map(|l| l.to_string()).unwrap_or_default();
    let mapping_to_us = mapping.as_ref().map(|m| m["internalClient"].as_str() == Some(local_str.as_str()));
    let used_if_str = probe
        .router
        .as_ref()
        .and_then(|r| r.interface.as_ref())
        .or(primary.as_ref())
        .map(|i| if i.alias.is_empty() { i.ip.to_string() } else { format!("{} ({})", i.alias, i.ip) });
    log.save("diagnóstico");
    json!({
        "localIp": local.map(|i| i.to_string()),
        "publicIp": public.map(|i| i.to_string()),
        "routerIp": router_ip.map(|i| i.to_string()),
        "routerAdminUrl": router_ip.map(|r| format!("http://{r}")),
        "routerName": probe.router.as_ref().and_then(|r| r.name.clone()),
        "routerConnectionStatus": probe.router.as_ref().and_then(|r| r.connection_status.clone()),
        "upnp": upnp_ok,
        "upnpState": probe.state,
        "upnpText": probe.text(),
        "upnpInterface": used_if_str,
        "upnpResponders": probe.responders,
        "upnpService": probe.router.as_ref().map(|r| r.service.service_type.clone()),
        "upnpDescription": probe.router.as_ref().map(|r| r.location.clone()),
        "upnpServices": probe.router.as_ref().map(|r| r.services.iter().map(|s| s.service_type.clone()).collect::<Vec<_>>()),
        "routerWanIp": router_wan.map(|i| i.to_string()),
        "routerWanText": router_wan_text,
        "hop1": hop1.map(|i| i.to_string()),
        "hop2": hop2.map(|i| i.to_string()),
        "hop2Kind": hop2_kind,
        "hopMethod": hop_method,
        "cgnatSource": cgnat_source,
        "routerMapping": mapping,
        "routerMappingToThisPc": mapping_to_us,
        "verdict": verdict,
        "advice": advice,
        "manualForwardNote": manual_ok,
        "port": port,
        "lanAddress": local.map(|i| format!("{i}:{port}")),
        "internetAddress": if verdict == "cgnat" { None } else { public.map(|i| if port == 25565 { i.to_string() } else { format!("{i}:{port}") }) },
        "log": log.lines(),
    })
}

/// `diagnose` plus what listens on the port here and which firewall rules cover it. Read-only.
pub fn diagnose_full(port: u16) -> Value {
    let probe = v2::probe();
    let mut v = diagnose(port);
    let listener = listener_report(port);
    let local = v["localIp"].as_str().and_then(|s| s.parse::<Ipv4Addr>().ok());
    let fw = firewall_report(port, local, listener["path"].as_str());
    v["firewallCovered"] = fw["covered"].clone();
    v["listener"] = listener;
    v["firewall"] = fw;
    v2::finish(&mut v, probe);
    v
}

/// Ask the router (UPnP) to send `port` (TCP) to this computer. Permanent lease first, then a
/// week for routers that refuse permanent ones. A forward that already points here — or a 718
/// ConflictInMappingEntry from an existing manual rule — is reported clearly without treating
/// UPnP as unsupported.
pub fn open_port(port: u16) -> Result<Value, String> {
    let mut log = NetLog::new();
    log.add(format!("Abrir porta {port}/TCP pelo UPnP"));
    let (topo, gateway, primary) = resolve_lan_context(&mut log);
    let probe = find_router(primary.as_ref(), gateway, &topo.interfaces, &mut log);
    let local = probe
        .router
        .as_ref()
        .and_then(|r| r.interface.as_ref().map(|i| i.ip))
        .or_else(|| primary.as_ref().map(|p| p.ip))
        .or_else(local_ip)
        .ok_or("Não achei o endereço deste computador na rede.")?;
    let manual = format!("Se você já criou o redirecionamento manual no roteador (TCP {port} -> {local}:{port}), não precisa disso: basta deixar o servidor ligado.");
    let Some(r) = probe.router else {
        log.save("abrir porta");
        return Err(format!("Não deu para abrir sozinho: {}. {manual} Senão, ative o UPnP no roteador ou siga o passo a passo.", probe.text()));
    };
    let local_s = local.to_string();
    let already = |m: &Value| m["internalClient"].as_str() == Some(local_s.as_str()) && m["internalPort"].as_u64() == Some(port as u64);
    let done = |r: &Router, log: &NetLog| {
        json!({
            "success": true,
            "alreadyOpen": true,
            "upnpSupported": true,
            "port": port,
            "forwardedTo": format!("{local}:{port}"),
            "routerWanIp": r.wan_ip.map(|i| i.to_string()),
            "service": r.service.service_type,
            "note": "O roteador já manda essa porta para este computador.",
            "log": log.lines(),
        })
    };
    if let Some(m) = mapping_entry(&r, port, &mut log) {
        if already(&m) {
            log.save("abrir porta");
            return Ok(done(&r, &log));
        }
    }
    let desc = "Packpilot Minecraft";
    let mut last_err: Option<SoapError> = None;
    let mut lease_used = None;
    for lease in [0u32, 7 * 24 * 3600] {
        let args = [
            ("NewRemoteHost", String::new()),
            ("NewExternalPort", port.to_string()),
            ("NewProtocol", "TCP".to_string()),
            ("NewInternalPort", port.to_string()),
            ("NewInternalClient", local.to_string()),
            ("NewEnabled", "1".to_string()),
            ("NewPortMappingDescription", desc.to_string()),
            ("NewLeaseDuration", lease.to_string()),
        ];
        match soap(&r.service, "AddPortMapping", &args, &mut log) {
            Ok(_) => {
                log.add(format!("UPnP: AddPortMapping ok para {local}:{port} (prazo {lease} s)"));
                lease_used = Some(lease);
                break;
            }
            Err(e) => {
                log.add(format!("UPnP: AddPortMapping (prazo {lease} s) retornou: {e}"));
                if is_port_mapping_conflict(&e) {
                    // Conflict (718 ConflictInMappingEntry or similar): check whether it's an
                    // existing UPnP mapping or a manual rule on the router.
                    let m = mapping_entry(&r, port, &mut log);
                    log.add(format!("UPnP: conflito ({e}) tratado como regra já existente para a porta {port}/TCP"));
                    log.save("abrir porta");
                    return match m {
                        Some(m) if already(&m) => Ok(done(&r, &log)),
                        Some(m) => Err(format!(
                            "Já existe uma regra no roteador para a porta {port}, mas apontando para outro aparelho ({}). Altere a regra no roteador para {local}.",
                            m["internalClient"].as_str().unwrap_or("?")
                        )),
                        None => Ok(json!({
                            "success": true,
                            "alreadyOpen": true,
                            "manualRuleConflict": true,
                            "upnpSupported": true,
                            "soapError": e.to_string(),
                            "port": port,
                            "forwardedTo": format!("{local}:{port}"),
                            "routerWanIp": r.wan_ip.map(|i| i.to_string()),
                            "service": r.service.service_type,
                            "note": format!("Já existe uma regra manual para a porta {port} no roteador ({e}). O UPnP funciona normalmente, mas o roteador não sobrescreve regras manuais — confira se ela aponta para {local}:{port} e use \"Testar de fora\"."),
                            "log": log.lines(),
                        })),
                    };
                }
                match &e {
                    SoapError::Upnp { code: 606, .. } | SoapError::Upnp { code: 401, .. } => {
                        last_err = Some(e);
                        break;
                    }
                    _ => last_err = Some(e),
                }
            }
        }
    }
    let Some(lease) = lease_used else {
        // Some routers return SOAP 501 (ActionFailed) or HTTP 500 when a manual/static rule
        // already occupies the port even though UPnP itself works (GetExternalIPAddress ok).
        if let Some(err @ (SoapError::Upnp { code: 501, .. } | SoapError::Http { http: 500, .. })) = &last_err {
            let m = mapping_entry(&r, port, &mut log);
            log.add(format!("UPnP: AddPortMapping retornou {err} em ambas as tentativas; provável regra manual já existente na porta {port}/TCP"));
            log.save("abrir porta");
            return match m {
                Some(m) if already(&m) => Ok(done(&r, &log)),
                Some(m) => Err(format!(
                    "Já existe uma regra no roteador para a porta {port}, apontando para outro aparelho ({}). Altere a regra no roteador para {local}.",
                    m["internalClient"].as_str().unwrap_or("?")
                )),
                None => Ok(json!({
                    "success": true,
                    "alreadyOpen": true,
                    "manualRuleConflict": true,
                    "upnpSupported": true,
                    "soapError": err.to_string(),
                    "port": port,
                    "forwardedTo": format!("{local}:{port}"),
                    "routerWanIp": r.wan_ip.map(|i| i.to_string()),
                    "service": r.service.service_type,
                    "note": format!("Já existe uma regra manual para a porta {port} no roteador (o roteador respondeu {err}, comportamento comum quando há regra manual). O UPnP funciona, mas não sobrescreve regras manuais — confira se ela aponta para {local}:{port} e use \"Testar de fora\"."),
                    "log": log.lines(),
                })),
            };
        }
        let err_text = match &last_err {
            Some(SoapError::Upnp { code: 606, .. }) | Some(SoapError::Upnp { code: 401, .. }) => {
                format!("o roteador não autoriza abrir portas por pedido automático ({})", last_err.as_ref().unwrap())
            }
            Some(e) => e.to_string(),
            None => "falha desconhecida".into(),
        };
        log.save("abrir porta");
        return Err(format!("O roteador respondeu ao UPnP, mas recusou abrir a porta {port} ({err_text}). {manual} Senão, abra pelo passo a passo."));
    };
    log.save("abrir porta");
    Ok(json!({
        "success": true,
        "upnpSupported": true,
        "port": port,
        "forwardedTo": format!("{local}:{port}"),
        "routerWanIp": r.wan_ip.map(|i| i.to_string()),
        "service": r.service.service_type,
        "leaseSeconds": lease,
        "note": if lease == 0 { "A porta fica aberta até você fechar." } else { "O roteador só aceitou abrir por 7 dias; o Packpilot abre de novo sempre que o servidor ligar." },
        "log": log.lines(),
    }))
}

// ------------------------------------------------------------------ outside test

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// The same server written the other way (with or without :25565): the status services keep
/// their answers per address, so this gets a fresh answer.
pub fn alternate_address(addr: &str) -> Option<String> {
    if let Some(h) = addr.strip_suffix(":25565") {
        Some(h.to_string())
    } else if !addr.contains(':') {
        Some(format!("{addr}:25565"))
    } else {
        None
    }
}

/// One status check: (online, players, version, seconds since the service really checked, service).
fn status_once(addr: &str) -> Result<(bool, Value, Value, Option<u64>, &'static str), String> {
    let enc = http::url_encode(addr).replace("%3A", ":");
    match http::get_json(&format!("{MC_STATUS_API_FAST}/{enc}")) {
        Ok(v) if v.get("online").is_some() => {
            let age = v["retrieved_at"].as_u64().map(|t| now_ms().saturating_sub(t) / 1000);
            Ok((v["online"].as_bool().unwrap_or(false), v["players"]["online"].clone(), v["version"]["name_clean"].clone(), age, "mcstatus.io"))
        }
        _ => {
            let v = http::get_json(&format!("{MC_STATUS_API}/{enc}")).map_err(|e| format!("Não consegui falar com o serviço de teste: {e}"))?;
            let age = v["debug"]["cachetime"].as_u64().filter(|t| *t > 0).map(|t| (now_ms() / 1000).saturating_sub(t));
            Ok((v["online"].as_bool().unwrap_or(false), v["players"]["online"].clone(), v["version"].clone(), age, "mcsrvstat.us"))
        }
    }
}

/// Ask a public status service (from outside the home network) whether the server answers.
/// With `local_port`, first checks that a server listens on that port here: when nothing does,
/// the service isn't asked (it would only say "offline" and keep that answer for minutes).
pub fn test_reachable(address: &str, local_port: Option<u16>) -> Result<Value, String> {
    let addr = address.trim();
    if addr.is_empty() {
        return Err("Sem endereço para testar.".into());
    }
    let listener = local_port.map(listener_report);
    if let Some(l) = &listener {
        if l["listening"].as_bool() != Some(true) {
            return Ok(json!({
                "address": addr,
                "reachableFromInternet": false,
                "serverOff": true,
                "listener": l,
                "note": "Servidor desligado: ligue o servidor antes de testar (nada está usando a porta neste computador).",
            }));
        }
    }
    let (mut online, mut players, mut version, mut age, mut service) = status_once(addr)?;
    let mut tested = addr.to_string();
    // An old "offline" answer from before the server was turned on: ask again in the other form.
    if !online && age.map(|a| a > 10).unwrap_or(false) {
        if let Some(alt) = alternate_address(addr) {
            if let Ok(r) = status_once(&alt) {
                (online, players, version, age, service) = r;
                tested = alt;
            }
        }
    }
    let local_hint = match &listener {
        Some(l) if l["onlyLoopback"].as_bool() == Some(true) => " O servidor só aceita conexões deste computador (127.0.0.1): mude isso primeiro.".to_string(),
        Some(l) => format!(
            " O servidor está ligado aqui ({}), então falta o caminho até ele: o redirecionamento no roteador, o firewall do computador, ou sua internet usa CGNAT (aí use o Playit).",
            if l["viaDocker"].as_bool() == Some(true) { "via Docker" } else { "porta em uso" }
        ),
        None => " Confira se ele está ligado, o redirecionamento no roteador e o firewall.".to_string(),
    };
    let note = if online { "Funcionou: amigos de fora da sua casa conseguem entrar.".to_string() } else { format!("De fora da sua casa o servidor não respondeu.{local_hint}") };
    Ok(json!({
        "address": tested,
        "reachableFromInternet": online,
        "players": players,
        "version": version,
        "service": service,
        "checkedSecondsAgo": age,
        "cached": age.map(|a| a > 10),
        "listener": listener,
        "note": note,
    }))
}

// ------------------------------------------------------------------ Windows firewall

/// Name of the Windows firewall rule the app adds.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn firewall_rule_name(port: u16) -> String {
    format!("Packpilot Minecraft {port}")
}

/// Whether the app's own inbound Windows firewall rule exists (always true elsewhere: macOS asks
/// on first use and its firewall is off by default).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn firewall_rule_present(port: u16) -> bool {
    #[cfg(target_os = "windows")]
    {
        return hidden(std::process::Command::new("netsh").args(["advfirewall", "firewall", "show", "rule", &format!("name={}", firewall_rule_name(port))]))
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
    }
    #[allow(unreachable_code)]
    {
        let _ = port;
        true
    }
}

/// Whether a firewall profile list ("Any", "Public", "Private, Public"...) includes `profile`.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn profile_covers(rule_profiles: &str, profile: &str) -> bool {
    let r = rule_profiles.to_ascii_lowercase();
    let want = profile.to_ascii_lowercase();
    r.contains("any") || r.split(|c: char| c == ',' || c.is_whitespace()).any(|p| !p.is_empty() && want.starts_with(p))
}

/// Whether a rule's local-port text ("Any", "25565", "25000-26000", "80,25565") includes `port`.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn port_covers(local_ports: &str, port: u16) -> bool {
    local_ports.split(|c: char| c == ',' || c.is_whitespace()).any(|p| {
        let p = p.trim();
        if p.eq_ignore_ascii_case("any") {
            return true;
        }
        match p.split_once('-') {
            Some((a, b)) => matches!((a.parse::<u16>(), b.parse::<u16>()), (Ok(a), Ok(b)) if (a..=b).contains(&port)),
            None => p.parse::<u16>().ok() == Some(port),
        }
    })
}

#[cfg_attr(not(windows), allow(dead_code))]
fn as_list(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a.clone(),
        Value::Null => vec![],
        other => vec![other.clone()],
    }
}

/// Which inbound Windows firewall rules cover `port` for this computer's network profile
/// (port rules, and program rules for Docker/Java and for the program listening on the port),
/// rules pointing at programs that no longer exist, and whether a new rule is needed. Read-only.
pub fn firewall_report(port: u16, local: Option<Ipv4Addr>, listener_path: Option<&str>) -> Value {
    #[cfg(target_os = "windows")]
    {
        let listen_path = listener_path.unwrap_or("").replace('\'', "''");
        let local_s = local.map(|l| l.to_string()).unwrap_or_default();
        let script = format!(
            r#"$ErrorActionPreference='SilentlyContinue'
$alias = ''; if ('{local_s}') {{ $alias = [string](Get-NetIPAddress -IPAddress '{local_s}').InterfaceAlias }}
$profiles = @(Get-NetConnectionProfile | ForEach-Object {{ [pscustomobject]@{{alias=[string]$_.InterfaceAlias; category=[string]$_.NetworkCategory}} }})
$fw = @(Get-NetFirewallProfile | ForEach-Object {{ [pscustomobject]@{{name=[string]$_.Name; enabled=[string]$_.Enabled; inbound=[string]$_.DefaultInboundAction}} }})
function Info($r) {{ $a = $r | Get-NetFirewallApplicationFilter; $p = $r | Get-NetFirewallPortFilter; $prog = [string]$a.Program; $exists = $true; if ($prog -and $prog -ne 'Any' -and $prog -ne 'System') {{ $exists = Test-Path -LiteralPath ([Environment]::ExpandEnvironmentVariables($prog)) }}; [pscustomobject]@{{name=[string]$r.DisplayName; enabled=[string]$r.Enabled; action=[string]$r.Action; profile=[string]$r.Profile; program=$prog; exists=$exists; protocol=[string]$p.Protocol; localPort=[string](@($p.LocalPort) -join ',')}} }}
$rules = @{{}}
foreach ($f in @(Get-NetFirewallPortFilter | Where-Object {{ ($_.Protocol -eq 'TCP' -or $_.Protocol -eq 'Any') -and ((@($_.LocalPort) -join ',') -match '\d') }})) {{
  $hit = $false; foreach ($x in @($f.LocalPort)) {{ $s=[string]$x; if ($s -match '^(\d+)-(\d+)$') {{ if ({port} -ge [int]$matches[1] -and {port} -le [int]$matches[2]) {{ $hit = $true }} }} elseif ($s -eq '{port}') {{ $hit = $true }} }}
  if ($hit) {{ $r = $f | Get-NetFirewallRule; if ([string]$r.Direction -eq 'Inbound') {{ $rules[[string]$r.Name] = Info $r }} }} }}
foreach ($f in @(Get-NetFirewallApplicationFilter | Where-Object {{ $_.Program -match 'docker|java|wslrelay|vpnkit' -or ('{listen_path}' -and $_.Program -eq '{listen_path}') }})) {{
  $r = $f | Get-NetFirewallRule; if ([string]$r.Direction -eq 'Inbound') {{ $rules[[string]$r.Name] = Info $r }} }}
[pscustomobject]@{{alias=$alias; profiles=$profiles; firewall=$fw; rules=@($rules.Values)}} | ConvertTo-Json -Compress -Depth 4"#
        );
        let text = powershell(&script).unwrap_or_default();
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if v.is_null() {
            return json!({"available": false, "covered": false, "needsRule": true, "text": "Não consegui ler as regras do firewall do Windows."});
        }
        return summarize_firewall(port, &v, listener_path);
    }
    #[allow(unreachable_code)]
    {
        let _ = (port, local, listener_path);
        json!({"available": false, "covered": true, "needsRule": false, "text": "No Mac o firewall vem desligado; se estiver ligado, ele pergunta na primeira vez que o servidor abrir: clique em Permitir."})
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn profile_pt(p: &str) -> &'static str {
    match p.to_ascii_lowercase().as_str() {
        "public" => "Pública",
        "private" => "Particular",
        "domain" | "domainauthenticated" => "Domínio",
        _ => "?",
    }
}

/// Work out coverage from the raw firewall query (separate so it can be tested).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn summarize_firewall(port: u16, v: &Value, listener_path: Option<&str>) -> Value {
    let alias = v["alias"].as_str().unwrap_or("").to_string();
    let profiles = as_list(&v["profiles"]);
    let category = profiles
        .iter()
        .find(|p| p["alias"].as_str() == Some(alias.as_str()))
        .or_else(|| profiles.first())
        .and_then(|p| p["category"].as_str())
        .unwrap_or("Public")
        .replace("DomainAuthenticated", "Domain");
    let fw_on = as_list(&v["firewall"])
        .iter()
        .find(|f| f["name"].as_str().map(|n| category.eq_ignore_ascii_case(n)).unwrap_or(false))
        .map(|f| f["enabled"].as_str() != Some("False"))
        .unwrap_or(true);
    let listener = listener_path.unwrap_or("").to_ascii_lowercase();
    let mut port_rules = Vec::new();
    let mut program_rules = Vec::new();
    let mut stale = Vec::new();
    let (mut covered_by, mut blocked_by) = (Vec::new(), Vec::new());
    let (mut docker_rules, mut java_rules): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    for r in as_list(&v["rules"]) {
        let enabled = r["enabled"].as_str() == Some("True");
        let allow = r["action"].as_str() == Some("Allow");
        let prof = r["profile"].as_str().unwrap_or("Any");
        let program = r["program"].as_str().unwrap_or("Any");
        let any_program = program.is_empty() || program.eq_ignore_ascii_case("any");
        let proto_ok = matches!(r["protocol"].as_str(), Some("TCP") | Some("Any") | None);
        if !proto_ok {
            // Minecraft Java uses TCP: UDP-only rules don't matter here.
            continue;
        }
        let port_ok = port_covers(r["localPort"].as_str().unwrap_or("Any"), port);
        let exists = r["exists"].as_bool() != Some(false);
        let this_network = profile_covers(prof, &category);
        let applies = enabled && proto_ok && port_ok && this_network && exists;
        let row = json!({
            "name": r["name"], "enabled": enabled, "action": r["action"], "profiles": prof,
            "program": if any_program { Value::Null } else { json!(program) },
            "programExists": exists, "protocol": r["protocol"], "localPort": r["localPort"],
            "coversThisNetwork": this_network,
        });
        if !exists {
            stale.push(row.clone());
        }
        // A program rule only helps when that program is the one receiving the connection.
        let prog_l = program.to_ascii_lowercase();
        let program_matches = any_program || (!listener.is_empty() && prog_l == listener);
        if applies && allow && !any_program {
            if prog_l.ends_with("com.docker.backend.exe") {
                docker_rules.push(r["name"].as_str().unwrap_or("").to_string());
            } else if prog_l.ends_with("\\java.exe") || prog_l.ends_with("\\javaw.exe") {
                java_rules.push(r["name"].as_str().unwrap_or("").to_string());
            }
        }
        if applies && program_matches {
            let n = r["name"].as_str().unwrap_or("").to_string();
            if allow {
                if !covered_by.contains(&n) {
                    covered_by.push(n);
                }
            } else if !blocked_by.contains(&n) {
                blocked_by.push(n);
            }
        }
        if any_program {
            port_rules.push(row);
        } else {
            program_rules.push(row);
        }
    }
    let covered = (!fw_on || !covered_by.is_empty()) && blocked_by.is_empty();
    let cat_pt = profile_pt(&category);
    let place = if alias.is_empty() { String::new() } else { format!(" ({alias})") };
    let mut text = if !blocked_by.is_empty() {
        format!("Uma regra BLOQUEIA a porta {port} na rede {cat_pt}{place}: {}. Bloqueio vence liberação: desative essa regra no Firewall do Windows.", blocked_by.join(", "))
    } else if !fw_on {
        format!("O firewall está desligado na rede {cat_pt}{place}: nada a liberar.")
    } else if !covered_by.is_empty() {
        format!("Já liberado na rede {cat_pt}{place} por: {}.", covered_by.join(", "))
    } else if listener.is_empty() && !docker_rules.is_empty() {
        docker_rules.dedup();
        format!(
            "Com o servidor desligado não dá para saber qual programa vai receber as conexões. Se ele roda no Docker, já está liberado na rede {cat_pt}{place} pela regra \"{}\". Se roda com Java direto, falta liberar: o botão cria a regra \"{}\" (porta {port} TCP, qualquer programa, redes Domínio, Particular e Pública).",
            docker_rules[0],
            firewall_rule_name(port)
        )
    } else {
        format!(
            "Nenhuma regra libera a porta {port} na rede {cat_pt}{place} para o programa que recebe as conexões. O botão cria a regra \"{}\": porta {port} TCP de entrada, para qualquer programa (vale para o Docker e o Java), nas redes Domínio, Particular e Pública.",
            firewall_rule_name(port)
        )
    };
    if !stale.is_empty() {
        text.push_str(&format!(" {} regra(s) antiga(s) apontam para programas que não existem mais (por exemplo o Docker instalado em outra pasta); elas não fazem nada.", stale.len()));
    }
    json!({
        "available": true,
        "interface": alias,
        "networkProfile": category,
        "networkProfilePt": cat_pt,
        "firewallOn": fw_on,
        "covered": covered,
        "needsRule": !covered && blocked_by.is_empty(),
        "coveredBy": covered_by,
        "blockedBy": blocked_by,
        "coveredIfDocker": covered || !docker_rules.is_empty(),
        "coveredIfJava": covered || !java_rules.is_empty(),
        "portRules": port_rules,
        "programRules": program_rules,
        "staleRules": stale,
        "connectionProfiles": v["profiles"],
        "text": text,
    })
}

/// Add the inbound firewall rule (Windows asks for permission with its own UAC window): port
/// `port` TCP, any program (Docker included), every profile (Domain, Private, Public). Skipped
/// when existing rules already cover the port.
pub fn allow_firewall(port: u16) -> Result<Value, String> {
    #[cfg(target_os = "windows")]
    {
        let l = listener_report(port);
        let path = l["path"].as_str().map(|s| s.to_string());
        let before = firewall_report(port, home_ip(), path.as_deref());
        if before["covered"].as_bool() == Some(true) {
            return Ok(json!({"success": true, "alreadyCovered": true, "text": before["text"], "report": before}));
        }
        let rule = firewall_rule_name(port);
        let args = format!("advfirewall firewall add rule name=\"{rule}\" dir=in action=allow protocol=TCP localport={port} profile=any description=\"Packpilot: servidor de Minecraft (qualquer programa, inclusive Docker)\"");
        let script = format!("Start-Process -FilePath netsh -ArgumentList '{}' -Verb RunAs -WindowStyle Hidden -Wait", args.replace('\'', "''"));
        let status = hidden(std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", &script])).status().map_err(|e| e.to_string())?;
        if !firewall_rule_present(port) {
            return Err(if status.success() { "A regra não apareceu no firewall (a permissão foi negada?).".into() } else { "O Windows não deu permissão para mudar o firewall.".into() });
        }
        return Ok(json!({"success": true, "rule": rule, "text": format!("Regra \"{rule}\" criada: porta {port} TCP de entrada, qualquer programa (Docker e Java), redes Domínio, Particular e Pública.")}));
    }
    #[allow(unreachable_code)]
    {
        let _ = port;
        Ok(json!({"success": true, "text": "No Mac o firewall vem desligado; se estiver ligado, ele pergunta na primeira vez que o servidor abrir — clique em Permitir."}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_cgnat_and_private_ranges() {
        assert!(is_private_or_cgnat("100.64.0.1".parse().unwrap()));
        assert!(is_private_or_cgnat("100.127.255.254".parse().unwrap()));
        assert!(!is_private_or_cgnat("100.128.0.1".parse().unwrap()));
        assert!(is_private_or_cgnat("192.168.0.10".parse().unwrap()));
        assert!(is_private_or_cgnat("10.1.2.3".parse().unwrap()));
        assert!(!is_private_or_cgnat("198.51.100.30".parse().unwrap()));
        assert_eq!(classify_hop2("203.0.113.10".parse().unwrap()), "public");
        assert_eq!(classify_hop2("100.70.1.1".parse().unwrap()), "cgnat");
        assert_eq!(classify_hop2("10.0.0.1".parse().unwrap()), "private");
    }

    #[test]
    fn reads_ssdp_replies() {
        let r = "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\nLocation: http://192.168.1.1:49152/rootDesc.xml\r\nServer: Linux UPnP/1.0 MiniUPnPd/2.1\r\nST: urn:schemas-upnp-org:device:InternetGatewayDevice:1\r\n\r\n";
        let (st, loc, server) = parse_ssdp_reply(r).unwrap();
        assert_eq!(st, "urn:schemas-upnp-org:device:InternetGatewayDevice:1");
        assert_eq!(loc, "http://192.168.1.1:49152/rootDesc.xml");
        assert!(server.contains("MiniUPnPd"));
        assert!(parse_ssdp_reply("M-SEARCH * HTTP/1.1\r\nST: x\r\n\r\n").is_none());
        assert!(is_gateway_st("urn:schemas-upnp-org:service:WANPPPConnection:1"));
        assert!(msearch("upnp:rootdevice").contains("ST: upnp:rootdevice\r\n"));
    }

    #[test]
    fn reads_router_description_with_ppp_service() {
        let xml = r#"<?xml version="1.0"?><root xmlns="urn:schemas-upnp-org:device-1-0"><device><friendlyName>Home Gateway</friendlyName>
<deviceList><device><deviceList><device><serviceList>
<service><serviceType>urn:schemas-upnp-org:service:WANPPPConnection:1</serviceType><controlURL>/ctl/PPPConn</controlURL></service>
<service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:2</serviceType><controlURL>ctl/IPConn</controlURL></service>
<service><serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType><controlURL>/ctl/L3F</controlURL></service>
</serviceList></device></deviceList></device></deviceList></device></root>"#;
        let (name, s) = parse_description(xml, "http://192.168.1.1:49152/desc/root.xml");
        assert_eq!(name.as_deref(), Some("Home Gateway"));
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].service_type, "urn:schemas-upnp-org:service:WANPPPConnection:1");
        assert_eq!(s[0].control_url, "http://192.168.1.1:49152/ctl/PPPConn");
        assert_eq!(s[1].control_url, "http://192.168.1.1:49152/desc/ctl/IPConn");
        let with_base = "<root><URLBase>http://10.0.0.1:5000/</URLBase><service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType><controlURL>/upnp/control/WANIPConn1</controlURL></service></root>";
        assert_eq!(parse_description(with_base, "http://x/y.xml").1[0].control_url, "http://10.0.0.1:5000/upnp/control/WANIPConn1");
        // SOAP answers with prefixes and errors.
        assert_eq!(tag("<s:Body><u:R><NewExternalIPAddress>203.0.113.2</NewExternalIPAddress></u:R>", "NewExternalIPAddress"), Some("203.0.113.2"));
        assert_eq!(tag("<UPnPError><errorCode>718</errorCode></UPnPError>", "errorCode"), Some("718"));
    }

    #[test]
    fn reads_hops_from_ping_and_tracert() {
        let ping = "\r\nDisparando 8.8.8.8 com 32 bytes de dados:\r\nResposta de 203.0.113.10: TTL expirado em trânsito.\r\n\r\nEstatísticas do Ping para 8.8.8.8:\r\n";
        let found = ipv4s_in(ping).into_iter().find(|i| i.to_string() != "8.8.8.8");
        assert_eq!(found, Some("203.0.113.10".parse().unwrap()));
        let tr = "\r\nRastreando a rota para 8.8.8.8 com no máximo 2 saltos\r\n\r\n  1    <1 ms    <1 ms    <1 ms  192.168.1.1\r\n  2     3 ms     2 ms     3 ms  203.0.113.10\r\n\r\nRastreamento concluído.\r\n";
        assert_eq!(hop_from_trace(tr, 1), Some("192.168.1.1".parse().unwrap()));
        assert_eq!(hop_from_trace(tr, 2), Some("203.0.113.10".parse().unwrap()));
        assert_eq!(hop_from_trace("  2     *        *        *     Esgotado o tempo limite do pedido.", 2), None);
    }

    #[test]
    fn classifies_listening_programs() {
        assert_eq!(listener_kind("java"), "java");
        assert_eq!(listener_kind("javaw.exe"), "java");
        assert_eq!(listener_kind("com.docker.backend"), "docker");
        assert_eq!(listener_kind("wslrelay"), "docker");
        assert_eq!(listener_kind("vpnkit"), "docker");
        assert_eq!(listener_kind("nginx"), "other");
        assert_eq!(alternate_address("1.2.3.4"), Some("1.2.3.4:25565".into()));
        assert_eq!(alternate_address("1.2.3.4:25565"), Some("1.2.3.4".into()));
        assert_eq!(alternate_address("1.2.3.4:25570"), None);
    }

    #[test]
    fn works_out_firewall_coverage() {
        assert!(port_covers("25565", 25565));
        assert!(port_covers("25000-26000", 25565));
        assert!(port_covers("80, 25565", 25565));
        assert!(!port_covers("8080", 25565));
        assert!(profile_covers("Any", "Public"));
        assert!(profile_covers("Private, Public", "Public"));
        assert!(!profile_covers("Private", "Public"));
        // A Docker program rule for the Public profile only, plus a stale one.
        let docker = r"D:\Docker\resources\com.docker.backend.exe";
        let raw = json!({
            "alias": "Ethernet",
            "profiles": [{"alias": "Tailscale", "category": "Private"}, {"alias": "Ethernet", "category": "Public"}],
            "firewall": [{"name": "Public", "enabled": "True"}],
            "rules": [
                {"name": "Docker Desktop Backend", "enabled": "True", "action": "Allow", "profile": "Public", "program": docker, "exists": true, "protocol": "TCP", "localPort": "Any"},
                {"name": "Docker Desktop Backend", "enabled": "True", "action": "Allow", "profile": "Public", "program": r"C:\program files\docker\docker\resources\com.docker.backend.exe", "exists": false, "protocol": "TCP", "localPort": "Any"}
            ]
        });
        let s = summarize_firewall(25565, &raw, Some(docker));
        assert_eq!(s["covered"], true);
        assert_eq!(s["staleRules"].as_array().unwrap().len(), 1);
        // Same rules, but the server is Java (not Docker): not covered.
        let s = summarize_firewall(25565, &raw, Some(r"C:\java\bin\java.exe"));
        assert_eq!(s["covered"], false);
        assert_eq!(s["needsRule"], true);
        // Server off: unknown program; the Docker rule would cover it, Java would not.
        let s = summarize_firewall(25565, &raw, None);
        assert_eq!(s["covered"], false);
        assert_eq!(s["coveredIfDocker"], true);
        assert_eq!(s["coveredIfJava"], false);
        // Private network: the Public-only Docker rule doesn't help.
        let mut private = raw.clone();
        private["alias"] = json!("Tailscale");
        assert_eq!(summarize_firewall(25565, &private, Some(docker))["covered"], false);
    }

    #[test]
    fn filters_vpn_and_picks_lan_gateway_route() {
        assert!(is_ignored_interface("Tailscale", "100.64.10.20".parse().unwrap()));
        assert!(is_ignored_interface("ZeroTier One [abc]", "10.147.17.5".parse().unwrap()));
        assert!(is_ignored_interface("vEthernet (WSL (Hyper-V firewall))", "172.19.0.1".parse().unwrap()));
        assert!(is_ignored_interface("Loopback Pseudo-Interface 1", "127.0.0.1".parse().unwrap()));
        assert!(!is_ignored_interface("Ethernet", "192.168.1.50".parse().unwrap()));
        assert!(!is_ignored_interface("Wi-Fi", "10.0.0.42".parse().unwrap()));

        // Tailscale has lower metric (5) than Ethernet (25): Ethernet LAN route must still win.
        let routes = vec![
            GatewayRoute {
                gateway: "100.64.0.1".parse().unwrap(),
                local_ip: "100.64.10.20".parse().unwrap(),
                alias: "Tailscale".into(),
                metric: 5,
            },
            GatewayRoute {
                gateway: "192.168.1.1".parse().unwrap(),
                local_ip: "192.168.1.50".parse().unwrap(),
                alias: "Ethernet".into(),
                metric: 25,
            },
        ];
        let best = select_gateway_route(&routes).unwrap();
        assert_eq!(best.alias, "Ethernet");
        assert_eq!(best.gateway, "192.168.1.1".parse::<Ipv4Addr>().unwrap());
        assert_eq!(best.local_ip, "192.168.1.50".parse::<Ipv4Addr>().unwrap());

        let ifs = vec![
            NetInterface { alias: "Tailscale".into(), ip: "100.64.10.20".parse().unwrap(), metric: 5 },
            NetInterface { alias: "vEthernet (WSL)".into(), ip: "172.19.0.1".parse().unwrap(), metric: 5000 },
            NetInterface { alias: "Loopback Pseudo-Interface 1".into(), ip: "127.0.0.1".parse().unwrap(), metric: 75 },
            NetInterface { alias: "Wi-Fi".into(), ip: "192.168.1.51".parse().unwrap(), metric: 35 },
            NetInterface { alias: "Ethernet".into(), ip: "192.168.1.50".parse().unwrap(), metric: 25 },
        ];
        let eligible = eligible_lan_interfaces(&ifs);
        assert_eq!(eligible.len(), 2);
        assert_eq!(eligible[0].alias, "Ethernet");
        assert_eq!(eligible[1].alias, "Wi-Fi");
    }

    #[test]
    fn recognizes_port_mapping_conflict_errors() {
        assert!(is_port_mapping_conflict(&SoapError::Upnp {
            http: 500,
            code: 718,
            desc: "ConflictInMappingEntry".into(),
        }));
        assert!(is_port_mapping_conflict(&SoapError::Upnp {
            http: 500,
            code: 501,
            desc: "Port mapping already exists".into(),
        }));
        assert!(is_port_mapping_conflict(&SoapError::Http {
            http: 500,
            body: "<errorDescription>ConflictInMappingEntry</errorDescription>".into(),
        }));
        assert!(!is_port_mapping_conflict(&SoapError::Upnp {
            http: 500,
            code: 606,
            desc: "Action not authorized".into(),
        }));
        assert!(!is_port_mapping_conflict(&SoapError::Upnp {
            http: 500,
            code: 714,
            desc: "NoSuchEntryInArray".into(),
        }));
    }
}
