//! Connect and run AI providers via their official CLIs (no API key needed):
//! - ChatGPT (`codex` — `@openai/codex`)
//! - Claude (`claude` — `@anthropic-ai/claude-code`)
//! - Gemini / Antigravity (`agy` — Antigravity CLI)
//! - OpenCode (`opencode` — `opencode-ai`)
//!
//! Each CLI runs non-interactively with the prompt piped on stdin, using a compact
//! `modbot_tool` fenced JSON protocol so our Rust agent loop runs all Minecraft/Modrinth/
//! config/quest/port tools safely on the user's behalf.

use crate::agent::{Msg, ToolCall};
use crate::ai::{AiConfig, Reply, ToolDef};
use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug)]
pub struct CliProviderSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub binary: &'static str,
    pub npm_pkg: &'static str,
    pub login_cmd: &'static str,
    pub model_hint: &'static str,
    pub suggested_models: &'static [&'static str],
    pub subtitle_help: &'static str,
}

pub const CLI_PROVIDERS: &[CliProviderSpec] = &[
    CliProviderSpec {
        id: "cli_chatgpt",
        label: "ChatGPT",
        binary: "codex",
        npm_pkg: "@openai/codex",
        login_cmd: "codex login",
        model_hint: "padrão da conta (ou ex.: gpt-5.4, o3)",
        suggested_models: &["", "gpt-6.3-astra", "gpt-5.4", "gpt-5.3-codex", "o3", "o4-mini"],
        subtitle_help: "Usa a sua assinatura do ChatGPT via Codex CLI",
    },
    CliProviderSpec {
        id: "cli_claude",
        label: "Claude",
        binary: "claude",
        npm_pkg: "@anthropic-ai/claude-code",
        login_cmd: "claude auth login",
        model_hint: "padrão da conta (ou ex.: sonnet, opus, haiku)",
        suggested_models: &["", "sonnet", "opus", "haiku"],
        subtitle_help: "Usa a sua conta do Claude via Claude Code CLI",
    },
    CliProviderSpec {
        id: "cli_gemini",
        label: "Gemini (Antigravity)",
        binary: "agy",
        npm_pkg: "Antigravity CLI (agy)",
        login_cmd: "agy",
        model_hint: "padrão (ou gemini-4-neon-high, gemini-4-carbon-medium)",
        suggested_models: &[
            "",
            "gemini-4-neon-high",
            "gemini-4-neon-medium",
            "gemini-4-carbon-high",
            "gemini-4-carbon-medium",
            "gemini-4-hydrogen-high",
            "claude-opus-5-5-high",
            "claude-sonnet-5-5-medium",
        ],
        subtitle_help: "Usa a sua conta Google pelo Antigravity CLI (agy), sem chave de API",
    },
    CliProviderSpec {
        id: "cli_opencode",
        label: "OpenCode",
        binary: "opencode",
        npm_pkg: "opencode-ai",
        login_cmd: "opencode auth login",
        model_hint: "padrão do OpenCode (ou ex.: provider/model)",
        suggested_models: &[""],
        subtitle_help: "Usa os provedores já configurados no OpenCode deste computador",
    },
];

pub fn cli_spec(id: &str) -> Option<&'static CliProviderSpec> {
    CLI_PROVIDERS.iter().find(|p| p.id == id)
}

/// Short CLI runtime subtitle shown under the provider title in the OpenBots-style picker.
pub fn cli_runtime_name(id: &str) -> &'static str {
    match id {
        "cli_claude" => "Claude Code CLI",
        "cli_chatgpt" => "Codex CLI",
        "cli_gemini" => "Antigravity CLI",
        "cli_opencode" => "OpenCode",
        _ => "CLI",
    }
}

/// Translate any CLI reasoning effort key into friendly Brazilian Portuguese.
pub fn effort_label_pt(effort: &str) -> &'static str {
    match effort.trim().to_lowercase().as_str() {
        "" => "Padrão",
        "none" | "off" => "Desligado",
        "minimal" => "Mínimo",
        "low" => "Baixo",
        "medium" => "Médio",
        "high" => "Alto",
        "xhigh" => "Muito alto",
        "max" => "Máximo",
        "ultra" => "Ultra",
        _ => "Padrão",
    }
}

/// Fallback provider-level effort choices when a model doesn't declare explicit effort metadata.
pub fn effort_options(provider_id: &str) -> &'static [(&'static str, &'static str)] {
    match provider_id {
        "cli_claude" => &[
            ("", "Padrão"),
            ("low", "Baixo"),
            ("medium", "Médio"),
            ("high", "Alto"),
            ("xhigh", "Muito alto"),
            ("max", "Máximo"),
        ],
        "cli_chatgpt" => &[
            ("", "Padrão"),
            ("low", "Baixo"),
            ("medium", "Médio"),
            ("high", "Alto"),
            ("xhigh", "Muito alto"),
            ("max", "Máximo"),
        ],
        "cli_gemini" => &[
            ("", "Padrão"),
            ("low", "Baixo"),
            ("medium", "Médio"),
            ("high", "Alto"),
            ("xhigh", "Muito alto"),
            ("max", "Máximo"),
        ],
        "cli_opencode" => &[
            ("", "Padrão"),
            ("minimal", "Mínimo"),
            ("low", "Baixo"),
            ("medium", "Médio"),
            ("high", "Alto"),
            ("max", "Máximo"),
        ],
        _ => &[("", "Padrão")],
    }
}

pub fn effort_label(_provider_id: &str, effort: &str) -> &'static str {
    effort_label_pt(effort)
}

/// Real effort choices tailored to the specific selected model (falling back to provider defaults).
/// Returns an empty list only when the model explicitly reports `supports_effort = false`.
pub fn model_effort_options(provider_id: &str, model: Option<&CliModelOption>) -> Vec<(String, String)> {
    if let Some(m) = model {
        if !m.supports_effort {
            return vec![];
        }
        if !m.supported_efforts.is_empty() {
            let mut out = vec![(String::new(), "Padrão".to_string())];
            for eff in &m.supported_efforts {
                out.push((eff.clone(), effort_label_pt(eff).to_string()));
            }
            return out;
        }
    }
    effort_options(provider_id)
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

/// A real selectable model entry returned live by a CLI provider.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CliModelOption {
    /// Stored model ID passed to the CLI (e.g. "opus", "gpt-6-luna", "gemini-4-neon", "opencode/beam-free").
    pub id: String,
    /// Real display name returned by the CLI (e.g. "Opus 5.5", "GPT-6-Luna", "Gemini 4 Neon").
    pub label: String,
    /// Shown inside the collapsible "Modelos anteriores" group when true.
    pub legacy: bool,
    /// Whether this model supports reasoning effort selection.
    pub supports_effort: bool,
    /// Exact effort levels supported by this model (in display order).
    pub supported_efforts: Vec<String>,
    /// Optional effort -> concrete CLI model ID mapping (used by Antigravity & OpenCode).
    pub effort_variants: Vec<(String, String)>,
}

/// Parse real live models from Claude Code CLI's `initialize` control_response NDJSON.
pub fn parse_claude_init_models(raw: &str) -> Vec<CliModelOption> {
    let mut models_arr: Option<Vec<Value>> = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') || !trimmed.contains("\"control_response\"") {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
            if let Some(arr) = v["response"]["response"]["models"].as_array() {
                models_arr = Some(arr.clone());
                break;
            }
        }
    }
    let Some(arr) = models_arr else { return vec![] };

    // Collect resolvedModel of explicit non-"default" entries so we don't duplicate "Default" + "Opus 5.5"
    let explicit_resolved: std::collections::HashSet<String> = arr
        .iter()
        .filter(|m| m["value"].as_str() != Some("default"))
        .filter_map(|m| m["resolvedModel"].as_str().map(|s| s.to_string()))
        .collect();

    let mut primary = Vec::new();
    let mut legacy_list = Vec::new();
    for m in arr {
        let Some(val) = m["value"].as_str().filter(|s| !s.is_empty()) else { continue };
        let resolved = m["resolvedModel"].as_str().unwrap_or("");
        if val == "default" && !resolved.is_empty() && explicit_resolved.contains(resolved) {
            continue;
        }
        let label = m["displayName"].as_str().unwrap_or(val).trim().to_string();
        let legacy = m["overflow"].as_bool() == Some(true);
        let supported_efforts: Vec<String> = m["supportedEffortLevels"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        let supports_effort = m["supportsEffort"].as_bool().unwrap_or(!supported_efforts.is_empty());
        let opt = CliModelOption {
            id: val.to_string(),
            label,
            legacy,
            supports_effort,
            supported_efforts,
            effort_variants: vec![],
        };
        if legacy {
            legacy_list.push(opt);
        } else {
            primary.push(opt);
        }
    }
    primary.extend(legacy_list);
    primary
}

