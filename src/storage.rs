//! Settings and saved chats, kept as JSON files in the user's config folder.

use crate::agent::Msg;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The wire format an AI service speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApiFormat {
    /// `POST {base}/chat/completions` (OpenAI, DeepSeek, OpenRouter, Groq, Gemini, Ollama...).
    OpenAi,
    /// `POST {base}/v1/messages` (Anthropic Claude).
    Anthropic,
    /// Official AI CLI installed on this computer (ChatGPT/Codex, Claude, Gemini, OpenCode — no API key).
    Cli,
}

/// A ready-made AI service the person can pick.
pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub format: ApiFormat,
    pub base_url: &'static str,
    pub needs_key: bool,
    pub model_hint: &'static str,
    pub key_help: &'static str,
}

pub const PRESETS: &[Preset] = &[
    Preset { id: "cli_chatgpt", label: "ChatGPT (CLI)", format: ApiFormat::Cli, base_url: "", needs_key: false, model_hint: "padrão da conta (ou gpt-5.4)", key_help: "Conecte com sua conta ChatGPT sem chave de API" },
    Preset { id: "cli_claude", label: "Claude (CLI)", format: ApiFormat::Cli, base_url: "", needs_key: false, model_hint: "padrão da conta (ou sonnet / opus)", key_help: "Conecte com sua conta Claude sem chave de API" },
    Preset { id: "cli_gemini", label: "Gemini · Antigravity (CLI)", format: ApiFormat::Cli, base_url: "", needs_key: false, model_hint: "padrão (ou gemini-4-neon-high)", key_help: "Conecte via Antigravity CLI (agy), sem chave de API" },
    Preset { id: "cli_opencode", label: "OpenCode (CLI)", format: ApiFormat::Cli, base_url: "", needs_key: false, model_hint: "padrão do OpenCode", key_help: "Usa o OpenCode instalado neste computador" },
    Preset { id: "openai", label: "OpenAI (ChatGPT)", format: ApiFormat::OpenAi, base_url: "https://api.openai.com/v1", needs_key: true, model_hint: "ex.: gpt-5", key_help: "platform.openai.com > API keys" },
    Preset { id: "anthropic", label: "Anthropic (Claude)", format: ApiFormat::Anthropic, base_url: "https://api.anthropic.com", needs_key: true, model_hint: "ex.: claude-sonnet-4-6", key_help: "console.anthropic.com > API Keys" },
    Preset { id: "deepseek", label: "DeepSeek", format: ApiFormat::OpenAi, base_url: "https://api.deepseek.com/v1", needs_key: true, model_hint: "ex.: deepseek-chat", key_help: "platform.deepseek.com > API keys" },
    Preset { id: "openrouter", label: "OpenRouter (vários modelos)", format: ApiFormat::OpenAi, base_url: "https://openrouter.ai/api/v1", needs_key: true, model_hint: "ex.: anthropic/claude-sonnet-4.6", key_help: "openrouter.ai > Keys" },
    Preset { id: "gemini", label: "Google Gemini", format: ApiFormat::OpenAi, base_url: "https://generativelanguage.googleapis.com/v1beta/openai", needs_key: true, model_hint: "ex.: gemini-2.5-pro", key_help: "aistudio.google.com > Get API key" },
    Preset { id: "groq", label: "Groq", format: ApiFormat::OpenAi, base_url: "https://api.groq.com/openai/v1", needs_key: true, model_hint: "ex.: llama-3.3-70b-versatile", key_help: "console.groq.com > API Keys" },
    Preset { id: "mistral", label: "Mistral", format: ApiFormat::OpenAi, base_url: "https://api.mistral.ai/v1", needs_key: true, model_hint: "ex.: mistral-large-latest", key_help: "console.mistral.ai > API Keys" },
    Preset { id: "xai", label: "xAI (Grok)", format: ApiFormat::OpenAi, base_url: "https://api.x.ai/v1", needs_key: true, model_hint: "ex.: grok-4", key_help: "console.x.ai > API Keys" },
    Preset { id: "ollama", label: "Ollama (IA local, grátis)", format: ApiFormat::OpenAi, base_url: "http://localhost:11434/v1", needs_key: false, model_hint: "ex.: qwen3:14b", key_help: "Instale o Ollama e baixe um modelo com suporte a ferramentas" },
    Preset { id: "lmstudio", label: "LM Studio (IA local, grátis)", format: ApiFormat::OpenAi, base_url: "http://localhost:1234/v1", needs_key: false, model_hint: "o modelo carregado no LM Studio", key_help: "Abra o LM Studio e ligue o servidor local" },
    Preset { id: "custom", label: "Outro (compatível com OpenAI)", format: ApiFormat::OpenAi, base_url: "", needs_key: false, model_hint: "nome do modelo", key_help: "Qualquer serviço com /chat/completions" },
];

