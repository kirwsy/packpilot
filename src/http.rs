//! Small blocking HTTP helpers shared by the AI client and the installers.

use serde_json::Value;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

pub const USER_AGENT: &str = concat!("packpilot/", env!("CARGO_PKG_VERSION"), " (personal Minecraft mod helper)");

pub fn agent(read_timeout_secs: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(read_timeout_secs))
        .user_agent(USER_AGENT)
        .build()
}

/// An error with the HTTP status (0 when there was no answer at all).
#[derive(Debug)]
pub struct HttpError {
    pub status: u16,
    pub body: String,
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.status == 0 {
            write!(f, "{}", self.body)
        } else {
            write!(f, "HTTP {}: {}", self.status, self.body)
        }
    }
}

pub fn from_ureq(e: ureq::Error) -> HttpError {
    match e {
        ureq::Error::Status(code, resp) => {
            let mut body = resp.into_string().unwrap_or_default();
            if body.len() > 1500 {
                body.truncate(1500);
            }
            HttpError { status: code, body }
        }
        ureq::Error::Transport(t) => HttpError { status: 0, body: t.to_string() },
    }
}

pub fn get_json(url: &str) -> Result<Value, HttpError> {
    let resp = agent(60).get(url).set("Accept", "application/json").call().map_err(from_ureq)?;
    resp.into_json::<Value>().map_err(|e| HttpError { status: 0, body: format!("invalid JSON: {e}") })
}

pub fn get_text(url: &str) -> Result<String, HttpError> {
    let resp = agent(60).get(url).call().map_err(from_ureq)?;
    resp.into_string().map_err(|e| HttpError { status: 0, body: e.to_string() })
}

/// Download a URL into `dest` (written to a temporary name first). Returns bytes written.
#[derive(Clone)]
pub struct Transfer {
    pub name:String, pub bytes:u64, pub total:u64, pub rate:u64, pub state:String, id:u64,
}
static DOWNLOADS:std::sync::Mutex<Vec<Transfer>>=std::sync::Mutex::new(Vec::new());
pub fn transfers()->Vec<Transfer>{
    DOWNLOADS.lock().map(|v|v.clone()).unwrap_or_default()
}
pub fn track<R:std::io::Read,W:std::io::Write>(name:&str,total:u64,mut reader:R,mut file:W)->Result<u64,String>{
    use std::sync::atomic::{AtomicU64,Ordering};
    static ID:AtomicU64=AtomicU64::new(0);
    let id=ID.fetch_add(1,Ordering::Relaxed);
    if let Ok(mut all)=DOWNLOADS.lock(){
        all.insert(0,Transfer{name:name.into(),bytes:0,total,rate:0,state:"Baixando".into(),id});
        all.truncate(60);
    }
    let start=std::time::Instant::now();
    let mut n=0u64;
    let report=|n:u64,state:&str|{
        if let Ok(mut all)=DOWNLOADS.lock(){
            if let Some(row)=all.iter_mut().find(|x|x.id==id){
                row.bytes=n;row.rate=(n as f64/start.elapsed().as_secs_f64().max(0.001)) as u64;
                row.state=state.into();
            }
        }
    };
    let result=(||->std::io::Result<()>{
        let mut buf=[0u8;65536];
        loop{
            let got=reader.read(&mut buf)?;
            if got==0{break;}
            file.write_all(&buf[..got])?;
            n+=got as u64;
            report(n,"Baixando");
        }
        file.flush()?;
        if total!=0 && n!=total{return Err(std::io::Error::other("Download incompleto."));}
        Ok(())
    })();
    report(n,if result.is_ok(){"Recebido"}else{"Falhou"});
    result.map(|_|n).map_err(|e|e.to_string())
}

pub fn download_to(url: &str, dest: &Path) -> Result<u64, String> {
    let resp = agent(600).get(url).call().map_err(|e| from_ureq(e).to_string())?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = dest.with_extension("part");
    let total=resp.header("Content-Length").and_then(|n|n.parse().ok()).unwrap_or(0);
    let mut reader = resp.into_reader().take(4 * 1024 * 1024 * 1024);
    let mut file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let name=dest.file_name().unwrap_or_default().to_string_lossy();
    let n = track(&name,total,&mut reader,&mut file)?;
    drop(file);
    if let Ok(meta) = std::fs::symlink_metadata(dest) {
        if meta.file_type().is_symlink() || meta.is_file() {
            let _ = std::fs::remove_file(dest);
        }
    }
    std::fs::rename(&tmp, dest).map_err(|e| e.to_string())?;
    Ok(n)
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

pub fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    Some(host.split(':').next().unwrap_or(host).to_lowercase())
}