/// Parse real live models from Codex CLI's `~/.codex/models_cache.json` (or `model/list` JSON-RPC response).
pub fn parse_codex_models_cache(raw: &str) -> Vec<CliModelOption> {
    let Ok(v) = serde_json::from_str::<Value>(raw) else { return vec![] };
    let arr = v["models"]
        .as_array()
        .or_else(|| v["result"]["data"].as_array())
        .or_else(|| v["data"].as_array());
    let Some(arr) = arr else { return vec![] };

    let mut primary = Vec::new();
    let mut legacy_list = Vec::new();
    for m in arr {
        let Some(slug) = m["slug"]
            .as_str()
            .or_else(|| m["id"].as_str())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        // Skip Codex's internal PR auto-review helper model
        if slug.contains("auto-review") {
            continue;
        }
        let label = m["display_name"]
            .as_str()
            .or_else(|| m["displayName"].as_str())
            .unwrap_or(slug)
            .trim()
            .to_string();
        let label = if slug == "gpt-6.3-astra" { "Astra 6.3".to_owned() } else { label };
        let visibility = m["visibility"].as_str().unwrap_or("list");
        let legacy = visibility != "list";
        let supported_efforts: Vec<String> = m["supported_reasoning_levels"]
            .as_array()
            .or_else(|| m["supportedReasoningEfforts"].as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|lvl| {
                        lvl["effort"]
                            .as_str()
                            .or_else(|| lvl["reasoningEffort"].as_str())
                            .or_else(|| lvl.as_str())
                            .map(|s| s.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default();
        let supports_effort = !supported_efforts.is_empty();
        let opt = CliModelOption {
            id: slug.to_string(),
            label,
            legacy,
            supports_effort,
            supported_efforts,
            effort_variants: vec![],
        };
        if legacy {
            legacy_list.push(opt);
        } else {
            primary.push(opt);
        }
    }
    primary.extend(legacy_list);
    primary
}

fn fetch_claude_live_models() -> Vec<CliModelOption> {
    let init_req = "{\"type\":\"control_request\",\"request_id\":\"req_init\",\"request\":{\"subtype\":\"initialize\"}}\n";
    let args: Vec<String> = vec![
        "-p".into(),
        "--input-format".into(),
        "stream-json".into(),
        "--output-format".into(),
        "stream-json".into(),
        "--verbose".into(),
        "--no-session-persistence".into(),
    ];
    if let Ok((_, stdout, _)) = run_with_stdin("claude", &args, init_req) {
        return parse_claude_init_models(&stdout);
    }
    vec![]
}

fn fetch_codex_live_models() -> Vec<CliModelOption> {
    // 1) Instant read from Codex CLI's official live models cache (~1 ms)
    if let Some(home) = dirs::home_dir() {
        let cache = home.join(".codex").join("models_cache.json");
        if let Ok(raw) = std::fs::read_to_string(&cache) {
            let parsed = parse_codex_models_cache(&raw);
            if !parsed.is_empty() {
                return parsed;
            }
        }
    }
    // 2) Fallback: ask `codex app-server` over stdio JSON-RPC (`initialize` + `model/list`)
    let rpc = concat!(
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"clientInfo\":{\"name\":\"packpilot\",\"version\":\"0.1\"}}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"model/list\",\"params\":{\"includeHidden\":true}}\n"
    );
    let args: Vec<String> = vec!["app-server".into()];
    if let Ok((_, stdout, _)) = run_with_stdin("codex", &args, rpc) {
        for line in stdout.lines() {
            if line.contains("\"id\":2") || line.contains("\"data\"") {
                let parsed = parse_codex_models_cache(line);
                if !parsed.is_empty() {
                    return parsed;
                }
            }
        }
    }
    vec![]
}

/// Group `agy models` TSV output into clean base models with real effort variants (like OpenBots).
pub fn parse_agy_models(raw: &str) -> Vec<CliModelOption> {
    let mut order: Vec<String> = Vec::new();
    let mut map: std::collections::HashMap<String, CliModelOption> = std::collections::HashMap::new();
    let effort_suffixes = [
        ("-xhigh", "xhigh", " (XHigh)"),
        ("-high", "high", " (High)"),
        ("-medium", "medium", " (Medium)"),
        ("-low", "low", " (Low)"),
        ("-max", "max", " (Max)"),
    ];

    for line in raw.lines() {
        let mut parts = line.split('\t');
        let Some(raw_id) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else { continue };
        let Some(raw_name) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else { continue };

        let mut base_id = raw_id.to_string();
        let mut base_label = raw_name.to_string();
        let mut effort_key: Option<&str> = None;

        for (id_suf, eff, lbl_suf) in effort_suffixes {
            if let Some(stripped) = raw_id.strip_suffix(id_suf) {
                base_id = stripped.to_string();
                if let Some(stripped_lbl) = base_label.strip_suffix(lbl_suf) {
                    base_label = stripped_lbl.trim().to_string();
                }
                effort_key = Some(eff);
                break;
            }
        }

        let low_id = base_id.to_lowercase();
        let legacy = (low_id.contains("carbon") && !low_id.contains("orchestrator"))
            || low_id.contains("hydrogen")
            || low_id.contains("2.5")
            || low_id.contains("2.0");

        if !map.contains_key(&base_id) {
            order.push(base_id.clone());
            map.insert(
                base_id.clone(),
                CliModelOption {
                    id: base_id.clone(),
                    label: base_label,
                    legacy,
                    supports_effort: true,
                    supported_efforts: vec![],
                    effort_variants: vec![],
                },
            );
        }
        if let (Some(eff), Some(entry)) = (effort_key, map.get_mut(&base_id)) {
            if !entry.effort_variants.iter().any(|(k, _)| k == eff) {
                entry.effort_variants.push((eff.to_string(), raw_id.to_string()));
            }
        }
    }

    let eff_order = ["low", "medium", "high", "xhigh", "max"];
    let mut primary = Vec::new();
    let mut legacy_list = Vec::new();
    for id in order {
        if let Some(mut opt) = map.remove(&id) {
            if !opt.effort_variants.is_empty() {
                opt.supported_efforts = eff_order
                    .iter()
                    .filter(|e| opt.effort_variants.iter().any(|(k, _)| k == *e))
                    .map(|e| (*e).to_string())
                    .collect();
            } else {
                // Models without explicit suffix variants (e.g. Orchestrator) still accept `agy --effort`
                opt.supported_efforts = eff_order.iter().map(|e| (*e).to_string()).collect();
            }
            if opt.legacy {
                legacy_list.push(opt);
            } else {
                primary.push(opt);
            }
        }
    }
    primary.extend(legacy_list);
    primary
}

/// Parse `opencode models` output (`provider/model` per line), grouping effort-suffixed variants cleanly.
pub fn parse_opencode_models(raw: &str) -> Vec<CliModelOption> {
    let mut order: Vec<String> = Vec::new();
    let mut map: std::collections::HashMap<String, CliModelOption> = std::collections::HashMap::new();
    let mut raw_ids: Vec<String> = Vec::new();
    for line in raw.lines() {
        let id = line.trim();
        if id.is_empty() || !id.contains('/') || id.contains(' ') {
            continue;
        }
        raw_ids.push(id.to_string());
    }
    let id_set: std::collections::HashSet<&str> = raw_ids.iter().map(String::as_str).collect();
    let suffixes = [("-minimal", "minimal"), ("-low", "low"), ("-medium", "medium"), ("-high", "high"), ("-xhigh", "xhigh"), ("-max", "max")];

    for id in &raw_ids {
        let mut base = id.as_str();
        let mut eff_found: Option<&str> = None;
        for (suf, eff) in suffixes {
            if let Some(stripped) = id.strip_suffix(suf) {
                if id_set.contains(stripped) {
                    base = stripped;
                    eff_found = Some(eff);
                    break;
                }
            }
        }
        if !map.contains_key(base) {
            order.push(base.to_string());
            let short = base.rsplit('/').next().unwrap_or(base);
            let provider_prefix = base.split('/').next().unwrap_or("");
            let label = if provider_prefix == "opencode" {
                short.to_string()
            } else {
                format!("{short} ({provider_prefix})")
            };
            map.insert(
                base.to_string(),
                CliModelOption {
                    id: base.to_string(),
                    label,
                    legacy: false,
                    supports_effort: true,
                    supported_efforts: vec![],
                    effort_variants: vec![],
                },
            );
        }
        if let (Some(eff), Some(entry)) = (eff_found, map.get_mut(base)) {
            if !entry.effort_variants.iter().any(|(k, _)| k == eff) {
                entry.effort_variants.push((eff.to_string(), id.clone()));
            }
        }
    }

    let eff_order = ["minimal", "low", "medium", "high", "xhigh", "max"];
    let mut out = Vec::with_capacity(order.len());
    for base in order {
        if let Some(mut opt) = map.remove(&base) {
            if !opt.effort_variants.is_empty() {
                opt.supported_efforts = eff_order
                    .iter()
                    .filter(|e| opt.effort_variants.iter().any(|(k, _)| k == *e))
                    .map(|e| (*e).to_string())
                    .collect();
            }
            out.push(opt);
        }
    }
    out
}

/// Fetches real live model lists from ALL 4 CLIs in parallel background threads.
pub fn fetch_live_models_stream() -> std::sync::mpsc::Receiver<(String, Vec<CliModelOption>)> {
    let (tx, rx) = std::sync::mpsc::channel();
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let parsed = fetch_codex_live_models();
            if !parsed.is_empty() {
                let _ = tx.send(("cli_chatgpt".into(), parsed));
            }
        });
    }
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let parsed = fetch_claude_live_models();
            if !parsed.is_empty() {
                let _ = tx.send(("cli_claude".into(), parsed));
            }
        });
    }
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let bin = resolve_agy_bin();
            if let Some((true, raw)) = run_direct(&bin, &["models"]) {
                let parsed = parse_agy_models(&raw);
                if !parsed.is_empty() {
                    let _ = tx.send(("cli_gemini".into(), parsed));
                }
            }
        });
    }
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            if let Some((true, raw)) = run_short("opencode", &["models"]) {
                let parsed = parse_opencode_models(&raw);
                if !parsed.is_empty() {
                    let _ = tx.send(("cli_opencode".into(), parsed));
                }
            }
        });
    }
    rx
}

