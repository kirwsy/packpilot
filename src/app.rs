//! The window, laid out like the original Modbot: a top bar (settings, Chat |
//! Instalados, the mark, Histórico and Nova conversa), the version/loader/mode
//! row, the home screen with idea chips and popular mods, and the message box.
//! Settings is where the person picks their own AI.

mod server_page;

use crate::agent::{self, Event, RunInput};
use crate::ai::{self, AiConfig};
use crate::minecraft::{self, Detection, FileEntry, LauncherPrefs};
use crate::storage::{self, Chat, Item, Settings, PRESETS};
use crate::tools::ToolCtx;
use egui::{Align, Color32, CornerRadius, FontId, Layout, RichText, Stroke, TextFormat, Vec2};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

const FALLBACK_VERSIONS: &[&str] = &["1.21.4", "1.21.3", "1.21.1", "1.20.6", "1.20.4", "1.20.1", "1.19.4", "1.19.2", "1.18.2", "1.16.5"];

const SUGGESTIONS: &[&str] = &[
    "Adicione waystones para viajar rápido",
    "Me ache um bom modpack de tecnologia",
    "Adicione shaders realistas",
    "Texturas mais limpas e nítidas",
    "Por que meu Minecraft fica crashando?",
    PORT_CHIP,
    SHARE_CHIP,
    "Crie missões para o meu modpack",
];

/// This chip opens the "Mandar mundo para amigos" tab of the Portar page.
const SHARE_CHIP: &str = "Mandar meu mundo para um amigo";

/// This chip opens the "Portar" page instead of sending a message.
const PORT_CHIP: &str = "Portar meu modpack e mundo para uma versão nova";

/// (id, label in the picker, word in the headline) — matches original Modbot's 8 modes.
const MODES: &[(&str, &str, &str)] = &[
    ("", "Auto", ""),
    ("mods", "Mods", "mods"),
    ("modpack", "Modpack", "modpacks"),
    ("custom_pack", "Pack personalizado", "pack personalizado"),
    ("shaders", "Shaders", "shaders"),
    ("resourcepack", "Pacotes de textura", "pacotes de textura"),
    ("settings", "Configurações e configs", "configurações"),
    ("crash", "Corrigir crash", "crash"),
];

const ROTATING: &[&str] = &["mods", "shaders", "pacotes de textura", "modpacks"];

#[derive(Clone)]
struct PopularMod {
    title: String,
    description: String,
    downloads: u64,
    loaders: Vec<String>,
    icon: Option<(usize, usize, Vec<u8>)>,
}

fn fallback_popular() -> Vec<PopularMod> {
    [
        ("Fabric API", "A base que quase todo mod de Fabric precisa.", "Fabric"),
        ("Sodium", "Deixa o jogo muito mais rápido e liso.", "Fabric • NeoForge"),
        ("Iris Shaders", "Carrega pacotes de shader junto com o Sodium.", "Fabric • NeoForge"),
        ("Entity Culling", "Não desenha o que você não está vendo.", "Fabric • Forge • NeoForge"),
    ]
    .iter()
    .map(|(t, d, l)| PopularMod { title: t.to_string(), description: d.to_string(), downloads: 0, loaders: l.split(" • ").map(|s| s.to_string()).collect(), icon: None })
    .collect()
}

#[derive(Clone, Copy)]
struct Palette {
    bg: Color32,
    bar: Color32,
    soft: Color32,
    subtle: Color32,
    border: Color32,
    border_soft: Color32,
    border_focus: Color32,
    accent: Color32,
    accent_bg: Color32,
    text: Color32,
    secondary: Color32,
    muted: Color32,
    danger: Color32,
}

fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

