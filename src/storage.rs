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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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

fn default_ui_scale_pct() -> u16 {
    100
}

fn default_cache_limit_mb() -> u32 {
    256
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_onboarding_done_for_existing")]
    pub onboarding_done: bool,
    /// Empty follows the operating system.
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub last_pack: String,
    #[serde(default)]
    pub pinned_chats: Vec<String>,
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
    /// Boost text and border contrast (WCAG AAA) in both Dark and Light themes.
    #[serde(default)]
    pub high_contrast: bool,
    /// Interface/font scale percentage (`90..=125`, default `100`).
    #[serde(default = "default_ui_scale_pct")]
    pub ui_scale_pct: u16,
    /// Maximum disk cache budget in MiB for icons and metadata caches (`64..=1024`, default `256`).
    #[serde(default = "default_cache_limit_mb")]
    pub cache_limit_mb: u32,
    pub mc_version: String,
    pub loader: String,
    /// The newest Packpilot release the person chose to ignore in the "nova versão" notice.
    #[serde(default)]
    pub dismissed_release: String,
    /// Preferred launcher when clicking "Jogar" ("auto", "official", "prism", "modrinth", "curseforge").
    #[serde(default)]
    pub play_launcher: String,
}

fn default_onboarding_done_for_existing() -> bool { true }

impl Default for Settings {
    fn default() -> Self {
        Settings {
            onboarding_done: false,
            language: String::new(),
            last_pack: String::new(),
            pinned_chats: vec![],
            provider: "openai".into(),
            providers: BTreeMap::new(),
            favorites: vec![],
            max_tokens: 16384,
            launcher: "auto".into(),
            minecraft_dir: String::new(),
            prism_dir: String::new(),
            dark: true,
            high_contrast: false,
            ui_scale_pct: default_ui_scale_pct(),
            cache_limit_mb: default_cache_limit_mb(),
            mc_version: String::new(),
            loader: String::new(),
            dismissed_release: String::new(),
            play_launcher: "auto".into(),
        }
    }
}

impl Settings {
    pub fn clamped_ui_scale_pct(&self) -> u16 {
        if self.ui_scale_pct == 0 {
            default_ui_scale_pct()
        } else {
            self.ui_scale_pct.clamp(90, 125)
        }
    }

    pub fn clamped_cache_limit_mb(&self) -> u32 {
        if self.cache_limit_mb == 0 {
            default_cache_limit_mb()
        } else {
            self.cache_limit_mb.clamp(64, 1024)
        }
    }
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

/// One screenshot / gallery photo of a modpack (or project).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModpackPhoto {
    pub url: String,
    #[serde(default)]
    pub raw_url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
}

/// One entry inside a modpack (mod, library, shader, resource pack, quest book, etc.).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModpackContentEntry {
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub kind: String,
}

/// Visual card shown in chat with modpack photos, stats, and categorized contents.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModpackPreview {
    #[serde(default)]
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub icon_url: String,
    #[serde(default)]
    pub mc_version: String,
    #[serde(default)]
    pub loader: String,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub total_files: usize,
    #[serde(default)]
    pub total_mb: u64,
    #[serde(default)]
    pub mods_count: usize,
    #[serde(default)]
    pub libraries_count: usize,
    #[serde(default)]
    pub shaders_count: usize,
    #[serde(default)]
    pub resourcepacks_count: usize,
    #[serde(default)]
    pub quests_info: String,
    #[serde(default)]
    pub photos: Vec<ModpackPhoto>,
    #[serde(default)]
    pub contents: Vec<ModpackContentEntry>,
    #[serde(default)]
    pub page_url: String,
}

/// Merge incoming modpack metadata into an existing chat card so multiple tool calls enrich
/// one card rather than duplicating it.
pub fn merge_modpack_preview(dst: &mut ModpackPreview, src: ModpackPreview) {
    if !src.id.is_empty() {
        dst.id = src.id;
    }
    if !src.title.is_empty() {
        dst.title = src.title;
    }
    if !src.slug.is_empty() {
        dst.slug = src.slug;
    }
    if !src.source.is_empty() {
        dst.source = src.source;
    }
    if !src.description.is_empty() {
        dst.description = src.description;
    }
    if !src.icon_url.is_empty() {
        dst.icon_url = src.icon_url;
    }
    if !src.mc_version.is_empty() {
        dst.mc_version = src.mc_version;
    }
    if !src.loader.is_empty() {
        dst.loader = src.loader;
    }
    if src.downloads > 0 {
        dst.downloads = src.downloads;
    }
    if src.total_files > 0 {
        dst.total_files = src.total_files;
    }
    if src.total_mb > 0 {
        dst.total_mb = src.total_mb;
    }
    if src.mods_count > 0 {
        dst.mods_count = src.mods_count;
    }
    if src.libraries_count > 0 {
        dst.libraries_count = src.libraries_count;
    }
    if src.shaders_count > 0 {
        dst.shaders_count = src.shaders_count;
    }
    if src.resourcepacks_count > 0 {
        dst.resourcepacks_count = src.resourcepacks_count;
    }
    if !src.quests_info.is_empty() {
        dst.quests_info = src.quests_info;
    }
    if !src.photos.is_empty() {
        dst.photos = src.photos;
    }
    if !src.contents.is_empty() {
        dst.contents = src.contents;
    }
    if !src.page_url.is_empty() {
        dst.page_url = src.page_url;
    }
}