/// Resolve a grouped base model ID (e.g. `gemini-4-neon`) + effort (`xhigh`) into the concrete CLI model ID.
pub fn resolve_agy_model_for_effort(model: &str, effort: &str) -> String {
    let m = model.trim();
    if m.is_empty() {
        return String::new();
    }
    for suf in ["-low", "-medium", "-high", "-xhigh", "-max"] {
        if m.ends_with(suf) {
            return m.to_string();
        }
    }
    if m.contains("orchestrator") {
        return m.to_string();
    }
    let eff = match effort.trim() {
        "low" => "low",
        "medium" => "medium",
        "xhigh" | "max" => {
            if m.contains("neon") || m.contains("hydrogen") {
                "xhigh"
            } else {
                "high"
            }
        }
        _ => "high",
    };
    if m.starts_with("gemini-4-") || m.starts_with("claude-opus-5-5") || m.starts_with("claude-sonnet-5-5") {
        format!("{m}-{eff}")
    } else {
        m.to_string()
    }
}

/// `agy` refuses `--effort` when the model id already carries an effort suffix
/// (e.g. `--model gemini-4-neon-xhigh --effort max` → "conflicts with --effort"),
/// so the flag is only sent for ids without a suffix (orchestrators, unknown ids).
pub fn agy_effort_flag(resolved_model: &str, effort: &str) -> Option<String> {
    let e = effort.trim();
    if e.is_empty() {
        return None;
    }
    let m = resolved_model.trim();
    if ["-low", "-medium", "-high", "-xhigh", "-max"].iter().any(|suf| m.ends_with(suf)) {
        return None;
    }
    Some(e.to_string())
}

#[derive(Clone, Debug, Default)]
pub struct CliStatus {
    pub id: String,
    pub installed: bool,
    pub version: String,
    pub logged_in: bool,
    /// Connected email or friendly status subtitle (like OpenBots' provider rows).
    pub account: String,
}

fn hidden_cmd(bin: &str, args: &[&str]) -> Command {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd");
        c.arg("/C").arg(bin);
        for a in args {
            c.arg(a);
        }
        c.creation_flags(0x0800_0000);
        c
    }
    #[cfg(not(target_os = "windows"))]
    {
        let mut c = Command::new(bin);
        for a in args {
            c.arg(a);
        }
        #[cfg(target_os = "macos")]
        {
            c.env("PATH", macos_augmented_path());
        }
        c
    }
}

#[cfg(target_os = "macos")]
fn macos_augmented_path() -> String {
    let cur = std::env::var("PATH").unwrap_or_default();
    let home = std::env::var("HOME").unwrap_or_default();
    let mut parts: Vec<String> = Vec::new();
    if !home.is_empty() {
        for rel in [".local/bin", ".agy/bin", ".npm-global/bin", ".cargo/bin"] {
            parts.push(format!("{home}/{rel}"));
        }
    }
    for sys in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"] {
        parts.push(sys.to_string());
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    parts.join(":")
}

fn run_short(bin: &str, args: &[&str]) -> Option<(bool, String)> {
    let out = hidden_cmd(bin, args).output().ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let text = if !stdout.is_empty() { stdout } else { stderr };
    Some((out.status.success(), text))
}

fn clean_version(raw: &str) -> String {
    let first = raw.lines().next().unwrap_or("").trim();
    // Extract e.g. "2.1.336", "0.146.1", "1.18.14"
    for tok in first.split_whitespace() {
        let t = tok.trim_start_matches('v');
        if t.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) && t.contains('.') {
            return format!("v{t}");
        }
    }
    first.chars().take(40).collect()
}

fn resolve_agy_bin() -> String {
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let candidate = PathBuf::from(local).join("agy").join("bin").join("agy.exe");
            if candidate.is_file() {
                return candidate.to_string_lossy().to_string();
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            for rel in [".local/bin/agy", ".agy/bin/agy"] {
                let candidate = PathBuf::from(&home).join(rel);
                if candidate.is_file() {
                    return candidate.to_string_lossy().to_string();
                }
            }
        }
        for p in ["/opt/homebrew/bin/agy", "/usr/local/bin/agy"] {
            if PathBuf::from(p).is_file() {
                return p.to_string();
            }
        }
    }
    "agy".to_string()
}