impl Palette {
    fn new(dark: bool) -> Self {
        if dark {
            Palette { bg: hex(0x111112), bar: hex(0x131315), soft: hex(0x18181b), subtle: hex(0x1e1e22), border: hex(0x26262b), border_soft: hex(0x1f1f23), border_focus: hex(0x3d3d46), accent: hex(0x5bc452), accent_bg: hex(0x172418), text: hex(0xf2f2f4), secondary: hex(0xb4b4bc), muted: hex(0x7c7c86), danger: hex(0xe5534b) }
        } else {
            Palette { bg: hex(0xffffff), bar: hex(0xfafafa), soft: hex(0xf7f7f7), subtle: hex(0xf3f3f3), border: hex(0xe5e5e8), border_soft: hex(0xf0f0f2), border_focus: hex(0xc9c9cf), accent: hex(0x469e3f), accent_bg: hex(0xf3f9ee), text: hex(0x1c1c1c), secondary: hex(0x4c4c54), muted: hex(0x6b6b6b), danger: hex(0xc93a32) }
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
enum View {
    Chat,
    Installed,
    Port,
    Server,
    Quests,
    Settings,
}

#[derive(PartialEq, Clone, Copy)]
enum PortTab {
    Port,
    Share,
    Export,
    Server,
}

/// The "Portar" page's choices (porting, sharing a world, exporting .mrpack, building a server).
struct PortForm {
    /// Index into the source list; the last entry is "another folder".
    source: usize,
    other: String,
    target: String,
    loader: String,
    copy_config: bool,
    /// The folder the info below was read for.
    scanned: String,
    scanned_share: bool,
    info: Option<Result<(String, String, String, usize), String>>,
    worlds: Vec<(String, u64, bool)>,
    /// A game folder to pick when the page opens (from the Installed page).
    preselect: Option<String>,
    tab: PortTab,
    // "Mandar mundo para amigos"
    share_world: String,
    share_mods: bool,
    share_rx: Option<Receiver<Result<serde_json::Value, String>>>,
    share_result: Option<Result<serde_json::Value, String>>,
    // "Exportar modpack (.mrpack)"
    export_name: String,
    export_unmatched: bool,
    export_options: bool,
    export_rx: Option<Receiver<Result<serde_json::Value, String>>>,
    export_result: Option<Result<serde_json::Value, String>>,
    // "Criar servidor"
    server_name: String,
    server_world: String,
    server_ram_gb: u64,
    server_eula: bool,
    server_rx: Option<Receiver<Result<serde_json::Value, String>>>,
    server_result: Option<Result<serde_json::Value, String>>,
}

impl Default for PortForm {
    fn default() -> Self {
        PortForm {
            tab: PortTab::Port,
            share_world: String::new(),
            share_mods: false,
            share_rx: None,
            share_result: None,
            export_name: String::new(),
            export_unmatched: true,
            export_options: false,
            export_rx: None,
            export_result: None,
            server_name: String::new(),
            server_world: String::new(),
            server_ram_gb: 4,
            server_eula: false,
            server_rx: None,
            server_result: None,
            preselect: None,
            source: 0,
            other: String::new(),
            target: String::new(),
            loader: String::new(),
            copy_config: true,
            scanned: String::new(),
            scanned_share: false,
            info: None,
            worlds: vec![],
        }
    }
}

/// In-app quest tree viewer ("Missões" tab).
struct QuestViewer {
    source: usize,
    other: String,
    scanned: String,
    tree: Option<crate::quests::QuestTreeView>,
    chapter_idx: usize,
    selected_id: Option<String>,
    pan: Vec2,
    zoom: f32,
}

impl Default for QuestViewer {
    fn default() -> Self {
        QuestViewer {
            source: 0,
            other: String::new(),
            scanned: String::new(),
            tree: None,
            chapter_idx: 0,
            selected_id: None,
            pan: Vec2::ZERO,
            zoom: 1.0,
        }
    }
}

struct Running {
    rx: Receiver<Event>,
    abort: Arc<AtomicBool>,
    chat_id: String,
}

struct InstalledCache {
    mods: Vec<FileEntry>,
    shaders: Vec<FileEntry>,
    packs: Vec<FileEntry>,
}

struct Pending {
    dir: String,
    file: String,
    ext: &'static str,
}

#[derive(Clone, Debug)]
struct ChatAttachment {
    name: String,
    path: String,
    is_mrpack: bool,
    /// Extracted UTF-8 text content (tail-capped for logs) for text/log/config files.
    content: Option<String>,
}

pub struct App {
    settings: Settings,
    saved_settings: Settings,
    chats: Vec<Chat>,
    current: usize,
    view: View,
    input: String,
    attachments: Vec<ChatAttachment>,
    running: Option<Running>,
    progress: Option<String>,
    scroll_to_bottom: bool,
    versions: Vec<String>,
    versions_rx: Option<Receiver<Vec<String>>>,
    mode: String,
    show_history: bool,
    popular: Vec<PopularMod>,
    popular_rx: Option<Receiver<Vec<PopularMod>>>,
    popular_tex: Vec<Option<egui::TextureHandle>>,
    port: PortForm,
    quests: QuestViewer,
    show_ai_switcher: bool,
    fav_name_input: String,
    // Installed page
    detection: Option<Detection>,
    profile_idx: usize,
    installed_custom_dir: String,
    installed: Option<InstalledCache>,
    installed_notice: Option<(bool, String)>,
    pending_remove: Option<Pending>,
    health_rx: Option<Receiver<crate::health::HealthReport>>,
    health_report: Option<(String, crate::health::HealthReport)>,
    // 1-click Modrinth updater + snapshot backups (Installed page)
    update_check_rx: Option<Receiver<Result<crate::updater::UpdatePlan, String>>>,
    update_plan: Option<(String, crate::updater::UpdatePlan)>,
    update_apply_rx: Option<Receiver<Result<crate::updater::UpdateApplyResult, String>>>,
    show_backups: bool,
    backup_busy_rx: Option<Receiver<Result<String, String>>>,
    pending_restore: Option<(String, String, String)>,
    // Settings page
    show_key: bool,
    models: Vec<String>,
    models_rx: Option<Receiver<Result<Vec<String>, String>>>,
    test_rx: Option<Receiver<Result<String, String>>>,
    status: Option<(bool, String)>,
    // CLI providers (ChatGPT, Claude, Gemini/Antigravity, OpenCode — no API key needed)
    settings_api_tab: bool,
    cli_search: String,
    cli_selected: String,
    cli_statuses: Vec<crate::cli::CliStatus>,
    cli_probe_rx: Option<Receiver<crate::cli::CliStatus>>,
    cli_update_rx: Option<Receiver<Result<String, String>>>,
    // OpenBots-style model + provider icon-rail + effort picker popup
    picker_provider: String,
    picker_search: String,
    picker_show_legacy: bool,
    cli_models_catalog: std::collections::BTreeMap<String, Vec<crate::cli::CliModelOption>>,
    cli_models_rx: Option<Receiver<(String, Vec<crate::cli::CliModelOption>)>>,
    // --screenshot
    screenshot: Option<PathBuf>,
    frame: u64,
    shot_requested: bool,
    style_dark: Option<bool>,
    brand_tex: Option<egui::TextureHandle>,
    // "Servidor" page (hosting)
    srv: server_page::ServerPage,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, screenshot: Option<PathBuf>) -> Self {
        let brand_tex = image::load_from_memory(crate::APP_ICON_PNG).ok().map(|img| {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            cc.egui_ctx.load_texture(
                "packpilot_brand_icon",
                egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba.into_raw()),
                egui::TextureOptions::LINEAR,
            )
        });
        let settings = storage::load_settings();
        let mut chats = storage::load_chats();
        chats.insert(0, Chat::new());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(fetch_game_versions());
        });
        let (ptx, prx) = channel();
        std::thread::spawn(move || {
            let _ = ptx.send(fetch_popular());
        });
        let crx_cli = crate::cli::probe_stream();
        let crx_models = crate::cli::fetch_live_models_stream();
        let cli_models_catalog = storage::load_cli_models_cache();
        let is_api_provider = storage::preset(&settings.provider).format != storage::ApiFormat::Cli && settings.ai_ready();
        let initial_cli_sel = if crate::cli::cli_spec(&settings.provider).is_some() {
            settings.provider.clone()
        } else {
            "cli_gemini".into()
        };
        let env_view = std::env::var("MBL_VIEW").ok();
        if screenshot.is_none() {
            // Servers marked "turn on with the app", and Docker servers still running.
            crate::hosting::autostart_all();
        }
        let initial_picker_prov = std::env::var("MBL_PICKER").unwrap_or_else(|_| initial_cli_sel.clone());
        App {
            saved_settings: settings.clone(),
            settings,
            chats,
            current: 0,
            view: match env_view.as_deref() {
                Some("settings") => View::Settings,
                Some("installed") => View::Installed,
                Some("port") | Some("share") | Some("export") | Some("serverpack") => View::Port,
                Some("server") | Some("server-lan") | Some("server-net") => View::Server,
                Some("quests") => View::Quests,
                _ => View::Chat,
            },
            input: String::new(),
            attachments: vec![],
            running: None,
            progress: None,
            scroll_to_bottom: false,
            versions: FALLBACK_VERSIONS.iter().map(|s| s.to_string()).collect(),
            versions_rx: Some(rx),
            mode: String::new(),
            show_history: env_view.as_deref() == Some("history"),
            popular: fallback_popular(),
            popular_rx: Some(prx),
            popular_tex: vec![],
            // MBL_PORT_DIR preselects a pack folder on the Portar/Quests page (for screenshots).
            port: PortForm {
                preselect: std::env::var("MBL_PORT_DIR").ok(),
                tab: match env_view.as_deref() {
                    Some("share") => PortTab::Share,
                    Some("export") => PortTab::Export,
                    Some("serverpack") => PortTab::Server,
                    _ => PortTab::Port,
                },
                ..PortForm::default()
            },
            quests: QuestViewer {
                other: std::env::var("MBL_PORT_DIR").unwrap_or_default(),
                source: if std::env::var("MBL_PORT_DIR").is_ok() { usize::MAX } else { 0 },
                ..QuestViewer::default()
            },
            show_ai_switcher: env_view.as_deref() == Some("picker"),
            fav_name_input: String::new(),
            detection: None,
            profile_idx: 0,
            installed_custom_dir: String::new(),
            installed: None,
            installed_notice: None,
            pending_remove: None,
            health_rx: None,
            health_report: None,
            update_check_rx: None,
            update_plan: None,
            update_apply_rx: None,
            show_backups: false,
            backup_busy_rx: None,
            pending_restore: None,
            show_key: false,
            models: vec![],
            models_rx: None,
            test_rx: None,
            status: None,
            settings_api_tab: is_api_provider,
            cli_search: String::new(),
            cli_selected: initial_cli_sel,
            cli_statuses: vec![],
            cli_probe_rx: Some(crx_cli),
            cli_update_rx: None,
            picker_provider: initial_picker_prov,
            picker_search: String::new(),
            picker_show_legacy: false,
            cli_models_catalog,
            cli_models_rx: Some(crx_models),
            screenshot,
            frame: 0,
            shot_requested: false,
            style_dark: None,
            brand_tex,
            srv: server_page::ServerPage::with_tab(match env_view.as_deref() {
                Some("server-lan") => server_page::SrvTab::Lan,
                Some("server-net") => server_page::SrvTab::Network,
                _ => server_page::SrvTab::Servers,
            }),
        }
    }

    fn pal(&self) -> Palette {
        Palette::new(self.settings.dark)
    }

    fn prefs(&self) -> LauncherPrefs {
        LauncherPrefs { launcher: self.settings.launcher.clone(), minecraft_dir: self.settings.minecraft_dir.clone(), prism_dir: self.settings.prism_dir.clone() }
    }

    fn ai_config(&self) -> AiConfig {
        let c = self.settings.current();
        AiConfig {
            format: self.settings.format(),
            base_url: c.base_url,
            api_key: c.api_key,
            model: c.model,
            effort: c.effort,
            max_tokens: self.settings.max_tokens,
            cli_id: self.settings.provider.clone(),
        }
    }

    fn cli_models_for(&self, id: &str) -> Vec<crate::cli::CliModelOption> {
        self.cli_models_catalog.get(id).cloned().unwrap_or_default()
    }

    fn cli_model_display_label(&self, provider_id: &str, model_id: &str) -> String {
        let m = model_id.trim();
        if let Some(list) = self.cli_models_catalog.get(provider_id) {
            if let Some(opt) = list.iter().find(|o| o.id == m || o.effort_variants.iter().any(|(_, v)| v == m)) {
                return opt.label.clone();
            }
        }
        if m.is_empty() {
            "Padrão da conta".to_string()
        } else {
            m.to_string()
        }
    }

    fn ai_ready_live(&self) -> bool {
        if self.settings.format() == storage::ApiFormat::Cli {
            return self
                .cli_statuses
                .iter()
                .find(|s| s.id == self.settings.provider)
                .map(|s| s.installed)
                .unwrap_or(true);
        }
        self.settings.ai_ready()
    }

    fn trigger_cli_probe(&mut self) {
        self.cli_probe_rx = Some(crate::cli::probe_stream());
        self.cli_models_rx = Some(crate::cli::fetch_live_models_stream());
    }

    fn apply_style(&mut self, ctx: &egui::Context) {
        if self.style_dark == Some(self.settings.dark) {
            return;
        }
        self.style_dark = Some(self.settings.dark);
        let p = self.pal();
        let mut v = if self.settings.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = p.bg;
        v.window_fill = p.soft;
        v.extreme_bg_color = p.bg;
        v.faint_bg_color = p.subtle;
        v.override_text_color = Some(p.text);
        v.hyperlink_color = p.accent;
        v.selection.bg_fill = p.accent.gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(1.0_f32, p.accent);
        v.window_corner_radius = CornerRadius::same(12);
        v.window_stroke = Stroke::new(1.0_f32, p.border_soft);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(8);
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border_soft);
        v.widgets.inactive.weak_bg_fill = p.subtle;
        v.widgets.inactive.bg_fill = p.subtle;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
        v.widgets.hovered.weak_bg_fill = p.subtle;
        v.widgets.hovered.bg_fill = p.subtle;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.border_focus);
        v.widgets.active.weak_bg_fill = p.border;
        v.widgets.active.bg_fill = p.border;
        v.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.border_focus);
        v.widgets.open.weak_bg_fill = p.subtle;
        v.widgets.open.bg_fill = p.subtle;
        v.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.border);
        ctx.set_visuals(v);
        ctx.style_mut(|s| {
            s.spacing.item_spacing = Vec2::new(8.0, 7.0);
            s.spacing.button_padding = Vec2::new(10.0, 5.0);
            s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.5));
            s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
            s.text_styles.insert(egui::TextStyle::Heading, FontId::proportional(22.0));
        });
    }

    // ---------- background work ----------

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.versions_rx {
            if let Ok(v) = rx.try_recv() {
                if !v.is_empty() {
                    self.versions = v;
                }
                self.versions_rx = None;
            }
        }
        if let Some(rx) = &self.popular_rx {
            if let Ok(list) = rx.try_recv() {
                if !list.is_empty() {
                    self.popular_tex = list
                        .iter()
                        .map(|m| m.icon.as_ref().map(|(w, h, px)| ctx.load_texture(format!("icon-{}", m.title), egui::ColorImage::from_rgba_unmultiplied([*w, *h], px), egui::TextureOptions::LINEAR)))
                        .collect();
                    self.popular = list;
                }
                self.popular_rx = None;
            }
        }
        if let Some(rx) = &self.models_rx {
            if let Ok(r) = rx.try_recv() {
                match r {
                    Ok(m) => {
                        self.status = Some((true, format!("{} modelos encontrados. Escolha um na lista.", m.len())));
                        self.models = m;
                    }
                    Err(e) => self.status = Some((false, e)),
                }
                self.models_rx = None;
            }
        }
        if let Some(rx) = &self.test_rx {
            if let Ok(r) = rx.try_recv() {
                self.status = Some(match r {
                    Ok(t) => (true, format!("Funcionou! A IA respondeu: {}", t.chars().take(120).collect::<String>())),
                    Err(e) => (false, e),
                });
                self.test_rx = None;
            }
        }
        if let Some(rx) = &self.cli_probe_rx {
            let mut disconnected = false;
            loop {
                match rx.try_recv() {
                    Ok(st) => {
                        if let Some(existing) = self.cli_statuses.iter_mut().find(|s| s.id == st.id) {
                            *existing = st;
                        } else {
                            self.cli_statuses.push(st);
                        }
                        // If the person hasn't set up any API key or CLI yet, auto-pick a logged-in CLI!
                        if !self.settings.ai_ready() {
                            if let Some(first_ready) = self
                                .cli_statuses
                                .iter()
                                .find(|s| s.installed && s.logged_in)
                                .or_else(|| self.cli_statuses.iter().find(|s| s.installed))
                            {
                                self.settings.provider = first_ready.id.clone();
                                self.cli_selected = first_ready.id.clone();
                                self.settings_api_tab = false;
                            }
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if disconnected {
                self.cli_probe_rx = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
        if let Some(rx) = &self.cli_models_rx {
            let mut disconnected = false;
            let mut updated_any = false;
            loop {
                match rx.try_recv() {
                    Ok((pid, list)) => {
                        self.cli_models_catalog.insert(pid, list);
                        updated_any = true;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if updated_any && self.screenshot.is_none() {
                storage::save_cli_models_cache(&self.cli_models_catalog);
            }
            if disconnected {
                self.cli_models_rx = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(160));
            }
        }
        if let Some(rx) = &self.cli_update_rx {
            if let Ok(r) = rx.try_recv() {
                self.status = Some(match r {
                    Ok(msg) => (true, msg),
                    Err(e) => (false, e),
                });
                self.cli_update_rx = None;
                self.trigger_cli_probe();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(180));
            }
        }
        let mut finished = false;
        if let Some(run) = &self.running {
            let id = run.chat_id.clone();
            while let Ok(ev) = run.rx.try_recv() {
                let Some(chat) = self.chats.iter_mut().find(|c| c.id == id) else { continue };
                match ev {
                    Event::Text(t) => chat.items.push(Item::Assistant(t)),
                    Event::ToolStart { label } => chat.items.push(Item::Tool { label, ok: None, detail: String::new() }),
                    Event::ToolEnd { ok, detail } => {
                        if let Some(Item::Tool { ok: o, detail: d, .. }) = chat.items.iter_mut().rev().find(|i| matches!(i, Item::Tool { ok: None, .. })) {
                            *o = Some(ok);
                            *d = detail;
                        }
                        self.progress = None;
                    }
                    Event::Progress(p) => self.progress = Some(p),
                    Event::Done { history, note } => {
                        chat.history = history;
                        if let Some(n) = note {
                            chat.items.push(Item::Notice(n));
                        }
                        finished = true;
                    }
                    Event::Failed { history, error } => {
                        chat.history = history;
                        chat.items.push(Item::Error(error));
                        finished = true;
                    }
                }
                self.scroll_to_bottom = true;
                if finished {
                    for i in chat.items.iter_mut() {
                        if let Item::Tool { ok: o @ None, .. } = i {
                            *o = Some(false);
                        }
                    }
                    storage::save_chat(chat);
                    break;
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
        if finished {
            self.running = None;
            self.progress = None;
            self.installed = None;
            self.detection = None;
        }
    }

    fn attach_path(&mut self, path: &std::path::Path) {
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(|s| s.to_string()) else { return };
        let path_str = path.to_string_lossy().to_string();
        if self.attachments.iter().any(|a| a.path == path_str) {
            return;
        }
        let low = name.to_lowercase();
        let is_mrpack = low.ends_with(".mrpack");
        let is_text = low.ends_with(".txt")
            || low.ends_with(".log")
            || low.ends_with(".toml")
            || low.ends_with(".json")
            || low.ends_with(".cfg")
            || low.ends_with(".properties")
            || low.ends_with(".yml")
            || low.ends_with(".yaml")
            || low.ends_with(".snbt");
        let content = if is_text {
            std::fs::read_to_string(path).ok().map(|raw| {
                // Keep tail for logs/crash reports (capped ~12 KB) so errors at the bottom are preserved
                let chars: Vec<char> = raw.chars().collect();
                if chars.len() <= 12_000 {
                    raw
                } else if low.ends_with(".log") {
                    let tail: String = chars[chars.len() - 12_000..].iter().collect();
                    format!("...[início omitido]...\n{tail}")
                } else {
                    let head: String = chars[..12_000].iter().collect();
                    format!("{head}\n...[restante omitido]...")
                }
            })
        } else {
            None
        };
        self.attachments.push(ChatAttachment { name, path: path_str, is_mrpack, content });
    }

    fn send(&mut self, text: String) {
        let mut text = text.trim().to_string();
        let attached = std::mem::take(&mut self.attachments);
        if text.is_empty() && attached.is_empty() {
            return;
        }
        if self.running.is_some() {
            self.attachments = attached;
            return;
        }
        if !self.ai_ready_live() {
            self.attachments = attached;
            self.view = View::Settings;
            self.status = Some((false, "Conecte um provedor (ChatGPT, Claude, Gemini…) ou configure sua IA antes de conversar.".into()));
            return;
        }
        if text.is_empty() {
            if attached.iter().any(|a| a.is_mrpack) {
                text = "Analise este modpack (.mrpack) anexado e me diga se quer importar.".into();
            } else {
                text = "Analise o arquivo anexado e me diga o que aconteceu ou como resolver.".into();
            }
        }
        let mut visible_msg = text.clone();
        let mut model_msg = text.clone();
        if !attached.is_empty() {
            let names: Vec<&str> = attached.iter().map(|a| a.name.as_str()).collect();
            visible_msg.push_str(&format!("\n\nAnexos: {}", names.join(", ")));
            for a in &attached {
                if let Some(body) = &a.content {
                    model_msg.push_str(&format!(
                        "\n\n<attached_file name=\"{}\" path=\"{}\">\n{}\n</attached_file>",
                        a.name, a.path, body
                    ));
                } else {
                    model_msg.push_str(&format!(
                        "\n\n<attached_file name=\"{}\" path=\"{}\" type=\"{}\" />",
                        a.name,
                        a.path,
                        if a.is_mrpack { "mrpack" } else { "binary" }
                    ));
                }
            }
        }
        let cfg = self.ai_config();
        let prefs = self.prefs();
        let chat = &mut self.chats[self.current];
        if chat.items.is_empty() {
            chat.title = text.chars().take(42).collect::<String>();
            if text.chars().count() > 42 {
                chat.title.push('…');
            }
        }
        chat.items.push(Item::User(visible_msg));
        let (tx, rx) = channel();
        let abort = Arc::new(AtomicBool::new(false));
        let input = RunInput {
            cfg,
            history: chat.history.clone(),
            user_message: model_msg,
            mc_version: self.settings.mc_version.clone(),
            loader: self.settings.loader.clone(),
            mode: self.mode.clone(),
            ctx: ToolCtx { prefs },
        };
        self.running = Some(Running { rx, abort: abort.clone(), chat_id: chat.id.clone() });
        storage::save_chat(chat);
        agent::spawn(input, tx, abort);
        self.scroll_to_bottom = true;
    }

    fn new_chat(&mut self) {
        if self.chats[self.current].items.is_empty() {
            self.view = View::Chat;
            return;
        }
        self.chats.insert(0, Chat::new());
        self.current = 0;
        self.view = View::Chat;
    }

    // ---------- header (top bar, like the original's) ----------

    fn header(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        let full = ui.max_rect();
        draw_brand(ui, full.center(), &p, self.brand_tex.as_ref());
        ui.horizontal_centered(|ui| {
            let in_settings = self.view == View::Settings;
            let gear = egui::Button::new(RichText::new("⚙").size(16.0).color(if in_settings { p.accent } else { p.muted }))
                .fill(if in_settings { p.subtle } else { Color32::TRANSPARENT })
                .stroke(Stroke::NONE)
                .corner_radius(8)
                .min_size(Vec2::splat(32.0));
            if ui.add(gear).on_hover_text("Configurações").clicked() {
                self.view = if in_settings { View::Chat } else { View::Settings };
            }
            ui.add_space(2.0);
            egui::Frame::new().fill(p.soft).stroke(Stroke::new(1.0_f32, p.border_soft)).corner_radius(10).inner_margin(egui::Margin::same(3)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (label, v) in [("Chat", View::Chat), ("Instalados", View::Installed), ("Portar", View::Port), ("Servidor", View::Server), ("Missões", View::Quests)] {
                        let sel = self.view == v;
                        let b = egui::Button::new(RichText::new(label).size(13.0).color(if sel { p.text } else { p.muted }))
                            .fill(if sel { p.border } else { Color32::TRANSPARENT })
                            .stroke(Stroke::NONE)
                            .corner_radius(7)
                            .min_size(Vec2::new(0.0, 28.0));
                        if ui.add(b).clicked() {
                            if v != self.view && matches!(v, View::Installed | View::Port | View::Quests | View::Server) {
                                self.installed = None;
                                self.detection = None;
                                if v == View::Quests {
                                    self.quests.scanned.clear();
                                }
                            }
                            self.view = v;
                        }
                    }
                });
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let empty = self.chats[self.current].items.is_empty() && self.view == View::Chat;
                let nb = egui::Button::new(RichText::new("Nova conversa").size(13.5).color(if empty { p.muted } else { p.text }))
                    .fill(p.soft)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(8)
                    .min_size(Vec2::new(0.0, 30.0));
                if ui.add(nb).clicked() {
                    self.new_chat();
                }
                let hb = egui::Button::new(RichText::new("      Histórico").size(13.5))
                    .fill(if self.show_history { p.subtle } else { Color32::TRANSPARENT })
                    .stroke(Stroke::NONE)
                    .corner_radius(8)
                    .min_size(Vec2::new(0.0, 30.0));
                let r = ui.add(hb);
                // a small clock, drawn (no icon font needed)
                let c = r.rect.left_center() + Vec2::new(17.0, 0.0);
                let s = Stroke::new(1.3_f32, p.muted);
                ui.painter().circle_stroke(c, 5.5, s);
                ui.painter().line_segment([c, c + Vec2::new(0.0, -3.5)], s);
                ui.painter().line_segment([c, c + Vec2::new(2.5, 0.0)], s);
                if r.clicked() {
                    self.show_history = !self.show_history;
                }
            });
        });
        ui.painter().line_segment(
            [egui::pos2(full.min.x, full.max.y - 0.5), egui::pos2(full.max.x, full.max.y - 0.5)],
            Stroke::new(1.0_f32, p.border_soft),
        );
    }

    /// Context selectors integrated into the message composer.
    fn version_bar(&mut self, ui: &mut egui::Ui, p: &Palette) {
        if self.detection.is_none() {
            self.detection = Some(minecraft::detect_profiles(&minecraft::resolve_env(&self.prefs())));
            self.installed = None;
        }
        let mut setups: Vec<(String, String)> = vec![];
        if let Some(d) = &self.detection {
            for pr in &d.profiles {
                if let Some(v) = &pr.mc_version {
                    let key = (v.clone(), pr.loader.clone());
                    if !setups.contains(&key) {
                        setups.push(key);
                    }
                }
            }
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.label(RichText::new("Versão:").size(12.0).color(p.muted));
            let v_text = if self.settings.mc_version.is_empty() { "Auto".to_string() } else { self.settings.mc_version.clone() };
            egui::ComboBox::from_id_salt("mcver").width(82.0).height(380.0).selected_text(v_text).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.settings.mc_version, String::new(), "Auto");
                if !setups.is_empty() {
                    ui.label(RichText::new("SUAS INSTALAÇÕES").size(10.5).color(p.muted));
                    for (v, l) in &setups {
                        let sel = self.settings.mc_version == *v && self.settings.loader == *l;
                        if ui.selectable_label(sel, format!("{v} · {}", loader_label(l))).clicked() {
                            self.settings.mc_version = v.clone();
                            self.settings.loader = l.clone();
                        }
                    }
                }
                ui.label(RichText::new("TODAS AS VERSÕES").size(10.5).color(p.muted));
                for v in &self.versions {
                    ui.selectable_value(&mut self.settings.mc_version, v.clone(), v);
                }
            });
            ui.add_space(4.0);
            ui.label(RichText::new("Loader:").size(12.0).color(p.muted));
            egui::ComboBox::from_id_salt("loader").width(74.0).selected_text(loader_label(&self.settings.loader)).show_ui(ui, |ui| {
                for id in ["", "fabric", "forge", "neoforge", "quilt"] {
                    ui.selectable_value(&mut self.settings.loader, id.to_string(), loader_label(id));
                }
            });
            ui.add_space(4.0);
            ui.label(RichText::new("Modo:").size(12.0).color(p.muted));
            egui::ComboBox::from_id_salt("mode").width(78.0).selected_text(mode_label(&self.mode)).show_ui(ui, |ui| {
                for (id, label, _) in MODES {
                    ui.selectable_value(&mut self.mode, id.to_string(), *label);
                }
            });
        });
    }
    fn history_window(&mut self, ctx: &egui::Context) {
        if !self.show_history {
            return;
        }
        let p = self.pal();
        let mut open = true;
        let mut select = None;
        let mut delete = None;
        egui::Window::new("Histórico")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::RIGHT_TOP, [-16.0, 64.0])
            .show(ctx, |ui| {
                ui.set_width(330.0);
                let any = self.chats.iter().any(|c| !c.items.is_empty());
                if !any {
                    ui.label(RichText::new("Nenhuma conversa ainda.").color(p.muted));
                }
                egui::ScrollArea::vertical().max_height(440.0).show(ui, |ui| {
                    for (i, c) in self.chats.iter().enumerate() {
                        if c.items.is_empty() {
                            continue;
                        }
                        ui.horizontal(|ui| {
                            let w = ui.available_width() - 26.0;
                            let resp = ui.add_sized([w, 28.0], egui::Button::new(RichText::new(&c.title).size(13.5)).selected(i == self.current).wrap_mode(egui::TextWrapMode::Truncate));
                            if resp.clicked() {
                                select = Some(i);
                            }
                            if ui.add(egui::Button::new(RichText::new("✖").size(11.0).color(p.muted)).frame(false)).on_hover_text("Apagar conversa").clicked() {
                                delete = Some(i);
                            }
                        });
                    }
                });
            });
        if let Some(i) = select {
            self.current = i;
            self.view = View::Chat;
            self.scroll_to_bottom = true;
            open = false;
        }
        if let Some(i) = delete {
            let running_here = self.running.as_ref().map(|r| r.chat_id == self.chats[i].id).unwrap_or(false);
            if !running_here {
                let current_id = self.chats[self.current].id.clone();
                storage::delete_chat(&self.chats[i].id);
                self.chats.remove(i);
                if !self.chats.iter().any(|c| c.items.is_empty()) {
                    self.chats.insert(0, Chat::new());
                }
                self.current = self.chats.iter().position(|c| c.id == current_id).unwrap_or(0);
            }
        }
        self.show_history = open;
    }

    // ---------- chat ----------

    fn chat_view(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        let empty = self.chats[self.current].items.is_empty();
        let viewport_h = ui.available_height();
        let mut picked = None;
        let running_here = self.running.as_ref().map(|r| r.chat_id == self.chats[self.current].id).unwrap_or(false);
        egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(!empty).show(ui, |ui| {
            let width = ui.available_width().min(if empty { 920.0 } else { 820.0 });
            let pad = ((ui.available_width() - width) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    if empty {
                        picked = self.home(ui, width, viewport_h);
                        return;
                    }
                    ui.add_space(14.0);
                    let items = self.chats[self.current].items.clone();
                    for item in &items {
                        draw_item(ui, item, &p, width);
                        ui.add_space(6.0);
                    }
                    if running_here {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().color(p.accent));
                            let t = self.progress.clone().unwrap_or_else(|| "Pensando…".into());
                            ui.label(RichText::new(t).color(p.muted));
                        });
                    }
                    ui.add_space(12.0);
                    if self.scroll_to_bottom {
                        ui.scroll_to_cursor(Some(Align::BOTTOM));
                        self.scroll_to_bottom = false;
                    }
                });
            });
        });
        if let Some(s) = picked {
            if s == PORT_CHIP || s == SHARE_CHIP {
                self.port.tab = if s == SHARE_CHIP { PortTab::Share } else { PortTab::Port };
                self.view = View::Port;
                self.detection = None;
            } else {
                self.send(s);
            }
        }
    }

    /// Empty chat layout: headline, shared composer, clean suggestions and popular mods.
    fn home(&mut self, ui: &mut egui::Ui, width: f32, viewport_h: f32) -> Option<String> {
        let p = self.pal();
        let mut picked = None;
        ui.add_space(((viewport_h - 600.0) * 0.5).clamp(10.0, 110.0));
        let word = match MODES.iter().find(|m| m.0 == self.mode && !m.0.is_empty()) {
            Some(m) => m.2,
            None => {
                let t = ui.input(|i| i.time);
                let rem = (3.0 - (t % 3.0)).max(0.05);
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(rem));
                ROTATING[((t / 3.0) as usize) % ROTATING.len()]
            }
        };
        ui.vertical_centered(|ui| {
            let mut job = egui::text::LayoutJob::default();
            let f = |c: Color32| TextFormat { font_id: FontId::proportional(32.0), color: c, ..Default::default() };
            match self.mode.as_str() {
                "custom_pack" => {
                    job.append("Qual ", 0.0, f(p.text));
                    job.append(word, 0.0, f(p.accent));
                    job.append(" você quer montar?", 0.0, f(p.text));
                }
                "settings" => {
                    job.append("Quais ", 0.0, f(p.text));
                    job.append(word, 0.0, f(p.accent));
                    job.append(" você quer ajustar?", 0.0, f(p.text));
                }
                "crash" => {
                    job.append("Qual ", 0.0, f(p.text));
                    job.append(word, 0.0, f(p.accent));
                    job.append(" você quer corrigir?", 0.0, f(p.text));
                }
                _ => {
                    job.append("Quais ", 0.0, f(p.text));
                    job.append(word, 0.0, f(p.accent));
                    job.append(" você quer instalar?", 0.0, f(p.text));
                }
            }
            ui.label(job);
            ui.add_space(2.0);
            ui.label(RichText::new("É só descrever como você quer mudar o Minecraft...").size(14.5).color(p.muted));
        });
        ui.add_space(20.0);
        self.composer(ui, &p);
        ui.add_space(16.0);

        let font = FontId::proportional(13.0);
        let gap = 8.0;
        let max_row = width.min(820.0);
        let mut rows: Vec<(Vec<(&str, &str, f32)>, f32)> = vec![];
        for s in SUGGESTIONS {
            let label = if *s == PORT_CHIP { "Portar meu modpack para versão nova" } else { *s };
            let w = ui.fonts(|f| f.layout_no_wrap(label.to_string(), font.clone(), p.secondary).size().x) + 30.0;
            match rows.last_mut() {
                Some((items, rw)) if *rw + gap + w <= max_row => {
                    items.push((s, label, w));
                    *rw += gap + w;
                }
                _ => rows.push((vec![(s, label, w)], w)),
            }
        }
        for (items, rw) in rows {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.add_space(((width - rw) / 2.0).max(0.0));
                for (s, label, w) in items {
                    let button = egui::Button::new(RichText::new(label).font(font.clone()).color(p.secondary))
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(17)
                        .min_size(Vec2::new(w, 34.0));
                    if ui.add(button).clicked() {
                        picked = Some((*s).to_string());
                    }
                }
            });
            ui.add_space(2.0);
        }

        ui.add_space(18.0);
        let cols = 4;
        let block = width.min(920.0);
        let lead = ((width - block) / 2.0).max(0.0);
        let cw = (block - (cols - 1) as f32 * 12.0) / cols as f32;
        ui.horizontal(|ui| {
            ui.add_space(lead);
            let mut job = egui::text::LayoutJob::default();
            job.append("POPULARES", 0.0, TextFormat { font_id: FontId::proportional(11.5), color: p.muted, extra_letter_spacing: 1.0, ..Default::default() });
            ui.label(job);
        });
        ui.add_space(6.0);
        let list = self.popular.clone();
        for (r, chunk) in list.chunks(cols).enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.add_space(lead);
                for (c, m) in chunk.iter().enumerate() {
                    let tex = self.popular_tex.get(r * cols + c).and_then(|t| t.as_ref());
                    if popular_card(ui, m, tex, Vec2::new(cw, 158.0), &p) {
                        picked = Some(format!("Instale o {}", m.title));
                    }
                }
            });
            ui.add_space(6.0);
        }
        ui.add_space(14.0);
        picked
    }
    /// Shared clean composer for the home screen and an active conversation.
    fn composer(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let ready = self.ai_ready_live();
        let is_cli = self.settings.format() == storage::ApiFormat::Cli;
        let current_chat_id = &self.chats[self.current].id;
        let running_here = self.running.as_ref().map(|r| &r.chat_id == current_chat_id).unwrap_or(false);
        let width = ui.available_width().min(780.0);
        let mut send_now = false;
        let mut stop_now = false;
        let mut toggle_switcher = false;
        let mut pill_rect = egui::Rect::NOTHING;

        ui.vertical_centered(|ui| {
            let id = egui::Id::new("composer_input");
            let focused = ui.memory(|m| m.has_focus(id));
            let edge = if focused { p.border_focus } else { p.border };
            let mut te_rect = egui::Rect::NOTHING;
            let mut divider_y = 0.0_f32;
            let frame_resp = egui::Frame::new()
                .fill(p.soft)
                .stroke(Stroke::new(1.0_f32, edge))
                .corner_radius(20)
                .inner_margin(egui::Margin { left: 16, right: 14, top: 12, bottom: 10 })
                .show(ui, |ui| {
                    ui.set_width((width - 30.0).max(260.0));
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        if focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
                            send_now = true;
                        }
                        if !self.attachments.is_empty() {
                            let mut remove_att: Option<usize> = None;
                            ui.horizontal_wrapped(|ui| {
                                for (i, att) in self.attachments.iter().enumerate() {
                                    egui::Frame::new()
                                        .fill(p.subtle)
                                        .stroke(Stroke::new(1.0_f32, p.border))
                                        .corner_radius(CornerRadius::same(8))
                                        .inner_margin(egui::Margin::symmetric(8, 3))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 5.0;
                                                ui.label(RichText::new(&att.name).size(12.0).color(p.secondary));
                                                if ui.add(egui::Button::new(RichText::new("×").size(12.5).color(p.muted)).frame(false)).clicked() {
                                                    remove_att = Some(i);
                                                }
                                            });
                                        });
                                }
                            });
                            if let Some(i) = remove_att {
                                self.attachments.remove(i);
                            }
                            ui.add_space(4.0);
                        }
                        let te = ui.add(
                            egui::TextEdit::multiline(&mut self.input)
                                .id(id)
                                .hint_text(RichText::new("Diga quais mods você quer...").color(p.muted))
                                .desired_rows(2)
                                .min_size(Vec2::new(0.0, 58.0))
                                .frame(false)
                                .desired_width(f32::INFINITY)
                                .font(FontId::proportional(15.0)),
                        );
                        te_rect = te.rect;
                        ui.add_space(8.0);
                        divider_y = ui.cursor().top();
                        ui.painter().line_segment(
                            [ui.cursor().left_top(), egui::pos2(ui.cursor().right(), ui.cursor().top())],
                            Stroke::new(1.0_f32, p.border_soft),
                        );
                        ui.add_space(7.0);
                        ui.horizontal(|ui| {
                            // Compact attach button (+ file picker for crash logs, configs, or .mrpack)
                            #[cfg(any(windows, target_os = "macos"))]
                            {
                                let (att_rect, att_resp) = ui.allocate_exact_size(Vec2::splat(26.0), egui::Sense::click());
                                if att_resp.hovered() {
                                    ui.painter().rect_filled(att_rect, CornerRadius::same(7), p.subtle);
                                }
                                let c = att_rect.center();
                                let col = if att_resp.hovered() { p.text } else { p.muted };
                                ui.painter().line_segment([c - Vec2::new(5.0, 0.0), c + Vec2::new(5.0, 0.0)], Stroke::new(1.6_f32, col));
                                ui.painter().line_segment([c - Vec2::new(0.0, 5.0), c + Vec2::new(0.0, 5.0)], Stroke::new(1.6_f32, col));
                                if att_resp
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text("Anexar log de crash, config ou .mrpack (ou arraste para a janela)")
                                    .clicked()
                                {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .set_title("Anexar arquivo ao chat")
                                        .add_filter("Logs, configs e modpacks", &["txt", "log", "mrpack", "toml", "json", "cfg", "properties", "snbt"])
                                        .pick_file()
                                    {
                                        self.attach_path(&path);
                                    }
                                }
                                ui.add_space(2.0);
                            }
                            self.version_bar(ui, p);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let can_send = (!self.input.trim().is_empty() || !self.attachments.is_empty()) && self.running.is_none();
                                let (send_rect, send_resp) = ui.allocate_exact_size(Vec2::splat(34.0), egui::Sense::click());
                                let send_fill = if can_send { hex(0x3a3a42) } else { hex(0x2b2b32) };
                                ui.painter().circle_filled(send_rect.center(), 17.0, send_fill);
                                if running_here {
                                    ui.painter().rect_filled(egui::Rect::from_center_size(send_rect.center(), Vec2::splat(10.0)), CornerRadius::same(2), p.text);
                                } else {
                                    let c = send_rect.center();
                                    let stroke = Stroke::new(2.0_f32, if can_send { p.text } else { p.muted });
                                    ui.painter().line_segment([c + Vec2::new(0.0, 6.0), c + Vec2::new(0.0, -6.0)], stroke);
                                    ui.painter().line_segment([c + Vec2::new(-5.0, -1.0), c + Vec2::new(0.0, -6.0)], stroke);
                                    ui.painter().line_segment([c + Vec2::new(5.0, -1.0), c + Vec2::new(0.0, -6.0)], stroke);
                                }
                                if send_resp.clicked() {
                                    if running_here { stop_now = true; } else if can_send { send_now = true; }
                                }
                                ui.add_space(4.0);

                                let c = self.settings.current();
                                let label = if ready {
                                    if is_cli {
                                        let short = match self.settings.provider.as_str() {
                                            "cli_gemini" => "Gemini",
                                            "cli_claude" => "Claude",
                                            "cli_chatgpt" => "ChatGPT",
                                            "cli_opencode" => "OpenCode",
                                            _ => storage::preset(&self.settings.provider).label,
                                        };
                                        let model = self.cli_model_display_label(&self.settings.provider, &c.model);
                                        let effort = c.effort.trim();
                                        if effort.is_empty() { format!("{short} · {model}") }
                                        else { format!("{short} · {model} · {}", crate::cli::effort_label(&self.settings.provider, effort)) }
                                    } else {
                                        let model = c.model.trim();
                                        if model.is_empty() { storage::preset(&self.settings.provider).label.to_string() }
                                        else { format!("{} · {model}", storage::preset(&self.settings.provider).label) }
                                    }
                                } else {
                                    "Conectar minha IA".to_string()
                                };
                                let text = clipped(ui, &label, 12.0, p.secondary, 178.0, 1, false);
                                let ai_width = text.size().x + if ready && is_cli { 48.0 } else { 36.0 };
                                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ai_width.max(138.0), 30.0), egui::Sense::click());
                                pill_rect = rect;
                                if resp.hovered() || self.show_ai_switcher {
                                    ui.painter().rect_filled(rect, CornerRadius::same(8), p.subtle);
                                }
                                let mut x = rect.min.x + 8.0;
                                if ready && is_cli {
                                    draw_cli_icon(ui.painter(), egui::pos2(x + 8.0, rect.center().y), &self.settings.provider, p);
                                    x += 22.0;
                                } else {
                                    ui.painter().circle_filled(egui::pos2(x + 4.0, rect.center().y), 3.0, if ready { p.secondary } else { p.muted });
                                    x += 12.0;
                                }
                                ui.painter().galley(egui::pos2(x, rect.center().y - text.size().y / 2.0), text, p.secondary);
                                ui.painter().text(egui::pos2(rect.right() - 10.0, rect.center().y), egui::Align2::CENTER_CENTER, "›", FontId::proportional(15.0), p.muted);
                                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Escolher provedor, modelo e esforço").clicked() {
                                    toggle_switcher = true;
                                }
                            });
                        });
                    });
                });
            // Clicking anywhere in the upper composer padding (above the divider) also focuses the input.
            let upper = egui::Rect::from_min_max(frame_resp.response.rect.min, egui::pos2(frame_resp.response.rect.max.x, divider_y));
            if ui.input(|i| i.pointer.primary_clicked()) {
                if let Some(pos) = ui.ctx().pointer_interact_pos() {
                    if upper.contains(pos) && !te_rect.contains(pos) && !self.show_ai_switcher {
                        ui.memory_mut(|m| m.request_focus(id));
                    }
                }
            }
        });

        if toggle_switcher {
            self.show_ai_switcher = !self.show_ai_switcher;
            if self.show_ai_switcher {
                if crate::cli::cli_spec(&self.settings.provider).is_some() {
                    self.picker_provider = self.settings.provider.clone();
                } else if self.picker_provider.is_empty() {
                    self.picker_provider = "cli_gemini".into();
                }
                self.picker_search.clear();
            }
        }
        if self.show_ai_switcher && self.draw_ai_picker_popup(ui.ctx(), p, pill_rect) {
            self.view = View::Settings;
        }
        if stop_now {
            if let Some(r) = &self.running { r.abort.store(true, Ordering::SeqCst); }
        }
        if send_now && self.running.is_none() {
            let t = std::mem::take(&mut self.input);
            self.send(t);
        }
    }
    /// OpenBots-style floating model & provider picker popup:
    /// left icon rail (provider icons + `+`), right model search + radio list + bottom `Esforço` selector.
    /// Returns `true` when the user clicks `+` to open Settings.
    fn draw_ai_picker_popup(&mut self, ctx: &egui::Context, p: &Palette, pill_rect: egui::Rect) -> bool {
        let mut go_settings = false;
        let mut close_now = ctx.input(|i| i.key_pressed(egui::Key::Escape));

        let rail_order: &[&str] = &["cli_claude", "cli_chatgpt", "cli_opencode", "cli_gemini"];
        let has_other = !self.settings.favorites.is_empty() || !self.settings.ready_providers().is_empty();
        if self.picker_provider.is_empty() || (self.picker_provider == "__other" && !has_other) {
            self.picker_provider = if crate::cli::cli_spec(&self.settings.provider).is_some() {
                self.settings.provider.clone()
            } else {
                "cli_gemini".into()
            };
        }

        let screen = ctx.screen_rect();
        // Open below the AI button on the centered home composer, and above it when docked at the bottom of a chat.
        let open_below = pill_rect.top() < 430.0 && (screen.max.y - pill_rect.bottom()) > 320.0;
        let (anchor, popup_offset) = if open_below {
            (
                egui::Align2::RIGHT_TOP,
                Vec2::new(pill_rect.right() - screen.max.x, pill_rect.bottom() - screen.min.y + 8.0),
            )
        } else {
            (
                egui::Align2::RIGHT_BOTTOM,
                Vec2::new(pill_rect.right() - screen.max.x, pill_rect.top() - screen.max.y - 8.0),
            )
        };
        let area_resp = egui::Area::new(egui::Id::new("ai_picker_popup"))
            .order(egui::Order::Foreground)
            .anchor(anchor, popup_offset)
            .show(ctx, |ui| {
                let frame = egui::Frame::new()
                    .fill(p.soft)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::same(0))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 8],
                        blur: 24,
                        spread: 0,
                        color: Color32::from_black_alpha(if self.settings.dark { 140 } else { 40 }),
                    });
                frame.show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;

                        // ---------- Left icon rail ----------
                        egui::Frame::new()
                            .inner_margin(egui::Margin::symmetric(6, 10))
                            .show(ui, |ui| {
                                ui.set_width(40.0);
                                ui.vertical_centered(|ui| {
                                    ui.spacing_mut().item_spacing.y = 6.0;
                                    for &pid in rail_order {
                                        let selected = self.picker_provider == pid;
                                        let st = self.cli_statuses.iter().find(|s| s.id == pid);
                                        let installed = st.map(|s| s.installed).unwrap_or(false);
                                        let logged = st.map(|s| s.logged_in).unwrap_or(false);
                                        let label = match pid {
                                            "cli_claude" => "Claude",
                                            "cli_chatgpt" => "ChatGPT",
                                            "cli_opencode" => "OpenCode",
                                            "cli_gemini" => "Gemini (Antigravity)",
                                            _ => pid,
                                        };
                                        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(36.0), egui::Sense::click());
                                        let painter = ui.painter();
                                        if selected {
                                            painter.rect(
                                                rect,
                                                CornerRadius::same(10),
                                                p.subtle,
                                                Stroke::new(1.0_f32, p.border),
                                                egui::StrokeKind::Inside,
                                            );
                                        } else if resp.hovered() {
                                            painter.rect_filled(rect, CornerRadius::same(10), p.subtle.gamma_multiply(0.65));
                                        }
                                        draw_cli_icon(painter, rect.center(), pid, p);
                                        if installed {
                                            let dot_col = if logged { p.accent } else { hex(0xd99a2b) };
                                            painter.circle_filled(
                                                egui::pos2(rect.max.x - 6.0, rect.max.y - 6.0),
                                                3.0,
                                                dot_col,
                                            );
                                        }
                                        let tip = match st {
                                            Some(s) if s.installed => format!("{label} — {}", s.account),
                                            Some(_) => format!("{label} — não instalado"),
                                            None => label.to_string(),
                                        };
                                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                                            self.picker_provider = pid.to_string();
                                            self.picker_search.clear();
                                            self.picker_show_legacy = false;
                                        }
                                    }

                                    if has_other {
                                        let selected = self.picker_provider == "__other";
                                        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(36.0), egui::Sense::click());
                                        let painter = ui.painter();
                                        if selected {
                                            painter.rect(
                                                rect,
                                                CornerRadius::same(10),
                                                p.subtle,
                                                Stroke::new(1.0_f32, p.border),
                                                egui::StrokeKind::Inside,
                                            );
                                        } else if resp.hovered() {
                                            painter.rect_filled(rect, CornerRadius::same(10), p.subtle.gamma_multiply(0.65));
                                        }
                                        painter.text(
                                            rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            "★",
                                            FontId::proportional(16.0),
                                            if selected { p.accent } else { p.muted },
                                        );
                                        if resp
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text("Favoritos e chaves de API / IA local")
                                            .clicked()
                                        {
                                            self.picker_provider = "__other".into();
                                            self.picker_search.clear();
                                        }
                                    }

                                    // `+` button at bottom of rail -> opens Settings
                                    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(36.0), egui::Sense::click());
                                    let painter = ui.painter();
                                    if resp.hovered() {
                                        painter.rect_filled(rect, CornerRadius::same(10), p.subtle.gamma_multiply(0.7));
                                    }
                                    let c = rect.center();
                                    let st_col = if resp.hovered() { p.text } else { p.muted };
                                    painter.line_segment([c - Vec2::new(5.5, 0.0), c + Vec2::new(5.5, 0.0)], Stroke::new(1.6_f32, st_col));
                                    painter.line_segment([c - Vec2::new(0.0, 5.5), c + Vec2::new(0.0, 5.5)], Stroke::new(1.6_f32, st_col));
                                    if resp
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text("Conectar ou gerenciar provedores")
                                        .clicked()
                                    {
                                        go_settings = true;
                                        close_now = true;
                                    }
                                });
                            });

                        // Hairline vertical divider between rail and panel
                        let div_h = 398.0;
                        let (div_rect, _) = ui.allocate_exact_size(Vec2::new(1.0, div_h), egui::Sense::hover());
                        ui.painter().line_segment(
                            [egui::pos2(div_rect.min.x, div_rect.min.y), egui::pos2(div_rect.min.x, div_rect.max.y)],
                            Stroke::new(1.0_f32, p.border),
                        );

                        // ---------- Right panel (Header + Search + Models + Effort footer) ----------
                        let panel_w = 310.0;
                        ui.vertical(|ui| {
                            ui.set_width(panel_w);
                            ui.spacing_mut().item_spacing.y = 0.0;

                            let pid = self.picker_provider.clone();
                            if pid == "__other" {
                                // Favorites & API / Local providers panel
                                egui::Frame::new()
                                    .inner_margin(egui::Margin::symmetric(14, 12))
                                    .show(ui, |ui| {
                                        ui.set_width(panel_w - 28.0);
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new("Favoritos e API").strong().size(15.5));
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if ui.small_button("×").clicked() {
                                                    close_now = true;
                                                }
                                            });
                                        });
                                        ui.label(RichText::new("Chaves de API, IA local e atalhos salvos").size(12.0).color(p.muted));
                                        ui.add_space(10.0);
                                        let cur_prov = self.settings.provider.clone();
                                        let cur_model = self.settings.current().model.trim().to_string();
                                        let favs = self.settings.favorites.clone();
                                        let ready_api = self.settings.ready_providers();
                                        let mut picked_fav: Option<storage::AiFavorite> = None;
                                        let mut picked_api: Option<String> = None;
                                        egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                                            if !favs.is_empty() {
                                                ui.label(RichText::new("FAVORITOS").size(10.5).color(p.muted));
                                                ui.add_space(4.0);
                                                for fav in &favs {
                                                    let active = fav.provider == cur_prov && fav.model == cur_model;
                                                    if draw_model_radio_row(ui, p, &fav.name, active, self.settings.dark) {
                                                        picked_fav = Some(fav.clone());
                                                    }
                                                }
                                                ui.add_space(8.0);
                                            }
                                            if !ready_api.is_empty() {
                                                ui.label(RichText::new("API / IA LOCAL").size(10.5).color(p.muted));
                                                ui.add_space(4.0);
                                                for (apid, albl, amodel) in &ready_api {
                                                    let active = *apid == cur_prov;
                                                    let txt = format!("{albl} · {amodel}");
                                                    if draw_model_radio_row(ui, p, &txt, active, self.settings.dark) {
                                                        picked_api = Some(apid.clone());
                                                    }
                                                }
                                            }
                                        });
                                        if let Some(f) = picked_fav {
                                            self.settings.apply_favorite(&f);
                                            close_now = true;
                                        }
                                        if let Some(apid) = picked_api {
                                            self.settings.provider = apid;
                                            close_now = true;
                                        }
                                    });
                            } else {
                                // CLI provider panel (exact OpenBots layout)
                                let st = self.cli_statuses.iter().find(|s| s.id == pid).cloned();
                                let installed = st.as_ref().map(|s| s.installed).unwrap_or(true);
                                let title = match pid.as_str() {
                                    "cli_gemini" => "Gemini",
                                    "cli_claude" => "Claude",
                                    "cli_chatgpt" => "ChatGPT",
                                    "cli_opencode" => "OpenCode",
                                    _ => "IA",
                                };
                                let subtitle = match &st {
                                    Some(s) if s.installed => {
                                        let ver = s.version.trim_start_matches('v');
                                        if ver.is_empty() {
                                            crate::cli::cli_runtime_name(&pid).to_string()
                                        } else {
                                            format!("{ver} ({})", crate::cli::cli_runtime_name(&pid))
                                        }
                                    }
                                    Some(_) => format!("Não instalado ({})", crate::cli::cli_runtime_name(&pid)),
                                    None => crate::cli::cli_runtime_name(&pid).to_string(),
                                };

                                // Top header + search + scrollable models
                                egui::Frame::new()
                                    .inner_margin(egui::Margin { left: 14, right: 14, top: 12, bottom: 8 })
                                    .show(ui, |ui| {
                                        ui.set_width(panel_w - 28.0);
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(title).strong().size(15.5));
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if ui.add(egui::Button::new(RichText::new("×").size(15.0).color(p.muted)).frame(false)).clicked() {
                                                    close_now = true;
                                                }
                                                let loading_models = self.cli_models_rx.is_some();
                                                if !loading_models && installed {
                                                    ui.add_space(8.0);
                                                    if ui
                                                        .add(egui::Button::new(RichText::new("⟳").size(13.5).color(p.muted)).frame(false))
                                                        .on_hover_text("Recarregar modelos disponíveis")
                                                        .clicked()
                                                    {
                                                        self.cli_models_rx = Some(crate::cli::fetch_live_models_stream());
                                                    }
                                                }
                                                if !installed {
                                                    if ui.small_button("Instalar").clicked() {
                                                        self.cli_selected = pid.clone();
                                                        go_settings = true;
                                                        close_now = true;
                                                    }
                                                }
                                            });
                                        });
                                        ui.add_space(1.0);
                                        ui.label(RichText::new(subtitle).size(12.0).color(p.muted));
                                        ui.add_space(9.0);

                                        // Search input ("Buscar modelos")
                                        egui::Frame::new()
                                            .fill(p.subtle)
                                            .stroke(Stroke::new(1.0_f32, p.border))
                                            .corner_radius(CornerRadius::same(8))
                                            .inner_margin(egui::Margin::symmetric(10, 6))
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::TextEdit::singleline(&mut self.picker_search)
                                                        .frame(false)
                                                        .hint_text("Buscar modelos")
                                                        .desired_width(panel_w - 50.0),
                                                );
                                            });
                                        ui.add_space(8.0);

                                        // Live models list (no fake hardcoded placeholders)
                                        let catalog = self.cli_models_for(&pid);
                                        let loading_now = catalog.is_empty() && self.cli_models_rx.is_some() && installed;
                                        let q = self.picker_search.trim().to_lowercase();
                                        let active_prov = self.settings.provider == pid;
                                        let saved_model = self
                                            .settings
                                            .providers
                                            .get(&pid)
                                            .map(|c| c.model.trim().to_string())
                                            .unwrap_or_default();

                                        let matches_q = |m: &crate::cli::CliModelOption| -> bool {
                                            q.is_empty()
                                                || m.label.to_lowercase().contains(&q)
                                                || m.id.to_lowercase().contains(&q)
                                        };
                                        let primary: Vec<&crate::cli::CliModelOption> =
                                            catalog.iter().filter(|m| !m.legacy && matches_q(m)).collect();
                                        let legacy: Vec<&crate::cli::CliModelOption> =
                                            catalog.iter().filter(|m| m.legacy && matches_q(m)).collect();

                                        let mut chosen_model: Option<String> = None;
                                        let is_model_selected = |m: &crate::cli::CliModelOption| -> bool {
                                            if !active_prov {
                                                return false;
                                            }
                                            if saved_model == m.id {
                                                return true;
                                            }
                                            if m.effort_variants.iter().any(|(_, v)| v == &saved_model) {
                                                return true;
                                            }
                                            if saved_model.is_empty() && primary.first().map(|f| f.id == m.id).unwrap_or(false) {
                                                return true;
                                            }
                                            false
                                        };

                                        egui::ScrollArea::vertical()
                                            .id_salt(("picker_models_scroll", &pid))
                                            .max_height(236.0)
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                ui.spacing_mut().item_spacing.y = 2.0;
                                                if loading_now {
                                                    ui.add_space(16.0);
                                                    ui.horizontal(|ui| {
                                                        ui.add(egui::Spinner::new().size(15.0).color(p.accent));
                                                        ui.add_space(6.0);
                                                        ui.label(RichText::new("Carregando modelos disponíveis…").size(13.0).color(p.muted));
                                                    });
                                                } else if !installed {
                                                    ui.add_space(10.0);
                                                    ui.label(
                                                        RichText::new(format!("Instale o CLI de {title} nas Configurações para ver os modelos reais."))
                                                            .size(13.0)
                                                            .color(p.muted),
                                                    );
                                                } else if primary.is_empty() && legacy.is_empty() {
                                                    ui.add_space(6.0);
                                                    ui.label(
                                                        RichText::new(if q.is_empty() {
                                                            "Nenhum modelo retornado pelo CLI."
                                                        } else {
                                                            "Nenhum modelo encontrado para essa busca."
                                                        })
                                                        .size(13.0)
                                                        .color(p.muted),
                                                    );
                                                }
                                                for m in &primary {
                                                    if draw_model_radio_row(ui, p, &m.label, is_model_selected(m), self.settings.dark) {
                                                        chosen_model = Some(m.id.clone());
                                                    }
                                                }
                                                if !legacy.is_empty() {
                                                    if !q.is_empty() {
                                                        for m in &legacy {
                                                            if draw_model_radio_row(ui, p, &m.label, is_model_selected(m), self.settings.dark) {
                                                                chosen_model = Some(m.id.clone());
                                                            }
                                                        }
                                                    } else {
                                                        ui.add_space(4.0);
                                                        let (lrect, lresp) = ui.allocate_exact_size(
                                                            Vec2::new(ui.available_width(), 28.0),
                                                            egui::Sense::click(),
                                                        );
                                                        let lp = ui.painter();
                                                        if lresp.hovered() {
                                                            lp.rect_filled(lrect, CornerRadius::same(7), p.subtle.gamma_multiply(0.7));
                                                        }
                                                        let lbl = lp.layout_no_wrap(
                                                            "Modelos anteriores".into(),
                                                            FontId::proportional(13.0),
                                                            p.muted,
                                                        );
                                                        let tx = lrect.min.x + 28.0;
                                                        lp.galley(egui::pos2(tx, lrect.center().y - lbl.size().y / 2.0), lbl.clone(), p.muted);
                                                        // Count pill
                                                        let cnt_txt = lp.layout_no_wrap(
                                                            legacy.len().to_string(),
                                                            FontId::proportional(11.0),
                                                            p.muted,
                                                        );
                                                        let pr = egui::Rect::from_min_size(
                                                            egui::pos2(tx + lbl.size().x + 8.0, lrect.center().y - 9.0),
                                                            Vec2::new((cnt_txt.size().x + 12.0).max(20.0), 18.0),
                                                        );
                                                        lp.rect_filled(pr, CornerRadius::same(9), p.subtle);
                                                        lp.galley(
                                                            egui::pos2(pr.center().x - cnt_txt.size().x / 2.0, pr.center().y - cnt_txt.size().y / 2.0),
                                                            cnt_txt,
                                                            p.muted,
                                                        );
                                                        // Painted chevron (v or ^) — crisp at every DPI, zero missing glyphs
                                                        let cc = egui::pos2(lrect.max.x - 14.0, lrect.center().y);
                                                        let cs = Stroke::new(1.5_f32, p.muted);
                                                        if self.picker_show_legacy {
                                                            lp.line_segment([cc + Vec2::new(-4.0, 2.0), cc + Vec2::new(0.0, -2.0)], cs);
                                                            lp.line_segment([cc + Vec2::new(0.0, -2.0), cc + Vec2::new(4.0, 2.0)], cs);
                                                        } else {
                                                            lp.line_segment([cc + Vec2::new(-4.0, -2.0), cc + Vec2::new(0.0, 2.0)], cs);
                                                            lp.line_segment([cc + Vec2::new(0.0, 2.0), cc + Vec2::new(4.0, -2.0)], cs);
                                                        }
                                                        if lresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                                            self.picker_show_legacy = !self.picker_show_legacy;
                                                        }
                                                        if self.picker_show_legacy {
                                                            for m in &legacy {
                                                                if draw_model_radio_row(ui, p, &m.label, is_model_selected(m), self.settings.dark) {
                                                                    chosen_model = Some(m.id.clone());
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            });

                                        if let Some(mid) = chosen_model {
                                            self.settings.provider = pid.clone();
                                            self.cli_selected = pid.clone();
                                            self.settings.providers.entry(pid.clone()).or_default().model = mid;
                                        }
                                    });

                                // Hairline horizontal divider before Esforço footer
                                let (hrect, _) = ui.allocate_exact_size(Vec2::new(panel_w, 1.0), egui::Sense::hover());
                                ui.painter().line_segment(
                                    [egui::pos2(hrect.min.x, hrect.min.y), egui::pos2(hrect.max.x, hrect.min.y)],
                                    Stroke::new(1.0_f32, p.border),
                                );

                                // Bottom Effort bar ("Esforço" + per-model real supported effort options)
                                egui::Frame::new()
                                    .inner_margin(egui::Margin::symmetric(14, 9))
                                    .show(ui, |ui| {
                                        ui.set_width(panel_w - 28.0);
                                        let catalog_for_eff = self.cli_models_for(&pid);
                                        let entry = self.settings.providers.entry(pid.clone()).or_default();
                                        let active_opt = catalog_for_eff
                                            .iter()
                                            .find(|m| {
                                                m.id == entry.model.trim()
                                                    || m.effort_variants.iter().any(|(_, v)| v == entry.model.trim())
                                            })
                                            .or_else(|| catalog_for_eff.first());
                                        let eff_opts = crate::cli::model_effort_options(&pid, active_opt);
                                        let before_eff = entry.effort.clone();
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new("Esforço").size(13.0).color(p.muted));
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if eff_opts.is_empty() {
                                                    ui.label(RichText::new("Não se aplica").size(12.5).color(p.muted));
                                                } else {
                                                    let cur_eff_lbl = eff_opts
                                                        .iter()
                                                        .find(|(k, _)| k == entry.effort.trim())
                                                        .map(|(_, v)| v.as_str())
                                                        .unwrap_or("Padrão");
                                                    egui::ComboBox::from_id_salt(("picker_effort", &pid))
                                                        .width(128.0)
                                                        .selected_text(RichText::new(cur_eff_lbl).strong().size(13.0))
                                                        .show_ui(ui, |ui| {
                                                            for (val, lbl) in &eff_opts {
                                                                ui.selectable_value(&mut entry.effort, val.clone(), lbl);
                                                            }
                                                        });
                                                }
                                            });
                                        });
                                        if before_eff != entry.effort && installed {
                                            self.settings.provider = pid.clone();
                                            self.cli_selected = pid.clone();
                                        }
                                    });
                            }
                        });
                    });
                });
            });

        // Close popup when clicking outside (unless a ComboBox dropdown inside it is currently open)
        let clicked_outside = ctx.input(|i| {
            if !i.pointer.primary_clicked() {
                return false;
            }
            if let Some(pos) = i.pointer.interact_pos() {
                !area_resp.response.rect.contains(pos) && !pill_rect.contains(pos)
            } else {
                false
            }
        });
        if clicked_outside && !ctx.memory(|m| m.any_popup_open()) {
            close_now = true;
        }
        if close_now {
            self.show_ai_switcher = false;
        }
        go_settings
    }

    // ---------- installed ----------

    fn installed_view(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        if self.detection.is_none() {
            self.detection = Some(minecraft::detect_profiles(&minecraft::resolve_env(&self.prefs())));
            self.installed = None;
        }
        let det = self.detection.as_ref().unwrap();
        let profiles_count = det.profiles.len();
        // options: (label, mods_dir, shaderpacks_dir, resourcepacks_dir, mc_version, loader)
        let mut options: Vec<(String, String, String, String, Option<String>, Option<String>)> = det
            .profiles
            .iter()
            .map(|pr| {
                (
                    pr.title(),
                    pr.mods_dir.clone(),
                    pr.shaderpacks_dir.clone(),
                    pr.resourcepacks_dir.clone(),
                    pr.mc_version.clone(),
                    Some(pr.loader.clone()),
                )
            })
            .collect();
        if !self.installed_custom_dir.trim().is_empty() {
            let gd = std::path::PathBuf::from(self.installed_custom_dir.trim());
            let name = gd.file_name().and_then(|n| n.to_str()).unwrap_or("Modpack");
            options.push((
                format!("{name} (pasta escolhida)"),
                gd.join("mods").to_string_lossy().to_string(),
                gd.join("shaderpacks").to_string_lossy().to_string(),
                gd.join("resourcepacks").to_string_lossy().to_string(),
                None,
                None,
            ));
        }
        options.push((
            "Pastas compartilhadas".into(),
            det.shared_mods_dir.clone(),
            det.shared_shaderpacks_dir.clone(),
            det.shared_resourcepacks_dir.clone(),
            None,
            None,
        ));
        if self.profile_idx >= options.len() {
            self.profile_idx = 0;
        }
        let (_, mods_dir, sh_dir, rp_dir, mut cur_mc, mut cur_loader) = options[self.profile_idx].clone();
        let cur_game_dir = std::path::Path::new(&mods_dir)
            .parent()
            .map(|x| x.to_string_lossy().to_string())
            .unwrap_or_default();
        if cur_mc.is_none() || cur_loader.is_none() {
            if let Ok((src, _, _)) = crate::port::local_info(&minecraft::resolve_env(&self.prefs()), &cur_game_dir, false) {
                if cur_mc.is_none() {
                    cur_mc = src.mc;
                }
                if cur_loader.is_none() {
                    cur_loader = src.loader;
                }
            }
        }
        if self.installed.is_none() {
            self.installed = Some(InstalledCache {
                mods: minecraft::list_files(&mods_dir, ".jar").1,
                shaders: minecraft::list_files(&sh_dir, ".zip").1,
                packs: minecraft::list_files(&rp_dir, ".zip").1,
            });
        }
        if let Some(rx) = &self.health_rx {
            if let Ok(rep) = rx.try_recv() {
                self.health_report = Some((cur_game_dir.clone(), rep));
                self.health_rx = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
        if let Some(rx) = &self.update_check_rx {
            if let Ok(res) = rx.try_recv() {
                match res {
                    Ok(plan) => {
                        if plan.available.is_empty() {
                            self.installed_notice = Some((
                                true,
                                format!("Tudo atualizado! {} mod(s) verificados para {} {}.", plan.checked_count, plan.loader, plan.mc_version),
                            ));
                        } else {
                            self.installed_notice = None;
                        }
                        self.update_plan = Some((cur_game_dir.clone(), plan));
                    }
                    Err(e) => self.installed_notice = Some((false, e)),
                }
                self.update_check_rx = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
        if let Some(rx) = &self.update_apply_rx {
            if let Ok(res) = rx.try_recv() {
                match res {
                    Ok(r) => {
                        let bak_note = if r.backup_label.is_some() { " (backup automático salvo antes)" } else { "" };
                        let msg = if r.failed.is_empty() {
                            format!("Pronto! {} mod(s) atualizados com sucesso{bak_note}.", r.updated_count)
                        } else {
                            format!("{} mod(s) atualizados e {} falharam{bak_note}.", r.updated_count, r.failed.len())
                        };
                        self.installed_notice = Some((r.failed.is_empty(), msg));
                        self.update_plan = None;
                        self.installed = None;
                    }
                    Err(e) => self.installed_notice = Some((false, e)),
                }
                self.update_apply_rx = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(140));
            }
        }
        if let Some(rx) = &self.backup_busy_rx {
            if let Ok(res) = rx.try_recv() {
                match res {
                    Ok(msg) => {
                        self.installed_notice = Some((true, msg));
                        self.installed = None;
                    }
                    Err(e) => self.installed_notice = Some((false, e)),
                }
                self.backup_busy_rx = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(140));
            }
        }

        let mut ask_ai_health: Option<String> = None;
        let mut ask_ai_new_pack = false;
        let is_real_profile = self.profile_idx + 1 < options.len();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let width = ui.available_width().min(860.0);
            let pad = ((ui.available_width() - width) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.add_space(18.0);
                    ui.heading(RichText::new("Instalados").strong());
                    ui.label(RichText::new("Gerencie mods, atualizações e backups das instalações do Launcher oficial, Prism, Modrinth App e CurseForge.").color(p.muted));
                    ui.add_space(10.0);
                    let mut changed = false;
                    ui.horizontal_wrapped(|ui| {
                        egui::ComboBox::from_id_salt("profile").width(250.0).selected_text(options[self.profile_idx].0.clone()).show_ui(ui, |ui| {
                            for (i, o) in options.iter().enumerate() {
                                if ui.selectable_label(i == self.profile_idx, &o.0).clicked() {
                                    self.profile_idx = i;
                                    changed = true;
                                }
                            }
                        });
                        #[cfg(any(windows, target_os = "macos"))]
                        if ui.button("Escolher pasta…").on_hover_text("Abrir qualquer pasta de modpack neste computador").clicked() {
                            if let Some(d) = rfd::FileDialog::new().set_title("Escolha a pasta do modpack").pick_folder() {
                                self.installed_custom_dir = d.to_string_lossy().to_string();
                                self.profile_idx = profiles_count;
                                changed = true;
                            }
                        }
                        if ui.button("⟳ Atualizar").clicked() {
                            self.detection = None;
                            changed = true;
                        }
                        if ui.button("Abrir pasta").clicked() {
                            minecraft::open_folder(&mods_dir);
                        }
                        let health_busy = self.health_rx.is_some();
                        if ui.add_enabled(!health_busy, egui::Button::new("✔ Saúde e FPS")).clicked() {
                            let gd = std::path::PathBuf::from(&cur_game_dir);
                            let ld = cur_loader.clone();
                            let (tx, rx) = channel();
                            std::thread::spawn(move || {
                                let _ = tx.send(crate::health::check_modpack_health(&gd, ld.as_deref()));
                            });
                            self.health_rx = Some(rx);
                        }
                        let upd_busy = self.update_check_rx.is_some() || self.update_apply_rx.is_some();
                        let can_check_upd = cur_mc.is_some() && cur_loader.is_some() && !upd_busy;
                        if ui
                            .add_enabled(can_check_upd, egui::Button::new("⬆ Atualizar mods"))
                            .on_disabled_hover_text("Selecione um modpack com versão e loader identificados.")
                            .clicked()
                        {
                            let md = std::path::PathBuf::from(&mods_dir);
                            let mc = cur_mc.clone().unwrap_or_default();
                            let ld = cur_loader.clone().unwrap_or_default();
                            let (tx, rx) = channel();
                            std::thread::spawn(move || {
                                let _ = tx.send(crate::updater::check_updates(&md, &mc, &ld));
                            });
                            self.update_check_rx = Some(rx);
                            self.installed_notice = None;
                        }
                        let snaps_count = crate::backup::list_snapshots(std::path::Path::new(&cur_game_dir)).len();
                        let bak_label = if snaps_count > 0 { format!("Backups ({snaps_count})") } else { "Backups".into() };
                        let bak_btn = if self.show_backups {
                            egui::Button::new(RichText::new(bak_label).color(p.accent))
                        } else {
                            egui::Button::new(bak_label)
                        };
                        if ui.add(bak_btn).clicked() {
                            self.show_backups = !self.show_backups;
                        }
                        if is_real_profile && ui.add(egui::Button::new(RichText::new("Portar / Exportar").color(Color32::WHITE)).fill(p.accent)).clicked() {
                            self.port.preselect = Some(cur_game_dir.clone());
                            self.port.tab = PortTab::Port;
                            self.view = View::Port;
                        }
                    });
                    if changed {
                        self.installed = None;
                        self.health_report = None;
                        self.update_plan = None;
                        self.installed_notice = None;
                    }
                    if let Some((ok, msg)) = &self.installed_notice {
                        ui.add_space(6.0);
                        ui.label(RichText::new(msg).size(13.0).color(if *ok { p.accent } else { p.danger }));
                    }
                    if self.health_rx.is_some() || self.update_check_rx.is_some() || self.update_apply_rx.is_some() || self.backup_busy_rx.is_some() {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().color(p.accent));
                            let busy_msg = if self.update_apply_rx.is_some() {
                                "Salvando backup automático e atualizando mods no Modrinth…"
                            } else if self.update_check_rx.is_some() {
                                "Consultando versões mais novas no Modrinth…"
                            } else if self.backup_busy_rx.is_some() {
                                "Processando ponto de restauração…"
                            } else {
                                "Analisando mods, dependências e otimização de FPS…"
                            };
                            ui.label(RichText::new(busy_msg).color(p.muted));
                        });
                    }

                    // 1-Click Modrinth Updates panel (shown when updates are available)
                    if let Some((gd, plan)) = self.update_plan.clone() {
                        if gd == cur_game_dir && !plan.available.is_empty() {
                            ui.add_space(10.0);
                            card(ui, &p, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("{} atualização(ões) disponível(is) no Modrinth", plan.available.len()))
                                            .strong()
                                            .size(15.5)
                                            .color(p.accent),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let applying = self.update_apply_rx.is_some();
                                        let btn = egui::Button::new(
                                            RichText::new(format!("Atualizar todos ({})", plan.available.len()))
                                                .color(Color32::WHITE)
                                                .strong(),
                                        )
                                        .fill(p.accent);
                                        if ui.add_enabled(!applying, btn).clicked() {
                                            let g_path = std::path::PathBuf::from(&cur_game_dir);
                                            let m_path = std::path::PathBuf::from(&mods_dir);
                                            let list = plan.available.clone();
                                            let (tx, rx) = channel();
                                            std::thread::spawn(move || {
                                                let _ = tx.send(crate::updater::apply_updates(&g_path, &m_path, &list));
                                            });
                                            self.update_apply_rx = Some(rx);
                                        }
                                    });
                                });
                                ui.label(
                                    RichText::new("Um backup automático (ponto de restauração) é salvo antes de atualizar. Seus mundos nunca são alterados.")
                                        .size(12.0)
                                        .color(p.muted),
                                );
                                ui.add_space(4.0);
                                for u in &plan.available {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(&u.old_filename).size(13.0));
                                        ui.label(RichText::new(format!("{} › {}", u.old_version, u.new_version)).size(12.5).color(p.accent));
                                    });
                                }
                            });
                        }
                    }

                    // Snapshot Backups & 1-click Restore panel
                    if self.show_backups {
                        ui.add_space(10.0);
                        card(ui, &p, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Backups e restauração rápida").strong().size(15.5));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let busy = self.backup_busy_rx.is_some();
                                    let btn = egui::Button::new(RichText::new("+ Criar ponto de restauração").color(Color32::WHITE)).fill(p.accent);
                                    if ui.add_enabled(!busy, btn).clicked() {
                                        let g_path = std::path::PathBuf::from(&cur_game_dir);
                                        let (tx, rx) = channel();
                                        std::thread::spawn(move || {
                                            let r = crate::backup::create_snapshot(&g_path, "Backup manual")
                                                .map(|s| format!("Backup salvo ({} mod(s)). Você pode restaurar quando quiser.", s.mod_count));
                                            let _ = tx.send(r);
                                        });
                                        self.backup_busy_rx = Some(rx);
                                    }
                                });
                            });
                            ui.label(
                                RichText::new("Guarda os mods e configurações atuais (até 8 pontos) para desfazer mudanças com 1 clique. Os seus mundos salvos nunca são mexidos.")
                                    .size(12.5)
                                    .color(p.muted),
                            );
                            ui.add_space(6.0);
                            let snaps = crate::backup::list_snapshots(std::path::Path::new(&cur_game_dir));
                            if snaps.is_empty() {
                                ui.label(RichText::new("Nenhum ponto de restauração salvo para este perfil ainda.").size(13.0).color(p.muted));
                            } else {
                                let mut del_id: Option<String> = None;
                                for s in &snaps {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(&s.label).strong().size(13.0));
                                        ui.label(
                                            RichText::new(format!(
                                                "· {} · {} mod(s) · {}",
                                                crate::backup::format_age(s.created_unix),
                                                s.mod_count,
                                                format_size(s.size_bytes)
                                            ))
                                            .size(12.0)
                                            .color(p.muted),
                                        );
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if ui.add(egui::Button::new(RichText::new("✖").size(12.0).color(p.muted)).frame(false)).clicked() {
                                                del_id = Some(s.id.clone());
                                            }
                                            if ui.small_button("Restaurar").clicked() {
                                                self.pending_restore = Some((cur_game_dir.clone(), s.id.clone(), s.label.clone()));
                                            }
                                        });
                                    });
                                }
                                if let Some(id) = del_id {
                                    let _ = crate::backup::delete_snapshot(std::path::Path::new(&cur_game_dir), &id);
                                }
                            }
                        });
                    }

                    if let Some((gd, rep)) = &self.health_report {
                        if gd == &cur_game_dir {
                            ui.add_space(10.0);
                            card(ui, &p, |ui| {
                                ui.horizontal(|ui| {
                                    let badge_col = if !rep.issues.is_empty() { p.danger } else if !rep.warnings.is_empty() { hex(0xd99a2b) } else { p.accent };
                                    ui.label(RichText::new(format!("Saúde do modpack · {}/100", rep.score)).strong().size(16.0).color(badge_col));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if (!rep.issues.is_empty() || !rep.warnings.is_empty() || !rep.fps_suggestions.is_empty())
                                            && ui.add(egui::Button::new(RichText::new("★ Pedir à IA para corrigir / otimizar").color(Color32::WHITE)).fill(p.accent)).clicked()
                                        {
                                            ask_ai_health = Some(format!(
                                                "Verifique a saúde e o FPS do meu perfil na pasta {} e corrija os problemas ou instale as otimizações recomendadas (nota atual {}/100).",
                                                cur_game_dir, rep.score
                                            ));
                                        }
                                    });
                                });
                                ui.label(RichText::new(&rep.summary).color(p.muted).size(13.0));
                                for iss in &rep.issues {
                                    ui.label(RichText::new(format!("✖  {iss}")).color(p.danger).size(13.0));
                                }
                                for warn in &rep.warnings {
                                    ui.label(RichText::new(format!("•  {warn}")).color(hex(0xd99a2b)).size(13.0));
                                }
                                if !rep.fps_suggestions.is_empty() {
                                    ui.add_space(4.0);
                                    ui.label(RichText::new("Dicas para ganhar mais FPS:").strong().size(13.5));
                                    for (m, reason) in &rep.fps_suggestions {
                                        ui.label(RichText::new(format!("•  {m} — {reason}")).color(p.accent).size(12.5));
                                    }
                                }
                            });
                        }
                    }

                    // Helpful inviting empty-state card when no launcher profiles exist yet
                    if options.len() == 1 && self.installed.as_ref().map(|c| c.mods.is_empty() && c.shaders.is_empty() && c.packs.is_empty()).unwrap_or(false) {
                        ui.add_space(10.0);
                        card(ui, &p, |ui| {
                            ui.label(RichText::new("Nenhum modpack detectado ainda").strong().size(15.5));
                            ui.label(
                                RichText::new("O Packpilot procura automaticamente no Launcher oficial, Prism, Modrinth App e CurseForge. Você também pode escolher a pasta de qualquer pack ou montar um novo no Chat.")
                                    .size(13.0)
                                    .color(p.muted),
                            );
                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui.add(egui::Button::new(RichText::new("Criar meu primeiro pack no Chat").color(Color32::WHITE).strong()).fill(p.accent)).clicked() {
                                    ask_ai_new_pack = true;
                                }
                                #[cfg(any(windows, target_os = "macos"))]
                                if ui.button("Escolher pasta de um modpack…").clicked() {
                                    if let Some(d) = rfd::FileDialog::new().set_title("Escolha a pasta do modpack").pick_folder() {
                                        self.installed_custom_dir = d.to_string_lossy().to_string();
                                        self.profile_idx = profiles_count;
                                        self.installed = None;
                                    }
                                }
                            });
                        });
                    }

                    ui.add_space(10.0);
                    let cache = self.installed.as_ref();
                    let sections: [(&str, &Vec<FileEntry>, &String, &'static str, bool); 3] = match cache {
                        Some(c) => [
                            ("Mods", &c.mods, &mods_dir, ".jar", true),
                            ("Shaders", &c.shaders, &sh_dir, ".zip", false),
                            ("Pacotes de textura", &c.packs, &rp_dir, ".zip", false),
                        ],
                        None => return,
                    };
                    let mut remove = None;
                    let mut toggle_mod: Option<(String, String)> = None;
                    for (title, files, dir, ext, allow_toggle) in sections {
                        egui::Frame::new().fill(p.soft).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(12).inner_margin(14).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(title).strong().size(15.5));
                                ui.label(RichText::new(format!("{}", files.len())).color(p.muted));
                                if allow_toggle && !files.is_empty() {
                                    let disabled_cnt = files.iter().filter(|f| f.name.to_lowercase().ends_with(".disabled")).count();
                                    if disabled_cnt > 0 {
                                        ui.label(RichText::new(format!("({disabled_cnt} desativado(s))")).size(12.0).color(p.muted));
                                    }
                                }
                            });
                            if files.is_empty() {
                                ui.label(RichText::new("Nada aqui ainda.").color(p.muted));
                            }
                            for f in files.iter() {
                                let disabled = allow_toggle && f.name.to_lowercase().ends_with(".disabled");
                                let shown_name = if disabled {
                                    f.name[..f.name.len() - ".disabled".len()].to_string()
                                } else {
                                    f.name.clone()
                                };
                                ui.horizontal(|ui| {
                                    if allow_toggle {
                                        let pill_lbl = if disabled { "Desligado" } else { "Ativo" };
                                        let pill_fill = if disabled { p.subtle } else { p.accent_bg };
                                        let pill_fg = if disabled { p.muted } else { p.accent };
                                        let pill_stroke = if disabled { p.border } else { p.accent.gamma_multiply(0.55) };
                                        let btn = egui::Button::new(RichText::new(pill_lbl).size(11.5).color(pill_fg))
                                            .fill(pill_fill)
                                            .stroke(Stroke::new(1.0_f32, pill_stroke))
                                            .corner_radius(CornerRadius::same(10))
                                            .min_size(Vec2::new(66.0, 20.0));
                                        if ui
                                            .add(btn)
                                            .on_hover_text(if disabled { "Clique para ativar este mod" } else { "Clique para desativar sem apagar" })
                                            .clicked()
                                        {
                                            toggle_mod = Some((dir.clone(), f.name.clone()));
                                        }
                                    }
                                    let name_col = if disabled { p.muted } else { p.text };
                                    ui.add(egui::Label::new(RichText::new(shown_name).color(name_col)).truncate());
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.add(egui::Button::new(RichText::new("Remover").size(12.5).color(p.danger)).frame(false)).clicked() {
                                            remove = Some(Pending { dir: dir.clone(), file: f.name.clone(), ext });
                                        }
                                        ui.label(RichText::new(format_size(f.size)).size(12.0).color(p.muted));
                                    });
                                });
                            }
                        });
                        ui.add_space(10.0);
                    }
                    if let Some((dir, file)) = toggle_mod {
                        match minecraft::toggle_mod_file(&dir, &file) {
                            Ok(new_name) => {
                                let state = if new_name.ends_with(".disabled") { "desativado" } else { "ativado" };
                                self.installed_notice = Some((true, format!("Mod {state} sem apagar nada.")));
                                self.installed = None;
                            }
                            Err(e) => self.installed_notice = Some((false, e)),
                        }
                    }
                    if remove.is_some() {
                        self.pending_remove = remove;
                    }
                });
            });
        });
        self.remove_dialog(ui.ctx(), &p);
        self.restore_dialog(ui.ctx(), &p);
        if let Some(msg) = ask_ai_health {
            self.view = View::Chat;
            self.send(msg);
        } else if ask_ai_new_pack {
            self.view = View::Chat;
            self.input = "Quero montar um modpack novo para o meu Minecraft — me sugira algumas ideias legais!".into();
        }
    }

    fn restore_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some((gd, snap_id, label)) = self.pending_restore.clone() else { return };
        let mut close = false;
        let mut confirm = false;
        egui::Window::new("Restaurar backup?")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(format!("Voltar os mods e configurações para o ponto \"{label}\"?"));
                ui.label(RichText::new("Seus mundos salvos (saves) não serão alterados.").size(12.5).color(p.muted));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancelar").clicked() {
                        close = true;
                    }
                    if ui.add(egui::Button::new(RichText::new("Restaurar agora").color(Color32::WHITE)).fill(p.accent)).clicked() {
                        confirm = true;
                    }
                });
            });
        if confirm {
            let g_path = std::path::PathBuf::from(gd);
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let r = crate::backup::restore_snapshot(&g_path, &snap_id)
                    .map(|res| format!("Backup \"{}\" restaurado ({} mod(s) e {} arquivo(s)).", res.label, res.restored_mods, res.restored_files));
                let _ = tx.send(r);
            });
            self.backup_busy_rx = Some(rx);
            self.pending_restore = None;
        } else if close {
            self.pending_restore = None;
        }
    }

    fn remove_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(pend) = &self.pending_remove else { return };
        let mut close = false;
        let mut confirm = false;
        egui::Window::new("Remover arquivo?").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label(format!("Apagar \"{}\"? Não dá para desfazer.", pend.file));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(RichText::new("Remover").color(Color32::WHITE)).fill(p.danger)).clicked() {
                    confirm = true;
                }
                if ui.button("Cancelar").clicked() {
                    close = true;
                }
            });
        });
        if confirm {
            minecraft::remove_files(&pend.dir, &[pend.file.clone()], pend.ext);
            self.installed = None;
            close = true;
        }
        if close {
            self.pending_remove = None;
        }
    }

    // ---------- port a modpack ----------

    /// The packs the person can port (or share a world from): each detected profile's game folder
    /// (once per folder), plus the main Minecraft folder when sharing a world if it has saves.
    fn port_sources(&mut self) -> Vec<(String, String)> {
        if self.detection.is_none() {
            self.detection = Some(minecraft::detect_profiles(&minecraft::resolve_env(&self.prefs())));
            self.installed = None;
        }
        let root = minecraft::detect_minecraft_path(&minecraft::resolve_env(&self.prefs()))["minecraftDir"].as_str().unwrap_or("").to_string();
        let mut out: Vec<(String, String)> = vec![];
        for pr in &self.detection.as_ref().unwrap().profiles {
            let dir = pr.game_dir.clone().unwrap_or_else(|| root.clone());
            let key = dir.to_lowercase().replace('\\', "/");
            if out.iter().any(|(_, d)| d.to_lowercase().replace('\\', "/") == key) {
                continue;
            }
            let label = if pr.game_dir.is_none() { format!("{} (pasta principal do Minecraft)", pr.title()) } else { pr.title() };
            out.push((label, dir));
        }
        if self.port.tab == PortTab::Share && !root.is_empty() && std::path::Path::new(&root).join("saves").is_dir() {
            let key = root.to_lowercase().replace('\\', "/");
            if !out.iter().any(|(_, d)| d.to_lowercase().replace('\\', "/") == key) {
                out.push(("Minecraft principal (pasta .minecraft)".into(), root));
            }
        }
        out
    }

    fn port_view(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        let sources = self.port_sources();
        if let Some(pre) = self.port.preselect.take() {
            let key = pre.to_lowercase().replace('\\', "/");
            match sources.iter().position(|(_, d)| d.to_lowercase().replace('\\', "/") == key) {
                Some(i) => self.port.source = i,
                None => {
                    self.port.source = sources.len();
                    self.port.other = pre;
                }
            }
        }
        if self.port.source > sources.len() {
            self.port.source = 0;
        }
        let chosen_dir = if self.port.source < sources.len() { sources[self.port.source].1.clone() } else { self.port.other.trim().to_string() };
        let allow_vanilla = self.port.tab == PortTab::Share;
        if chosen_dir != self.port.scanned || self.port.scanned_share != allow_vanilla {
            self.port.scanned = chosen_dir.clone();
            self.port.scanned_share = allow_vanilla;
            self.port.share_result = None;
            self.port.export_result = None;
            self.port.server_result = None;
            self.port.worlds.clear();
            self.port.info = if chosen_dir.is_empty() {
                None
            } else {
                Some(match crate::port::local_info(&minecraft::resolve_env(&self.prefs()), &chosen_dir, !allow_vanilla) {
                    Ok((src, mods, worlds)) => {
                        self.port.export_name = src.name.clone();
                        self.port.server_name = src.name.clone();
                        self.port.worlds = worlds.into_iter().map(|(n, b)| (n, b, true)).collect();
                        Ok((src.name, src.loader.unwrap_or_default(), src.mc.unwrap_or_default(), mods))
                    }
                    Err(e) => Err(e),
                })
            };
        }
        let mut go = false;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let width = ui.available_width().min(780.0);
            let pad = ((ui.available_width() - width) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.add_space(20.0);
                    ui.horizontal(|ui| {
                        let title = match self.port.tab {
                            PortTab::Port => "Portar modpack",
                            PortTab::Share => "Mandar mundo",
                            PortTab::Export => "Exportar modpack",
                            PortTab::Server => "Criar servidor",
                        };
                        ui.heading(RichText::new(title).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            egui::Frame::new().fill(p.soft).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(18).inner_margin(egui::Margin::same(3)).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    // right_to_left places items right-to-left, so list rightmost first.
                                    for (label, tab) in [
                                        ("Criar servidor", PortTab::Server),
                                        ("Exportar pack", PortTab::Export),
                                        ("Mandar mundo", PortTab::Share),
                                        ("Portar versão", PortTab::Port),
                                    ] {
                                        let sel = self.port.tab == tab;
                                        let b = egui::Button::new(RichText::new(label).size(13.0).color(if sel { p.text } else { p.muted }))
                                            .fill(if sel { p.border } else { Color32::TRANSPARENT })
                                            .stroke(Stroke::NONE)
                                            .corner_radius(15)
                                            .min_size(Vec2::new(0.0, 28.0));
                                        if ui.add(b).clicked() {
                                            self.port.tab = tab;
                                        }
                                    }
                                });
                            });
                        });
                    });
                    let intro = match self.port.tab {
                        PortTab::Port => "Leve um modpack que você já tem, com os seus mundos, para uma versão mais nova do Minecraft. A IA confere cada mod no Modrinth, monta um perfil novo e copia os mundos — o pack e os mundos originais ficam intactos.",
                        PortTab::Share => "Escolha o modpack e o mundo: o app cria um arquivo para mandar para os seus amigos, com um tutorial dentro dizendo onde colocar o mundo e como jogar junto. Cada um fica com o seu personagem, mesmo quando o amigo for o host.",
                        PortTab::Export => "Transforme o seu modpack completo (mods, shaders, texturas, configurações e missões) em um único arquivo .mrpack para seus amigos importarem com um clique no Packpilot, Prism ou Modrinth App.",
                        PortTab::Server => "Monte uma pasta de servidor pronta a partir do seu modpack: remove automaticamente mods só visuais do cliente, inclui configurações e missões, pode levar um mundo com personagens separados e gera o script para ligar.",
                    };
                    ui.label(RichText::new(intro).color(p.muted));
                    ui.add_space(10.0);
                    card(ui, &p, |ui| {
                        ui.label(RichText::new(if self.port.tab == PortTab::Share { "1. De qual modpack ou Minecraft?" } else { "1. Qual modpack?" }).strong().size(16.0));
                        ui.add_space(2.0);
                        let current = if self.port.source < sources.len() { sources[self.port.source].0.clone() } else { "Outra pasta…".to_string() };
                        egui::ComboBox::from_id_salt("port_src").width(width - 60.0).selected_text(current).show_ui(ui, |ui| {
                            for (i, (label, _)) in sources.iter().enumerate() {
                                ui.selectable_value(&mut self.port.source, i, label);
                            }
                            ui.selectable_value(&mut self.port.source, sources.len(), "Outra pasta… (CurseForge, outro launcher, backup)");
                        });
                        if self.port.source == sources.len() {
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut self.port.other).hint_text("cole a pasta do modpack (a que tem mods e saves)").desired_width(width - 190.0));
                                #[cfg(any(windows, target_os = "macos"))]
                                if ui.button("Escolher pasta…").clicked() {
                                    if let Some(d) = rfd::FileDialog::new().set_title("Escolha a pasta do modpack").pick_folder() {
                                        self.port.other = d.to_string_lossy().to_string();
                                    }
                                }
                            });
                        }
                        match &self.port.info {
                            Some(Ok((name, loader, mc, mods))) => {
                                let summary = if *mods == 0 && loader.is_empty() {
                                    let w = self.port.worlds.len();
                                    format!("{name} · {w} mundo(s) salvo(s)")
                                } else {
                                    let mut parts = vec![name.clone()];
                                    match (loader.is_empty(), mc.is_empty()) {
                                        (false, false) => parts.push(format!("{} {mc}", loader_label(loader))),
                                        (false, true) => parts.push(loader_label(loader).to_string()),
                                        (true, false) => parts.push(mc.clone()),
                                        (true, true) => {}
                                    }
                                    parts.push(format!("{mods} mod(s)"));
                                    if matches!(self.port.tab, PortTab::Share | PortTab::Server) {
                                        parts.push(format!("{} mundo(s)", self.port.worlds.len()));
                                    }
                                    parts.join(" · ")
                                };
                                ui.label(RichText::new(summary).color(p.accent));
                            }
                            Some(Err(e)) => {
                                ui.label(RichText::new(e).color(p.danger).size(12.5));
                            }
                            None if sources.is_empty() => {
                                ui.label(RichText::new("Nenhum modpack encontrado no seu launcher. Escolha a pasta dele em \"Outra pasta…\".").color(p.muted).size(12.5));
                            }
                            None => {}
                        }
                    });
                    ui.add_space(10.0);
                    match self.port.tab {
                        PortTab::Share => {
                            self.share_card(ui, &p, &chosen_dir);
                            ui.add_space(24.0);
                            return;
                        }
                        PortTab::Export => {
                            self.export_card(ui, &p, &chosen_dir);
                            ui.add_space(24.0);
                            return;
                        }
                        PortTab::Server => {
                            self.server_card(ui, &p, &chosen_dir);
                            ui.add_space(24.0);
                            return;
                        }
                        PortTab::Port => {}
                    }
                    card(ui, &p, |ui| {
                        ui.label(RichText::new("2. Para qual versão?").strong().size(16.0));
                        ui.horizontal(|ui| {
                            ui.label("Minecraft");
                            let t = if self.port.target.is_empty() { "escolha…".to_string() } else { self.port.target.clone() };
                            egui::ComboBox::from_id_salt("port_ver").width(150.0).height(360.0).selected_text(t).show_ui(ui, |ui| {
                                for v in &self.versions {
                                    ui.selectable_value(&mut self.port.target, v.clone(), v);
                                }
                            });
                            ui.add_space(12.0);
                            ui.label("Loader");
                            let lt = if self.port.loader.is_empty() { "O mesmo do pack" } else { loader_label(&self.port.loader) };
                            egui::ComboBox::from_id_salt("port_loader").width(150.0).selected_text(lt).show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.port.loader, String::new(), "O mesmo do pack");
                                for id in ["fabric", "forge", "neoforge"] {
                                    ui.selectable_value(&mut self.port.loader, id.to_string(), loader_label(id));
                                }
                            });
                        });
                        if let Some(Ok((_, _, mc, _))) = &self.port.info {
                            if !mc.is_empty() && !self.port.target.is_empty() && version_older(&self.port.target, mc) {
                                ui.label(RichText::new(format!("{} é mais antiga que a {mc} do pack: mundos não voltam de versão.", self.port.target)).color(p.danger).size(12.5));
                            }
                        }
                    });
                    ui.add_space(10.0);
                    card(ui, &p, |ui| {
                        ui.label(RichText::new("3. Quais mundos levar?").strong().size(16.0));
                        if self.port.worlds.is_empty() {
                            ui.label(RichText::new("Esse pack não tem mundos salvos (ou a pasta ainda não foi escolhida).").color(p.muted).size(12.5));
                        }
                        for (name, bytes, on) in self.port.worlds.iter_mut() {
                            ui.horizontal(|ui| {
                                ui.checkbox(on, name.as_str());
                                ui.label(RichText::new(format_size(*bytes)).size(12.0).color(p.muted));
                            });
                        }
                        ui.add_space(4.0);
                        ui.checkbox(&mut self.port.copy_config, "Levar as configurações dos mods também");
                        ui.label(RichText::new("Os mundos são copiados. Ao abrir a cópia na versão nova, o Minecraft atualiza o mundo; blocos e itens de mods que não tiverem versão nova somem dessa cópia.").size(12.0).color(p.muted));
                    });
                    ui.add_space(14.0);
                    let ready = matches!(self.port.info, Some(Ok(_))) && !self.port.target.is_empty() && self.running.is_none();
                    ui.horizontal(|ui| {
                        let b = egui::Button::new(RichText::new("Conferir e portar").color(Color32::WHITE).strong()).fill(p.accent).min_size(Vec2::new(180.0, 36.0)).corner_radius(18);
                        if ui.add_enabled(ready, b).clicked() {
                            go = true;
                        }
                        if !ready {
                            let why = if self.running.is_some() { "Espere a conversa atual terminar." } else { "Escolha o modpack e a versão nova." };
                            ui.label(RichText::new(why).size(12.5).color(p.muted));
                        } else {
                            ui.label(RichText::new("A IA mostra o que dá pra portar e pede o seu OK antes de instalar.").size(12.5).color(p.muted));
                        }
                    });
                    ui.add_space(24.0);
                });
            });
        });
        if go {
            let Some(Ok((name, _, _, _))) = &self.port.info else { return };
            let worlds: Vec<String> = self.port.worlds.iter().filter(|w| w.2).map(|w| format!("\"{}\"", w.0)).collect();
            let worlds_text = if self.port.worlds.is_empty() {
                "Esse pack não tem mundos.".to_string()
            } else if worlds.is_empty() {
                "Não leve nenhum mundo.".to_string()
            } else {
                format!("Leve estes mundos: {}.", worlds.join(", "))
            };
            let loader = if self.port.loader.is_empty() { String::new() } else { format!(" com {}", loader_label(&self.port.loader)) };
            let config = if self.port.copy_config { "Leve as configurações dos mods." } else { "Não leve as configurações dos mods." };
            let msg = format!(
                "Quero portar meu modpack \"{name}\" para o Minecraft {}{loader}, incluindo os mundos. Pasta do modpack: {}\n{worlds_text} {config}\nConfira primeiro o que dá pra portar e me diga antes de fazer.",
                self.port.target, self.port.scanned
            );
            // A port gets a fresh conversation of its own.
            if !self.chats[self.current].items.is_empty() {
                self.chats.insert(0, Chat::new());
                self.current = 0;
            }
            self.view = View::Chat;
            self.send(msg);
        }
    }

    /// "Mandar mundo para amigos": a .zip of one world with a guide, characters kept apart.
    fn share_card(&mut self, ui: &mut egui::Ui, p: &Palette, source_dir: &str) {
        if let Some(rx) = &self.port.share_rx {
            if let Ok(r) = rx.try_recv() {
                self.port.share_result = Some(r);
                self.port.share_rx = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
        let names: Vec<String> = self.port.worlds.iter().map(|w| w.0.clone()).collect();
        if !names.contains(&self.port.share_world) {
            self.port.share_world = names.first().cloned().unwrap_or_default();
        }
        let has_mods = matches!(&self.port.info, Some(Ok((_, _, _, m))) if *m > 0);
        card(ui, p, |ui| {
            ui.label(RichText::new("2. Qual mundo?").strong().size(16.0));
            ui.add_space(2.0);
            if names.is_empty() {
                ui.label(RichText::new("Escolha acima um modpack ou pasta do Minecraft que tenha mundos salvos.").color(p.muted).size(12.5));
                return;
            }
            let prev_world = self.port.share_world.clone();
            ui.horizontal(|ui| {
                ui.label("Mundo");
                egui::ComboBox::from_id_salt("share_world").width(260.0).selected_text(self.port.share_world.clone()).show_ui(ui, |ui| {
                    for n in &names {
                        ui.selectable_value(&mut self.port.share_world, n.clone(), n);
                    }
                });
            });
            if self.port.share_world != prev_world {
                self.port.share_result = None;
            }
            if has_mods {
                ui.checkbox(&mut self.port.share_mods, "Mandar os mods do pack junto (para quem ainda não tem o pack)");
            }
            ui.label(RichText::new("O arquivo vai para a sua pasta Downloads. Dentro dele: o mundo e o \"COMO USAR - LEIA PRIMEIRO.txt\" (onde colocar o mundo, versão e mods certos, como abrir para LAN ou pela internet). Na cópia, o seu personagem fica guardado na sua conta: quem hospedar joga com o próprio personagem e você recebe o seu ao entrar. O mundo original não muda.").size(12.0).color(p.muted));
            ui.add_space(4.0);
            let busy = self.port.share_rx.is_some();
            ui.horizontal(|ui| {
                let b = egui::Button::new(RichText::new("Criar arquivo para mandar").color(Color32::WHITE).strong()).fill(p.accent).min_size(Vec2::new(200.0, 34.0)).corner_radius(17);
                if ui.add_enabled(!busy && !self.port.share_world.is_empty(), b).clicked() {
                    let env = minecraft::resolve_env(&self.prefs());
                    let args = serde_json::json!({"source_dir": source_dir, "world": self.port.share_world, "include_mods": has_mods && self.port.share_mods});
                    let (tx, rx) = channel();
                    std::thread::spawn(move || {
                        let _ = tx.send(crate::share::share_world(&env, &args, &|_| {}));
                    });
                    self.port.share_rx = Some(rx);
                    self.port.share_result = None;
                }
                if busy {
                    ui.add(egui::Spinner::new().color(p.accent));
                    ui.label(RichText::new("Copiando o mundo… (mundos grandes levam um tempinho)").size(12.5).color(p.muted));
                }
            });
            match &self.port.share_result {
                Some(Ok(v)) => {
                    let file = v["file"].as_str().unwrap_or("");
                    let short = std::path::Path::new(file).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                    ui.label(RichText::new(format!("Pronto! \"{short}\" ({} MB) está na pasta Downloads. Mande esse arquivo para o seu amigo: o tutorial está dentro dele.", v["sizeMb"])).color(p.accent));
                    if v["charactersSeparated"].as_bool() == Some(true) {
                        let who = v["ownerName"].as_str().map(|n| format!("O personagem de {n}")).unwrap_or_else(|| "O seu personagem".into());
                        let others = v["otherPlayersPreserved"].as_u64().unwrap_or(0);
                        let extra = if others > 0 { format!(" Os dados de outros {others} jogador(es) já salvos no mundo também ficaram separados.") } else { String::new() };
                        ui.label(RichText::new(format!("{who} foi guardado separado: quem hospedar fica com o próprio personagem, e você recebe o seu de volta ao entrar.{extra}")).size(12.5).color(p.muted));
                    }
                    if ui.button("📂  Abrir pasta").clicked() {
                        minecraft::open_folder(v["folder"].as_str().unwrap_or(""));
                    }
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e).color(p.danger));
                }
                None => {}
            }
        });
    }

    /// "Exportar modpack (.mrpack)": package mods, shaders, resource packs, configs and quests.
    fn export_card(&mut self, ui: &mut egui::Ui, p: &Palette, source_dir: &str) {
        if let Some(rx) = &self.port.export_rx {
            if let Ok(r) = rx.try_recv() {
                self.port.export_result = Some(r);
                self.port.export_rx = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
        let ok_src = matches!(self.port.info, Some(Ok(_)));
        card(ui, p, |ui| {
            ui.label(RichText::new("2. Opções do arquivo .mrpack").strong().size(16.0));
            ui.add_space(4.0);
            if !ok_src {
                ui.label(RichText::new("Escolha acima a pasta de um modpack válido.").color(p.muted).size(12.5));
                return;
            }
            ui.horizontal(|ui| {
                ui.label("Nome do pack");
                ui.add(egui::TextEdit::singleline(&mut self.port.export_name).hint_text("ex.: Meu Modpack").desired_width(280.0));
            });
            ui.checkbox(&mut self.port.export_unmatched, "Incluir mods que não estão no Modrinth direto dentro do arquivo");
            ui.checkbox(&mut self.port.export_options, "Incluir também minhas configurações de vídeo e teclas (options.txt)");
            ui.label(RichText::new("Todas as configurações de mods (pasta config) e missões criadas entram automaticamente no .mrpack. O arquivo é salvo na pasta Downloads.").size(12.0).color(p.muted));
            ui.add_space(6.0);
            let busy = self.port.export_rx.is_some();
            ui.horizontal(|ui| {
                let b = egui::Button::new(RichText::new("Exportar modpack (.mrpack)").color(Color32::WHITE).strong()).fill(p.accent).min_size(Vec2::new(220.0, 34.0)).corner_radius(17);
                if ui.add_enabled(!busy, b).clicked() {
                    let env = minecraft::resolve_env(&self.prefs());
                    let args = serde_json::json!({
                        "source_dir": source_dir,
                        "pack_name": self.port.export_name,
                        "include_unmatched": self.port.export_unmatched,
                        "include_options": self.port.export_options,
                    });
                    let (tx, rx) = channel();
                    std::thread::spawn(move || {
                        let _ = tx.send(crate::export::export_mrpack(&env, &args, &|_| {}));
                    });
                    self.port.export_rx = Some(rx);
                    self.port.export_result = None;
                }
                if busy {
                    ui.add(egui::Spinner::new().color(p.accent));
                    ui.label(RichText::new("Empacotando o modpack…").size(12.5).color(p.muted));
                }
            });
            match &self.port.export_result {
                Some(Ok(v)) => {
                    let file = v["file"].as_str().unwrap_or("");
                    let short = std::path::Path::new(file).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                    ui.label(RichText::new(format!("Pronto! \"{short}\" ({} MB) foi salvo em Downloads ({} mods via Modrinth, {} arquivos incluídos).", v["sizeMb"], v["modrinthFiles"], v["overridesCount"])).color(p.accent));
                    if ui.button("📂  Abrir pasta").clicked() {
                        minecraft::open_folder(v["folder"].as_str().unwrap_or(""));
                    }
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e).color(p.danger));
                }
                None => {}
            }
        });
    }

    /// "Criar servidor": build a ready-to-run dedicated server folder filtering client-only mods.
    fn server_card(&mut self, ui: &mut egui::Ui, p: &Palette, source_dir: &str) {
        if let Some(rx) = &self.port.server_rx {
            if let Ok(r) = rx.try_recv() {
                self.port.server_result = Some(r);
                self.port.server_rx = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
        let ok_src = matches!(self.port.info, Some(Ok(_)));
        let worlds: Vec<String> = self.port.worlds.iter().map(|w| w.0.clone()).collect();
        if !self.port.server_world.is_empty() && !worlds.contains(&self.port.server_world) {
            self.port.server_world.clear();
        }
        card(ui, p, |ui| {
            ui.label(RichText::new("2. Configurar o servidor").strong().size(16.0));
            ui.add_space(4.0);
            if !ok_src {
                ui.label(RichText::new("Escolha acima a pasta de um modpack válido.").color(p.muted).size(12.5));
                return;
            }
            egui::Grid::new("server_grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("Nome do servidor");
                ui.add(egui::TextEdit::singleline(&mut self.port.server_name).hint_text("ex.: Meu Servidor").desired_width(260.0));
                ui.end_row();
                ui.label("Levar um mundo");
                let w_lbl = if self.port.server_world.is_empty() { "Nenhum (gerar mundo novo)".to_string() } else { self.port.server_world.clone() };
                egui::ComboBox::from_id_salt("srv_world").width(260.0).selected_text(w_lbl).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.port.server_world, String::new(), "Nenhum (gerar mundo novo)");
                    for w in &worlds {
                        ui.selectable_value(&mut self.port.server_world, w.clone(), w);
                    }
                });
                ui.end_row();
                ui.label("Memória RAM");
                ui.horizontal(|ui| {
                    ui.add(egui::Slider::new(&mut self.port.server_ram_gb, 2..=16).suffix(" GB"));
                    ui.label(RichText::new("(4 a 6 GB é ótimo para a maioria dos packs)").size(12.0).color(p.muted));
                });
                ui.end_row();
            });
            ui.add_space(4.0);
            ui.checkbox(&mut self.port.server_eula, "Concordo com o EULA do Minecraft (já deixar eula=true pronto para ligar)");
            ui.label(RichText::new("Mods só visuais/do cliente (Sodium, Iris, minimapas, HUDs) são removidos automaticamente da pasta do servidor. Se levar um mundo, seu personagem já vai separado na sua conta.").size(12.0).color(p.muted));
            ui.label(RichText::new("Esta pasta é para mandar a uma hospedagem. Para ligar o servidor neste computador (ou num Mac só de servidor), use a página Servidor.").size(12.0).color(p.muted));
            ui.add_space(6.0);
            let busy = self.port.server_rx.is_some();
            ui.horizontal(|ui| {
                let b = egui::Button::new(RichText::new("Criar pasta do servidor").color(Color32::WHITE).strong()).fill(p.accent).min_size(Vec2::new(210.0, 34.0)).corner_radius(17);
                if ui.add_enabled(!busy, b).clicked() {
                    let env = minecraft::resolve_env(&self.prefs());
                    let args = serde_json::json!({
                        "source_dir": source_dir,
                        "pack_name": self.port.server_name,
                        "world": self.port.server_world,
                        "ram_gb": self.port.server_ram_gb,
                        "accept_eula": self.port.server_eula,
                    });
                    let (tx, rx) = channel();
                    std::thread::spawn(move || {
                        let _ = tx.send(crate::server::create_server_pack(&env, &args, &|_| {}));
                    });
                    self.port.server_rx = Some(rx);
                    self.port.server_result = None;
                }
                if busy {
                    ui.add(egui::Spinner::new().color(p.accent));
                    ui.label(RichText::new("Montando servidor e filtrando mods do cliente…").size(12.5).color(p.muted));
                }
            });
            match &self.port.server_result {
                Some(Ok(v)) => {
                    let skipped = v["skippedClientMods"].as_array().map(|a| a.len()).unwrap_or(0);
                    ui.label(RichText::new(format!("Servidor pronto em Downloads! {} mod(s) no servidor ({} mod(s) só visuais removidos). Abra \"iniciar-servidor.bat\" e leia o tutorial dentro da pasta.", v["includedModsCount"], skipped)).color(p.accent));
                    if ui.button("📂  Abrir pasta do servidor").clicked() {
                        minecraft::open_folder(v["folder"].as_str().unwrap_or(""));
                    }
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e).color(p.danger));
                }
                None => {}
            }
        });
    }

    // ---------- quest tree viewer ("Missões" tab) ----------

    fn quests_view(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        let sources = self.port_sources();
        if self.quests.source == usize::MAX || self.quests.source > sources.len() {
            self.quests.source = if !self.quests.other.trim().is_empty() { sources.len() } else { 0 };
        }
        let chosen_dir = if self.quests.source < sources.len() {
            sources[self.quests.source].1.clone()
        } else {
            self.quests.other.trim().to_string()
        };
        if chosen_dir != self.quests.scanned {
            self.quests.scanned = chosen_dir.clone();
            self.quests.chapter_idx = 0;
            self.quests.selected_id = None;
            self.quests.pan = Vec2::ZERO;
            self.quests.zoom = 1.0;
            self.quests.tree = if chosen_dir.is_empty() {
                None
            } else {
                Some(crate::quests::load_quest_tree(std::path::Path::new(&chosen_dir)))
            };
        }
        let mut ask_ai: Option<String> = None;

        ui.vertical(|ui| {
            ui.add_space(10.0);
            // Top bar: profile selector + refresh + AI actions
            ui.horizontal_wrapped(|ui| {
                ui.heading(RichText::new("Árvore de missões").strong());
                ui.add_space(10.0);
                let cur_label = if self.quests.source < sources.len() { sources[self.quests.source].0.clone() } else { "Outra pasta…".into() };
                egui::ComboBox::from_id_salt("quests_src").width(260.0).selected_text(cur_label).show_ui(ui, |ui| {
                    for (i, (lbl, _)) in sources.iter().enumerate() {
                        ui.selectable_value(&mut self.quests.source, i, lbl);
                    }
                    ui.selectable_value(&mut self.quests.source, sources.len(), "Outra pasta…");
                });
                if self.quests.source == sources.len() {
                    ui.add(egui::TextEdit::singleline(&mut self.quests.other).hint_text("pasta do modpack").desired_width(220.0));
                    #[cfg(any(windows, target_os = "macos"))]
                    if ui.button("Escolher…").clicked() {
                        if let Some(d) = rfd::FileDialog::new().set_title("Escolha a pasta do modpack").pick_folder() {
                            self.quests.other = d.to_string_lossy().to_string();
                        }
                    }
                }
                if ui.button("⟳  Atualizar").clicked() {
                    self.quests.scanned.clear();
                }
                if !chosen_dir.is_empty() && ui.add(egui::Button::new(RichText::new("✨ Criar / expandir missões").color(Color32::WHITE)).fill(p.accent)).clicked() {
                    ask_ai = Some(format!("Quero criar ou expandir uma linha de missões para o meu modpack na pasta {chosen_dir}. Veja os mods instalados e proponha os capítulos."));
                }
            });
            ui.add_space(8.0);

            let Some(tree) = self.quests.tree.clone() else {
                ui.add_space(48.0);
                let card_w = ui.available_width().min(540.0);
                let pad = ((ui.available_width() - card_w) / 2.0).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(card_w);
                        card(ui, &p, |ui| {
                            ui.label(RichText::new("Visualize e crie árvores de missões").strong().size(16.0));
                            ui.label(
                                RichText::new("Escolha um modpack instalado (Launcher oficial, Prism, Modrinth ou CurseForge) ou selecione uma pasta para ver as missões do Odyssey Quests / FTB Quests.")
                                    .size(13.0)
                                    .color(p.muted),
                            );
                            ui.add_space(10.0);
                            ui.horizontal_wrapped(|ui| {
                                #[cfg(any(windows, target_os = "macos"))]
                                if ui.button("Escolher pasta do modpack…").clicked() {
                                    if let Some(d) = rfd::FileDialog::new().set_title("Escolha a pasta do modpack").pick_folder() {
                                        self.quests.source = sources.len();
                                        self.quests.other = d.to_string_lossy().to_string();
                                    }
                                }
                                if ui
                                    .add(egui::Button::new(RichText::new("Criar modpack com missões no Chat").color(Color32::WHITE).strong()).fill(p.accent))
                                    .clicked()
                                {
                                    ask_ai = Some("Quero montar um modpack com uma árvore de missões divertida — me sugira um tema e os mods!".into());
                                }
                            });
                        });
                    });
                });
                return;
            };
            if tree.chapters.is_empty() {
                ui.add_space(28.0);
                card(ui, &p, |ui| {
                    ui.label(RichText::new("Nenhuma missão encontrada neste modpack ainda.").strong().size(16.0));
                    ui.add_space(4.0);
                    ui.label(RichText::new("A IA do Packpilot lê os itens e chefes reais dos seus mods e monta capítulos inteiros de missões (Odyssey Quests na 1.20.1 ou FTB Quests na 1.20.x / 1.21.x).").color(p.muted));
                    if tree.heracles_installed || tree.ftb_installed {
                        let which = if tree.ftb_installed { "FTB Quests" } else { "Odyssey Quests" };
                        ui.label(RichText::new(format!("{which} já está instalado neste modpack — é só pedir à IA para escrever os capítulos.")).color(p.accent).size(12.5));
                    }
                    ui.add_space(8.0);
                    if ui.add(egui::Button::new(RichText::new("✨ Pedir à IA para criar missões agora").color(Color32::WHITE).strong()).fill(p.accent).min_size(Vec2::new(260.0, 36.0)).corner_radius(18)).clicked() {
                        ask_ai = Some(format!("Crie uma linha de missões completa para o meu modpack na pasta {chosen_dir}. Veja os mods instalados primeiro."));
                    }
                });
                return;
            }

            if self.quests.chapter_idx >= tree.chapters.len() {
                self.quests.chapter_idx = 0;
            }
            // Chapter tabs bar
            ui.horizontal_wrapped(|ui| {
                for (i, ch) in tree.chapters.iter().enumerate() {
                    let sel = i == self.quests.chapter_idx;
                    let b = egui::Button::new(RichText::new(format!("{} ({})", ch.name, ch.quests.len())).size(13.0).color(if sel { Color32::WHITE } else { p.text }))
                        .fill(if sel { p.accent } else { p.soft })
                        .stroke(Stroke::new(1.0_f32, if sel { p.accent } else { p.border }))
                        .corner_radius(14);
                    if ui.add(b).clicked() {
                        self.quests.chapter_idx = i;
                        self.quests.selected_id = None;
                        self.quests.pan = Vec2::ZERO;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ch = &tree.chapters[self.quests.chapter_idx];
                    if ui.small_button("Centralizar").clicked() {
                        self.quests.pan = Vec2::ZERO;
                        self.quests.zoom = 1.0;
                    }
                    if ui.small_button("+").clicked() {
                        self.quests.zoom = (self.quests.zoom * 1.15).min(2.2);
                    }
                    if ui.small_button("−").clicked() {
                        self.quests.zoom = (self.quests.zoom / 1.15).max(0.45);
                    }
                    if ui.small_button("🌐 Traduzir capítulo").clicked() {
                        ask_ai = Some(format!("Traduza o capítulo \"{}\" das missões do modpack na pasta {chosen_dir} para português brasileiro.", ch.name));
                    }
                    ui.label(RichText::new(&ch.system).size(12.0).color(p.muted));
                });
            });
            ui.add_space(8.0);

            let ch = &tree.chapters[self.quests.chapter_idx];
            if self.quests.selected_id.is_none() {
                self.quests.selected_id = ch.quests.first().map(|q| q.id.clone());
            }

            let avail = ui.available_size();
            let detail_w = 300.0_f32.min(avail.x * 0.34);
            let canvas_w = (avail.x - detail_w - 14.0).max(260.0);
            let canvas_h = (avail.y - 10.0).max(320.0);

            ui.horizontal_top(|ui| {
                // Interactive quest graph canvas
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(canvas_w, canvas_h), egui::Sense::click_and_drag());
                if resp.dragged() {
                    self.quests.pan += resp.drag_delta();
                }
                if resp.hovered() {
                    let scroll = ui.input(|i| i.raw_scroll_delta.y);
                    if scroll.abs() > 0.1 {
                        self.quests.zoom = (self.quests.zoom * (1.0 + scroll * 0.0015)).clamp(0.45, 2.2);
                    }
                }
                let painter = ui.painter_at(rect);
                painter.rect(rect, CornerRadius::same(12), p.soft, Stroke::new(1.0_f32, p.border), egui::StrokeKind::Inside);

                // Subtle grid dots
                let step = 32.0 * self.quests.zoom;
                if step >= 12.0 {
                    let ox = self.quests.pan.x.rem_euclid(step);
                    let oy = self.quests.pan.y.rem_euclid(step);
                    let dot_col = p.border.gamma_multiply(0.55);
                    let mut gx = rect.min.x + ox;
                    while gx < rect.max.x {
                        let mut gy = rect.min.y + oy;
                        while gy < rect.max.y {
                            painter.circle_filled(egui::pos2(gx, gy), 1.2, dot_col);
                            gy += step;
                        }
                        gx += step;
                    }
                }

                // Compute bounding center of chapter quests so the tree starts nicely centred
                let (mut min_x, mut max_x, mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
                for q in &ch.quests {
                    min_x = min_x.min(q.x);
                    max_x = max_x.max(q.x);
                    min_y = min_y.min(q.y);
                    max_y = max_y.max(q.y);
                }
                let mid = Vec2::new((min_x + max_x) * 0.5, (min_y + max_y) * 0.5);
                let to_screen = |qx: f32, qy: f32| -> egui::Pos2 {
                    rect.center() + (Vec2::new(qx - mid.x, qy - mid.y) * self.quests.zoom) + self.quests.pan
                };

                let pos_map: std::collections::HashMap<&str, egui::Pos2> = ch.quests.iter().map(|q| (q.id.as_str(), to_screen(q.x, q.y))).collect();

                // Dependency arrows
                for q in &ch.quests {
                    let Some(&to) = pos_map.get(q.id.as_str()) else { continue };
                    for dep in &q.depends_on {
                        let Some(&from) = pos_map.get(dep.as_str()) else { continue };
                        let highlight = self.quests.selected_id.as_deref() == Some(q.id.as_str()) || self.quests.selected_id.as_deref() == Some(dep.as_str());
                        let stroke = Stroke::new(if highlight { 2.2_f32 } else { 1.4_f32 }, if highlight { p.accent } else { p.muted.gamma_multiply(0.55) });
                        painter.line_segment([from, to], stroke);
                        let dir = (to - from).normalized();
                        if dir.length_sq() > 0.5 {
                            let tip = to - dir * (26.0 * self.quests.zoom);
                            let perp = Vec2::new(-dir.y, dir.x);
                            let a1 = tip - dir * 7.0 + perp * 4.5;
                            let a2 = tip - dir * 7.0 - perp * 4.5;
                            painter.line_segment([tip, a1], stroke);
                            painter.line_segment([tip, a2], stroke);
                        }
                    }
                }

                // Quest nodes
                let click_pos = if resp.clicked() { resp.interact_pointer_pos() } else { None };
                for q in &ch.quests {
                    let c = pos_map[q.id.as_str()];
                    let nw = (104.0 * q.size.clamp(0.9, 1.35) * self.quests.zoom).clamp(58.0, 180.0);
                    let nh = (46.0 * q.size.clamp(0.9, 1.35) * self.quests.zoom).clamp(28.0, 82.0);
                    let nr = egui::Rect::from_center_size(c, Vec2::new(nw, nh));
                    if let Some(cp) = click_pos {
                        if nr.contains(cp) {
                            self.quests.selected_id = Some(q.id.clone());
                        }
                    }
                    let sel = self.quests.selected_id.as_deref() == Some(q.id.as_str());
                    let fill = if sel { p.accent_bg } else { p.bg };
                    let border = Stroke::new(if sel { 2.0_f32 } else { 1.2_f32 }, if sel { p.accent } else { p.border });
                    painter.rect(nr, CornerRadius::same(10), fill, border, egui::StrokeKind::Inside);
                    let font_sz = (12.0 * self.quests.zoom).clamp(9.0, 15.0);
                    let gal = clipped(ui, &q.title, font_sz, if sel { p.accent } else { p.text }, nw - 12.0, 2, false);
                    painter.galley(egui::pos2(c.x - gal.size().x * 0.5, c.y - gal.size().y * 0.5), gal, p.text);
                }

                ui.add_space(8.0);
                // Side inspector for selected quest
                egui::Frame::new().fill(p.soft).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(12).inner_margin(14).show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(detail_w - 28.0);
                        ui.set_min_height(canvas_h - 28.0);
                        let sel_q = self.quests.selected_id.as_deref().and_then(|id| ch.quests.iter().find(|q| q.id == id));
                        let Some(q) = sel_q else {
                            ui.label(RichText::new("Clique em uma missão na árvore para ver os detalhes.").color(p.muted));
                            return;
                        };
                        egui::ScrollArea::vertical().max_height(canvas_h - 32.0).show(ui, |ui| {
                            ui.set_width(detail_w - 34.0);
                            ui.label(RichText::new(&q.title).strong().size(17.0));
                            if !q.subtitle.is_empty() {
                                ui.label(RichText::new(&q.subtitle).size(12.5).color(p.accent));
                            }
                            if !q.description.is_empty() {
                                ui.add_space(6.0);
                                for line in &q.description {
                                    ui.add(egui::Label::new(RichText::new(line).size(13.0).color(p.muted)).wrap());
                                }
                            }
                            ui.add_space(10.0);
                            ui.label(RichText::new("Tarefas").strong().size(14.0));
                            for t in &q.tasks {
                                ui.add(egui::Label::new(RichText::new(format!("•  {t}")).size(13.0)).wrap());
                            }
                            if !q.rewards.is_empty() {
                                ui.add_space(8.0);
                                ui.label(RichText::new("Recompensas").strong().size(14.0));
                                for r in &q.rewards {
                                    ui.add(egui::Label::new(RichText::new(format!("★  {r}")).size(13.0).color(p.accent)).wrap());
                                }
                            }
                            ui.add_space(14.0);
                            if ui.add(egui::Button::new(RichText::new("★ Ajustar esta missão com a IA").color(Color32::WHITE)).fill(p.accent)).clicked() {
                                ask_ai = Some(format!(
                                    "No capítulo \"{}\" do modpack em {chosen_dir}, quero melhorar/ajustar a missão \"{}\" (id {}). O que você sugere mudar nas tarefas ou recompensas?",
                                    ch.name, q.title, q.id
                                ));
                            }
                        });
                    });
                });
            });
        });

        if let Some(msg) = ask_ai {
            self.view = View::Chat;
            self.send(msg);
        }
    }

    // ---------- settings ----------

    fn settings_view(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let width = ui.available_width().min(760.0);
            let pad = ((ui.available_width() - width) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.add_space(12.0);
                    ui.heading(RichText::new("Configurações").strong());
                    ui.add_space(6.0);
                    card(ui, &p, |ui| {
                        ui.label(RichText::new("Sua IA").strong().size(17.0));
                        ui.label(
                            RichText::new(
                                "Conecte suas contas de IA pelo CLI (sem chave de API e sem créditos extras) ou use uma chave / IA local.",
                            )
                            .color(p.muted),
                        );
                        ui.add_space(8.0);
                        // Segmented switcher: CLI (default, OpenBots-style) vs API Key / Local AI
                        egui::Frame::new()
                            .fill(p.bg)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(egui::Margin::same(4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let cli_active = !self.settings_api_tab;
                                    let b1 = egui::Button::new(
                                        RichText::new("Provedores via CLI (sem chave)")
                                            .size(13.5)
                                            .strong()
                                            .color(if cli_active { Color32::WHITE } else { p.text }),
                                    )
                                    .fill(if cli_active { p.accent } else { Color32::TRANSPARENT })
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(7));
                                    if ui.add(b1).clicked() {
                                        self.settings_api_tab = false;
                                    }
                                    let api_active = self.settings_api_tab;
                                    let b2 = egui::Button::new(
                                        RichText::new("Chave de API / IA local")
                                            .size(13.5)
                                            .strong()
                                            .color(if api_active { Color32::WHITE } else { p.text }),
                                    )
                                    .fill(if api_active { p.accent } else { Color32::TRANSPARENT })
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(7));
                                    if ui.add(b2).clicked() {
                                        self.settings_api_tab = true;
                                    }
                                });
                            });
                        ui.add_space(12.0);

                        if !self.settings_api_tab {
                            self.settings_cli_tab(ui, &p);
                        } else {
                            self.settings_api_key_tab(ui, &p);
                        }

                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.label(RichText::new("Favoritos (troca rápida na conversa)").strong().size(14.5));
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut self.fav_name_input).hint_text("apelido (ex.: Forte p/ missões, Rápido local)").desired_width(270.0));
                            if ui.add_enabled(self.ai_ready_live(), egui::Button::new("★  Salvar IA atual como favorito")).clicked() {
                                let c = self.settings.current();
                                let model_label = if c.model.trim().is_empty() { "Padrão" } else { c.model.trim() };
                                let label = if self.fav_name_input.trim().is_empty() {
                                    format!("{} · {}", storage::preset(&self.settings.provider).label, model_label)
                                } else {
                                    self.fav_name_input.trim().to_string()
                                };
                                let fav = storage::AiFavorite { name: label, provider: self.settings.provider.clone(), model: c.model.trim().to_string() };
                                if !self.settings.favorites.contains(&fav) {
                                    self.settings.favorites.push(fav);
                                }
                                self.fav_name_input.clear();
                            }
                        });
                        let mut apply_fav: Option<storage::AiFavorite> = None;
                        let mut del_fav: Option<usize> = None;
                        for (i, fav) in self.settings.favorites.iter().enumerate() {
                            ui.horizontal(|ui| {
                                let m = if fav.model.is_empty() { "Padrão" } else { &fav.model };
                                ui.label(RichText::new(format!("★ {} — {} ({})", fav.name, storage::preset(&fav.provider).label, m)).size(13.0));
                                if ui.small_button("Usar").clicked() {
                                    apply_fav = Some(fav.clone());
                                }
                                if ui.small_button("✖").clicked() {
                                    del_fav = Some(i);
                                }
                            });
                        }
                        if let Some(f) = apply_fav {
                            self.settings.apply_favorite(&f);
                            if storage::preset(&f.provider).format == storage::ApiFormat::Cli {
                                self.cli_selected = f.provider;
                            }
                        }
                        if let Some(i) = del_fav {
                            self.settings.favorites.remove(i);
                        }
                    });
                    ui.add_space(12.0);
                    card(ui, &p, |ui| {
                        ui.label(RichText::new("Minecraft").strong().size(17.0));
                        egui::Grid::new("mc_grid").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
                            ui.label("Launcher");
                            let txt = match self.settings.launcher.as_str() {
                                "official" => "Launcher oficial",
                                "prism" => "Prism Launcher",
                                _ => "Automático",
                            };
                            egui::ComboBox::from_id_salt("launcher").selected_text(txt).show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.settings.launcher, "auto".to_string(), "Automático");
                                ui.selectable_value(&mut self.settings.launcher, "official".to_string(), "Launcher oficial");
                                ui.selectable_value(&mut self.settings.launcher, "prism".to_string(), "Prism Launcher");
                            });
                            ui.end_row();
                            ui.label("Pasta .minecraft");
                            ui.add(egui::TextEdit::singleline(&mut self.settings.minecraft_dir).hint_text(minecraft::default_official_dir().to_string_lossy()).desired_width(420.0));
                            ui.end_row();
                            ui.label("Pasta do Prism");
                            ui.add(egui::TextEdit::singleline(&mut self.settings.prism_dir).hint_text(minecraft::default_prism_dir().to_string_lossy()).desired_width(420.0));
                            ui.end_row();
                        });
                        let found = minecraft::detect_minecraft_path(&minecraft::resolve_env(&self.prefs()));
                        let ok = found["exists"].as_bool() == Some(true);
                        ui.label(
                            RichText::new(if ok {
                                format!("Usando: {} ({})", found["minecraftDir"].as_str().unwrap_or(""), found["launcher"].as_str().unwrap_or(""))
                            } else {
                                "Não encontrei o Minecraft nessa pasta. Abra o launcher e jogue uma vez, ou escolha a pasta acima.".to_string()
                            })
                            .size(12.5)
                            .color(if ok { p.muted } else { p.danger }),
                        );
                    });
                    ui.add_space(12.0);
                    card(ui, &p, |ui| {
                        ui.label(RichText::new("Aparência").strong().size(17.0));
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut self.settings.dark, true, "Escuro");
                            ui.radio_value(&mut self.settings.dark, false, "Claro");
                        });
                    });
                    ui.add_space(24.0);
                });
            });
        });
    }

    fn settings_cli_tab(&mut self, ui: &mut egui::Ui, p: &Palette) {
        // Header row: "Conectados" + refresh
        ui.horizontal(|ui| {
            ui.label(RichText::new("Conectados").strong().size(15.5));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let probing = self.cli_probe_rx.is_some();
                if ui.add_enabled(!probing, egui::Button::new("⟳  Verificar")).clicked() {
                    self.trigger_cli_probe();
                }
                if probing {
                    ui.add(egui::Spinner::new().size(14.0).color(p.accent));
                }
            });
        });
        ui.add_space(6.0);

        // Search input (OpenBots-style, crisp border so it stands out)
        let search_w = ui.available_width();
        egui::Frame::new()
            .fill(p.bg)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.cli_search)
                        .frame(false)
                        .hint_text("Buscar provedores (ChatGPT, Claude, Gemini / Antigravity, OpenCode…)")
                        .desired_width((search_w - 24.0).max(160.0)),
                );
            });
        ui.add_space(6.0);

        // Connected providers list card
        let query = self.cli_search.trim().to_lowercase();
        let matching: Vec<&'static crate::cli::CliProviderSpec> = crate::cli::CLI_PROVIDERS
            .iter()
            .filter(|spec| {
                query.is_empty()
                    || spec.label.to_lowercase().contains(&query)
                    || spec.binary.to_lowercase().contains(&query)
                    || spec.subtitle_help.to_lowercase().contains(&query)
            })
            .collect();

        egui::Frame::new()
            .fill(p.bg)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(egui::Margin::same(4))
            .show(ui, |ui| {
                if matching.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new("Nenhum provedor encontrado para essa busca.").color(p.muted));
                    ui.add_space(8.0);
                }
                for (idx, spec) in matching.iter().enumerate() {
                    let st = self.cli_statuses.iter().find(|s| s.id == spec.id);
                    let installed = st.map(|s| s.installed).unwrap_or(false);
                    let logged = st.map(|s| s.logged_in).unwrap_or(false);
                    let subtitle = match st {
                        Some(s) => s.account.clone(),
                        None => "Verificando neste computador…".into(),
                    };
                    let is_selected = self.cli_selected == spec.id;
                    let is_active = self.settings.provider == spec.id;

                    let row_w = ui.available_width();
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 42.0), egui::Sense::click());
                    let painter = ui.painter();
                    let fill = if is_selected {
                        p.accent_bg
                    } else if resp.hovered() {
                        p.subtle
                    } else {
                        Color32::TRANSPARENT
                    };
                    if fill != Color32::TRANSPARENT {
                        painter.rect_filled(rect, CornerRadius::same(8), fill);
                    }
                    if is_selected {
                        painter.rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0_f32, p.accent.gamma_multiply(0.55)), egui::StrokeKind::Inside);
                    }

                    // Left neutral geometric icon inside soft badge
                    let badge = egui::Rect::from_center_size(egui::pos2(rect.min.x + 24.0, rect.center().y), Vec2::splat(28.0));
                    painter.rect_filled(badge, CornerRadius::same(7), p.subtle);
                    draw_cli_icon(painter, badge.center(), spec.id, p);

                    // Provider title + active pill
                    let tx = rect.min.x + 46.0;
                    let title_galley = painter.layout_no_wrap(spec.label.to_string(), FontId::proportional(13.5), p.text);
                    let title_pos = egui::pos2(tx, rect.min.y + 5.0);
                    painter.galley(title_pos, title_galley.clone(), p.text);
                    painter.galley(egui::pos2(title_pos.x + 0.4, title_pos.y), title_galley.clone(), p.text);

                    if is_active {
                        let tag = painter.layout_no_wrap("Em uso".into(), FontId::proportional(10.0), Color32::WHITE);
                        let tr = egui::Rect::from_min_size(
                            egui::pos2(title_pos.x + title_galley.size().x + 8.0, rect.min.y + 5.0),
                            Vec2::new(tag.size().x + 12.0, 16.0),
                        );
                        painter.rect_filled(tr, CornerRadius::same(8), p.accent);
                        painter.galley(egui::pos2(tr.min.x + 6.0, tr.center().y - tag.size().y / 2.0), tag, Color32::WHITE);
                    }

                    // Subtitle (email or availability)
                    let sub_max_w = (rect.width() - 98.0).max(120.0);
                    let sub_galley = painter.layout(subtitle, FontId::proportional(11.5), p.muted, sub_max_w);
                    painter.galley(egui::pos2(tx, rect.min.y + 23.0), sub_galley, p.muted);

                    // Right status dot + chevron
                    let dot_color = if st.is_none() {
                        p.muted
                    } else if installed && logged {
                        p.accent
                    } else if installed {
                        Color32::from_rgb(218, 165, 52)
                    } else {
                        p.muted.gamma_multiply(0.5)
                    };
                    painter.circle_filled(egui::pos2(rect.max.x - 32.0, rect.center().y), 4.0, dot_color);
                    painter.text(
                        egui::pos2(rect.max.x - 16.0, rect.center().y),
                        egui::Align2::CENTER_CENTER,
                        "›",
                        FontId::proportional(18.0),
                        p.muted,
                    );

                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.cli_selected = spec.id.to_string();
                        self.status = None;
                    }

                    if idx + 1 < matching.len() {
                        let y = rect.max.y + 1.0;
                        painter.line_segment([egui::pos2(rect.min.x + 56.0, y), egui::pos2(rect.max.x - 10.0, y)], Stroke::new(1.0_f32, p.border));
                    }
                }
            });

        ui.add_space(8.0);

        // Selected CLI detail + Runtime card
        let sel_id = self.cli_selected.clone();
        if let Some(spec) = crate::cli::cli_spec(&sel_id) {
            let st = self.cli_statuses.iter().find(|s| s.id == spec.id).cloned();
            let installed = st.as_ref().map(|s| s.installed).unwrap_or(false);
            let logged = st.as_ref().map(|s| s.logged_in).unwrap_or(false);
            let version_str = st.as_ref().map(|s| s.version.clone()).unwrap_or_default();
            let is_active = self.settings.provider == spec.id;

            // Detail panel
            egui::Frame::new()
                .fill(p.bg)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(11))
                .inner_margin(egui::Margin::same(11))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(spec.label).strong().size(15.0));
                        egui::Frame::new()
                            .fill(p.subtle)
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(7, 2))
                            .show(ui, |ui| {
                                ui.label(RichText::new(format!("CLI: {}", spec.binary)).size(11.0).color(p.muted));
                            });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if is_active {
                                egui::Frame::new()
                                    .fill(p.accent_bg)
                                    .stroke(Stroke::new(1.0_f32, p.accent))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(egui::Margin::symmetric(9, 3))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new("✔  Em uso nas conversas").size(12.0).strong().color(p.accent));
                                    });
                            } else {
                                let use_btn = egui::Button::new(RichText::new("Usar nas conversas").color(Color32::WHITE).strong())
                                    .fill(p.accent);
                                if ui.add_enabled(installed, use_btn).on_disabled_hover_text("Instale o CLI abaixo antes de usar.").clicked() {
                                    self.settings.provider = spec.id.to_string();
                                    self.status = Some((true, format!("Agora as conversas usam {} (via CLI).", spec.label)));
                                }
                            }
                        });
                    });
                    ui.add_space(6.0);

                    // Compact Model + Effort single-row controls (shows real model display names like "Opus 5.5")
                    let live_models = self.cli_models_for(spec.id);
                    let entry = self
                        .settings
                        .providers
                        .entry(spec.id.to_string())
                        .or_default();
                    let active_opt = live_models
                        .iter()
                        .find(|m| m.id == entry.model.trim() || m.effort_variants.iter().any(|(_, v)| v == entry.model.trim()))
                        .or_else(|| live_models.first());
                    let cur_label = active_opt
                        .filter(|_| !entry.model.trim().is_empty())
                        .map(|m| m.label.clone())
                        .unwrap_or_else(|| {
                            if entry.model.trim().is_empty() {
                                active_opt.map(|m| m.label.clone()).unwrap_or_else(|| "Padrão da conta".to_string())
                            } else {
                                entry.model.clone()
                            }
                        });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Modelo").size(13.0).color(p.muted));
                        egui::ComboBox::from_id_salt(("cli_model", spec.id))
                            .width(195.0)
                            .selected_text(cur_label)
                            .show_ui(ui, |ui| {
                                for m in &live_models {
                                    ui.selectable_value(&mut entry.model, m.id.clone(), &m.label);
                                }
                            });
                        ui.add_space(8.0);
                        ui.label(RichText::new("Esforço").size(13.0).color(p.muted));
                        let eff_opts = crate::cli::model_effort_options(spec.id, active_opt);
                        if eff_opts.is_empty() {
                            ui.label(RichText::new("Não se aplica").size(12.5).color(p.muted));
                        } else {
                            let eff_cur = eff_opts
                                .iter()
                                .find(|(k, _)| k == entry.effort.trim())
                                .map(|(_, v)| v.as_str())
                                .unwrap_or("Padrão");
                            egui::ComboBox::from_id_salt(("cli_effort", spec.id))
                                .width(126.0)
                                .selected_text(eff_cur)
                                .show_ui(ui, |ui| {
                                    for (val, lbl) in &eff_opts {
                                        ui.selectable_value(&mut entry.effort, val.clone(), lbl);
                                    }
                                });
                        }
                    });
                    ui.add_space(8.0);

                    // Connect / Test actions
                    let busy = self.test_rx.is_some() || self.cli_update_rx.is_some();
                    ui.horizontal(|ui| {
                        let login_label = if logged { "Trocar conta / entrar de novo" } else { "Conectar conta" };
                        if ui
                            .add_enabled(installed, egui::Button::new(login_label))
                            .on_disabled_hover_text("Instale o CLI primeiro usando o botão no Runtime abaixo.")
                            .clicked()
                        {
                            match crate::cli::launch_login(spec.id) {
                                Ok(()) => {
                                    self.status = Some((
                                        true,
                                        format!("Abri o login do {}. Conclua no navegador e depois clique em Reiniciar abaixo.", spec.label),
                                    ));
                                }
                                Err(e) => self.status = Some((false, e)),
                            }
                        }

                        let test_btn = egui::Button::new(RichText::new("Testar conexão").color(Color32::WHITE)).fill(p.accent);
                        if ui.add_enabled(installed && !busy, test_btn).clicked() {
                            let saved = self.settings.providers.get(spec.id);
                            let cfg = AiConfig {
                                format: storage::ApiFormat::Cli,
                                base_url: String::new(),
                                api_key: String::new(),
                                model: saved.map(|c| c.model.clone()).unwrap_or_default(),
                                effort: saved.map(|c| c.effort.clone()).unwrap_or_default(),
                                max_tokens: self.settings.max_tokens,
                                cli_id: spec.id.to_string(),
                            };
                            let (tx, rx) = channel();
                            std::thread::spawn(move || {
                                let r = ai::chat(&cfg, "Reply with the single word OK.", &[crate::agent::Msg::User("Say OK.".into())], &[])
                                    .map(|r| r.text);
                                let _ = tx.send(r);
                            });
                            self.test_rx = Some(rx);
                            self.status = Some((true, format!("Testando {}…", spec.label)));
                        }
                        if busy {
                            ui.add(egui::Spinner::new().size(16.0).color(p.accent));
                        }
                    });

                    if let Some((ok, msg)) = &self.status {
                        ui.add_space(6.0);
                        ui.label(RichText::new(msg).size(13.0).color(if *ok { p.accent } else { p.danger }));
                    }
                });

            ui.add_space(12.0);

            // Runtime card (OpenBots-style: Version + Check updates + Restart check)
            ui.label(RichText::new("Runtime").strong().size(15.0));
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(p.bg)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    // Row 1: Version + Buscar atualizações / Instalar CLI
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Versão").strong().size(13.5));
                            let ver_txt = if st.is_none() {
                                "Verificando…".to_string()
                            } else if installed {
                                if version_str.is_empty() {
                                    "Instalado neste computador".to_string()
                                } else {
                                    format!("{version_str}  ·  {}", spec.npm_pkg)
                                }
                            } else {
                                format!("Não instalado  ·  pacote {}", spec.npm_pkg)
                            };
                            ui.label(RichText::new(ver_txt).size(12.5).color(p.muted));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let updating = self.cli_update_rx.is_some();
                            let btn_txt = if installed { "Buscar atualizações" } else { "Instalar CLI" };
                            let btn = if installed {
                                egui::Button::new(btn_txt)
                            } else {
                                egui::Button::new(RichText::new(btn_txt).color(Color32::WHITE)).fill(p.accent)
                            };
                            if ui.add_enabled(!updating, btn).clicked() {
                                let id_owned = spec.id.to_string();
                                let label_owned = spec.label.to_string();
                                let (tx, rx) = channel();
                                std::thread::spawn(move || {
                                    let _ = tx.send(crate::cli::install_or_update(&id_owned));
                                });
                                self.cli_update_rx = Some(rx);
                                self.status = Some((true, format!("Instalando/atualizando {label_owned}… isso pode levar alguns segundos.")));
                            }
                        });
                    });

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(6.0);

                    // Row 2: Reiniciar (re-check installed CLIs and account sessions)
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Reiniciar").strong().size(13.5));
                            ui.label(RichText::new("Recarrega a versão e o login dos provedores instalados").size(12.5).color(p.muted));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let probing = self.cli_probe_rx.is_some();
                            if ui.add_enabled(!probing, egui::Button::new("Reiniciar")).clicked() {
                                self.trigger_cli_probe();
                                self.status = Some((true, "Recarregando status dos provedores CLI…".into()));
                            }
                        });
                    });
                });
        }
    }

    fn settings_api_key_tab(&mut self, ui: &mut egui::Ui, p: &Palette) {
        if storage::preset(&self.settings.provider).format == storage::ApiFormat::Cli {
            ui.label(
                RichText::new(format!(
                    "Você está usando {} (via CLI) no momento. Se preferir usar uma chave de API ou uma IA local (Ollama, LM Studio, OpenRouter, etc.), escolha um serviço abaixo:",
                    storage::preset(&self.settings.provider).label
                ))
                .size(13.0)
                .color(p.muted),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for pr in PRESETS.iter().filter(|pr| pr.format != storage::ApiFormat::Cli) {
                    if ui.button(pr.label).clicked() {
                        self.settings.provider = pr.id.to_string();
                        self.models.clear();
                        self.status = None;
                    }
                }
            });
            return;
        }

        egui::Grid::new("ai_grid").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
            ui.label("Serviço");
            let before = self.settings.provider.clone();
            egui::ComboBox::from_id_salt("provider")
                .width(330.0)
                .selected_text(storage::preset(&self.settings.provider).label)
                .show_ui(ui, |ui| {
                    for pr in PRESETS.iter().filter(|pr| pr.format != storage::ApiFormat::Cli) {
                        ui.selectable_value(&mut self.settings.provider, pr.id.to_string(), pr.label);
                    }
                });
            if before != self.settings.provider {
                self.models.clear();
                self.status = None;
            }
            ui.end_row();
            let preset = storage::preset(&self.settings.provider);
            ui.label("");
            ui.label(RichText::new(preset.key_help).size(12.0).color(p.muted));
            ui.end_row();
            let show_key = self.show_key;
            let cfg = self.settings.current_mut();
            ui.label("Endereço");
            ui.add(egui::TextEdit::singleline(&mut cfg.base_url).desired_width(420.0));
            ui.end_row();
            ui.label("Chave da API");
            ui.horizontal(|ui| {
                let hint = if preset.needs_key { "cole a sua chave aqui" } else { "não precisa (deixe vazio)" };
                ui.add(egui::TextEdit::singleline(&mut cfg.api_key).password(!show_key).hint_text(hint).desired_width(330.0));
                if ui.small_button(if show_key { "esconder" } else { "mostrar" }).clicked() {
                    self.show_key = !show_key;
                }
            });
            ui.end_row();
            let cfg = self.settings.current_mut();
            ui.label("Modelo");
            ui.add(egui::TextEdit::singleline(&mut cfg.model).hint_text(preset.model_hint).desired_width(330.0));
            ui.end_row();
            if !self.models.is_empty() {
                ui.label("");
                let cfg = self.settings.current_mut();
                egui::ComboBox::from_id_salt("models").width(330.0).height(360.0).selected_text("Escolher da lista…").show_ui(ui, |ui| {
                    for m in &self.models {
                        if ui.selectable_label(cfg.model == *m, m).clicked() {
                            cfg.model = m.clone();
                        }
                    }
                });
                ui.end_row();
            }
            if self.settings.provider == "custom" {
                ui.label("Formato");
                let cfg = self.settings.current_mut();
                ui.checkbox(&mut cfg.anthropic_format, "Usa a API da Anthropic (Messages) em vez da OpenAI");
                ui.end_row();
            }
            ui.label("Tokens por resposta");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut self.settings.max_tokens).range(1024..=128000).speed(256));
                ui.label(RichText::new("(usado no Claude; o original usa 16384)").size(12.0).color(p.muted));
            });
            ui.end_row();
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let busy = self.models_rx.is_some() || self.test_rx.is_some();
            if ui.add_enabled(!busy, egui::Button::new("Carregar modelos")).clicked() {
                let cfg = self.ai_config();
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let _ = tx.send(ai::list_models(&cfg));
                });
                self.models_rx = Some(rx);
                self.status = Some((true, "Buscando os modelos…".into()));
            }
            let test = egui::Button::new(RichText::new("Testar conexão").color(Color32::WHITE)).fill(p.accent);
            if ui.add_enabled(!busy && self.settings.ai_ready(), test).clicked() {
                let cfg = self.ai_config();
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let r = ai::chat(&cfg, "Reply with the single word OK.", &[crate::agent::Msg::User("Say OK.".into())], &[]).map(|r| r.text);
                    let _ = tx.send(r);
                });
                self.test_rx = Some(rx);
                self.status = Some((true, "Testando…".into()));
            }
            if busy {
                ui.add(egui::Spinner::new().color(p.accent));
            }
        });
        if let Some((ok, msg)) = &self.status {
            ui.add_space(4.0);
            ui.label(RichText::new(msg).color(if *ok { p.accent } else { p.danger }));
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Dica: para instalar mods a IA precisa saber usar ferramentas (tool calling). Modelos fortes recomendados: GPT, Claude Sonnet/Opus, Gemini Pro, DeepSeek. Em IA local, prefira Qwen 3 ou Llama 3.1+ com 14B ou mais.",
            )
            .size(12.0)
            .color(p.muted),
        );
    }

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot.clone() else { return };
        ctx.style_mut(|style| style.interaction.tooltip_delay = 3600.0);
        self.frame += 1;
        ctx.request_repaint();
        let mut saved = false;
        ctx.input(|i| {
            for e in &i.raw.events {
                if let egui::Event::Screenshot { image, .. } = e {
                    let mut bytes = Vec::with_capacity(image.pixels.len() * 4);
                    for px in &image.pixels {
                        bytes.extend_from_slice(&px.to_srgba_unmultiplied());
                    }
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = image::save_buffer(&path, &bytes, image.size[0] as u32, image.size[1] as u32, image::ColorType::Rgba8);
                    saved = true;
                }
            }
        });
        if saved || self.frame > 900 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let ready_for_shot = self.frame >= 120
            && ((self.cli_probe_rx.is_none() && self.cli_models_rx.is_none() && self.srv.diag_rx.is_none()) || self.frame >= 480);
        if ready_for_shot && !self.shot_requested {
            self.shot_requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
    }
}

