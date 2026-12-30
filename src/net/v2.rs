use crate::storage;
use serde_json::{json, Value};
use std::{
    net::{IpAddr, Ipv6Addr},
    path::Path,
    sync::{mpsc, Mutex},
    time::{Duration, Instant},
};

fn mesh(alias: &str) -> Option<&'static str> {
    let a = alias.to_ascii_lowercase();
    if a.starts_with("zt") {
        return Some("ZeroTier");
    }
    ["Tailscale", "ZeroTier", "Radmin"]
        .into_iter()
        .find(|name| a.contains(&name.to_ascii_lowercase()))
}
pub(super) fn vpn(alias: &str) -> bool {
    let a = alias.to_ascii_lowercase();
    mesh(&a).is_some()
        || [
            "wireguard",
            "wintun",
            "hamachi",
            "warp",
            "mullvad",
            "nordlynx",
            "proton",
            "vpn",
        ]
        .iter()
        .any(|s| a.contains(s))
}
fn global(alias: &str, ip: Ipv6Addr) -> bool {
    ip.segments()[0] >> 13 == 1 && !super::ignored_adapter(alias)
}
pub(super) struct Probe {
    start: Instant,
    rx: mpsc::Receiver<Option<Ipv6Addr>>,
    mesh: Vec<String>,
}
pub(super) fn probe() -> Probe {
    let (tx, rx) = mpsc::channel();
    let mut mesh_ips = vec![];
    let mut candidates = vec![];
    for (name, interface) in sysinfo::Networks::new_with_refreshed_list().iter() {
        for net in interface.ip_networks() {
            match net.addr {
                IpAddr::V6(ip) if global(name, ip) => candidates.push(ip),
                IpAddr::V4(ip)
                    if !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() =>
                {
                    if let Some(label) = mesh(name) {
                        mesh_ips.push(format!("{label} · {ip}"));
                    }
                }
                _ => (),
            }
        }
    }
    let start = Instant::now();
    if !candidates.is_empty() {
        std::thread::spawn(move || {
            let addr = ureq::get("https://api6.ipify.org")
                .timeout(Duration::from_secs(3))
                .call()
                .ok()
                .and_then(|r| r.into_string().ok())
                .and_then(|s| s.trim().parse::<Ipv6Addr>().ok())
                .filter(|ip| candidates.contains(ip));
            let _ = tx.send(addr);
        });
    }
    Probe {
        start,
        rx,
        mesh: mesh_ips,
    }
}
pub(super) fn finish(v: &mut Value, probe: Probe) {
    let timeout = Duration::from_secs(3).saturating_sub(probe.start.elapsed());
    v["publicIpv6"] = json!(probe.rx.recv_timeout(timeout).ok().flatten());
    v["mesh"] = json!(probe.mesh);
    if v["verdict"] == "cgnat" && v["publicIpv6"].is_string() {
        v["advice"]=json!("O CGNAT afeta o IPv4. Amigos com IPv6 podem tentar o endereço abaixo. Libere a porta TCP no firewall do roteador e do computador e confirme que o servidor aceita IPv6.");
    }
    if save(&history_path(), v, None).is_err() {
        v["historyError"] = json!(true);
    }
}
fn history_path() -> std::path::PathBuf {
    storage::data_dir().join("net_history.json")
}
fn load(path: &Path) -> Vec<Value> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}
pub fn history() -> Vec<Value> {
    load(&history_path())
}
pub fn external(v: &Value, ok: bool) -> std::io::Result<()> {
    save(&history_path(), v, Some(ok))
}
fn save(path: &Path, v: &Value, reachable: Option<bool>) -> std::io::Result<()> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut rows = load(path);
    rows.insert(
        0,
        json!({
            "timestamp": storage::now_secs(), "port": v["port"],
            "ipv4": v["publicIp"], "ipv6": v["publicIpv6"], "verdict": v["verdict"],
            "upnp": v["upnp"], "firewall": v["firewallCovered"],
            "listening": v["listener"]["listening"], "reachable": reachable
        }),
    );
    rows.truncate(10);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    storage::atomic_write(path, &serde_json::to_vec(&rows)?)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ipv6() {
        for ip in ["::1", "fe80::1", "fc00::1", "fd00::1", "4000::1", "::"] {
            assert!(!global("Ethernet", ip.parse().unwrap()));
        }
        for ip in ["2001:4860::1", "3fff::1"] {
            assert!(global("Wi-Fi", ip.parse().unwrap()));
        }
    }
    #[test]
    fn adapters() {
        for name in [
            "WireGuard",
            "Cloudflare WARP",
            "Mullvad",
            "NordLynx",
            "ProtonVPN",
            "Radmin VPN",
            "Hamachi",
            "Tailscale",
            "ZeroTier",
            "utun2",
            "wg0",
        ] {
            assert!(!global(name, "2001:4860::1".parse().unwrap()));
        }
        assert_eq!(mesh("ZeroTier One"), Some("ZeroTier"));
        assert_eq!(mesh("Mullvad"), None);
    }
    #[test]
    fn rotation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("net_history.json");
        for i in 0..13 {
            save(&path,&json!({"port":i,"publicIpv6":"2001:4860::1","verdict":"cgnat","listener":{"listening":true}}),Some(false)).unwrap();
        }
        let rows = load(&path);
        assert_eq!(rows.len(), 10);
        assert_eq!(rows[0]["port"], 12);
        assert_eq!(rows[9]["port"], 3);
        assert_eq!(rows[0]["listening"], true);
        assert_eq!(rows[0]["reachable"], false);
        assert_eq!(rows[0]["ipv6"], "2001:4860::1");
    }
}