pub fn preset(id: &str) -> &'static Preset {
    PRESETS.iter().find(|p| p.id == id).unwrap_or(&PRESETS[0])
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    /// Optional reasoning effort for CLI providers (e.g. "", "low", "medium", "high", "xhigh", "max").
    #[serde(default)]
    pub effort: String,
    /// Only used for the custom preset (the others take the preset's format).
    #[serde(default)]
    pub anthropic_format: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiFavorite {
    pub name: String,
    pub provider: String,
    pub model: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub provider: String,
    pub providers: BTreeMap<String, ProviderConfig>,
    /// Saved favourite AI shortcuts for instant switching in the chat bar.
    #[serde(default)]
    pub favorites: Vec<AiFavorite>,
    /// 0 = let the service decide (OpenAI format); Anthropic needs a value.
    pub max_tokens: u32,
    /// "auto", "official" or "prism".
    pub launcher: String,
    /// Empty = detect automatically.
    pub minecraft_dir: String,
    pub prism_dir: String,
    pub dark: bool,
    pub mc_version: String,
    pub loader: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            provider: "openai".into(),
            providers: BTreeMap::new(),
            favorites: vec![],
            max_tokens: 16384,
            launcher: "auto".into(),
            minecraft_dir: String::new(),
            prism_dir: String::new(),
            dark: true,
            mc_version: String::new(),
            loader: String::new(),
        }
    }
}

impl Settings {
    pub fn current(&self) -> ProviderConfig {
        let p = preset(&self.provider);
        let mut c = self.providers.get(&self.provider).cloned().unwrap_or_default();
        if c.base_url.trim().is_empty() {
            c.base_url = p.base_url.to_string();
        }
        c
    }
    pub fn current_mut(&mut self) -> &mut ProviderConfig {
        let p = preset(&self.provider);
        let e = self.providers.entry(self.provider.clone()).or_default();
        if e.base_url.is_empty() {
            e.base_url = p.base_url.to_string();
        }
        e
    }
    pub fn format(&self) -> ApiFormat {
        if self.provider == "custom" {
            if self.current().anthropic_format {
                ApiFormat::Anthropic
            } else {
                ApiFormat::OpenAi
            }
        } else {
            preset(&self.provider).format
        }
    }
    /// True when the chosen service has what it needs to answer.
    pub fn ai_ready(&self) -> bool {
        self.provider_ready(&self.provider)
    }
    pub fn provider_ready(&self, provider_id: &str) -> bool {
        let p = preset(provider_id);
        if p.format == ApiFormat::Cli {
            return true;
        }
        let mut c = self.providers.get(provider_id).cloned().unwrap_or_default();
        if c.base_url.trim().is_empty() {
            c.base_url = p.base_url.to_string();
        }
        !c.model.trim().is_empty() && !c.base_url.trim().is_empty() && (!p.needs_key || !c.api_key.trim().is_empty())
    }
    /// Every configured API/local provider that is ready to answer right now.
    pub fn ready_providers(&self) -> Vec<(String, String, String)> {
        let mut out = vec![];
        for p in PRESETS {
            if p.format == ApiFormat::Cli {
                continue;
            }
            if self.provider_ready(p.id) {
                let model = self.providers.get(p.id).map(|c| c.model.trim().to_string()).unwrap_or_default();
                out.push((p.id.to_string(), p.label.to_string(), model));
            }
        }
        out
    }
    /// Switch active AI to a saved favorite (keeps the provider's saved API key & base URL).
    pub fn apply_favorite(&mut self, fav: &AiFavorite) {
        self.provider = fav.provider.clone();
        let cfg = self.current_mut();
        cfg.model = fav.model.clone();
    }
}