fn card(ui: &mut egui::Ui, p: &Palette, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(p.soft).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(14).inner_margin(18).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

fn format_size(b: u64) -> String {
    if b >= 1024 * 1024 {
        format!("{:.1} MB", b as f64 / 1048576.0)
    } else {
        format!("{} KB", b / 1024)
    }
}

fn draw_item(ui: &mut egui::Ui, item: &Item, p: &Palette, width: f32) {
    match item {
        Item::User(t) => {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                egui::Frame::new().fill(p.accent_bg).stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.35))).corner_radius(14).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
                    ui.set_max_width(width * 0.72);
                    ui.add(egui::Label::new(RichText::new(t).size(15.0)).wrap());
                });
            });
        }
        Item::Assistant(t) => {
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(6), p.accent);
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "M", FontId::proportional(13.0), Color32::WHITE);
                ui.vertical(|ui| {
                    ui.set_max_width(width - 36.0);
                    markdown(ui, t, p);
                });
            });
        }
        Item::Tool { label, ok, detail } => {
            egui::Frame::new().fill(p.soft).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(10).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    match ok {
                        None => {
                            ui.add(egui::Spinner::new().size(14.0).color(p.accent));
                        }
                        Some(true) => {
                            ui.label(RichText::new("✔").color(p.accent));
                        }
                        Some(false) => {
                            ui.label(RichText::new("✖").color(p.danger));
                        }
                    }
                    ui.label(RichText::new(label).size(13.5));
                    if !detail.is_empty() {
                        ui.add(egui::Label::new(RichText::new(format!("· {detail}")).size(12.5).color(p.muted)).truncate());
                    }
                });
            });
        }
        Item::Error(e) => {
            egui::Frame::new().fill(p.danger.gamma_multiply(0.12)).stroke(Stroke::new(1.0_f32, p.danger.gamma_multiply(0.6))).corner_radius(10).inner_margin(12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Algo deu errado").strong().color(p.danger));
                ui.add(egui::Label::new(e).wrap());
            });
        }
        Item::Notice(n) => {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(n).italics().size(12.5).color(p.muted));
            });
        }
    }
}