/// An image/screenshot attached by the user in chat (for example an error screenshot).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageAttachment {
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub media_type: String,
}

/// What the chat shows (the AI's own history is kept separately).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Item {
    User(String),
    UserMedia { text: String, images: Vec<ImageAttachment> },
    Assistant(String),
    Tool { label: String, ok: Option<bool>, detail: String },
    ModpackCard(ModpackPreview),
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
    /// The modpack's game folder when this conversation was started from the Instalados tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack_dir: Option<String>,
}

impl Chat {
    pub fn new() -> Self {
        let now = now_secs();
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        Chat { id: format!("{}-{}", now, nanos), title: "Nova conversa".into(), created: now, items: vec![], history: vec![], pack_dir: None }
    }
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub mod cache;
pub mod jar_cache;
pub mod profile;

pub fn data_dir() -> PathBuf {
    if let Some(dir) = crate::env_os("DATA_DIR").filter(|s| !s.is_empty()) {
        return PathBuf::from(dir);
    }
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

mod secrets;
#[cfg(test)]
mod rc_migration;
pub(crate) fn validate_api_key(key: &str) -> Result<(), String> {
    if secrets::reserved(key) {
        Err("Esta referência de cofre não é uma chave de API.".into())
    } else {
        Ok(())
    }
}

fn decode_settings(bytes: &[u8]) -> Result<(Settings, bool), String> {
    let mut s: Settings = serde_json::from_slice(bytes).map_err(|_| "Configuração do Packpilot inválida.")?;
    let mut migrate = false;
    for (id, cfg) in &mut s.providers {
        let (key, legacy) = secrets::decode(id, &cfg.api_key)?;
        cfg.api_key = key;
        migrate |= legacy;
    }
    Ok((s, migrate))
}

fn encode_settings(s: &Settings, previous: Option<&Settings>) -> Result<Vec<u8>, String> {
    encode_settings_with(s, previous, secrets::encode)
}

fn encode_settings_with(
    s: &Settings,
    previous: Option<&Settings>,
    protect: impl Fn(&str, &str, bool) -> Result<String, String>,
) -> Result<Vec<u8>, String> {
    let mut copy = s.clone();
    for (id, cfg) in &mut copy.providers {
        let unchanged = previous
            .and_then(|old| old.providers.get(id))
            .is_some_and(|old| old.api_key == cfg.api_key);
        cfg.api_key = protect(id, &cfg.api_key, unchanged)?;
    }
    serde_json::to_vec_pretty(&copy).map_err(|e| e.to_string())
}

pub fn read_settings() -> Result<(Settings, bool), String> {
    read_settings_in(&data_dir())
}

#[test]
fn onboarding_migration() {
    let tmp = tempfile::tempdir().unwrap();
    let read = || read_settings_in(tmp.path()).unwrap().0.onboarding_done;
    assert!(!read());
    let mut legacy = serde_json::to_value(Settings::default()).unwrap();
    legacy.as_object_mut().unwrap().remove("onboarding_done");
    let file = tmp.path().join("settings.json");
    std::fs::write(&file, legacy.to_string()).unwrap();
    assert!(read());
    legacy["onboarding_done"] = false.into();
    std::fs::write(file, legacy.to_string()).unwrap();
    assert!(!read());
}

fn read_settings_in(dir: &std::path::Path) -> Result<(Settings, bool), String> {
    match std::fs::read(dir.join("settings.json")) {
        Ok(bytes) => decode_settings(&bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((Settings::default(), false)),
        Err(e) => Err(format!("Erro ao ler configurações. {e}")),
    }
}

pub fn load_settings() -> Settings {
    read_settings().map(|(s, _)| s).unwrap_or_default()
}

pub(crate) fn atomic_write(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    let mut f = std::fs::File::create_new(&tmp)?;
    let result = (|| {
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

pub fn save_settings(s: &Settings, previous: &Settings, migrate: bool) -> Result<(), String> {
    let bytes = encode_settings(s, (!migrate).then_some(previous))?;
    let dir = data_dir();
    std::fs::create_dir_all(&dir)
        .and_then(|_| atomic_write(&dir.join("settings.json"), &bytes))
        .map_err(|e| format!("Erro ao salvar as configurações. {e}"))?;
    #[cfg(unix)]
    for (id, old) in &previous.providers {
        if !old.api_key.is_empty() && s.providers.get(id).is_none_or(|c| c.api_key.is_empty()) {
            secrets::clear(id)?;
        }
    }
    Ok(())
}

#[cfg(all(test, windows))]
#[test]
fn legacy_keys_migrate_and_bad_secrets_do_not_load_as_api_keys() {
    let mut settings = Settings::default();
    settings.current_mut().api_key = "fake-test-secret".into();
    let (plain, migrate) = decode_settings(&serde_json::to_vec(&settings).unwrap()).unwrap();
    assert!(migrate);
    let protected = encode_settings(&plain,None).unwrap();
    assert!(!String::from_utf8_lossy(&protected).contains("fake-test-secret"));
    let (restored, migrate) = decode_settings(&protected).unwrap();
    assert!(!migrate);
    assert_eq!(restored, settings);
    settings.current_mut().api_key = "dpapi:v1:01".into();
    assert!(decode_settings(&serde_json::to_vec(&settings).unwrap()).is_err());
}

fn chats_dir() -> PathBuf {
    data_dir().join("chats")
}

pub fn load_chats() -> Vec<Chat> {
    load_chats_in(&chats_dir())
}

fn load_chats_in(dir: &std::path::Path) -> Vec<Chat> {
    let mut out: Vec<Chat> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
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
        let _ = atomic_write(&dir.join(format!("{}.json", safe_id(&c.id))), text.as_bytes());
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

pub fn attachments_dir() -> PathBuf {
    data_dir().join("attachments")
}

pub fn is_image_extension(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low.ends_with(".png")
        || low.ends_with(".jpg")
        || low.ends_with(".jpeg")
        || low.ends_with(".webp")
}

pub fn media_type_for_image(name: &str) -> &'static str {
    let low = name.to_ascii_lowercase();
    if low.ends_with(".jpg") || low.ends_with(".jpeg") {
        "image/jpeg"
    } else if low.ends_with(".webp") {
        "image/webp"
    } else if low.ends_with(".gif") {
        "image/gif"
    } else {
        "image/png"
    }
}

/// Standard RFC 4648 base64 encoder (used for multimodal API image payloads).
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((input.len() + 2) / 3 * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Copy a local image into Packpilot's `attachments/` folder (normalized to PNG/JPEG/WEBP so
/// screenshots stay available in history and readable by all AI providers).
pub fn persist_image_attachment(src: &std::path::Path) -> Result<ImageAttachment, String> {
    let bytes = std::fs::read(src).map_err(|e| format!("Não consegui ler a imagem: {e}"))?;
    if bytes.len() > 20 * 1024 * 1024 {
        return Err("A imagem é grande demais (máximo 20 MB).".into());
    }
    let img = image::load_from_memory(&bytes).map_err(|e| format!("Arquivo de imagem inválido ou formato não suportado: {e}"))?;
    let dir = attachments_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let orig_name = src
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("imagem.png")
        .to_string();
    let resized = if img.width() > 1920 || img.height() > 1920 {
        img.thumbnail(1920, 1920)
    } else {
        img
    };
    let dest = dir.join(format!("img-{}-{nanos}.png", now_secs()));
    resized.save_with_format(&dest, image::ImageFormat::Png).map_err(|e| format!("Não consegui salvar a imagem: {e}"))?;
    Ok(ImageAttachment {
        name: orig_name,
        path: dest.to_string_lossy().to_string(),
        media_type: "image/png".into(),
    })
}

/// Read an attached image file and return `(media_type, base64)` suitable for vision APIs.
pub fn encode_image_for_ai(path: &std::path::Path) -> Option<(String, String)> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() <= 4 * 1024 * 1024 {
        let mime = media_type_for_image(&path.to_string_lossy()).to_string();
        return Some((mime, base64_encode(&bytes)));
    }
    // Downscale oversized images cleanly so API calls never fail on payload size.
    let img = image::load_from_memory(&bytes).ok()?.thumbnail(1440, 1440);
    let mut buf = std::io::Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Jpeg).ok()?;
    Some(("image/jpeg".into(), base64_encode(&buf.into_inner())))
}

mod collections;
pub use collections::*;