/// Run a native executable directly without spawning `cmd /C` (avoids 8 KB shell arg limits & escaping).
fn direct_cmd(bin: &str, args: &[&str]) -> Command {
    let mut c = Command::new(bin);
    for a in args {
        c.arg(a);
    }
    #[cfg(target_os = "macos")]
    {
        c.env("PATH", macos_augmented_path());
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

fn run_direct(bin: &str, args: &[&str]) -> Option<(bool, String)> {
    let out = direct_cmd(bin, args).output().ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let text = if !stdout.is_empty() { stdout } else { stderr };
    Some((out.status.success(), text))
}

/// Parse `agy usage` TSV output into a short friendly Portuguese status subtitle.
fn parse_agy_usage(ok: bool, raw: &str) -> (bool, String) {
    if !ok {
        return (false, "Clique em Conectar para entrar no Antigravity CLI".into());
    }
    let mut five_h: Option<String> = None;
    let mut weekly: Option<String> = None;
    for line in raw.lines() {
        let cols: Vec<&str> = line.split('\t').map(str::trim).collect();
        if cols.len() >= 3 && cols[0].to_lowercase().contains("gemini") {
            let kind = cols[1].to_lowercase();
            if kind.contains("five hour") || kind.contains("5h") {
                five_h = Some(cols[2].to_string());
            } else if kind.contains("weekly") {
                weekly = Some(cols[2].to_string());
            }
        }
    }
    match (five_h, weekly) {
        (Some(f), Some(w)) => (true, format!("Conectado via Antigravity · cota Gemini {f} (5h) · {w} (semana)")),
        (Some(f), None) => (true, format!("Conectado via Antigravity · cota Gemini {f} (5h)")),
        (None, Some(w)) => (true, format!("Conectado via Antigravity · cota Gemini {w} (semana)")),
        (None, None) => (true, "Conectado via Antigravity CLI (agy)".into()),
    }
}

/// Read only the email claim (if any) from Codex's ChatGPT login without touching tokens,
/// or rely on `codex login status`.
fn codex_account_label(status_text: &str) -> (bool, String) {
    let low = status_text.to_lowercase();
    let logged = low.contains("logged in") && !low.contains("not logged in");
    if !logged {
        return (false, "Clique em Conectar para entrar com o ChatGPT".into());
    }
    // Check if ~/.codex/auth.json has a standard OIDC id_token JWT with an email claim (read-only)
    if let Some(home) = dirs::home_dir() {
        if let Ok(t) = std::fs::read_to_string(home.join(".codex").join("auth.json")) {
            if let Ok(v) = serde_json::from_str::<Value>(&t) {
                if let Some(jwt) = v["tokens"]["id_token"].as_str() {
                    if let Some(email) = decode_jwt_email(jwt) {
                        return (true, email);
                    }
                }
            }
        }
    }
    (true, "Conectado com sua conta ChatGPT".into())
}

fn decode_jwt_email(jwt: &str) -> Option<String> {
    let payload_b64 = jwt.split('.').nth(1)?;
    let bytes = base64_url_decode(payload_b64)?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    v["email"].as_str().filter(|s| s.contains('@')).map(|s| s.to_string())
}

fn base64_url_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}

pub fn probe_provider(spec: &CliProviderSpec) -> CliStatus {
    // Run version check and login check concurrently so startup stays snappy.
    let auth_handle = match spec.id {
        "cli_claude" => Some(std::thread::spawn(|| run_short("claude", &["auth", "status"]))),
        "cli_chatgpt" => Some(std::thread::spawn(|| run_short("codex", &["login", "status"]))),
        "cli_gemini" => Some(std::thread::spawn(|| {
            let bin = resolve_agy_bin();
            run_direct(&bin, &["usage"])
        })),
        _ => None,
    };
    let ver_res = if spec.id == "cli_gemini" {
        let bin = resolve_agy_bin();
        run_direct(&bin, &["--version"])
    } else {
        run_short(spec.binary, &["--version"])
    };
    let Some((ok, ver_raw)) = ver_res else {
        return CliStatus {
            id: spec.id.into(),
            installed: false,
            version: String::new(),
            logged_in: false,
            account: "Não instalado — clique para instalar".into(),
        };
    };
    if !ok {
        return CliStatus {
            id: spec.id.into(),
            installed: false,
            version: String::new(),
            logged_in: false,
            account: "Não instalado — clique para instalar".into(),
        };
    }
    let version = clean_version(&ver_raw);
    match spec.id {
        "cli_claude" => {
            let auth_res = auth_handle.and_then(|h| h.join().ok()).flatten();
            if let Some((_, raw)) = auth_res {
                if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                    let logged = v["loggedIn"].as_bool() == Some(true);
                    let email = v["email"].as_str().unwrap_or("").trim().to_string();
                    let label = if logged {
                        if !email.is_empty() { email } else { "Conectado via Claude".into() }
                    } else {
                        "Clique em Conectar para entrar na sua conta Claude".into()
                    };
                    return CliStatus { id: spec.id.into(), installed: true, version, logged_in: logged, account: label };
                }
            }
            CliStatus { id: spec.id.into(), installed: true, version, logged_in: true, account: "Disponível neste computador".into() }
        }
        "cli_chatgpt" => {
            let auth_res = auth_handle.and_then(|h| h.join().ok()).flatten();
            let status_txt = auth_res.map(|(_, t)| t).unwrap_or_default();
            let (logged, label) = codex_account_label(&status_txt);
            CliStatus { id: spec.id.into(), installed: true, version, logged_in: logged, account: label }
        }
        "cli_gemini" => {
            let auth_res = auth_handle.and_then(|h| h.join().ok()).flatten();
            let (logged, label) = match auth_res {
                Some((uok, txt)) => parse_agy_usage(uok, &txt),
                None => (true, "Disponível neste computador (agy)".into()),
            };
            CliStatus { id: spec.id.into(), installed: true, version, logged_in: logged, account: label }
        }
        "cli_opencode" => CliStatus {
            id: spec.id.into(),
            installed: true,
            version,
            logged_in: true,
            account: "Disponível neste computador".into(),
        },
        _ => CliStatus { id: spec.id.into(), installed: true, version, logged_in: true, account: "Disponível".into() },
    }
}

/// Probes all CLI providers in parallel and streams each result as soon as it completes.
pub fn probe_stream() -> std::sync::mpsc::Receiver<CliStatus> {
    let (tx, rx) = std::sync::mpsc::channel();
    for spec in CLI_PROVIDERS {
        let tx = tx.clone();
        std::thread::spawn(move || {
            if spec.id == "cli_gemini" {
                // Fast local version check (~140 ms) so Antigravity appears ready immediately,
                // followed by the live `agy usage` quota/login status once the network responds.
                let bin = resolve_agy_bin();
                let Some((ok, ver_raw)) = run_direct(&bin, &["--version"]) else {
                    let _ = tx.send(CliStatus {
                        id: spec.id.into(),
                        installed: false,
                        version: String::new(),
                        logged_in: false,
                        account: "Não instalado — clique para instalar".into(),
                    });
                    return;
                };
                if !ok {
                    let _ = tx.send(CliStatus {
                        id: spec.id.into(),
                        installed: false,
                        version: String::new(),
                        logged_in: false,
                        account: "Não instalado — clique para instalar".into(),
                    });
                    return;
                }
                let version = clean_version(&ver_raw);
                let _ = tx.send(CliStatus {
                    id: spec.id.into(),
                    installed: true,
                    version: version.clone(),
                    logged_in: true,
                    account: "Conectado via Antigravity CLI (agy)".into(),
                });
                if let Some((uok, txt)) = run_direct(&bin, &["usage"]) {
                    let (logged, label) = parse_agy_usage(uok, &txt);
                    let _ = tx.send(CliStatus {
                        id: spec.id.into(),
                        installed: true,
                        version,
                        logged_in: logged,
                        account: label,
                    });
                }
                return;
            }
            let _ = tx.send(probe_provider(spec));
        });
    }
    rx
}