/// A small Markdown reader: headings, bullets, numbered lists, **bold**, `code`, [links](url).
fn markdown(ui: &mut egui::Ui, text: &str, p: &Palette) {
    let mut in_code = false;
    for raw in text.lines() {
        let line = raw.trim_end();
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            ui.label(RichText::new(line).monospace().size(13.0).color(p.text));
            continue;
        }
        if line.trim().is_empty() {
            ui.add_space(4.0);
            continue;
        }
        let trimmed = line.trim_start();
        let indent = (line.len() - trimmed.len()) as f32 * 4.0;
        if let Some(h) = trimmed.strip_prefix("### ").or_else(|| trimmed.strip_prefix("## ")).or_else(|| trimmed.strip_prefix("# ")) {
            ui.add_space(4.0);
            ui.add(egui::Label::new(inline_job(h, p, 17.0, true)).wrap());
            continue;
        }
        let (prefix, rest) = if let Some(r) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")).or_else(|| trimmed.strip_prefix("• ")) {
            ("•  ".to_string(), r)
        } else if let Some(pos) = trimmed.find(". ") {
            if pos <= 3 && trimmed[..pos].chars().all(|c| c.is_ascii_digit()) {
                (format!("{}. ", &trimmed[..pos]), &trimmed[pos + 2..])
            } else {
                (String::new(), trimmed)
            }
        } else {
            (String::new(), trimmed)
        };
        ui.horizontal_top(|ui| {
            ui.add_space(indent);
            if !prefix.is_empty() {
                ui.label(RichText::new(prefix).size(15.0).color(p.accent));
            }
            ui.add(egui::Label::new(inline_job(rest, p, 15.0, false)).wrap());
        });
    }
}