/// What the chat shows (the AI's own history is kept separately).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Item {
    User(String),
    Assistant(String),
    Tool { label: String, ok: Option<bool>, detail: String },
    Error(String),
    Notice(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub created: u64,
    pub items: Vec<Item>,
    pub history: Vec<Msg>,
}

impl Chat {
    pub fn new() -> Self {
        let now = now_secs();
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        Chat { id: format!("{}-{}", now, nanos), title: "Nova conversa".into(), created: now, items: vec![], history: vec![] }
    }
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn data_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("packpilot");
    let legacy = base.join("modbot-livre");
    if !dir.join("settings.json").is_file() && legacy.join("settings.json").is_file() {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::copy(legacy.join("settings.json"), dir.join("settings.json"));
        let old_chats = legacy.join("chats");
        let new_chats = dir.join("chats");
        if old_chats.is_dir() && !new_chats.exists() {
            let _ = std::fs::create_dir_all(&new_chats);
            if let Ok(rd) = std::fs::read_dir(&old_chats) {
                for entry in rd.flatten() {
                    let src = entry.path();
                    if src.is_file() {
                        let _ = std::fs::copy(&src, new_chats.join(entry.file_name()));
                    }
                }
            }
        }
    }
    dir
}

pub fn load_settings() -> Settings {
    let path = data_dir().join("settings.json");
    std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save_settings(s: &Settings) {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(text) = serde_json::to_string_pretty(s) {
        let tmp = dir.join("settings.json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join("settings.json"));
        }
    }
}

fn chats_dir() -> PathBuf {
    data_dir().join("chats")
}

pub fn load_chats() -> Vec<Chat> {
    let mut out: Vec<Chat> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(chats_dir()) {
        for e in rd.flatten() {
            if e.path().extension().map(|x| x == "json").unwrap_or(false) {
                if let Some(c) = std::fs::read_to_string(e.path()).ok().and_then(|s| serde_json::from_str::<Chat>(&s).ok()) {
                    out.push(c);
                }
            }
        }
    }
    out.sort_by(|a, b| b.created.cmp(&a.created));
    out
}

pub fn save_chat(c: &Chat) {
    if c.items.is_empty() {
        return;
    }
    let dir = chats_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(text) = serde_json::to_string(c) {
        let _ = std::fs::write(dir.join(format!("{}.json", safe_id(&c.id))), text);
    }
}

pub fn delete_chat(id: &str) {
    let _ = std::fs::remove_file(chats_dir().join(format!("{}.json", safe_id(id))));
}

fn safe_id(id: &str) -> String {
    id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect()
}

/// Persist the last live CLI model catalogs so the AI picker opens instantaneously on next launch
/// while refreshing in the background.
pub fn load_cli_models_cache() -> BTreeMap<String, Vec<crate::cli::CliModelOption>> {
    let path = data_dir().join("cli_models_cache.json");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_cli_models_cache(map: &BTreeMap<String, Vec<crate::cli::CliModelOption>>) {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(text) = serde_json::to_string(map) {
        let tmp = dir.join("cli_models_cache.json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join("cli_models_cache.json"));
        }
    }
}