/// Open a visible terminal so the person can sign in via browser with their subscription/account.
pub fn launch_login(id: &str) -> Result<(), String> {
    let spec = cli_spec(id).ok_or("Provedor CLI desconhecido.")?;
    #[cfg(target_os = "windows")]
    {
        let title = format!("Conectar {}", spec.label);
        Command::new("cmd")
            .args(["/C", "start", &title, "cmd", "/K", spec.login_cmd])
            .spawn()
            .map_err(|e| format!("Não consegui abrir a janela de login: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let script = format!("tell application \"Terminal\" to do script \"{}\"", spec.login_cmd);
        Command::new("osascript").args(["-e", &script]).spawn().map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("x-terminal-emulator")
            .args(["-e", "sh", "-c", &format!("{}; read -p 'Pressione Enter para fechar'", spec.login_cmd)])
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// Install or update a CLI provider (`agy update` for Antigravity, or `npm install -g <pkg>@latest`).
pub fn install_or_update(id: &str) -> Result<String, String> {
    let spec = cli_spec(id).ok_or("Provedor CLI desconhecido.")?;
    if id == "cli_gemini" {
        let bin = resolve_agy_bin();
        if run_direct(&bin, &["--version"]).is_none() {
            return Err("O Antigravity CLI (agy) não foi encontrado neste computador. Instale-o em antigravity.google e clique em Reiniciar.".into());
        }
        let out = direct_cmd(&bin, &["update"])
            .output()
            .map_err(|e| format!("Erro ao atualizar Antigravity CLI: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let stdout = String::from_utf8_lossy(&out.stdout);
            let msg = if !err.trim().is_empty() { err } else { stdout };
            return Err(format!("Não consegui atualizar o Antigravity CLI: {}", msg.chars().take(300).collect::<String>()));
        }
        let st = probe_provider(spec);
        return Ok(format!("Antigravity CLI atualizado ({}).", if st.version.is_empty() { "pronto" } else { &st.version }));
    }
    if run_short("npm", &["--version"]).is_none() {
        return Err("Node.js / npm não foi encontrado neste computador. Instale o Node.js em nodejs.org e tente de novo.".into());
    }
    let pkg = format!("{}@latest", spec.npm_pkg);
    let out = hidden_cmd("npm", &["install", "-g", &pkg])
        .output()
        .map_err(|e| format!("Erro ao rodar npm: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("Não consegui instalar/atualizar {}: {}", spec.label, err.chars().take(300).collect::<String>()));
    }
    let st = probe_provider(spec);
    Ok(format!("{} atualizado ({}).", spec.label, if st.version.is_empty() { "pronto" } else { &st.version }))
}

// ---------- Non-interactive CLI chat + tool-calling protocol ----------

fn collect_recent_images(msgs: &[Msg]) -> Vec<crate::storage::ImageAttachment> {
    let mut out = Vec::new();
    for m in msgs.iter().rev() {
        if let Msg::UserWithImages { images, .. } = m {
            for img in images.iter().rev() {
                if std::path::Path::new(&img.path).is_file() {
                    out.push(img.clone());
                    if out.len() >= 4 {
                        break;
                    }
                }
            }
            if !out.is_empty() {
                break;
            }
        }
    }
    out.reverse();
    out
}

fn build_cli_prompt(system: &str, msgs: &[Msg], tools: &[ToolDef], cli_id: &str) -> String {
    let has_images = msgs.iter().any(|m| matches!(m, Msg::UserWithImages { images, .. } if !images.is_empty()));
    let mut p = String::new();
    p.push_str(system);
    p.push_str("\n\n");
    if !tools.is_empty() {
        p.push_str("# Tool calling protocol (CRITICAL)\n");
        p.push_str("You do NOT have shell or filesystem access directly — instead, Packpilot runs your tools for you.\n");
        if has_images && cli_id == "cli_gemini" {
            p.push_str("EXCEPTION FOR ATTACHED IMAGES: The user attached screenshot/image file(s) listed in <attached_image path=\"...\"/>. Use your built-in file viewer tool ONLY to open and visually inspect those image files so you can read the error message, crash screen, or launcher dialog shown in them; then respond normally with ```modbot_tool blocks or plain text.\n");
        }
        p.push_str("Whenever you need to call one or more tools, reply ONLY with fenced blocks named `modbot_tool` containing valid JSON:\n");
        p.push_str("```modbot_tool\n{\"name\": \"tool_name\", \"arguments\": {\"key\": \"value\"}}\n```\n");
        p.push_str("You may emit multiple ```modbot_tool blocks in one reply to batch calls (e.g. downloading several mods at once).\n");
        p.push_str("Do NOT write any text outside the ```modbot_tool blocks when calling tools.\n");
        p.push_str("When you are done calling tools and ready to talk to the user, answer in plain friendly text with NO ```modbot_tool blocks.\n");
        p.push_str("Your own built-in tools (Bash, Read, Write, Edit, WebSearch, WebFetch, file viewers…) are switched off on purpose. That is normal: EVERY tool listed under 'Available tools' below works — call it with a ```modbot_tool block. Never tell the user a tool is unavailable, refused or blocked, and never ask them to do by hand what a listed tool can do.\n");
        p.push_str("JSON rules: escape line breaks inside strings as \\n, use double quotes, no comments. Put long texts (quest descriptions) in normal JSON strings.\n");
        p.push_str("If a [TOOL RESULT] says success:false, read its error, fix the arguments and call again (at most twice), or use another tool — don't give up after the first error.\n\n");
        p.push_str("# Available tools\n");
        for t in tools {
            p.push_str(&format!("- `{}`: {} | schema: {}\n", t.name, t.description, t.schema));
        }
        p.push('\n');
    }
    p.push_str("# Conversation so far\n");
    for m in msgs {
        match m {
            Msg::User(text) => {
                p.push_str("\n[USER]\n");
                p.push_str(text);
                p.push('\n');
            }
            Msg::UserWithImages { text, images } => {
                p.push_str("\n[USER]\n");
                p.push_str(text);
                p.push('\n');
                for img in images {
                    p.push_str(&format!("<attached_image name=\"{}\" path=\"{}\" />\n", img.name, img.path));
                }
            }
            Msg::Assistant { text, tool_calls } => {
                p.push_str("\n[ASSISTANT]\n");
                if !text.trim().is_empty() {
                    p.push_str(text);
                    p.push('\n');
                }
                for tc in tool_calls {
                    p.push_str(&format!(
                        "```modbot_tool\n{}\n```\n",
                        json!({"name": tc.name, "arguments": tc.args})
                    ));
                }
            }
            Msg::ToolResult { name, content, .. } => {
                p.push_str(&format!("\n[TOOL RESULT: {name}]\n{content}\n"));
            }
        }
    }
    p.push_str("\n[ASSISTANT]\nRespond now (either ```modbot_tool blocks to act, or a plain friendly answer to the user).\n");
    p
}

/// Extract `modbot_tool` blocks from a CLI's text response into standard `Reply`.
pub fn parse_cli_reply(raw: &str) -> Reply {
    let mut reply = Reply::default();
    let mut rest = raw;
    let mut plain = String::new();
    let mut idx = 0usize;

    while let Some(start) = rest.find("```modbot_tool") {
        plain.push_str(&rest[..start]);
        let after_tag = &rest[start + "```modbot_tool".len()..];
        let body_start = after_tag.find('\n').map(|i| i + 1).unwrap_or(0);
        let body_rest = &after_tag[body_start..];
        let Some(end) = body_rest.find("```") else {
            // Unclosed block: try parsing the rest
            parse_tool_json(body_rest.trim(), &mut reply.tool_calls, &mut idx);
            rest = "";
            break;
        };
        let block = body_rest[..end].trim();
        parse_tool_json(block, &mut reply.tool_calls, &mut idx);
        rest = &body_rest[end + 3..];
    }
    plain.push_str(rest);
    // Some models fence the call as ```json (or ```tool_call) instead of ```modbot_tool: accept a
    // block that is clearly a call ({"name": ..., "arguments": {...}}).
    if reply.tool_calls.is_empty() {
        let mut kept = String::new();
        let mut r = plain.as_str();
        while let Some(start) = r.find("```") {
            let after = &r[start + 3..];
            let tag_end = after.find('\n').unwrap_or(after.len());
            let tag = after[..tag_end].trim().to_lowercase();
            let body = &after[(tag_end + 1).min(after.len())..];
            let Some(end) = body.find("```") else { break };
            let block = body[..end].trim();
            let is_call = matches!(tag.as_str(), "json" | "tool_call" | "tool" | "")
                && crate::health::lenient_json(block)
                    .map(|v| v["name"].is_string() && (v["arguments"].is_object() || v["args"].is_object()))
                    .unwrap_or(false);
            if is_call {
                kept.push_str(&r[..start]);
                parse_tool_json(block, &mut reply.tool_calls, &mut idx);
            } else {
                kept.push_str(&r[..start + 3 + tag_end + 1 + end + 3]);
            }
            r = &body[end + 3..];
        }
        if !reply.tool_calls.is_empty() {
            kept.push_str(r);
            plain = kept;
        }
    }
    // If tools were called, keep any brief non-empty prose clean (or clear whitespace)
    reply.text = strip_think_tags(plain.trim());
    reply
}

fn parse_tool_json(block: &str, out: &mut Vec<ToolCall>, idx: &mut usize) {
    let push_one = |v: &Value, out: &mut Vec<ToolCall>, idx: &mut usize| {
        if let Some(name) = v["name"].as_str().filter(|s| !s.is_empty()) {
            let args = v
                .get("arguments")
                .or_else(|| v.get("args"))
                .or_else(|| v.get("input"))
                .cloned()
                .unwrap_or_else(|| json!({}));
            *idx += 1;
            out.push(ToolCall {
                id: format!("cli_{}_{}", *idx, crate::storage::now_secs()),
                name: name.to_string(),
                args,
            });
        }
    };
    // Long quest texts often come with real line breaks inside strings or a trailing comma:
    // read them the forgiving way instead of throwing the whole call away.
    match crate::health::lenient_json(block) {
        Some(v @ Value::Object(_)) => push_one(&v, out, idx),
        Some(Value::Array(arr)) => {
            for item in arr {
                push_one(&item, out, idx);
            }
        }
        _ => {
            // Fallback: try line-by-line JSON objects
            let mut matched_any = false;
            for line in block.lines().map(str::trim).filter(|l| l.starts_with('{')) {
                if let Ok(v) = serde_json::from_str::<Value>(line) {
                    push_one(&v, out, idx);
                    matched_any = true;
                }
            }
            if !matched_any && !block.is_empty() {
                *idx += 1;
                out.push(ToolCall {
                    id: format!("cli_bad_{}", *idx),
                    name: "invalid".into(),
                    args: json!({"__invalid_json": block}),
                });
            }
        }
    }
}

fn strip_think_tags(text: &str) -> String {
    let mut s = text.to_string();
    while let (Some(a), Some(b)) = (s.find("<think>"), s.find("</think>")) {
        if b < a {
            break;
        }
        s.replace_range(a..b + "</think>".len(), "");
    }
    s.trim().to_string()
}

fn run_direct_with_stdin(bin: &str, args: &[String], stdin_text: &str) -> Result<(bool, String, String), String> {
    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let mut child = direct_cmd(bin, &arg_refs)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(stdin_text.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    ))
}

/// Extract the final assistant text (or friendly error) from `agy --output-format stream-json` NDJSON.
fn parse_agy_stream_json_output(ok: bool, stdout: &str, stderr: &str, label: &str) -> Result<String, String> {
    let mut deltas = String::new();
    let mut result_response: Option<String> = None;
    let mut result_error: Option<String> = None;
    let mut result_status: Option<String> = None;

    for line in stdout.lines().map(str::trim).filter(|l| l.starts_with('{')) {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        match v["event"].as_str() {
            Some("step_update") => {
                let su = &v["step_update"];
                if su["step_type"].as_str() == Some("agent_response") {
                    if let Some(d) = su["text_delta"].as_str() {
                        deltas.push_str(d);
                    }
                }
            }
            Some("result") => {
                let r = &v["result"];
                if let Some(st) = r["status"].as_str() {
                    result_status = Some(st.to_string());
                }
                if let Some(resp) = r["response"].as_str() {
                    if !resp.trim().is_empty() {
                        result_response = Some(resp.to_string());
                    }
                }
                if let Some(err) = r["error"].as_str() {
                    if !err.trim().is_empty() {
                        result_error = Some(err.to_string());
                    }
                }
            }
            _ => {}
        }
    }

    if let Some(resp) = result_response {
        return Ok(resp);
    }
    if !deltas.trim().is_empty() {
        return Ok(deltas);
    }
    if let Some(err) = result_error {
        return Err(friendly_cli_error(label, &err));
    }
    if result_status.as_deref() == Some("ERROR") || (!ok && stdout.trim().is_empty()) {
        let err = if !stderr.trim().is_empty() { stderr } else { stdout };
        return Err(friendly_cli_error(label, err));
    }
    Ok(stdout.to_string())
}

fn run_with_stdin(bin: &str, args: &[String], stdin_text: &str) -> Result<(bool, String, String), String> {
    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let mut child = hidden_cmd(bin, &arg_refs)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Não consegui executar o CLI \"{bin}\": {e}. Confira em Configurações se ele está instalado."))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(stdin_text.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| format!("Erro esperando o CLI \"{bin}\": {e}"))?;
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    ))
}