fn inline_job(text: &str, p: &Palette, size: f32, heading: bool) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let normal = TextFormat { font_id: FontId::proportional(size), color: p.text, ..Default::default() };
    let bold = TextFormat { font_id: FontId::proportional(size), color: if heading { p.text } else { p.text }, underline: Stroke::NONE, ..Default::default() };
    let strong_color = if heading { p.accent } else { p.text };
    let code = TextFormat { font_id: FontId::monospace(size - 1.5), color: p.text, background: p.subtle, ..Default::default() };
    let mut rest = text;
    let mut is_bold = heading;
    while !rest.is_empty() {
        let next_bold = rest.find("**");
        let next_code = rest.find('`');
        let next_link = rest.find('[');
        let candidates = [next_bold, next_code, next_link];
        let first = candidates.iter().flatten().min().copied();
        let Some(pos) = first else {
            push(&mut job, rest, if is_bold { &bold } else { &normal }, is_bold, strong_color);
            break;
        };
        if pos > 0 {
            push(&mut job, &rest[..pos], if is_bold { &bold } else { &normal }, is_bold, strong_color);
        }
        rest = &rest[pos..];
        if rest.starts_with("**") {
            is_bold = !is_bold;
            rest = &rest[2..];
        } else if rest.starts_with('`') {
            if let Some(end) = rest[1..].find('`') {
                job.append(&rest[1..1 + end], 0.0, code.clone());
                rest = &rest[end + 2..];
            } else {
                push(&mut job, "`", &normal, false, strong_color);
                rest = &rest[1..];
            }
        } else {
            // [label](url) → label
            if let (Some(close), true) = (rest.find("]("), true) {
                if let Some(end) = rest[close..].find(')') {
                    let label = &rest[1..close];
                    let link = TextFormat { font_id: FontId::proportional(size), color: p.accent, underline: Stroke::new(1.0_f32, p.accent), ..Default::default() };
                    job.append(label, 0.0, link);
                    rest = &rest[close + end + 1..];
                    continue;
                }
            }
            push(&mut job, "[", &normal, false, strong_color);
            rest = &rest[1..];
        }
    }
    job
}

fn push(job: &mut egui::text::LayoutJob, s: &str, fmt: &TextFormat, bold: bool, strong_color: Color32) {
    let mut f = fmt.clone();
    if bold {
        // egui's default font has no bold face; brighter colour + slight size bump reads as emphasis.
        f.color = strong_color;
        f.font_id = FontId::proportional(fmt.font_id.size + 0.5);
        f.extra_letter_spacing = 0.2;
    }
    job.append(s, 0.0, f);
}

/// Draws a crisp OpenBots-style model radio row (checked circle with painted checkmark or empty ring + label).
fn draw_model_radio_row(ui: &mut egui::Ui, p: &Palette, label: &str, selected: bool, dark: bool) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), egui::Sense::click());
    let painter = ui.painter();
    if resp.hovered() {
        painter.rect_filled(rect, CornerRadius::same(7), p.subtle.gamma_multiply(0.8));
    }
    let cc = egui::pos2(rect.min.x + 12.0, rect.center().y);
    if selected {
        let fill = if dark { Color32::WHITE } else { p.accent };
        let fg = if dark { p.bg } else { Color32::WHITE };
        painter.circle_filled(cc, 7.5, fill);
        let s = Stroke::new(1.8_f32, fg);
        painter.line_segment([cc + Vec2::new(-3.2, 0.2), cc + Vec2::new(-0.8, 2.8)], s);
        painter.line_segment([cc + Vec2::new(-0.8, 2.8), cc + Vec2::new(3.6, -2.6)], s);
    } else {
        painter.circle_stroke(cc, 7.2, Stroke::new(1.2_f32, p.muted.gamma_multiply(0.65)));
    }
    let max_text_w = (rect.width() - 34.0).max(80.0);
    let galley = clipped(ui, label, 13.8, p.text, max_text_w, 1, selected);
    let ty = rect.center().y - galley.size().y / 2.0;
    painter.galley(egui::pos2(rect.min.x + 28.0, ty), galley, p.text);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Draws a simple neutral geometric badge icon for each CLI provider (no trademark logos).