fn parse_claude_stream_json_output(ok: bool, stdout: &str, stderr: &str, label: &str) -> Result<String, String> {
    let mut result_text: Option<String> = None;
    let mut assistant_chunks = String::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(trimmed) else { continue };
        match v["type"].as_str() {
            Some("result") => {
                if let Some(r) = v["result"].as_str().filter(|s| !s.trim().is_empty()) {
                    result_text = Some(r.to_string());
                }
            }
            Some("assistant") => {
                if let Some(arr) = v["message"]["content"].as_array() {
                    for b in arr {
                        if b["type"].as_str() == Some("text") {
                            if let Some(t) = b["text"].as_str() {
                                assistant_chunks.push_str(t);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(t) = result_text {
        return Ok(t);
    }
    if !assistant_chunks.trim().is_empty() {
        return Ok(assistant_chunks);
    }
    if !ok {
        let err = if !stderr.trim().is_empty() { stderr } else { stdout };
        return Err(friendly_cli_error(label, err));
    }
    Ok(stdout.to_string())
}

/// Run one turn through the chosen CLI provider (`cli_chatgpt`, `cli_claude`, `cli_gemini`, `cli_opencode`).
pub fn chat_cli(cfg: &AiConfig, system: &str, msgs: &[Msg], tools: &[ToolDef]) -> Result<Reply, String> {
    let id = cfg.cli_id.as_str();
    let spec = cli_spec(id).ok_or_else(|| format!("Provedor CLI \"{id}\" não reconhecido."))?;
    let recent_images = collect_recent_images(msgs);
    let prompt = build_cli_prompt(system, msgs, tools, id);
    let model = cfg.model.trim();

    let raw_output = match id {
        "cli_claude" => {
            let mut args: Vec<String> = vec!["-p".into(), "--no-session-persistence".into(), "--tools".into(), "".into()];
            if !model.is_empty() {
                args.push("--model".into());
                args.push(model.into());
            }
            let effort = cfg.effort.trim();
            if !effort.is_empty() {
                args.push("--effort".into());
                args.push(effort.into());
            }
            if recent_images.is_empty() {
                args.push("--output-format".into());
                args.push("text".into());
                let (ok, stdout, stderr) = run_with_stdin("claude", &args, &prompt)?;
                if !ok && stdout.trim().is_empty() {
                    let err = if !stderr.trim().is_empty() { stderr } else { stdout };
                    return Err(friendly_cli_error(spec.label, &err));
                }
                stdout
            } else {
                args.push("--input-format".into());
                args.push("stream-json".into());
                args.push("--output-format".into());
                args.push("stream-json".into());
                args.push("--verbose".into());
                let mut content = vec![json!({"type": "text", "text": prompt})];
                for img in &recent_images {
                    if let Some((mime, b64)) = crate::storage::encode_image_for_ai(std::path::Path::new(&img.path)) {
                        content.push(json!({
                            "type": "image",
                            "source": {"type": "base64", "media_type": mime, "data": b64}
                        }));
                    }
                }
                let payload = format!(
                    "{}\n",
                    json!({"type": "user", "message": {"role": "user", "content": content}})
                );
                let (ok, stdout, stderr) = run_with_stdin("claude", &args, &payload)?;
                parse_claude_stream_json_output(ok, &stdout, &stderr, spec.label)?
            }
        }
        "cli_chatgpt" => {
            let tmp_out = std::env::temp_dir().join(format!(
                "modbot-codex-out-{}-{}.txt",
                std::process::id(),
                crate::storage::now_secs()
            ));
            let mut args: Vec<String> = vec![
                "exec".into(),
                "--skip-git-repo-check".into(),
                "--sandbox".into(),
                "read-only".into(),
                "-o".into(),
                tmp_out.to_string_lossy().to_string(),
            ];
            if !model.is_empty() {
                args.push("-m".into());
                args.push(model.into());
            }
            let effort = cfg.effort.trim();
            if !effort.is_empty() {
                args.push("-c".into());
                args.push(format!("model_reasoning_effort=\"{effort}\""));
            }
            for img in &recent_images {
                args.push("-i".into());
                args.push(img.path.clone());
            }
            args.push("-".into());
            let (ok, stdout, stderr) = run_with_stdin("codex", &args, &prompt)?;
            let file_text = std::fs::read_to_string(&tmp_out).ok();
            let _ = std::fs::remove_file(&tmp_out);
            match file_text {
                Some(t) if !t.trim().is_empty() => t,
                _ if ok && !stdout.trim().is_empty() => stdout,
                _ => {
                    let err = if !stderr.trim().is_empty() { stderr } else { stdout };
                    return Err(friendly_cli_error(spec.label, &err));
                }
            }
        }
        "cli_gemini" => {
            // Antigravity CLI (`agy`): pipe the prompt over stdin via `stream-json` NDJSON so
            // arbitrarily large prompts never hit Windows's 32 KB command-line limit (os error 206).
            let bin = resolve_agy_bin();
            let mut args: Vec<String> = vec![
                "--input-format".into(),
                "stream-json".into(),
                "--output-format".into(),
                "stream-json".into(),
                "--disable-slash-commands".into(),
            ];
            let effort = cfg.effort.trim();
            let resolved_model = resolve_agy_model_for_effort(model, effort);
            let effort_flag = agy_effort_flag(&resolved_model, effort);
            if !resolved_model.is_empty() {
                args.push("--model".into());
                args.push(resolved_model);
            }
            if let Some(e) = effort_flag {
                args.push("--effort".into());
                args.push(e);
            }
            let payload = format!(
                "{}\n",
                json!({
                    "event": "user",
                    "message": {
                        "role": "user",
                        "content": prompt
                    }
                })
            );
            let (ok, stdout, stderr) = run_direct_with_stdin(&bin, &args, &payload)
                .map_err(|e| format!("Não consegui executar o Antigravity CLI (agy): {e}. Confira em Configurações se ele está instalado."))?;
            parse_agy_stream_json_output(ok, &stdout, &stderr, spec.label)?
        }
        "cli_opencode" => {
            let mut args: Vec<String> = vec!["run".into(), "--pure".into()];
            if !model.is_empty() {
                args.push("-m".into());
                args.push(model.into());
            }
            let effort = cfg.effort.trim();
            if !effort.is_empty() {
                args.push("--variant".into());
                args.push(effort.into());
            }
            // Write prompt to a temp file attached via -f so we never hit Windows arg length limits
            let tmp_in = PathBuf::from(std::env::temp_dir()).join(format!(
                "modbot-opencode-in-{}-{}.txt",
                std::process::id(),
                crate::storage::now_secs()
            ));
            let _ = std::fs::write(&tmp_in, prompt.as_bytes());
            args.push("-f".into());
            args.push(tmp_in.to_string_lossy().to_string());
            for img in &recent_images {
                args.push("-f".into());
                args.push(img.path.clone());
            }
            args.push("Siga exatamente as instruções e a conversa do arquivo anexado.".into());
            let (ok, stdout, stderr) = run_with_stdin("opencode", &args, "")?;
            let _ = std::fs::remove_file(&tmp_in);
            if !ok && stdout.trim().is_empty() {
                let err = if !stderr.trim().is_empty() { stderr } else { stdout };
                return Err(friendly_cli_error(spec.label, &err));
            }
            stdout
        }
        _ => return Err("Provedor CLI não suportado.".into()),
    };

    Ok(parse_cli_reply(&raw_output))
}

fn friendly_cli_error(label: &str, raw: &str) -> String {
    let low = raw.to_lowercase();
    let detail: String = raw.trim().chars().take(360).collect();
    if low.contains("not logged in") || low.contains("login") || low.contains("unauthenticated") || low.contains("auth") {
        return format!("Você ainda não está conectado no {label}. Vá em Configurações e clique em \"Conectar\". ({detail})");
    }
    if low.contains("not recognized") || low.contains("not found") || low.contains("enoent") {
        return format!("O CLI do {label} não está instalado. Vá em Configurações e clique em \"Instalar CLI\".");
    }
    if low.contains("limit") || low.contains("quota") || low.contains("429") {
        return format!("Sua conta no {label} atingiu o limite temporário de uso. Troque rapidamente para outro provedor na barrinha do chat ou tente mais tarde. ({detail})");
    }
    format!("O {label} respondeu com erro: {detail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_single_and_batched_modbot_tool_blocks() {
        let raw = r#"
```modbot_tool
{"name": "search_modrinth", "arguments": {"query": "waystones", "mcVersion": "1.21.1", "loader": "fabric"}}
```
```modbot_tool
{"name": "list_installed_mods", "arguments": {"modsDir": "C:/mc/mods"}}
```
"#;
        let rep = parse_cli_reply(raw);
        assert!(rep.text.is_empty());
        assert_eq!(rep.tool_calls.len(), 2);
        assert_eq!(rep.tool_calls[0].name, "search_modrinth");
        assert_eq!(rep.tool_calls[0].args["query"], json!("waystones"));
        assert_eq!(rep.tool_calls[1].name, "list_installed_mods");
    }

    #[test]
    fn forgives_line_breaks_in_tool_json_and_json_fences() {
        // A quest description with a real line break and a trailing comma used to be thrown away.
        let raw = "```modbot_tool\n{\"name\": \"edit_quest\", \"arguments\": {\"game_dir\": \"C:/mc\", \"chapter\": \"Start\", \"description\": [\"Linha um\nLinha dois\"],}}\n```";
        let rep = parse_cli_reply(raw);
        assert_eq!(rep.tool_calls.len(), 1);
        assert_eq!(rep.tool_calls[0].name, "edit_quest");
        assert_eq!(rep.tool_calls[0].args["description"][0], json!("Linha um\nLinha dois"));
        // Some models fence the call as ```json.
        let raw = "Vou ler o livro.\n```json\n{\"name\": \"read_quest_book\", \"arguments\": {\"game_dir\": \"C:/mc\"}}\n```";
        let rep = parse_cli_reply(raw);
        assert_eq!(rep.tool_calls.len(), 1);
        assert_eq!(rep.tool_calls[0].name, "read_quest_book");
        assert_eq!(rep.text, "Vou ler o livro.");
        // A JSON example that isn't a call stays as text.
        let raw = "Exemplo:\n```json\n{\"id\": \"betterend\"}\n```";
        let rep = parse_cli_reply(raw);
        assert!(rep.tool_calls.is_empty());
        assert!(rep.text.contains("betterend"));
    }

    #[test]
    fn parses_plain_reply_and_strips_think_tags() {
        let raw = "<think>checking</think>\nPronto! Instalei o Waystones para o Minecraft 1.21.1.";
        let rep = parse_cli_reply(raw);
        assert!(rep.tool_calls.is_empty());
        assert_eq!(rep.text, "Pronto! Instalei o Waystones para o Minecraft 1.21.1.");
    }

    #[test]
    fn decodes_jwt_email_claim() {
        // {"email":"player@example.com"} base64url = eyJlbWFpbCI6InBsYXllckBleGFtcGxlLmNvbSJ9
        let jwt = "eyJhbGciOiJub25lIn0.eyJlbWFpbCI6InBsYXllckBleGFtcGxlLmNvbSJ9.sig";
        assert_eq!(decode_jwt_email(jwt).as_deref(), Some("player@example.com"));
    }

    #[test]
    fn parses_agy_usage_quota_summary() {
        let raw = "Gemini Models\tWeekly Limit Remaining\t79%\t2026-12-10T14:49:26Z\nGemini Models\tFive Hour Limit Remaining\t56%\t2026-12-04T18:37:35Z\n";
        let (ok, msg) = parse_agy_usage(true, raw);
        assert!(ok);
        assert!(msg.contains("56%") && msg.contains("79%"));
        let (ok2, _) = parse_agy_usage(false, "not logged in");
        assert!(!ok2);
    }

    #[test]
    fn groups_agy_models_and_resolves_effort_variants() {
        let raw = "\
gemini-4-neon-high\tGemini 4 Neon (High)
gemini-4-neon-xhigh\tGemini 4 Neon (XHigh)
gemini-4-neon-low\tGemini 4 Neon (Low)
gemini-pro-orchestrator-neon\tOrchestrator (Neon)
gemini-4-carbon-high\tGemini 4 Carbon (High)
claude-opus-5-5-high\tClaude Opus 5.5 (High)
";
        let list = parse_agy_models(raw);
        let neon = list.iter().find(|m| m.id == "gemini-4-neon").expect("neon grouped");
        assert_eq!(neon.label, "Gemini 4 Neon");
        assert!(!neon.legacy);
        assert_eq!(neon.effort_variants.len(), 3);
        let carbon = list.iter().find(|m| m.id == "gemini-4-carbon").expect("carbon grouped");
        assert!(carbon.legacy);
        assert_eq!(resolve_agy_model_for_effort("gemini-4-neon", "xhigh"), "gemini-4-neon-xhigh");
        assert_eq!(resolve_agy_model_for_effort("claude-opus-5-5", "xhigh"), "claude-opus-5-5-high");
        assert_eq!(resolve_agy_model_for_effort("gemini-pro-orchestrator-neon", "low"), "gemini-pro-orchestrator-neon");
    }

    #[test]
    fn agy_effort_flag_skips_models_that_already_carry_an_effort() {
        // Variant ids already encode the effort: `agy` rejects an extra --effort ("conflicts with --effort").
        assert_eq!(agy_effort_flag("gemini-4-hydrogen-medium", "high"), None);
        assert_eq!(agy_effort_flag("gemini-4-neon-xhigh", "max"), None);
        assert_eq!(agy_effort_flag("claude-opus-5-5-high", "xhigh"), None);
        // Ids without a suffix still receive the chosen effort; empty effort sends nothing.
        assert_eq!(agy_effort_flag("gemini-pro-orchestrator-neon", "low"), Some("low".to_string()));
        assert_eq!(agy_effort_flag("gemini-4-neon-high", ""), None);
        // End to end: the model PackPilot resolves for "max" never pairs with a conflicting flag.
        let resolved = resolve_agy_model_for_effort("gemini-4-neon", "max");
        assert_eq!(resolved, "gemini-4-neon-xhigh");
        assert_eq!(agy_effort_flag(&resolved, "max"), None);
    }

    #[test]
    fn parses_real_claude_and_codex_live_models() {
        let claude_ndjson = concat!(
            "{\"type\":\"system\",\"subtype\":\"hook_started\"}\n",
            "{\"type\":\"control_response\",\"response\":{\"subtype\":\"success\",\"request_id\":\"req_init\",\"response\":{\"models\":[",
            "{\"value\":\"default\",\"resolvedModel\":\"claude-opus-5-5\",\"displayName\":\"Default\",\"supportsEffort\":true,\"supportedEffortLevels\":[\"low\",\"medium\",\"high\",\"xhigh\",\"max\"]},",
            "{\"value\":\"opus\",\"resolvedModel\":\"claude-opus-5-5\",\"displayName\":\"Opus 5.5\",\"supportsEffort\":true,\"supportedEffortLevels\":[\"low\",\"medium\",\"high\",\"xhigh\",\"max\"]},",
            "{\"value\":\"sonnet\",\"resolvedModel\":\"claude-sonnet-5-5\",\"displayName\":\"Sonnet 5.5\",\"supportsEffort\":true,\"supportedEffortLevels\":[\"low\",\"medium\",\"high\",\"xhigh\",\"max\"]},",
            "{\"value\":\"claude-haiku-4-5-20251001\",\"resolvedModel\":\"claude-haiku-4-5-20251001\",\"displayName\":\"Haiku 4.5\",\"overflow\":true,\"supportsEffort\":false}",
            "]}}}\n"
        );
        let c = parse_claude_init_models(claude_ndjson);
        assert_eq!(c.len(), 3); // "default" deduplicated because "opus" has same resolvedModel
        assert_eq!(c[0].label, "Opus 5.5");
        assert!(!c[0].legacy);
        assert_eq!(c[0].supported_efforts, vec!["low", "medium", "high", "xhigh", "max"]);
        assert_eq!(c[2].label, "Haiku 4.5");
        assert!(c[2].legacy);
        assert!(!c[2].supports_effort);

        let codex_json = r#"{"models":[
            {"slug":"gpt-6-luna","display_name":"GPT-6-Luna","visibility":"list","supported_reasoning_levels":[{"effort":"low"},{"effort":"medium"},{"effort":"high"},{"effort":"xhigh"},{"effort":"max"}]},
            {"slug":"gpt-5.6-terra","display_name":"GPT-5.6-Terra","visibility":"hide","supported_reasoning_levels":[{"effort":"low"},{"effort":"ultra"}]},
            {"slug":"codex-auto-review","display_name":"Codex Auto Review","visibility":"hide","supported_reasoning_levels":[]}
        ]}"#;
        let x = parse_codex_models_cache(codex_json);
        assert_eq!(x.len(), 2); // auto-review filtered out
        assert_eq!(x[0].label, "GPT-6-Luna");
        assert!(!x[0].legacy);
        assert_eq!(x[0].supported_efforts, vec!["low", "medium", "high", "xhigh", "max"]);
        assert_eq!(x[1].label, "GPT-5.6-Terra");
        assert!(x[1].legacy);
        assert_eq!(x[1].supported_efforts, vec!["low", "ultra"]);
    }

    #[test]
    fn parses_agy_stream_json_output() {
        let ok_ndjson = concat!(
            "{\"event\":\"init\",\"conversation_id\":\"c1\"}\n",
            "{\"event\":\"step_update\",\"step_update\":{\"step_type\":\"agent_response\",\"text_delta\":\"Olá \"}}\n",
            "{\"event\":\"step_update\",\"step_update\":{\"step_type\":\"agent_response\",\"text_delta\":\"mundo!\"}}\n",
            "{\"event\":\"result\",\"result\":{\"status\":\"SUCCESS\",\"response\":\"Olá mundo!\\n\"}}\n"
        );
        assert_eq!(parse_agy_stream_json_output(true, ok_ndjson, "", "Gemini").unwrap(), "Olá mundo!\n");

        let deltas_only = "{\"event\":\"step_update\",\"step_update\":{\"step_type\":\"agent_response\",\"text_delta\":\"via delta\"}}\n";
        assert_eq!(parse_agy_stream_json_output(true, deltas_only, "", "Gemini").unwrap(), "via delta");

        let err_ndjson = "{\"event\":\"result\",\"result\":{\"status\":\"ERROR\",\"response\":\"\",\"error\":\"quota exceeded\"}}\n";
        let err = parse_agy_stream_json_output(false, err_ndjson, "", "Gemini").unwrap_err();
        assert!(err.contains("Gemini") || err.to_lowercase().contains("limite") || err.to_lowercase().contains("quota"));
    }
}