fn draw_cli_icon(painter: &egui::Painter, c: egui::Pos2, id: &str, p: &Palette) {
    match id {
        "cli_chatgpt" => {
            // Simple neutral hexagon ring + center dot
            let col = Color32::from_rgb(76, 178, 134);
            let r = 8.5_f32;
            let mut pts = Vec::with_capacity(6);
            for i in 0..6 {
                let a = (i as f32) * std::f32::consts::TAU / 6.0 - std::f32::consts::FRAC_PI_6;
                pts.push(egui::pos2(c.x + r * a.cos(), c.y + r * a.sin()));
            }
            painter.add(egui::Shape::closed_line(pts, Stroke::new(1.8_f32, col)));
            painter.circle_filled(c, 2.3, col);
        }
        "cli_claude" => {
            // Simple neutral 8-ray compass/starburst
            let col = Color32::from_rgb(218, 132, 86);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::TAU / 8.0;
                let inner = 2.0_f32;
                let outer = if i % 2 == 0 { 8.8_f32 } else { 6.2_f32 };
                painter.line_segment(
                    [
                        egui::pos2(c.x + inner * a.cos(), c.y + inner * a.sin()),
                        egui::pos2(c.x + outer * a.cos(), c.y + outer * a.sin()),
                    ],
                    Stroke::new(1.8_f32, col),
                );
            }
        }
        "cli_opencode" => {
            // Simple neutral framed terminal square
            let col = p.text;
            let outer = egui::Rect::from_center_size(c, Vec2::splat(16.0));
            let inner = egui::Rect::from_center_size(c, Vec2::splat(8.0));
            painter.rect_stroke(outer, CornerRadius::same(3), Stroke::new(1.8_f32, col), egui::StrokeKind::Inside);
            painter.rect_filled(inner, CornerRadius::same(1), col.gamma_multiply(0.45));
        }
        "cli_gemini" => {
            // Simple neutral 4-point diamond (convex polygon + inner highlight)
            let col = Color32::from_rgb(92, 152, 232);
            let pts = vec![
                egui::pos2(c.x, c.y - 9.0),
                egui::pos2(c.x + 8.5, c.y),
                egui::pos2(c.x, c.y + 9.0),
                egui::pos2(c.x - 8.5, c.y),
            ];
            painter.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
            painter.circle_filled(c, 2.5, p.subtle);
        }
        _ => {
            painter.circle_stroke(c, 7.5, Stroke::new(1.8_f32, p.accent));
        }
    }
}

/// True when Minecraft version `a` is older than `b` ("1.20.1" < "1.21", "1.21.4" < "26.1").
fn version_older(a: &str, b: &str) -> bool {
    let parse = |s: &str| -> Vec<u32> { s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).map(|x| x.parse().unwrap_or(0)).collect() };
    let (mut x, mut y) = (parse(a), parse(b));
    match (x.first() == Some(&1), y.first() == Some(&1)) {
        (true, false) => return true,
        (false, true) => return false,
        _ => {}
    }
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    x < y
}

fn mode_label(id: &str) -> &'static str {
    MODES.iter().find(|m| m.0 == id).map(|m| m.1).unwrap_or("Auto")
}

fn loader_label(id: &str) -> &'static str {
    match id {
        "fabric" => "Fabric",
        "forge" => "Forge",
        "neoforge" => "NeoForge",
        "quilt" => "Quilt",
        _ => "Auto",
    }
}

/// Text cut to `rows` lines with an ellipsis.
fn clipped(ui: &egui::Ui, text: &str, size: f32, color: Color32, max_w: f32, rows: usize, mono: bool) -> Arc<egui::Galley> {
    let font = if mono { FontId::monospace(size) } else { FontId::proportional(size) };
    let mut job = egui::text::LayoutJob::simple(text.to_string(), font, color, max_w);
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = rows == 1;
    job.wrap.overflow_character = Some('…');
    ui.fonts(|f| f.layout_job(job))
}

/// The app's own icon and wordmark, centred on `center`.
fn draw_brand(ui: &egui::Ui, center: egui::Pos2, p: &Palette, icon_tex: Option<&egui::TextureHandle>) {
    let mut job = egui::text::LayoutJob::default();
    let f = |c: Color32| TextFormat { font_id: FontId::proportional(15.0), color: c, extra_letter_spacing: 2.5, ..Default::default() };
    job.append("PACK", 0.0, f(p.text));
    job.append("PILOT", 0.0, f(p.accent));
    let galley = ui.fonts(|fo| fo.layout_job(job));
    let mark = 30.0;
    let gap = 9.0;
    let total = mark + gap + galley.size().x;
    let left = center.x - total / 2.0;
    let painter = ui.painter();
    let block = egui::Rect::from_min_size(egui::pos2(left, center.y - mark / 2.0), Vec2::splat(mark));
    if let Some(tex) = icon_tex {
        painter.image(
            tex.id(),
            block,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        painter.rect_filled(block, CornerRadius::same(5), hex(0x7a5230));
        let top = egui::Rect::from_min_size(block.min, Vec2::new(mark, 9.0));
        painter.rect_filled(top, CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 }, p.accent);
    }
    let pos = egui::pos2(left + mark + gap, center.y - galley.size().y / 2.0);
    painter.galley(pos, galley.clone(), p.text);
    painter.galley(pos + Vec2::new(0.6, 0.0), galley, p.text);
}

fn format_downloads(n: u64) -> String {
    let f = n as f64;
    if f >= 1e9 {
        format!("{:.1}B", f / 1e9)
    } else if f >= 1e6 {
        format!("{:.1}M", f / 1e6)
    } else if f >= 1e3 {
        format!("{:.1}K", f / 1e3)
    } else if n == 0 {
        "—".to_string()
    } else {
        n.to_string()
    }
}

/// One card of the "Populares" row. Returns true when clicked.
fn popular_card(ui: &mut egui::Ui, m: &PopularMod, tex: Option<&egui::TextureHandle>, size: Vec2, p: &Palette) -> bool {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let hovered = resp.hovered();
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(14),
        if hovered { p.subtle } else { p.soft },
        Stroke::new(1.0_f32, if hovered { p.border_focus } else { p.border }),
        egui::StrokeKind::Inside,
    );

    let icon = egui::Rect::from_min_size(rect.min + Vec2::splat(14.0), Vec2::splat(42.0));
    match tex {
        Some(t) => {
            painter.rect_filled(icon, CornerRadius::same(9), p.subtle);
            painter.image(t.id(), icon, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
        None => {
            painter.rect_filled(icon, CornerRadius::same(9), p.subtle);
            let letter: String = m.title.chars().take(1).collect();
            painter.text(icon.center(), egui::Align2::CENTER_CENTER, letter, FontId::proportional(20.0), p.secondary);
        }
    }

    let title = clipped(ui, &m.title, 14.5, p.text, (size.x - 82.0).max(60.0), 1, false);
    let dl = clipped(ui, &format_downloads(m.downloads), 12.0, p.muted, size.x - 82.0, 1, false);
    let desc = clipped(ui, &m.description, 12.5, p.secondary, size.x - 28.0, 2, false);
    let text_x = rect.min.x + 68.0;
    painter.galley(egui::pos2(text_x, rect.min.y + 14.0), title.clone(), p.text);
    painter.galley(egui::pos2(text_x + 0.35, rect.min.y + 14.0), title, p.text);
    painter.galley(egui::pos2(text_x, rect.min.y + 36.0), dl, p.muted);
    painter.galley(egui::pos2(rect.min.x + 14.0, rect.min.y + 68.0), desc, p.secondary);

    let mut x = rect.min.x + 14.0;
    let y = rect.max.y - 27.0;
    for loader in &m.loaders {
        let galley = clipped(ui, loader, 11.0, p.muted, size.x, 1, false);
        let chip_w = galley.size().x + 16.0;
        if x + chip_w > rect.max.x - 10.0 { break; }
        let chip = egui::Rect::from_min_size(egui::pos2(x, y), Vec2::new(chip_w, 18.0));
        painter.rect(chip, CornerRadius::same(6), p.bg, Stroke::new(1.0_f32, p.border_soft), egui::StrokeKind::Inside);
        painter.galley(egui::pos2(chip.min.x + 8.0, chip.center().y - galley.size().y / 2.0), galley, p.muted);
        x += chip_w + 6.0;
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("Pedir para instalar {}", m.title)).clicked()
}
/// The most downloaded mods on Modrinth, like the original's "Popular" row (project_type:mod, index=downloads).
fn fetch_popular() -> Vec<PopularMod> {
    let url = "https://api.modrinth.com/v2/search?limit=4&index=downloads&facets=%5B%5B%22project_type%3Amod%22%5D%5D";
    let Ok(v) = crate::http::get_json(url) else { return vec![] };
    let mut out = vec![];
    for h in v["hits"].as_array().cloned().unwrap_or_default() {
        let cats: Vec<String> = h["categories"].as_array().map(|a| a.iter().filter_map(|c| c.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
        let loaders = ["fabric", "forge", "neoforge"].iter().filter(|l| cats.iter().any(|c| c == *l)).map(|l| loader_label(l).to_string()).collect();
        out.push(PopularMod {
            title: h["title"].as_str().unwrap_or("").to_string(),
            description: h["description"].as_str().unwrap_or("").to_string(),
            downloads: h["downloads"].as_u64().unwrap_or(0),
            loaders,
            icon: h["icon_url"].as_str().filter(|u| !u.is_empty()).and_then(fetch_icon),
        });
    }
    out
}

fn fetch_icon(url: &str) -> Option<(usize, usize, Vec<u8>)> {
    use std::io::Read;
    let resp = crate::http::agent(20).get(url).call().ok()?;
    let mut buf = Vec::new();
    resp.into_reader().take(4_000_000).read_to_end(&mut buf).ok()?;
    let img = image::load_from_memory(&buf).ok()?.thumbnail(96, 96).to_rgba8();
    Some((img.width() as usize, img.height() as usize, img.into_raw()))
}

fn fetch_game_versions() -> Vec<String> {
    let Ok(v) = crate::http::get_json("https://api.modrinth.com/v2/tag/game_version") else { return vec![] };
    let mut out = vec![];
    for e in v.as_array().cloned().unwrap_or_default() {
        if e["version_type"].as_str() != Some("release") {
            continue;
        }
        let ver = e["version"].as_str().unwrap_or("").to_string();
        out.push(ver.clone());
        if ver == "1.16.5" || out.len() >= 45 {
            break;
        }
    }
    out
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.apply_style(ctx);
        self.poll(ctx);
        let p = self.pal();
        egui::TopBottomPanel::top("header")
            .exact_height(54.0)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(p.bar).inner_margin(egui::Margin::symmetric(22, 0)))
            .show(ctx, |ui| self.header(ui));
        if self.view == View::Chat {
            let active_chat = !self.chats[self.current].items.is_empty();
            if active_chat {
                egui::TopBottomPanel::bottom("composer_panel")
                    .show_separator_line(false)
                    .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin { left: 24, right: 24, top: 8, bottom: 10 }))
                    .show(ctx, |ui| self.composer(ui, &p));
            }
        }
        self.history_window(ctx);
        egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::symmetric(24, 6))).show(ctx, |ui| match self.view {
            View::Chat => self.chat_view(ui),
            View::Installed => self.installed_view(ui),
            View::Port => self.port_view(ui),
            View::Server => self.server_view(ui),
            View::Quests => self.quests_view(ui),
            View::Settings => self.settings_view(ui),
        });
        self.srv_close_guard(ctx);
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() {
            for p_file in dropped {
                self.attach_path(&p_file);
            }
            self.view = View::Chat;
        }
        let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering_files {
            let screen = ctx.screen_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop_overlay")));
            painter.rect_filled(screen, CornerRadius::ZERO, Color32::from_black_alpha(150));
            let box_rect = egui::Rect::from_center_size(screen.center(), Vec2::new(420.0, 96.0));
            painter.rect(box_rect, CornerRadius::same(16), p.soft, Stroke::new(1.5_f32, p.accent), egui::StrokeKind::Inside);
            painter.text(
                box_rect.center() - Vec2::new(0.0, 10.0),
                egui::Align2::CENTER_CENTER,
                "Solte o arquivo aqui para anexar ao chat",
                FontId::proportional(16.0),
                p.text,
            );
            painter.text(
                box_rect.center() + Vec2::new(0.0, 14.0),
                egui::Align2::CENTER_CENTER,
                "Logs de crash (.txt/.log), configs ou modpacks (.mrpack)",
                FontId::proportional(12.5),
                p.muted,
            );
        }
        if self.settings_changed() {
            if self.screenshot.is_none() {
                storage::save_settings(&self.settings);
            }
            self.saved_settings = self.settings.clone();
        }
        self.handle_screenshot(ctx);
    }
}

impl App {
    fn settings_changed(&self) -> bool {
        serde_json::to_string(&self.settings).ok() != serde_json::to_string(&self.saved_settings).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> App {
        let settings = Settings::default();
        let chats = vec![Chat::new()];
        App {
            saved_settings: settings.clone(),
            settings,
            chats,
            current: 0,
            view: View::Chat,
            input: String::new(),
            attachments: vec![],
            running: None,
            progress: None,
            scroll_to_bottom: false,
            versions: vec!["1.21.1".into()],
            versions_rx: None,
            mode: String::new(),
            show_history: false,
            popular: vec![],
            popular_rx: None,
            popular_tex: vec![],
            port: PortForm::default(),
            quests: QuestViewer::default(),
            show_ai_switcher: false,
            fav_name_input: String::new(),
            detection: Some(Detection {
                shared_mods_dir: String::new(),
                shared_shaderpacks_dir: String::new(),
                shared_resourcepacks_dir: String::new(),
                profiles: vec![],
            }),
            profile_idx: 0,
            installed_custom_dir: String::new(),
            installed: None,
            installed_notice: None,
            pending_remove: None,
            health_rx: None,
            health_report: None,
            update_check_rx: None,
            update_plan: None,
            update_apply_rx: None,
            show_backups: false,
            backup_busy_rx: None,
            pending_restore: None,
            show_key: false,
            models: vec![],
            models_rx: None,
            test_rx: None,
            status: None,
            settings_api_tab: false,
            cli_search: String::new(),
            cli_selected: "cli_gemini".into(),
            cli_statuses: vec![],
            cli_probe_rx: None,
            cli_update_rx: None,
            picker_provider: "cli_gemini".into(),
            picker_search: String::new(),
            picker_show_legacy: false,
            cli_models_catalog: std::collections::BTreeMap::new(),
            cli_models_rx: None,
            screenshot: None,
            frame: 0,
            shot_requested: false,
            style_dark: None,
            brand_tex: None,
            srv: server_page::ServerPage::default(),
        }
    }

    #[test]
    fn composer_focus_and_typing_work_in_home_and_active_chat() {
        let ctx = egui::Context::default();
        let mut app = test_app();
        let input_id = egui::Id::new("composer_input");

        for (case_name, active_chat) in [("home", false), ("active_chat", true)] {
            app.input.clear();
            app.chats[0].items = if active_chat { vec![Item::User("oi".into())] } else { vec![] };
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1180.0, 760.0));
            let mut te_rect = egui::Rect::NOTHING;

            let run_frame = |app: &mut App, events: Vec<egui::Event>, te_rect: &mut egui::Rect| {
                let mut raw = egui::RawInput::default();
                raw.screen_rect = Some(screen);
                raw.focused = true;
                raw.events = events;
                let _ = ctx.run(raw, |ctx| {
                    app.apply_style(ctx);
                    let p = app.pal();
                    if active_chat {
                        egui::TopBottomPanel::bottom("composer_panel")
                            .show_separator_line(false)
                            .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin { left: 24, right: 24, top: 8, bottom: 10 }))
                            .show(ctx, |ui| app.composer(ui, &p));
                    }
                    egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::symmetric(24, 6))).show(ctx, |ui| {
                        app.chat_view(ui);
                    });
                    if let Some(r) = ctx.read_response(input_id) {
                        *te_rect = r.rect;
                    }
                });
            };

            // Warmup frame (2 frames so bottom panel settles to its content height).
            run_frame(&mut app, vec![], &mut te_rect);
            run_frame(&mut app, vec![], &mut te_rect);
            assert!(te_rect.width() > 200.0 && te_rect.height() >= 50.0 && te_rect.height() < 200.0, "[{case_name}] unexpected te_rect={te_rect:?}");
            let click_pos = te_rect.center();

            // Click press + release inside the text box
            run_frame(&mut app, vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton { pos: click_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            ], &mut te_rect);
            run_frame(&mut app, vec![
                egui::Event::PointerButton { pos: click_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
            ], &mut te_rect);
            assert!(ctx.memory(|m| m.has_focus(input_id)), "[{case_name}] composer should have focus after click");

            // Type text
            run_frame(&mut app, vec![
                egui::Event::Text("quero instalar o Sodium".into()),
            ], &mut te_rect);
            assert_eq!(app.input, "quero instalar o Sodium", "[{case_name}] typed text should appear in input");
        }
    }
}
