//! The window, laid out like a dashboard: a sidebar with the pages, recent
//! conversations, the person's Minecraft instances and the AI in use (shell.rs),
//! a home screen with a landscape, the message box, quick actions and
//! popular mods, and a Monitor column on wide windows. Settings is where the
//! person picks their own AI.

mod calendar_page;
mod catalog;
mod chat;
mod local_models;
mod replay;
mod desk;
mod editors;
mod kits;
mod extras;
mod home;
mod installed_page;
mod pack_chat;
mod server_page;
mod shell;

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

/// This chip opens the "Mandar mundo para amigos" tab of the Portar page.
const SHARE_CHIP: &str = "Mandar meu mundo para um amigo";

/// This chip opens the "Portar" page instead of sending a message.
const PORT_CHIP: &str = "Portar meu modpack e mundo para uma versão nova";

/// Mode id, picker label and the matching question on the home screen.
const MODES: &[(&str, &str, &str)] = &[
    ("", "Auto", "Quais mods vamos instalar?"),
    ("mods", "Mods", "Quais mods vamos instalar?"),
    ("modpack", "Modpack", "Qual modpack vamos instalar?"),
    ("custom_pack", "Pack personalizado", "Que pack vamos montar?"),
    ("shaders", "Shaders", "Quais shaders vamos usar?"),
    ("resourcepack", "Pacotes de textura", "Quais texturas vamos usar?"),
    ("settings", "Configurações e configs", "O que vamos configurar?"),
    ("crash", "Corrigir crash", "Qual erro vamos corrigir?"),
];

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
    on_accent: Color32,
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
            Palette {
                bg: hex(0x0e1118), bar: hex(0x12161e), soft: hex(0x191e29), subtle: hex(0x222a38),
                border: hex(0x2b3444), border_soft: hex(0x242c3a), border_focus: hex(0x485970),
                accent: hex(0x64e6b0), accent_bg: hex(0x18372f), on_accent: hex(0x092e25),
                text: hex(0xf2f5fb), secondary: hex(0xc1cad8), muted: hex(0x94a1b7), danger: hex(0xff807c),
            }
        } else {
            Palette {
                bg: hex(0xf4f6fa), bar: hex(0xfafbfd), soft: Color32::WHITE, subtle: hex(0xeef2f8),
                border: hex(0xd9e0eb), border_soft: hex(0xe4e9f0), border_focus: hex(0x9cabc1),
                accent: hex(0x007856), accent_bg: hex(0xdaf4e9), on_accent: Color32::WHITE,
                text: hex(0x172031), secondary: hex(0x3c4c63), muted: hex(0x586880), danger: hex(0xb62b3e),
            }
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
enum View {
    Catalog,
    Desk,
    Chat,
    Installed,
    Calendar,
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

struct EditQuestModal {
    quest_id: String,
    source_file: String,
    system: String,
    chapter_name: String,
    title: String,
    subtitle: String,
    desc: String,
    ai_note: String,
}

struct EditChapterModal {
    chapter_name: String,
    source_file: String,
    system: String,
    new_name: String,
    ai_note: String,
}

/// In-app quest tree viewer ("Missões" tab & "Instalados -> Missões").
struct QuestViewer {
    source: usize,
    other: String,
    scanned: String,
    tree: Option<crate::quests::QuestTreeView>,
    chapter_idx: usize,
    selected_id: Option<String>,
    pan: Vec2,
    zoom: f32,
    fit_needed: bool,
    drag_offsets: std::collections::HashMap<String, Vec2>,
    dragging_quest: Option<String>,
    search: String,
    notice: Option<(bool, String)>,
    item_textures: std::collections::HashMap<String, egui::TextureHandle>,
    item_icons_dir: String,
    item_icons_rx: Option<Receiver<Vec<(String, usize, usize, Vec<u8>)>>>,
    item_icons_requested: std::collections::HashSet<String>,
    add_chapter_open: bool,
    add_chapter_name: String,
    add_chapter_prompt: String,
    edit_quest: Option<EditQuestModal>,
    edit_chapter: Option<EditChapterModal>,
    /// Show every chapter tab instead of the first two rows.
    chapters_expanded: bool,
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
            fit_needed: true,
            drag_offsets: std::collections::HashMap::new(),
            dragging_quest: None,
            search: String::new(),
            notice: None,
            item_textures: std::collections::HashMap::new(),
            item_icons_dir: String::new(),
            item_icons_rx: None,
            item_icons_requested: std::collections::HashSet::new(),
            add_chapter_open: false,
            add_chapter_name: String::new(),
            add_chapter_prompt: String::new(),
            edit_quest: None,
            edit_chapter: None,
            chapters_expanded: false,
        }
    }
}

struct Running {
    rx: Receiver<Event>,
    abort: Arc<AtomicBool>,
    chat_id: String,
}

/// An AI request waiting for the person's yes or no on screen (see `agent::Event::Confirm`).
struct PendingAiConfirm {
    request: crate::tools::Confirmation,
    reply: std::sync::mpsc::Sender<Vec<bool>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum InstalledTab {
    #[default]
    Mods,
    Shaders,
    Configs,
    ResourcePacks,
    Quests,
    Map,
    HealthAndTools,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum ModStateFilter {
    #[default]
    All,
    Enabled,
    Disabled,
}

struct InstalledCache {
    mods: Vec<FileEntry>,
    shaders: Vec<FileEntry>,
    packs: Vec<FileEntry>,
    snaps_count: usize,
    snapshots: Vec<crate::backup::SnapshotInfo>,
    removals: Vec<crate::backup::RemovalInfo>,
    detected_mc: Option<String>,
    detected_loader: Option<String>,
}

struct ModVisualItem {
    display_name: Option<String>,
    version: Option<String>,
    texture: Option<egui::TextureHandle>,
    circle_texture: Option<egui::TextureHandle>,
}

struct Pending {
    dir: String,
    file: String,
}

#[derive(Clone, Debug)]
struct ChatAttachment {
    name: String,
    path: String,
    is_mrpack: bool,
    /// Extracted UTF-8 text content (tail-capped for logs) for text/log/config files.
    content: Option<String>,
    /// Persisted local screenshot/image ready to send to the AI and preview in chat.
    image: Option<storage::ImageAttachment>,
}

enum ChatImageState {
    Loading,
    Ready { tex: egui::TextureHandle, size: [usize; 2] },
    Failed,
}

#[derive(Clone)]
struct LightboxState {
    pack_title: String,
    photos: Vec<storage::ModpackPhoto>,
    index: usize,
}

struct PackTask<T> {
    origin: String,
    rx: Receiver<T>,
}

impl<T> PackTask<T> {
    fn new(origin: &str, rx: Receiver<T>) -> Self {
        Self { origin: origin.to_owned(), rx }
    }

    fn poll(slot: &mut Option<Self>, current: &str, ctx: &egui::Context) -> Option<T> {
        let task = slot.as_ref()?;
        if task.origin == current {
            match task.rx.try_recv() {
                Ok(value) => {
                    *slot = None;
                    return Some(value);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(120));
                    return None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            }
        }
        *slot = None;
        None
    }
}

pub struct App {
    editor: editors::Editor,
    kits: kits::Kits,
    desk: desk::Desk,
    settings: Settings,
    saved_settings: Settings,
    settings_error: Option<String>,
    settings_readonly: bool,
    migrate_settings: bool,
    chats: Vec<Chat>,
    current: usize,
    view: View,
    input: String,
    attachments: Vec<ChatAttachment>,
    draft_key: String,
    drafts: std::collections::HashMap<String, (String, Vec<ChatAttachment>)>,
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
    new_mods: Vec<crate::calendar::NewModSpotlight>,
    new_mods_rx: Option<Receiver<Vec<crate::calendar::NewModSpotlight>>>,
    new_mods_tex: Vec<Option<egui::TextureHandle>>,
    cal: calendar_page::CalendarPage,
    catalog: catalog::Catalog,
    port: PortForm,
    quests: QuestViewer,
    show_ai_switcher: bool,
    fav_name_input: String,
    // Installed page
    detection: Option<Detection>,
    profile_idx: usize,
    installed_custom_dir: String,
    installed: Option<InstalledCache>,
    installed_tab: InstalledTab,
    installed_filter: String,
    installed_state_filter: ModStateFilter,
    quests_preload_rx: Option<Receiver<(String, crate::quests::QuestTreeView)>>,
    mod_visuals: std::collections::HashMap<String, ModVisualItem>,
    mod_visuals_dir: String,
    mod_visuals_rx: Vec<(String, Receiver<Vec<crate::mod_icons::ModVisualMeta>>)>,
    /// Resolved real modpack/instance icons (keyed by `pack_icon_key`) for Sidebar, Instalados & Pack Chat.
    pack_icons: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    pack_icons_requested: std::collections::HashSet<String>,
    pack_icons_rx: Vec<Receiver<(String, Option<(usize, usize, Vec<u8>)>)>>,
    installed_notice: Option<(bool, String)>,
    installed_scroll_top: bool,
    pending_remove: Option<Pending>,
    health_rx: Option<PackTask<crate::health::HealthReport>>,
    health_report: Option<(String, crate::health::HealthReport)>,
    /// "Completar sozinho": missing libraries being installed in the background, and its result line.
    libfix_rx: Option<PackTask<Result<serde_json::Value, String>>>,
    libfix_msg: Option<(String, bool)>,
    // 1-click Modrinth updater + snapshot backups (Installed page)
    update_check_rx: Option<PackTask<Result<crate::updater::UpdatePlan, String>>>,
    update_plan: Option<(String, crate::updater::UpdatePlan)>,
    selected_updates: std::collections::HashSet<String>,
    update_apply_rx: Option<PackTask<Result<crate::updater::UpdateApplyResult, String>>>,
    backup_busy_rx: Option<PackTask<Result<String, String>>>,
    pending_restore: Option<(String, String, String, RestorePreview)>,
    /// (game folder, removal) waiting for a yes before its kept files are deleted for good.
    pending_purge: Option<(String, crate::backup::RemovalInfo)>,
    ram_shader_tier: minecraft::ShaderRamTier,
    ram_selected_gb: u64,
    ram_cached: Option<(String, minecraft::ShaderRamTier, minecraft::RamPlan)>,
    installed_launchers: Option<Vec<minecraft::DetectedLauncher>>,
    launch_rx: Option<Receiver<Result<serde_json::Value, String>>>,
    launch_progress_rx: Option<Receiver<String>>,
    launch_status: Option<String>,
    pending_delete_pack: Option<minecraft::DeleteModpackSurvey>,
    delete_pack_rx: Option<Receiver<Result<serde_json::Value, String>>>,
    local_discovery: std::collections::HashMap<&'static str,local_models::Discovery>,
    streaming: bool,
    pending_ai_confirm: Option<PendingAiConfirm>,
    new_pack: Option<minecraft::NewPack>,
    import_pack_rx: Option<Receiver<Result<(serde_json::Value,minecraft::Detection), String>>>,
    import_pack_progress_rx: Option<Receiver<String>>,
    import_pack_status: Option<String>,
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
    // Safety check, mod map and the "nova versão" notice
    ex: extras::Extras,
    // Sidebar, home hero numbers and the Monitor column
    shell: shell::Shell,
    // Chat modpack photo gallery & lightbox
    chat_images: std::collections::HashMap<String, ChatImageState>,
    chat_image_tx: std::sync::mpsc::Sender<(String, Option<(usize, usize, Vec<u8>)>)>,
    chat_image_rx: Receiver<(String, Option<(usize, usize, Vec<u8>)>)>,
    paste_img_rx: Option<Receiver<(String, bool, Vec<storage::ImageAttachment>)>>,
    paste_notice: Option<String>,
    prev_ctrl_v: bool,
    last_paste_instant: Option<std::time::Instant>,
    expanded_pack_cards: std::collections::HashSet<String>,
    pack_card_filters: std::collections::HashMap<String, String>,
    pack_card_tabs: std::collections::HashMap<String, String>,
    lightbox: Option<LightboxState>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, screenshot: Option<PathBuf>) -> Self {
        install_fonts(&cc.egui_ctx);
        let brand_tex =image::load_from_memory(crate::APP_ICON_PNG).ok().map(|img| {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            cc.egui_ctx.load_texture(
                "packpilot_brand_icon",
                egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba.into_raw()),
                egui::TextureOptions::LINEAR,
            )
        });
        let (mut settings, migrate_settings, settings_error) = match storage::read_settings() {
            Ok((settings, migrate)) => (settings, migrate, None),
            Err(e) => (Settings::default(), false, Some(format!("{e} Arquivo preservado. Salvamento desativado nesta sessão."))),
        };
        if screenshot.is_some() {
            match std::env::var("MBL_THEME").as_deref() {
                Ok("light") => settings.dark = false,
                Ok("dark") => settings.dark = true,
                _ => {}
            }
        }
        // Test switch, screenshots only: show a scratch Minecraft folder (same as for `--tool`).
        if let Some(d) = screenshot.as_ref().and_then(|_| std::env::var("MBL_MCDIR").ok()) {
            settings.launcher = "official".into();
            settings.minecraft_dir = d;
        }
        // Documentation screenshots must never include personal conversation titles.
        let mut chats = if screenshot.is_some() { Vec::new() } else { storage::load_chats() };
        chats.insert(0, Chat::new());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(fetch_game_versions());
        });
        let (ptx, prx) = channel();
        std::thread::spawn(move || {
            let _ = ptx.send(fetch_popular());
        });
        let (ntx, nrx) = channel();
        std::thread::spawn(move || {
            let _ = ntx.send(crate::calendar::fetch_home_new_mods(4));
        });
        let crx_cli = crate::cli::probe_stream();
        let crx_models = crate::cli::fetch_live_models_stream();
        let mut cli_models_catalog = storage::load_cli_models_cache();
        if let Some(models) = cli_models_catalog.get_mut("cli_chatgpt") {
            for model in models.iter_mut().filter(|m| m.id == "gpt-6.3-astra") {
                model.label = "Astra 6.3".into();
            }
        }
        let is_api_provider = storage::preset(&settings.provider).format != storage::ApiFormat::Cli && settings.ai_ready();
        let initial_cli_sel = if crate::cli::cli_spec(&settings.provider).is_some() {
            settings.provider.clone()
        } else {
            "cli_gemini".into()
        };
        let env_view = std::env::var("MBL_VIEW").ok();
        let (chat_image_tx, chat_image_rx) = channel();
        if env_view.as_deref() == Some("modpack-preview") {
            let mut sample = Chat::new();
            sample.title = "Isabel's Aeroscapes".into();
            sample.items = vec![
                Item::User("Isabel's Aeroscapes me mostra esse aqui e fala o que tem nele".into()),
                Item::Tool {
                    label: "Vendo fotos e conteúdo de Isabel's Aeroscapes".into(),
                    ok: Some(true),
                    detail: "4 foto(s) · 78 mods principais".into(),
                },
                Item::ModpackCard(storage::ModpackPreview {
                    id: "modrinth:x308hQIU".into(),
                    title: "Isabel's Aeroscapes [for Create Aeronautics]".into(),
                    slug: "aeroscapes".into(),
                    source: "Modrinth".into(),
                    description: "Sobrevivência imersiva em ilhas flutuantes feita para explorar de dirigível com Create: Aeronautics.".into(),
                    icon_url: String::new(),
                    mc_version: "1.21.1".into(),
                    loader: "NeoForge".into(),
                    downloads: 15_458,
                    total_files: 132,
                    total_mb: 400,
                    mods_count: 78,
                    libraries_count: 54,
                    shaders_count: 1,
                    resourcepacks_count: 2,
                    quests_info: "FTB Quests (4 capítulos)".into(),
                    photos: vec![
                        storage::ModpackPhoto { url: "sample://sky1".into(), raw_url: "sample://sky1".into(), title: "Pôr do sol nas nuvens".into(), description: "Ilhas flutuantes sobre o mar de nuvens".into() },
                        storage::ModpackPhoto { url: "sample://sky2".into(), raw_url: "sample://sky2".into(), title: "Cachoeiras aéreas".into(), description: "Aquíferos na base das ilhas".into() },
                        storage::ModpackPhoto { url: "sample://sky3".into(), raw_url: "sample://sky3".into(), title: "Base nas alturas".into(), description: "Construção e dirigíveis".into() },
                    ],
                    contents: vec![
                        storage::ModpackContentEntry { name: "Create: Aeronautics".into(), summary: "Dirigíveis e máquinas voadoras com física realista".into(), kind: "mod".into() },
                        storage::ModpackContentEntry { name: "Terralith".into(), summary: "Mais de 150 biomas e geração de mundo".into(), kind: "mod".into() },
                        storage::ModpackContentEntry { name: "Sodium".into(), summary: "Otimização de FPS e renderização".into(), kind: "mod".into() },
                        storage::ModpackContentEntry { name: "Complementary Unbound".into(), summary: "Shader realista otimizado".into(), kind: "shader".into() },
                        storage::ModpackContentEntry { name: "Fresh Animations".into(), summary: "Animações mais vivas para mobs".into(), kind: "resourcepack".into() },
                        storage::ModpackContentEntry { name: "Architectury API".into(), summary: "Biblioteca de compatibilidade".into(), kind: "library".into() },
                    ],
                    page_url: "https://modrinth.com/modpack/aeroscapes".into(),
                }),
                Item::Assistant("O **Isabel's Aeroscapes** é um modpack de sobrevivência em ilhas flutuantes para **Minecraft 1.21.1 (NeoForge)** (~400 MB, 132 arquivos).\n\n- **Aeronaves & Tecnologia:** Create e Create: Aeronautics para construir dirigíveis reais.\n- **Exploração & Biomas:** Terralith (+150 biomas), ruínas, planadores e ganchos.\n- **Visual & Missões:** Inclui shader Complementary Unbound, texturas Fresh Animations e livro de missões FTB Quests.\n\nQuer que eu instale ele para você agora?".into()),
            ];
            chats[0] = sample;
        }
        if screenshot.is_none() {
            // Servers marked "turn on with the app", and Docker servers still running.
            crate::hosting::autostart_all();
        }
        let initial_picker_prov = std::env::var("MBL_PICKER").unwrap_or_else(|_| initial_cli_sel.clone());
        // Ask GitHub once per start for a newer Packpilot (never during a screenshot check).
        let check_release = screenshot.is_none() && std::env::var("MBL_NO_UPDATE_CHECK").is_err();
        App {
            editor: Default::default(),
            kits: Default::default(),
            desk: Default::default(),
            saved_settings: settings.clone(),
            settings_readonly: settings_error.is_some(),
            settings_error,
            migrate_settings,
            settings,
            chats,
            current: 0,
            view: match env_view.as_deref() {
                Some("desk") => View::Desk,
                Some("settings") => View::Settings,
                Some("installed") | Some("installed-chat") | Some("modmap") | Some("security") | Some("installed-quests") => View::Installed,
                Some("catalog" | "catalog-packs") => View::Catalog,
                Some("calendar") | Some("calendar-new") | Some("calendar-week") => View::Calendar,
                Some("port") | Some("share") | Some("export") | Some("serverpack") => View::Port,
                Some("server") | Some("server-lan") | Some("server-net") => View::Server,
                Some("quests") => View::Quests,
                _ => View::Chat,
            },
            input: String::new(),
            attachments: vec![],
            draft_key: String::new(),
            drafts: Default::default(),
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
            new_mods: vec![],
            new_mods_rx: Some(nrx),
            new_mods_tex: vec![],
            catalog: catalog::Catalog::new(env_view.as_deref() == Some("catalog-packs")),
            cal: {
                let mut cp = calendar_page::CalendarPage::new(env_view.as_deref() == Some("calendar-new"));
                if env_view.as_deref() == Some("calendar-week") {
                    cp.layout = calendar_page::CalLayout::Week;
                }
                cp
            },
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
            installed_tab: match env_view.as_deref() {
                Some("installed-quests") => InstalledTab::Quests,
                Some("modmap") => InstalledTab::Map,
                Some("security") => InstalledTab::HealthAndTools,
                _ => InstalledTab::Mods,
            },
            installed_filter: String::new(),
            installed_state_filter: ModStateFilter::All,
            quests_preload_rx: None,
            mod_visuals: std::collections::HashMap::new(),
            mod_visuals_dir: String::new(),
            mod_visuals_rx: vec![],
            pack_icons: std::collections::HashMap::new(),
            pack_icons_requested: std::collections::HashSet::new(),
            pack_icons_rx: vec![],
            installed_notice: None,
            installed_scroll_top: false,
            pending_remove: None,
            health_rx: None,
            health_report: None,
            libfix_rx: None,
            libfix_msg: None,
            update_check_rx: None,
            update_plan: None,
            selected_updates: Default::default(),
            update_apply_rx: None,
            backup_busy_rx: None,
            pending_restore: None,
            pending_purge: None,
            ram_shader_tier: minecraft::ShaderRamTier::Auto,
            ram_selected_gb: 0,
            ram_cached: None,
            installed_launchers: None,
            launch_rx: None,
            launch_progress_rx: None,
            launch_status: None,
            pending_delete_pack: None,
            delete_pack_rx: None,
            local_discovery:Default::default(),
            streaming:false,
            pending_ai_confirm: None,
            new_pack: None,
            import_pack_rx: None,
            import_pack_progress_rx: None,
            import_pack_status: None,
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
            ex: extras::Extras::new(check_release),
            shell: {
                let mut sh = shell::Shell::new();
                if env_view.as_deref() == Some("installed-chat") {
                    sh.pack.open = Some(true);
                }
                sh
            },
            chat_images: {
                let mut map = std::collections::HashMap::new();
                if env_view.as_deref() == Some("modpack-preview") {
                    for (idx, key) in ["sample://sky1", "sample://sky2", "sample://sky3"].iter().enumerate() {
                        let (w, h, px) = sample_preview_image(idx);
                        let tex = cc.egui_ctx.load_texture(format!("sample-{idx}"), egui::ColorImage::from_rgba_unmultiplied([w, h], &px), egui::TextureOptions::LINEAR);
                        map.insert((*key).to_string(), ChatImageState::Ready { tex, size: [w, h] });
                    }
                }
                map
            },
            chat_image_tx,
            chat_image_rx,
            paste_img_rx: None,
            paste_notice: None,
            prev_ctrl_v: false,
            last_paste_instant: None,
            expanded_pack_cards: std::collections::HashSet::new(),
            pack_card_filters: std::collections::HashMap::new(),
            pack_card_tabs: std::collections::HashMap::new(),
            lightbox: None,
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
                .map(|s| s.installed && s.logged_in)
                .unwrap_or(false);
        }
        self.settings.ai_ready()
    }

    pub(super) fn ai_probing_current(&self) -> bool {
        self.settings.format() == storage::ApiFormat::Cli
            && self.cli_probe_rx.is_some()
            && !self.cli_statuses.iter().any(|s| s.id == self.settings.provider)
    }

    pub(super) fn ai_needs_login(&self) -> bool {
        self.settings.format() == storage::ApiFormat::Cli
            && self
                .cli_statuses
                .iter()
                .find(|s| s.id == self.settings.provider)
                .is_some_and(|s| s.installed && !s.logged_in)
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
        v.selection.bg_fill = p.accent.gamma_multiply(0.27);
        v.selection.stroke = Stroke::new(1.0_f32, p.accent);
        v.window_corner_radius = CornerRadius::same(12);
        v.window_stroke = Stroke::new(1.0_f32, p.border_soft);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(8);
        }
        v.widgets.noninteractive.fg_stroke.color = p.secondary;
        v.widgets.inactive.fg_stroke.color = p.secondary;
        v.widgets.hovered.fg_stroke.color = p.text;
        v.widgets.active.fg_stroke.color = p.text;
        v.widgets.open.fg_stroke.color = p.accent;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border_soft);
        v.widgets.inactive.weak_bg_fill = p.subtle;
        v.widgets.inactive.bg_fill = p.subtle;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
        v.widgets.hovered.weak_bg_fill = p.border;
        v.widgets.hovered.bg_fill = p.subtle;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.border_focus);
        v.widgets.active.weak_bg_fill = p.border;
        v.widgets.active.bg_fill = p.border;
        v.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
        v.widgets.open.weak_bg_fill = p.subtle;
        v.widgets.open.bg_fill = p.subtle;
        v.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.accent);
        ctx.set_visuals(v);
        let heading_family = medium_font(ctx, 23.0).family;
        ctx.style_mut(|s| {
            s.spacing.item_spacing = Vec2::new(8.0, 7.0);
            s.spacing.button_padding = Vec2::new(10.0, 5.0);
            s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.5));
            s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
            s.text_styles.insert(egui::TextStyle::Heading, FontId::new(23.0, heading_family));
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
        if let Some(rx) = &self.new_mods_rx {
            if let Ok(list) = rx.try_recv() {
                if !list.is_empty() {
                    self.new_mods_tex = list
                        .iter()
                        .map(|m| m.icon_rgba.as_ref().map(|(w, h, px)| ctx.load_texture(format!("newmod-{}", m.project.id), egui::ColorImage::from_rgba_unmultiplied([*w, *h], px), egui::TextureOptions::LINEAR)))
                        .collect();
                    self.new_mods = list;
                }
                self.new_mods_rx = None;
                ctx.request_repaint();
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
        if !self.mod_visuals_rx.is_empty() {
            let mut idx = 0;
            while idx < self.mod_visuals_rx.len() {
                let mut disconnected = false;
                let dir_key = self.mod_visuals_rx[idx].0.clone();
                loop {
                    match self.mod_visuals_rx[idx].1.try_recv() {
                        Ok(batch) => {
                            for m in batch {
                                let k = format!("{dir_key}\n{}", crate::mod_icons::canonical_filename(&m.file));
                                let (tex, circle_tex) = match m.icon_rgba {
                                    Some((w, h, px)) => {
                                        let sq = ctx.load_texture(
                                            format!("modicon-{k}"),
                                            egui::ColorImage::from_rgba_unmultiplied([w, h], &px),
                                            egui::TextureOptions::LINEAR,
                                        );
                                        let circ_px = crate::mod_icons::circle_masked_rgba(w, h, &px);
                                        let circ = ctx.load_texture(
                                            format!("modicon-circle-{k}"),
                                            egui::ColorImage::from_rgba_unmultiplied([w, h], &circ_px),
                                            egui::TextureOptions::LINEAR,
                                        );
                                        (Some(sq), Some(circ))
                                    }
                                    None => (None, None),
                                };
                                let entry = self.mod_visuals.entry(k).or_insert_with(|| ModVisualItem {
                                    display_name: None,
                                    version: None,
                                    texture: None,
                                    circle_texture: None,
                                });
                                if m.display_name.is_some() {
                                    entry.display_name = m.display_name;
                                }
                                if m.version.is_some() {
                                    entry.version = m.version;
                                }
                                if tex.is_some() {
                                    entry.texture = tex;
                                }
                                if circle_tex.is_some() {
                                    entry.circle_texture = circle_tex;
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
                    self.mod_visuals_rx.remove(idx);
                } else {
                    idx += 1;
                }
            }
            if !self.mod_visuals_rx.is_empty() {
                ctx.request_repaint_after(std::time::Duration::from_millis(90));
            }
        }
        if !self.pack_icons_rx.is_empty() {
            let mut idx = 0;
            while idx < self.pack_icons_rx.len() {
                let mut disconnected = false;
                loop {
                    match self.pack_icons_rx[idx].try_recv() {
                        Ok((key, maybe_img)) => {
                            let tex = maybe_img.map(|(w, h, px)| {
                                ctx.load_texture(
                                    format!("packicon-{key}"),
                                    egui::ColorImage::from_rgba_unmultiplied([w, h], &px),
                                    egui::TextureOptions::LINEAR,
                                )
                            });
                            self.pack_icons.insert(key, tex);
                            ctx.request_repaint();
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
                if disconnected {
                    self.pack_icons_rx.remove(idx);
                } else {
                    idx += 1;
                }
            }
            if !self.pack_icons_rx.is_empty() {
                ctx.request_repaint_after(std::time::Duration::from_millis(90));
            }
        }
        if let Some(rx) = &self.quests_preload_rx {
            if let Ok((gd, tree)) = rx.try_recv() {
                self.quests_preload_rx = None;
                if self.quests.scanned != gd {
                    self.quests.scanned = gd;
                    self.quests.chapter_idx = 0;
                    self.quests.selected_id = None;
                    self.quests.pan = Vec2::ZERO;
                    self.quests.zoom = 1.0;
                    self.quests.fit_needed = true;
                    self.quests.drag_offsets.clear();
                    self.quests.notice = None;
                    self.quests.tree = Some(tree);
                    ctx.request_repaint();
                }
            }
        }
        if let Some(rx) = &self.quests.item_icons_rx {
            let mut disconnected = false;
            loop {
                match rx.try_recv() {
                    Ok(batch) => {
                        for (id, w, h, px) in batch {
                            let tex = ctx.load_texture(
                                format!("qitem-{id}"),
                                egui::ColorImage::from_rgba_unmultiplied([w, h], &px),
                                egui::TextureOptions::NEAREST,
                            );
                            self.quests.item_textures.insert(id, tex);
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
                self.quests.item_icons_rx = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
            }
        }
        let mut loading_chat_img = false;
        loop {
            match self.chat_image_rx.try_recv() {
                Ok((url, Some((w, h, px)))) => {
                    let tex = ctx.load_texture(
                        format!("chatimg-{url}"),
                        egui::ColorImage::from_rgba_unmultiplied([w, h], &px),
                        egui::TextureOptions::LINEAR,
                    );
                    self.chat_images.insert(url, ChatImageState::Ready { tex, size: [w, h] });
                    loading_chat_img = true;
                }
                Ok((url, None)) => {
                    self.chat_images.insert(url, ChatImageState::Failed);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) | Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        }
        if loading_chat_img || self.chat_images.values().any(|s| matches!(s, ChatImageState::Loading)) {
            ctx.request_repaint_after(std::time::Duration::from_millis(90));
        }
        if let Some(rx) = &self.paste_img_rx {
            if let Ok((origin, explicit, imgs)) = rx.try_recv() {
                if !imgs.is_empty() {
                    if origin == self.draft_key { self.paste_notice = None; }
                    for img in imgs {
                        let key = format!("file://{}", img.path);
                        self.ensure_chat_image(&key);
                        let target = if origin == self.draft_key {
                            &mut self.attachments
                        } else {
                            &mut self.drafts.entry(origin.clone()).or_default().1
                        };
                        target.push(ChatAttachment {
                            name: img.name.clone(),
                            path: img.path.clone(),
                            is_mrpack: false,
                            content: None,
                            image: Some(img),
                        });
                    }
                    ctx.request_repaint();
                } else if explicit && origin == self.draft_key {
                    self.paste_notice = Some("Nenhuma imagem na área de transferência — tire um print (Win+Shift+S) e aperte Ctrl+V.".into());
                }
                self.paste_img_rx = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
            }
        }
        let mut finished = false;
        if let Some(run) = &self.running {
            let id = run.chat_id.clone();
            while let Ok(ev) = run.rx.try_recv() {
                let Some(chat) = self.chats.iter_mut().find(|c| c.id == id) else { continue };
                match ev {
                    Event::TextDelta(delta) => {
                        if run.abort.load(Ordering::Relaxed) { continue; }
                        if !self.streaming { chat.items.push(Item::Assistant(String::new())); }
                        self.streaming = true;
                        if let Some(Item::Assistant(t)) = chat.items.last_mut() { t.push_str(&delta); }
                        self.progress = None;
                        ctx.request_repaint();
                    }
                    Event::Text(t) => {
                        if self.streaming { chat.items.pop(); }
                        self.streaming = false;
                        self.progress = None;
                        if !t.trim().is_empty() { chat.items.push(Item::Assistant(t)); }
                    }
                    Event::ToolStart { label } => chat.items.push(Item::Tool { label, ok: None, detail: String::new() }),
                    Event::ToolEnd { ok, detail } => {
                        if let Some(Item::Tool { ok: o, detail: d, .. }) = chat.items.iter_mut().rev().find(|i| matches!(i, Item::Tool { ok: None, .. })) {
                            *o = Some(ok);
                            *d = detail;
                        }
                        self.progress = None;
                    }
                    Event::ModpackPreview(preview) => {
                        let last_user_pos = chat
                            .items
                            .iter()
                            .rposition(|i| matches!(i, Item::User(_) | Item::UserMedia { .. }))
                            .unwrap_or(0);
                        let matched = chat.items[last_user_pos..].iter_mut().rev().find_map(|item| {
                            if let Item::ModpackCard(existing) = item {
                                let same_id = !existing.id.is_empty() && existing.id == preview.id;
                                let same_slug = !existing.slug.is_empty() && existing.slug.eq_ignore_ascii_case(&preview.slug);
                                let same_title = !existing.title.is_empty() && existing.title.eq_ignore_ascii_case(&preview.title);
                                if same_id || same_slug || same_title {
                                    return Some(existing);
                                }
                            }
                            None
                        });
                        if let Some(existing) = matched {
                            storage::merge_modpack_preview(existing, preview);
                        } else {
                            chat.items.push(Item::ModpackCard(preview));
                        }
                    }
                    Event::Progress(p) => self.progress = Some(p),
                    Event::Confirm { request, reply } => {
                        self.pending_ai_confirm = Some(PendingAiConfirm { request, reply });
                        ctx.request_repaint();
                    }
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
                self.shell.pack.scroll_to_bottom = true;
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
            ctx.request_repaint_after(std::time::Duration::from_millis(32));
        }
        if finished {
            self.streaming = false;
            self.running = None;
            self.pending_ai_confirm = None;
            self.progress = None;
            self.invalidate_pack_checks();
            self.installed = None;
            self.detection = None;
        }
    }

    // ---------- installed ----------

    fn invalidate_pack_checks(&mut self) {
        self.cal.invalidate_packs();
        self.health_rx = None;
        self.health_report = None;
        self.update_check_rx = None;
        self.update_plan = None;
        self.selected_updates.clear();
        self.pending_restore = None;
        self.pending_remove = None;
        self.libfix_msg = None;
    }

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
        if self.installed.is_none() {
            let mods = minecraft::list_files(&mods_dir, ".jar").1;
            let shaders = minecraft::list_files(&sh_dir, ".zip").1;
            let packs = minecraft::list_files(&rp_dir, ".zip").1;
            let snapshots = crate::backup::list_snapshots(std::path::Path::new(&cur_game_dir));
            let snaps_count = snapshots.len();
            let (detected_mc, detected_loader) = if cur_mc.is_none() || cur_loader.is_none() {
                if let Ok((src, _, _)) = crate::port::local_info(&minecraft::resolve_env(&self.prefs()), &cur_game_dir, false) {
                    (cur_mc.clone().or(src.mc), cur_loader.clone().or(src.loader))
                } else {
                    (cur_mc.clone(), cur_loader.clone())
                }
            } else {
                (cur_mc.clone(), cur_loader.clone())
            };
            if self.mod_visuals_dir != mods_dir {
                self.mod_visuals.clear();
                self.mod_visuals_rx.clear();
                self.mod_visuals_dir = mods_dir.clone();
            }
            let missing_mods: Vec<FileEntry> = mods
                .iter()
                .filter(|f| {
                    let k = format!("{mods_dir}\n{}", crate::mod_icons::canonical_filename(&f.name));
                    !self.mod_visuals.contains_key(&k)
                })
                .cloned()
                .collect();
            if !missing_mods.is_empty() {
                let rx = crate::mod_icons::spawn_loader(
                    PathBuf::from(&mods_dir),
                    missing_mods,
                    true,
                    self.screenshot.is_none(),
                    ui.ctx().clone(),
                );
                self.mod_visuals_rx.push((mods_dir.clone(), rx));
            }
            let missing_packs: Vec<FileEntry> = packs
                .iter()
                .filter(|f| {
                    let k = format!("{rp_dir}\n{}", crate::mod_icons::canonical_filename(&f.name));
                    !self.mod_visuals.contains_key(&k)
                })
                .cloned()
                .collect();
            if !missing_packs.is_empty() {
                let rx = crate::mod_icons::spawn_loader(
                    PathBuf::from(&rp_dir),
                    missing_packs,
                    false,
                    false,
                    ui.ctx().clone(),
                );
                self.mod_visuals_rx.push((rp_dir.clone(), rx));
            }
            if !cur_game_dir.is_empty() && self.quests.scanned != cur_game_dir && self.quests_preload_rx.is_none() {
                let gd_bg = cur_game_dir.clone();
                let repaint = ui.ctx().clone();
                let (qtx, qrx) = channel();
                std::thread::spawn(move || {
                    let tree = crate::quests::load_quest_tree(std::path::Path::new(&gd_bg));
                    let _ = qtx.send((gd_bg, tree));
                    repaint.request_repaint();
                });
                self.quests_preload_rx = Some(qrx);
            }
            self.installed = Some(InstalledCache {
                mods,
                shaders,
                packs,
                snaps_count,
                snapshots,
                removals: crate::backup::list_removals(std::path::Path::new(&cur_game_dir)),
                detected_mc,
                detected_loader,
            });
        }
        if let Some(c) = &self.installed {
            if cur_mc.is_none() {
                cur_mc = c.detected_mc.clone();
            }
            if cur_loader.is_none() {
                cur_loader = c.detected_loader.clone();
            }
        }
        if let Some(res) = PackTask::poll(&mut self.libfix_rx, &cur_game_dir, ui.ctx()) {
            self.update_check_rx = None;
            self.update_plan = None;
            self.libfix_msg = Some(match res {
                Ok(v) => {
                    let added: Vec<String> = v["installed"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|x| x["file"].as_str().map(String::from)).collect())
                        .unwrap_or_default();
                    let left: Vec<String> = v["stillMissing"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|x| x["modId"].as_str().map(String::from)).collect())
                        .unwrap_or_default();
                    if left.is_empty() {
                        (format!("Pronto! Adicionei {} biblioteca(s) que faltavam: {}. Nenhum mod foi removido. Pode abrir o jogo.", added.len(), added.join(", ")), true)
                    } else {
                        (format!("Adicionei {}, mas ainda faltam: {}. Essas não estão no Modrinth nem no servidor da FTB.", if added.is_empty() { "nada".to_string() } else { added.join(", ") }, left.join(", ")), false)
                    }
                }
                Err(e) => (e, false),
            });
            self.installed = None;
            // Check again so the card shows the pack as it is now.
            let gd = std::path::PathBuf::from(&cur_game_dir);
            let ld = cur_loader.clone();
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(crate::health::check_modpack_health(&gd, ld.as_deref()));
            });
            self.health_rx = Some(PackTask::new(&cur_game_dir, rx));
        }
        if let Some(rep) = PackTask::poll(&mut self.health_rx, &cur_game_dir, ui.ctx()) {
            self.health_report = Some((cur_game_dir.clone(), rep));
        }
        if let Some(res) = PackTask::poll(&mut self.update_check_rx, &cur_game_dir, ui.ctx()) {
            match res {
                Ok(plan) => {
                    self.installed_notice = plan.notice();
                    self.selected_updates = plan.available.iter().map(|u| u.old_filename.clone()).collect();
                    self.update_plan = Some((cur_game_dir.clone(), plan));
                }
                Err(e) => self.installed_notice = Some((false, e)),
            }
        }
        let applied = PackTask::poll(&mut self.update_apply_rx, &cur_game_dir, ui.ctx())
            .map(|result| result.map(|r| format!("{} mod(s) atualizados. Backup automático salvo.", r.updated_count)));
        let backup = PackTask::poll(&mut self.backup_busy_rx, &cur_game_dir, ui.ctx());
        for res in applied.into_iter().chain(backup) {
            self.installed_notice = Some(match res {
                Ok(msg) => (true, msg),
                Err(e) => (false, e),
            });
            self.update_plan = None;
            self.update_check_rx = None;
            self.health_rx = None;
            self.health_report = None;
            self.installed = None;
        }
        if let Some(prx) = &self.launch_progress_rx {
            while let Ok(msg) = prx.try_recv() {
                self.launch_status = Some(msg);
            }
        }
        if let Some(rx) = &self.launch_rx {
            if let Ok(res) = rx.try_recv() {
                match res {
                    Ok(v) => {
                        if let Some(path)=self.desk.launch_target.take(){self.settings.last_pack=path;}
                        let msg = v["message"].as_str().unwrap_or("Launcher aberto!").to_string();
                        let provisioned = v["provisioned"].as_bool() == Some(true);
                        let loader_fixed = v["loaderFixed"].as_bool() == Some(true);
                        self.installed_notice = Some((true, msg));
                        if provisioned || loader_fixed {
                            self.detection = None;
                        }
                    }
                    Err(e) => self.installed_notice = Some((false, e)),
                }
                self.launch_rx = None;
                self.launch_progress_rx = None;
                self.launch_status = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
        if let Some(rx) = &self.delete_pack_rx {
            if let Ok(res) = rx.try_recv() {
                match res {
                    Ok(v) => {
                        let msg = v["message"].as_str().unwrap_or("Modpack excluído com sucesso!").to_string();
                        self.installed_notice = Some((true, msg));
                        self.profile_idx = 0;
                        self.installed_custom_dir.clear();
                        self.detection = None;
                        self.installed = None;
                        self.ram_cached = None;
                        self.health_report = None;
                        self.update_plan = None;
                        self.ex.profile_changed();
                    }
                    Err(e) => self.installed_notice = Some((false, e)),
                }
                self.delete_pack_rx = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
        if let Some(prx) = &self.import_pack_progress_rx {
            while let Ok(msg) = prx.try_recv() {
                self.import_pack_status = Some(msg);
            }
        }
        if let Some(rx) = &self.import_pack_rx {
            let result=match rx.try_recv(){
                Ok(res)=>Some(res),
                Err(std::sync::mpsc::TryRecvError::Disconnected)=>Some(Err("A preparação do modpack foi interrompida.".into())),
                Err(std::sync::mpsc::TryRecvError::Empty)=>None,
            };
            if let Some(res) = result {
                match res {
                    Ok((v,fresh)) => {
                        let msg = if let Some(m) = v["message"].as_str() {
                            m.to_string()
                        } else {
                            let name = v["name"].as_str().unwrap_or("Modpack");
                            let files = v["filesInstalled"].as_u64().unwrap_or(0);
                            let ram_note = v["ramAllocatedGb"]
                                .as_u64()
                                .map(|g| format!(" · RAM ajustada para {g} GB"))
                                .unwrap_or_default();
                            format!("Pronto! \"{name}\" importado ({files} arquivo(s){ram_note}). Clique em ▶ Jogar para abrir!")
                        };
                        let new_gd = v["gameDir"].as_str().unwrap_or("").to_string();
                        self.installed_notice = Some((true, msg));
                        if !new_gd.is_empty() {
                            let target = new_gd.trim_end_matches(['/', '\\']).to_lowercase().replace('\\', "/");
                            if let Some(idx) = fresh.profiles.iter().position(|pr| {
                                pr.game_dir
                                    .as_deref()
                                    .map(|g| g.trim_end_matches(['/', '\\']).to_lowercase().replace('\\', "/") == target)
                                    .unwrap_or(false)
                            }) {
                                self.profile_idx = idx;
                                self.settings.last_pack=new_gd;
                            }
                        }
                        self.detection = Some(fresh);
                        self.invalidate_pack_checks();
                        self.installed_tab=InstalledTab::Mods;
                        self.installed = None;
                        self.ram_cached = None;
                        self.ex.profile_changed();
                    }
                    Err(e) => self.installed_notice = Some((false, e)),
                }
                self.import_pack_rx = None;
                self.import_pack_progress_rx = None;
                self.import_pack_status = None;
                ui.ctx().request_repaint();
                return;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
            }
        }

        let is_real_profile = self.profile_idx + 1 < options.len();
        let cur_is_isolated = self
            .detection
            .as_ref()
            .and_then(|d| d.profiles.get(self.profile_idx))
            .map(|pr| pr.isolated)
            .unwrap_or(is_real_profile);

        let pack_name = self
            .detection
            .as_ref()
            .and_then(|d| d.profiles.get(self.profile_idx))
            .map(shell::instance_name)
            .unwrap_or_else(|| {
                std::path::Path::new(&cur_game_dir)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| options[self.profile_idx].0.clone())
            });
        let mods_count = self.installed.as_ref().map(|c| c.mods.len()).unwrap_or(0);
        let pack_info = if !cur_game_dir.is_empty() {
            Some(pack_chat::PackInfo {
                name: pack_name.clone(),
                game_dir: cur_game_dir.clone(),
                mods_dir: mods_dir.clone(),
                mc: cur_mc.clone(),
                loader: cur_loader.clone(),
                mods: mods_count,
            })
        } else {
            None
        };
        self.shell.pack.current = pack_info.clone();

        let avail_w = ui.available_width();
        let pack_chat_shown = pack_info.is_some() && self.pack_chat_is_open(avail_w);
        let pack_has_msgs = pack_info
            .as_ref()
            .and_then(|pk| self.pack_chat_index(&pk.game_dir))
            .map(|i| !self.chats[i].items.is_empty())
            .unwrap_or(false);
        if let Some(pk) = pack_info.as_ref().filter(|_| pack_chat_shown) {
            let max_w = (avail_w - 310.0).clamp(290.0, 560.0);
            let def_w = (avail_w * 0.45).clamp(320.0, 390.0).min(max_w);
            egui::SidePanel::right("pack_chat")
                .resizable(true)
                .default_width(def_w)
                .width_range(290.0..=max_w)
                .show_separator_line(false)
                .frame(
                    egui::Frame::new()
                        .fill(p.bar)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(14)
                        .outer_margin(egui::Margin { left: 16, right: 0, top: 8, bottom: 8 })
                        .inner_margin(egui::Margin::same(0)),
                )
                .show_inside(ui, |ui| self.pack_chat_panel(ui, &p, pk));
        }

        let ic = installed_page::InstalledCtx {
            p,
            options: &options,
            profiles_count,
            pack_name,
            cur_game_dir: cur_game_dir.clone(),
            mods_dir: mods_dir.clone(),
            sh_dir: sh_dir.clone(),
            rp_dir: rp_dir.clone(),
            cur_mc: cur_mc.clone(),
            cur_loader: cur_loader.clone(),
            is_real_profile,
            cur_is_isolated,
            has_pack_info: pack_info.is_some(),
            pack_chat_shown,
            pack_has_msgs,
        };
        let outcome = egui::CentralPanel::default()
            .frame(egui::Frame::new())
            .show_inside(ui, |ui| self.installed_central_ui(ui, ic))
            .inner;
        let ask_ai_health = outcome.ask_ai_health;
        let start_libfix = outcome.start_libfix;
        let ask_ai_inspect = outcome.ask_ai_inspect;
        let ask_ai_crash = outcome.ask_ai_crash;
        let ask_ai_new_pack = outcome.ask_ai_new_pack;
        if let Some(msg) = outcome.ask_ai_prompt {
            if let Some(pk) = pack_info.as_ref() {
                self.shell.pack.open = Some(true);
                self.send_about_pack(msg, pk);
            } else {
                self.view = View::Chat;
                self.send(msg);
            }
        }
        self.remove_dialog(ui.ctx(), &p);
        self.restore_dialog(ui.ctx(), &p);
        self.purge_dialog(ui.ctx(), &p);
        self.delete_pack_dialog(ui.ctx(), &p);
        if start_libfix && self.libfix_rx.is_none() {
            let gd = std::path::PathBuf::from(&cur_game_dir);
            let mc = cur_mc.clone();
            let ld = cur_loader.clone();
            let (tx, rx) = channel();
            let repaint = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(crate::libfix::complete_pack(&gd, mc.as_deref(), ld.as_deref(), &|_| {}));
                repaint.request_repaint();
            });
            self.libfix_rx = Some(PackTask::new(&cur_game_dir, rx));
            self.libfix_msg = None;
        }
        if let Some(msg) = ask_ai_health {
            if let Some(pk) = pack_info.as_ref() {
                self.shell.pack.open = Some(true);
                self.send_about_pack(msg, pk);
            } else {
                self.view = View::Chat;
                self.send(msg);
            }
        } else if let Some(dir) = ask_ai_inspect {
            let prompt = format!("Mostre fotos e me diga o que tem no meu modpack instalado em {dir}");
            if let Some(pk) = pack_info.as_ref() {
                self.shell.pack.open = Some(true);
                self.send_about_pack(prompt, pk);
            } else {
                self.view = View::Chat;
                self.send(prompt);
            }
        } else if let Some(dir) = ask_ai_crash {
            let prompt = format!("Leia o último crash report e log do meu modpack em {dir}, me explique o motivo do erro e me ajude a corrigir.");
            if let Some(pk) = pack_info.as_ref() {
                self.shell.pack.open = Some(true);
                self.send_about_pack(prompt, pk);
            } else {
                self.view = View::Chat;
                self.send(prompt);
            }
        } else if ask_ai_new_pack {
            self.view = View::Chat;
            self.main_draft();
            self.input = "Quero montar um modpack novo para o meu Minecraft — me sugira algumas ideias legais!".into();
        }
    }

    fn delete_pack_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(survey) = self.pending_delete_pack.clone() else { return };
        let answer = Self::delete_pack_window(ctx, p, &survey, false);
        if answer == Some(true) {
            let env = minecraft::resolve_env(&self.prefs());
            let gd = std::path::PathBuf::from(survey.game_dir);
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(minecraft::delete_modpack(&env, &gd, true));
            });
            self.delete_pack_rx = Some(rx);
            self.pending_delete_pack = None;
            self.installed_notice = None;
        } else if answer == Some(false) {
            self.pending_delete_pack = None;
        }
    }

    /// The AI asked to do something that can't be undone: it only happens after a yes here,
    /// whatever page is open. Stopping the run closes the window (the run takes it as a no).
    fn ai_confirm_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(pending) = &mut self.pending_ai_confirm else { return };
        if self.running.as_ref().is_none_or(|r| r.abort.load(Ordering::SeqCst)) {
            self.pending_ai_confirm = None;
            return;
        }
        let answer = match &mut pending.request {
            crate::tools::Confirmation::Plan{actions,selected}=>{
                let mut decision=None;
                egui::Modal::new(egui::Id::new("ai_plan")).show(ctx,|ui|{
                    ui.set_width(480.0_f32.min(ctx.screen_rect().width()-48.0));
                    ui.heading("Plano da IA");
                    ui.label(format!("{} alterações propostas. Confira antes de aplicar.",actions.len()));
                    egui::ScrollArea::vertical().max_height(ctx.screen_rect().height()*0.55).show(ui,|ui|{
                        for (i,((label,details),checked)) in actions.iter().zip(selected.iter_mut()).enumerate(){
                            ui.push_id(i,|ui|{
                                ui.checkbox(checked,label.as_str());
                                ui.collapsing("Ver detalhes",|ui|{ui.monospace(details);});
                            });
                        }
                    });
                    ui.horizontal_wrapped(|ui|{
                        if ui.button("Cancelar").clicked(){decision=Some(false);}
                        let n=selected.iter().filter(|x|**x).count();
                        if n>0 && n<selected.len() && ui.button("Aplicar selecionadas").clicked(){decision=Some(true);}
                        if ui.button("Aprovar tudo").clicked(){selected.fill(true);decision=Some(true);}
                    });
                });
                decision
            }
            crate::tools::Confirmation::DeleteModpack(survey) => Self::delete_pack_window(ctx, p, survey, true),
            crate::tools::Confirmation::Edit { destination, action, details } => {
                let mut decision=None;
                egui::Window::new("Revisar pedido da IA").anchor(egui::Align2::CENTER_CENTER,Vec2::ZERO)
                    .collapsible(false).default_width(460.0).show(ctx,|ui|{
                        ui.heading(action.as_str());
                        ui.label(destination.as_str());
                        ui.separator();
                        egui::ScrollArea::vertical().max_height(260.0).show(ui,|ui|{ui.monospace(details.as_str());});
                        ui.horizontal(|ui|{
                            if ui.button("Cancelar").clicked(){decision=Some(false);}
                            if ui.add(egui::Button::new(RichText::new("Permitir alteração").color(p.on_accent)).fill(p.accent)).clicked(){decision=Some(true);}
                        });
                    });
                decision
            }
        };
        if let Some(yes) = answer {
            if let Some(pending) = self.pending_ai_confirm.take() {
                let answers=match pending.request{
                    crate::tools::Confirmation::Plan{selected,..} if yes=>selected,
                    _=>vec![yes],
                };
                let _ = pending.reply.send(answers);
            }
            ctx.request_repaint();
        }
    }

    /// The "delete this modpack?" window: Some(true) = delete, Some(false) = cancel, None = still open.
    fn delete_pack_window(ctx: &egui::Context, p: &Palette, survey: &minecraft::DeleteModpackSurvey, asked_by_ai: bool) -> Option<bool> {
        let mut close = false;
        let mut confirm = false;
        let size_txt = if survey.size_mb() >= 1024.0 {
            format!("{:.2} GB", survey.size_mb() / 1024.0)
        } else {
            format!("{:.0} MB", survey.size_mb())
        };
        let launcher_lbl = minecraft::launcher_display_name(&survey.launcher);
        egui::Window::new("Excluir modpack?")
            .id(egui::Id::new(if asked_by_ai { "ai_delete_pack_window" } else { "delete_pack_window" }))
            .collapsible(false)
            .resizable(false)
            .max_width(460.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                if asked_by_ai {
                    ui.label(
                        RichText::new("A sua IA pediu para excluir este modpack. Confira se é o certo antes de confirmar.")
                            .size(12.5)
                            .color(p.secondary),
                    );
                    ui.add_space(6.0);
                }
                ui.label(
                    RichText::new(format!("Tem certeza que deseja excluir \"{}\"?", survey.name))
                        .strong()
                        .size(14.5),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "Launcher: {launcher_lbl} · {} mod(s) · {size_txt} serão liberados no disco.",
                        survey.mod_count
                    ))
                    .size(12.5)
                    .color(p.secondary),
                );
                ui.label(RichText::new(format!("Pasta: {}", survey.delete_root)).size(11.5).color(p.muted));
                if !survey.worlds.is_empty() {
                    ui.add_space(8.0);
                    egui::Frame::new()
                        .fill(p.danger.gamma_multiply(0.14))
                        .stroke(Stroke::new(1.0_f32, p.danger.gamma_multiply(0.55)))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Atenção: {} mundo(s) salvo(s) serão apagados junto com este modpack:",
                                    survey.worlds.len()
                                ))
                                .strong()
                                .size(12.5)
                                .color(p.danger),
                            );
                            let listed: Vec<String> = survey.worlds.iter().take(6).cloned().collect();
                            let mut txt = listed.join(", ");
                            if survey.worlds.len() > 6 {
                                txt.push_str(&format!(" e mais {}", survey.worlds.len() - 6));
                            }
                            ui.label(RichText::new(txt).size(12.0).color(p.text));
                            ui.label(
                                RichText::new("Se quiser guardar algum mundo, use Portar / Exportar antes de excluir.")
                                    .size(11.5)
                                    .color(p.muted),
                            );
                        });
                } else {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Nenhum mundo salvo encontrado neste modpack. Esta ação não pode ser desfeita.")
                            .size(12.0)
                            .color(p.muted),
                    );
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancelar").clicked() {
                        close = true;
                    }
                    let btn = egui::Button::new(RichText::new("Excluir permanentemente").strong().color(Color32::WHITE))
                        .fill(p.danger)
                        .corner_radius(7);
                    if ui.add(btn).clicked() {
                        confirm = true;
                    }
                });
            });
        if confirm {
            Some(true)
        } else if close {
            Some(false)
        } else {
            None
        }
    }

    fn restore_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some((gd, snap_id, label, preview)) = self.pending_restore.clone() else { return };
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
                let ready = preview.show(ui);
                ui.horizontal(|ui| {
                    if ui.button("Cancelar").clicked() {
                        close = true;
                    }
                    if ui.add_enabled(ready, egui::Button::new(RichText::new("Restaurar agora").color(p.on_accent)).fill(p.accent)).clicked() {
                        confirm = true;
                    }
                });
            });
        if confirm {
            let g_path = std::path::PathBuf::from(&gd);
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let r = crate::backup::restore_snapshot(&g_path, &snap_id)
                    .map(|res| format!("Backup \"{}\" restaurado ({} mod(s) e {} arquivo(s)).", res.label, res.restored_mods, res.restored_files));
                let _ = tx.send(r);
            });
            self.backup_busy_rx = Some(PackTask::new(&gd, rx));
            self.pending_restore = None;
        } else if close {
            self.pending_restore = None;
        }
    }

    fn purge_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some((gd, removal)) = self.pending_purge.clone() else { return };
        let mut close = false;
        egui::Window::new("Apagar de vez?").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.label(format!("{} ({}):", removal.title(), format_size(removal.size_bytes)));
            ui.label(RichText::new(removal.files.iter().take(6).cloned().collect::<Vec<_>>().join(", ")).size(12.5).color(p.muted));
            if removal.files.len() > 6 {
                ui.label(RichText::new(format!("e mais {}", removal.files.len() - 6)).size(12.5).color(p.muted));
            }
            ui.add_space(4.0);
            ui.label("Depois disso não dá mais para restaurar.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Cancelar").clicked() {
                    close = true;
                }
                if ui.add(egui::Button::new(RichText::new("Apagar de vez").color(Color32::WHITE)).fill(p.danger)).clicked() {
                    if let Err(e) = crate::backup::delete_removal(std::path::Path::new(&gd), &removal.id) {
                        self.installed_notice = Some((false, e));
                    }
                    self.installed = None;
                    close = true;
                }
            });
        });
        if close {
            self.pending_purge = None;
        }
    }

    fn remove_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(pend) = &self.pending_remove else { return };
        let mut close = false;
        let mut confirm = false;
        egui::Window::new("Remover arquivo?").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label(format!("Tirar \"{}\" deste modpack?", pend.file));
            ui.label(RichText::new("Dá para trazer de volta em Saúde & RAM, na lista \"Arquivos removidos\".").size(12.5).color(p.muted));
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
            let failed = match minecraft::remove_files(&pend.dir, &[pend.file.clone()]) {
                Ok(v) => v["errors"][0]["error"].as_str().map(String::from),
                Err(e) => Some(e),
            };
            self.installed_notice = Some(match failed {
                None => (true, format!("\"{}\" removido. Dá para trazer de volta em Saúde & RAM.", pend.file)),
                Some(e) => (false, format!("Não consegui remover \"{}\": {e}. Se o jogo estiver aberto, feche e tente de novo.", pend.file)),
            });
            self.installed = None;
            self.invalidate_pack_checks();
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
        egui::ScrollArea::vertical().id_salt("port_scroll").auto_shrink([false, false]).show(ui, |ui| {
            let width = ui.available_width().min(1180.0);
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
                                        let b = egui::Button::new(RichText::new(label).size(13.0).color(if sel { p.accent } else { p.secondary }))
                                            .fill(if sel { p.accent_bg } else { Color32::TRANSPARENT })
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
                        egui::ComboBox::from_id_salt("port_src").width(ui.available_width()).selected_text(current).show_ui(ui, |ui| {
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
                        hrow(ui, |ui| {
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
                        let b = egui::Button::new(RichText::new("Conferir e portar").color(p.on_accent).strong()).fill(p.accent).min_size(Vec2::new(180.0, 36.0)).corner_radius(18);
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
            hrow(ui, |ui| {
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
                let b = egui::Button::new(RichText::new("Criar arquivo para mandar").color(p.on_accent).strong()).fill(p.accent).min_size(Vec2::new(200.0, 34.0)).corner_radius(17);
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
                let b = egui::Button::new(RichText::new("Exportar modpack (.mrpack)").color(p.on_accent).strong()).fill(p.accent).min_size(Vec2::new(220.0, 34.0)).corner_radius(17);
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
                let b = egui::Button::new(RichText::new("Criar pasta do servidor").color(p.on_accent).strong()).fill(p.accent).min_size(Vec2::new(210.0, 34.0)).corner_radius(17);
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

    // ---------- quest tree viewer ("Missões" tab & "Instalados -> Missões") ----------

    fn sync_quest_icons(&mut self, ctx: &egui::Context, game_dir: &str) {
        if self.quests.item_icons_dir != game_dir {
            self.quests.item_textures.clear();
            self.quests.item_icons_requested.clear();
            self.quests.item_icons_rx = None;
            self.quests.item_icons_dir = game_dir.to_string();
        }
        let Some(tree) = &self.quests.tree else { return };
        let Some(ch) = tree.chapters.get(self.quests.chapter_idx) else { return };
        let missing: Vec<String> = ch
            .quests
            .iter()
            .filter_map(|q| {
                let k = q.icon_id.trim().to_ascii_lowercase();
                if k.is_empty() || !k.contains(':') || self.quests.item_icons_requested.contains(&k) {
                    None
                } else {
                    self.quests.item_icons_requested.insert(k.clone());
                    Some(k)
                }
            })
            .collect();
        if !missing.is_empty() {
            self.quests.item_icons_rx = Some(crate::mod_icons::spawn_quest_item_icons(
                PathBuf::from(game_dir),
                missing,
                ctx.clone(),
            ));
        }
    }

    pub(super) fn draw_quests_embedded(&mut self, ui: &mut egui::Ui, game_dir: &str) {
        let p = self.pal();
        if self.quests.scanned != game_dir {
            self.quests.scanned = game_dir.to_string();
            self.quests.chapter_idx = 0;
            self.quests.selected_id = None;
            self.quests.pan = Vec2::ZERO;
            self.quests.zoom = 1.0;
            self.quests.fit_needed = true;
            self.quests.drag_offsets.clear();
            self.quests.notice = None;
            self.quests.tree = Some(crate::quests::load_quest_tree(std::path::Path::new(game_dir)));
        }
        self.sync_quest_icons(ui.ctx(), game_dir);
        let mut ask_ai: Option<String> = None;
        if let Some((ok, msg)) = &self.quests.notice {
            ui.label(RichText::new(msg).size(12.0).color(if *ok { p.accent } else { p.danger }));
            ui.add_space(4.0);
        }
        self.draw_quests_body(ui, &p, game_dir, true, &mut ask_ai);
        self.quest_modals(ui.ctx(), &p, game_dir, &mut ask_ai);
        if let Some(msg) = ask_ai {
            if let Some(pk) = self.shell.pack.current.clone() {
                self.shell.pack.open = Some(true);
                self.send_about_pack(msg, &pk);
            } else {
                self.view = View::Chat;
                self.send(msg);
            }
        }
    }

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
            self.quests.fit_needed = true;
            self.quests.drag_offsets.clear();
            self.quests.notice = None;
            self.quests.tree = if chosen_dir.is_empty() {
                None
            } else {
                Some(crate::quests::load_quest_tree(std::path::Path::new(&chosen_dir)))
            };
        }
        self.sync_quest_icons(ui.ctx(), &chosen_dir);
        let mut ask_ai: Option<String> = None;

        let width = ui.available_width();
        ui.vertical(|ui| {
            ui.set_width(width);
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.heading(RichText::new("Missões").strong());
                ui.add_space(8.0);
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
                if !chosen_dir.is_empty() && ui.add(egui::Button::new(RichText::new("+ Adicionar capítulo…").color(p.on_accent)).fill(p.accent)).clicked() {
                    self.quests.add_chapter_open = true;
                }
            });
            if let Some((ok, msg)) = &self.quests.notice {
                ui.add_space(4.0);
                ui.label(RichText::new(msg).size(12.5).color(if *ok { p.accent } else { p.danger }));
            }
            ui.add_space(8.0);

            if self.quests.tree.is_none() {
                ui.add_space(32.0);
                let card_w = width.min(580.0);
                let cpad = ((width - card_w) * 0.5).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(cpad);
                    ui.vertical(|ui| {
                        ui.set_width(card_w);
                        card(ui, &p, |ui| {
                            ui.label(RichText::new("Visualize, edite e crie missões").strong().size(16.0));
                            ui.label(
                                RichText::new("Escolha um modpack instalado (Launcher oficial, Prism, Modrinth ou CurseForge) para ver os capítulos, árvore de missões e editar tudo de forma organizada.")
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
                                if ui.add(egui::Button::new(RichText::new("Criar modpack com missões no Chat").color(p.on_accent).strong()).fill(p.accent)).clicked() {
                                    ask_ai = Some("Quero montar um modpack com uma árvore de missões divertida — me sugira um tema e os mods!".into());
                                }
                            });
                        });
                    });
                });
                return;
            }

            self.draw_quests_body(ui, &p, &chosen_dir, false, &mut ask_ai);
        });

        self.quest_modals(ui.ctx(), &p, &chosen_dir, &mut ask_ai);
        if let Some(msg) = ask_ai {
            self.view = View::Chat;
            self.send(msg);
        }
    }

    fn draw_quests_body(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        chosen_dir: &str,
        embedded: bool,
        ask_ai: &mut Option<String>,
    ) {
        let Some(tree) = self.quests.tree.clone() else { return };
        if tree.chapters.is_empty() {
            card(ui, p, |ui| {
                ui.label(RichText::new("Nenhuma missão encontrada neste modpack ainda.").strong().size(15.5));
                ui.add_space(4.0);
                ui.label(RichText::new("Crie capítulos diretamente aqui ou peça para a IA do Packpilot gerar capítulos completos usando os itens e chefes reais dos seus mods.").color(p.muted));
                if tree.heracles_installed || tree.ftb_installed {
                    let which = if tree.ftb_installed { "FTB Quests" } else { "Odyssey Quests" };
                    ui.label(RichText::new(format!("{which} já está instalado neste modpack.")).color(p.accent).size(12.5));
                }
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.add(egui::Button::new(RichText::new("★ Pedir à IA para criar missões").color(p.on_accent).strong()).fill(p.accent)).clicked() {
                        *ask_ai = Some(format!("Crie uma linha de missões completa para o meu modpack na pasta {chosen_dir}. Veja os mods instalados primeiro."));
                    }
                    if ui.button("+ Adicionar capítulo…").clicked() {
                        self.quests.add_chapter_open = true;
                    }
                });
            });
            return;
        }

        if self.quests.chapter_idx >= tree.chapters.len() {
            self.quests.chapter_idx = 0;
        }

        // 1. Wrapped chapter tabs bar: two whole rows, or every row when expanded (it used to
        // cut a third row in half behind a hidden scroll bar).
        let tab_h = ui.fonts(|f| f.row_height(&FontId::proportional(12.5))) + 2.0 * ui.spacing().button_padding.y;
        let gap_y = ui.spacing().item_spacing.y;
        let collapsed_h = 2.0 * tab_h + gap_y + 1.0;
        let expanded = self.quests.chapters_expanded;
        let tabs_out = egui::ScrollArea::vertical()
            .id_salt(if embedded { "q_chs_emb" } else { "q_chs_full" })
            .max_height(if expanded { 5.0 * tab_h + 4.0 * gap_y + 1.0 } else { collapsed_h })
            .enable_scrolling(expanded)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (i, ch) in tree.chapters.iter().enumerate() {
                        let sel = i == self.quests.chapter_idx;
                        let mut job = egui::text::LayoutJob::default();
                        job.append(&ch.name, 0.0, TextFormat { font_id: FontId::proportional(12.5), color: if sel { p.accent } else { p.text }, ..Default::default() });
                        job.append(&format!("  {}", ch.quests.len()), 0.0, TextFormat { font_id: FontId::proportional(11.5), color: if sel { p.accent.gamma_multiply(0.8) } else { p.muted }, ..Default::default() });
                        let b = egui::Button::new(job)
                            .fill(if sel { p.accent_bg } else { Color32::TRANSPARENT })
                            .stroke(Stroke::new(1.0_f32, if sel { p.accent.gamma_multiply(0.65) } else { Color32::TRANSPARENT }))
                            .corner_radius(CornerRadius::same(14));
                        if ui.add(b).clicked() {
                            self.quests.chapter_idx = i;
                            self.quests.selected_id = None;
                            self.quests.pan = Vec2::ZERO;
                            self.quests.fit_needed = true;
                            self.quests.drag_offsets.clear();
                        }
                    }
                    ui.add_space(4.0);
                    if ui
                        .add(egui::Button::new(RichText::new("Adicionar capítulo…").size(12.5).underline().color(p.muted)).frame(false))
                        .on_hover_text("Criar um novo capítulo vazio ou pedir para a IA montar um")
                        .clicked()
                    {
                        self.quests.add_chapter_open = true;
                    }
                });
            });
        if tabs_out.content_size.y > collapsed_h + 1.0 {
            let lbl = if expanded { "Mostrar menos capítulos".to_string() } else { format!("Ver todos os {} capítulos", tree.chapters.len()) };
            if ui.add(egui::Button::new(RichText::new(lbl).size(12.0).color(p.accent)).frame(false)).clicked() {
                self.quests.chapters_expanded = !expanded;
            }
        }
        ui.add_space(6.0);

        let ch = &tree.chapters[self.quests.chapter_idx];
        let total_chapters = tree.chapters.len();
        let ch_idx_display = self.quests.chapter_idx + 1;

        // 2. Branching numbered quest tree canvas (scales with viewport height)
        let canvas_w = ui.available_width();
        let screen_h = ui.ctx().screen_rect().height();
        let canvas_h = if embedded {
            (screen_h * 0.36).clamp(260.0, 380.0)
        } else {
            (ui.available_height() * 0.44).clamp(220.0, 420.0)
        };
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(canvas_w, canvas_h), egui::Sense::click_and_drag());

        let (mut min_x, mut max_x, mut min_y, mut max_y) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        if !ch.quests.is_empty() {
            let mut xs: Vec<f32> = ch.quests.iter().map(|q| q.x).collect();
            let mut ys: Vec<f32> = ch.quests.iter().map(|q| q.y).collect();
            xs.sort_by(|a, b| a.total_cmp(b));
            ys.sort_by(|a, b| a.total_cmp(b));
            // Trim single far-away outlier quests (e.g. secret quests at y=-22) so the main tree fits centred.
            let trim = if xs.len() >= 18 { (xs.len() / 16).max(1) } else { 0 };
            min_x = xs[trim];
            max_x = xs[xs.len() - 1 - trim];
            min_y = ys[trim];
            max_y = ys[ys.len() - 1 - trim];
        }
        let mid = Vec2::new((min_x + max_x) * 0.5, (min_y + max_y) * 0.5);
        if self.quests.fit_needed {
            let bw = (max_x - min_x).max(180.0) + 120.0;
            let bh = (max_y - min_y).max(100.0) + 95.0;
            self.quests.zoom = ((rect.width() - 48.0) / bw).min((rect.height() - 36.0) / bh).clamp(0.18, 1.35);
            self.quests.pan = Vec2::ZERO;
            self.quests.fit_needed = false;
        }

        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let old = self.quests.zoom;
                let new = (old * (1.0 + scroll * 0.0018)).clamp(0.22, 2.5);
                if let Some(mouse) = resp.hover_pos() {
                    let rel = mouse - rect.center() - self.quests.pan;
                    self.quests.pan -= rel * (new / old - 1.0);
                }
                self.quests.zoom = new;
            }
        }
        if resp.double_clicked() {
            self.quests.fit_needed = true;
            self.quests.drag_offsets.clear();
        }

        let quest_pos = |offsets: &std::collections::HashMap<String, Vec2>, zoom: f32, pan: Vec2, id: &str, qx: f32, qy: f32| -> egui::Pos2 {
            let off = offsets.get(id).copied().unwrap_or(Vec2::ZERO);
            rect.center() + (Vec2::new(qx - mid.x, qy - mid.y) + off) * zoom + pan
        };
        let box_sz = (28.0 * self.quests.zoom).clamp(18.0, 42.0);
        let node_box = |q: &crate::quests::QuestNodeView| (box_sz * q.size.clamp(0.75, 2.0)).clamp(16.0, 64.0);
        if resp.drag_started() {
            let (z, pan) = (self.quests.zoom, self.quests.pan);
            self.quests.dragging_quest = resp.interact_pointer_pos().and_then(|mp| {
                ch.quests.iter().rev().find(|q| {
                    let c = quest_pos(&self.quests.drag_offsets, z, pan, &q.id, q.x, q.y);
                    egui::Rect::from_center_size(c, Vec2::splat(node_box(q) + 8.0)).contains(mp)
                }).map(|q| q.id.clone())
            });
        }
        if resp.dragged() {
            let delta = resp.drag_delta();
            if let Some(qid) = self.quests.dragging_quest.clone() {
                let z = self.quests.zoom;
                let e = self.quests.drag_offsets.entry(qid).or_insert(Vec2::ZERO);
                *e += delta / z;
            } else {
                self.quests.pan += delta;
            }
        }
        if resp.drag_stopped() {
            self.quests.dragging_quest = None;
        }

        let painter = ui.painter_at(rect);
        let tree_bg = if p.bg.r() < 64 { hex(0x141418) } else { p.soft };
        painter.rect(rect, CornerRadius::same(12), tree_bg, Stroke::new(1.0_f32, p.border), egui::StrokeKind::Inside);

        let step = 28.0 * self.quests.zoom;
        if step >= 10.0 {
            let ox = self.quests.pan.x.rem_euclid(step);
            let oy = self.quests.pan.y.rem_euclid(step);
            let dot_col = p.border.gamma_multiply(0.45);
            let mut gx = rect.min.x + ox;
            while gx < rect.max.x {
                let mut gy = rect.min.y + oy;
                while gy < rect.max.y {
                    painter.circle_filled(egui::pos2(gx, gy), 1.1, dot_col);
                    gy += step;
                }
                gx += step;
            }
        }

        let pos_map: std::collections::HashMap<&str, egui::Pos2> = ch
            .quests
            .iter()
            .map(|q| (q.id.as_str(), quest_pos(&self.quests.drag_offsets, self.quests.zoom, self.quests.pan, &q.id, q.x, q.y)))
            .collect();

        let hover_q = resp.hover_pos().and_then(|mp| {
            ch.quests.iter().enumerate().rev().find(|(_, q)| {
                let c = pos_map[q.id.as_str()];
                egui::Rect::from_center_size(c, Vec2::splat(node_box(q) + 8.0)).contains(mp)
            }).map(|(idx, q)| (idx, q.id.as_str()))
        });
        let focus_id = hover_q.map(|(_, id)| id).or(self.quests.selected_id.as_deref());

        // Dependency arrows
        for q in &ch.quests {
            let Some(&to) = pos_map.get(q.id.as_str()) else { continue };
            let q_sz = node_box(q);
            for dep in &q.depends_on {
                let Some(&from) = pos_map.get(dep.as_str()) else { continue };
                let highlight = focus_id == Some(q.id.as_str()) || focus_id == Some(dep.as_str());
                let offscreen = !rect.expand(40.0).contains(from) || !rect.expand(40.0).contains(to);
                let alpha = if highlight {
                    1.0
                } else if offscreen {
                    0.12
                } else {
                    0.42
                };
                let stroke = Stroke::new(if highlight { 1.9_f32 } else { 1.1_f32 }, if highlight { p.accent } else { p.muted.gamma_multiply(alpha) });
                painter.line_segment([from, to], stroke);
                let dir = (to - from).normalized();
                if dir.length_sq() > 0.5 && from.distance(to) > q_sz + 6.0 {
                    let tip = to - dir * (q_sz * 0.5 + 3.0);
                    let perp = Vec2::new(-dir.y, dir.x);
                    let s = 4.0 * self.quests.zoom.clamp(0.6, 1.1);
                    painter.add(egui::Shape::convex_polygon(
                        vec![tip, tip - dir * s * 1.5 + perp * s, tip - dir * s * 1.5 - perp * s],
                        stroke.color,
                        Stroke::NONE,
                    ));
                }
            }
        }

        // Numbered icon nodes (like picture-10 & picture-11)
        if resp.clicked() {
            self.quests.selected_id = hover_q.map(|(_, id)| id.to_string());
        }
        for (idx, q) in ch.quests.iter().enumerate() {
            let c = pos_map[q.id.as_str()];
            let q_sz = node_box(q);
            if !rect.expand(q_sz + 18.0).contains(c) {
                continue;
            }
            let nr = egui::Rect::from_center_size(c, Vec2::splat(q_sz));
            let sel = self.quests.selected_id.as_deref() == Some(q.id.as_str());
            let hov = hover_q.map(|(_, id)| id == q.id.as_str()).unwrap_or(false);
            let fill = if sel { p.accent_bg } else { hex(0x1e1e24) };
            let border = Stroke::new(if sel || hov { 2.0_f32 } else { 1.1_f32 }, if sel || hov { p.accent } else { p.border });
            painter.rect(nr, CornerRadius::same(6), fill, border, egui::StrokeKind::Inside);

            let icon_key = q.icon_id.trim().to_ascii_lowercase();
            if let Some(tex) = self.quests.item_textures.get(&icon_key) {
                painter.image(
                    tex.id(),
                    nr.shrink(3.5),
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            } else {
                let col = fallback_mod_color(&q.title);
                painter.rect_filled(nr.shrink(5.0), CornerRadius::same(3), col.gamma_multiply(0.28));
                if q_sz >= 18.0 {
                    let letter: String = q.title.chars().take(1).collect::<String>().to_uppercase();
                    painter.text(c, egui::Align2::CENTER_CENTER, letter, FontId::proportional((q_sz * 0.42).clamp(8.0, 14.0)), col);
                }
            }

            if self.quests.zoom >= 0.42 || sel || hov {
                let num_col = if sel || hov { p.accent } else { p.muted };
                painter.text(
                    egui::pos2(c.x, nr.max.y + 8.0),
                    egui::Align2::CENTER_CENTER,
                    format!("{}", idx + 1),
                    FontId::proportional(10.5),
                    num_col,
                );
            }
        }

        // Top-right mini tree controls (`-`, `+`, `Centralizar`) via new_child so cursor stays below tree
        let ctrl_rect = egui::Rect::from_min_max(
            egui::pos2((rect.max.x - 190.0).max(rect.min.x + 10.0), rect.min.y + 8.0),
            egui::pos2(rect.max.x - 8.0, rect.min.y + 34.0),
        );
        let mut ctrl_ui = ui.new_child(egui::UiBuilder::new().max_rect(ctrl_rect));
        ctrl_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.small_button("Centralizar").clicked() {
                self.quests.fit_needed = true;
                self.quests.drag_offsets.clear();
            }
            if ui.small_button("+").clicked() {
                self.quests.zoom = (self.quests.zoom * 1.18).min(2.5);
            }
            if ui.small_button("−").clicked() {
                self.quests.zoom = (self.quests.zoom / 1.18).max(0.22);
            }
        });

        if let Some((idx, qid)) = hover_q {
            if let Some(hq) = ch.quests.iter().find(|q| q.id == qid) {
                painter.text(
                    rect.left_top() + Vec2::new(12.0, 16.0),
                    egui::Align2::LEFT_CENTER,
                    format!("#{} · {}", idx + 1, hq.title),
                    FontId::proportional(12.0),
                    p.text,
                );
            }
        }

        ui.add_space(10.0);

        // 3. Responsive split below the tree: side-by-side on wide panels, stacked cleanly when narrow (e.g. with Pack Chat open).
        let total_w = ui.available_width();
        let gap = ui.spacing().item_spacing.x;
        let side_by_side = total_w >= 620.0;
        let insp_w = if side_by_side { (total_w * 0.34).clamp(240.0, 440.0) } else { total_w };
        let list_w = if side_by_side { (total_w - insp_w - gap).max(240.0) } else { total_w };
        let panel_h = if embedded {
            if side_by_side {
                (ui.ctx().screen_rect().height() * 0.44).clamp(320.0, 520.0)
            } else {
                280.0
            }
        } else {
            (ui.available_height() - 32.0).max(220.0)
        };

        let draw_list_panel = |ui: &mut egui::Ui, quests: &mut QuestViewer| {
            // Left column: numbered quest list with icons and "Mudar…" buttons
            egui::Frame::new()
                .fill(p.soft)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(12)
                .inner_margin(12)
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        let inner_list_w = (list_w - 26.0).max(200.0);
                        ui.set_width(inner_list_w);
                        ui.set_min_height(panel_h);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{} missões", ch.quests.len())).strong().size(13.5));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if !quests.search.is_empty() && ui.add(egui::Button::new(RichText::new("×").color(p.muted)).frame(false)).clicked() {
                                    quests.search.clear();
                                }
                                ui.add(egui::TextEdit::singleline(&mut quests.search).hint_text(RichText::new("Buscar missão…").color(p.muted)).desired_width(165.0));
                            });
                        });
                        ui.add_space(6.0);
                        let qf = quests.search.trim().to_ascii_lowercase();
                        let mut open_edit_q: Option<usize> = None;
                        egui::ScrollArea::vertical().id_salt(if embedded { "q_list_emb" } else { "q_list_full" }).max_height(panel_h - 36.0).show(ui, |ui| {
                            ui.set_width(inner_list_w);
                            let mut any = false;
                            for (idx, q) in ch.quests.iter().enumerate() {
                                if !qf.is_empty()
                                    && !q.title.to_ascii_lowercase().contains(&qf)
                                    && !q.subtitle.to_ascii_lowercase().contains(&qf)
                                    && !q.tasks.iter().any(|t| t.to_ascii_lowercase().contains(&qf))
                                {
                                    continue;
                                }
                                any = true;
                                let sel = quests.selected_id.as_deref() == Some(q.id.as_str());
                                let row_w = ui.available_width();
                                let (row_rect, row_resp) = ui.allocate_exact_size(Vec2::new(row_w, 46.0), egui::Sense::click());
                                if !ui.is_rect_visible(row_rect) {
                                    continue;
                                }
                                let painter = ui.painter();
                                if sel {
                                    painter.rect_filled(row_rect.shrink2(Vec2::new(0.0, 1.0)), CornerRadius::same(8), p.accent_bg.gamma_multiply(0.55));
                                } else if row_resp.hovered() {
                                    painter.rect_filled(row_rect.shrink2(Vec2::new(0.0, 1.0)), CornerRadius::same(8), p.subtle.gamma_multiply(0.5));
                                }
                                painter.line_segment(
                                    [egui::pos2(row_rect.min.x + 4.0, row_rect.max.y), egui::pos2(row_rect.max.x - 4.0, row_rect.max.y)],
                                    Stroke::new(1.0_f32, p.border_soft),
                                );

                                // Right-side "Mudar…" button first to know max_text_w
                                let btn_rect = egui::Rect::from_min_max(
                                    egui::pos2((row_rect.max.x - 84.0).max(row_rect.min.x + 120.0), row_rect.min.y),
                                    egui::pos2(row_rect.max.x - 6.0, row_rect.max.y),
                                );
                                let mut btn_ui = ui.new_child(egui::UiBuilder::new().max_rect(btn_rect));
                                let mut mudar_clicked = false;
                                btn_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let b = egui::Button::new(RichText::new("Mudar…").size(12.0).color(p.text))
                                        .fill(p.subtle)
                                        .stroke(Stroke::new(1.0_f32, p.border))
                                        .corner_radius(CornerRadius::same(8));
                                    if ui.add(b).clicked() {
                                        mudar_clicked = true;
                                    }
                                });
                                if mudar_clicked {
                                    open_edit_q = Some(idx);
                                }

                                // Left number + icon + title + summary
                                let painter = ui.painter();
                                painter.text(
                                    egui::pos2(row_rect.min.x + 14.0, row_rect.center().y),
                                    egui::Align2::CENTER_CENTER,
                                    format!("{}", idx + 1),
                                    FontId::proportional(11.5),
                                    if sel { p.accent } else { p.muted },
                                );
                                let irec = egui::Rect::from_center_size(egui::pos2(row_rect.min.x + 40.0, row_rect.center().y), Vec2::splat(24.0));
                                painter.rect(irec, CornerRadius::same(5), p.bg, Stroke::new(1.0_f32, p.border_soft), egui::StrokeKind::Inside);
                                let icon_key = q.icon_id.trim().to_ascii_lowercase();
                                if let Some(tex) = quests.item_textures.get(&icon_key) {
                                    painter.image(tex.id(), irec.shrink(2.0), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                                } else {
                                    let col = fallback_mod_color(&q.title);
                                    let letter: String = q.title.chars().take(1).collect::<String>().to_uppercase();
                                    painter.text(irec.center(), egui::Align2::CENTER_CENTER, letter, FontId::proportional(11.5), col);
                                }

                                let text_x = row_rect.min.x + 60.0;
                                let max_w = (btn_rect.min.x - text_x - 8.0).max(60.0);
                                let tcol = if sel { p.accent } else { p.text };
                                let g_title = clipped(ui, &q.title, 13.0, tcol, max_w, 1, false);
                                let sub = if !q.subtitle.is_empty() {
                                    q.subtitle.clone()
                                } else if !q.tasks.is_empty() {
                                    if q.tasks.len() > 1 {
                                        format!("{}, e mais {}", q.tasks[0], q.tasks.len() - 1)
                                    } else {
                                        q.tasks[0].clone()
                                    }
                                } else {
                                    q.description.first().cloned().unwrap_or_default()
                                };
                                let painter = ui.painter();
                                if !sub.is_empty() {
                                    let g_sub = clipped(ui, &sub, 11.5, p.muted, max_w, 1, false);
                                    let top_y = row_rect.center().y - (g_title.size().y + g_sub.size().y + 1.0) / 2.0;
                                    painter.galley(egui::pos2(text_x, top_y), g_title.clone(), tcol);
                                    painter.galley(egui::pos2(text_x + 0.25, top_y), g_title, tcol);
                                    painter.galley(egui::pos2(text_x, top_y + 16.5), g_sub, p.muted);
                                } else {
                                    let y = row_rect.center().y - g_title.size().y / 2.0;
                                    painter.galley(egui::pos2(text_x, y), g_title, tcol);
                                }

                                if row_resp.clicked() && !mudar_clicked {
                                    quests.selected_id = Some(q.id.clone());
                                }
                            }
                            if !any {
                                ui.label(RichText::new("Nenhuma missão encontrada com esse filtro.").color(p.muted));
                            }
                        });
                        if let Some(qidx) = open_edit_q {
                            let q = &ch.quests[qidx];
                            quests.edit_quest = Some(EditQuestModal {
                                quest_id: q.id.clone(),
                                source_file: ch.source_file.clone(),
                                system: ch.system.clone(),
                                chapter_name: ch.name.clone(),
                                title: q.title.clone(),
                                subtitle: q.subtitle.clone(),
                                desc: q.description.join("\n"),
                                ai_note: String::new(),
                            });
                        }
                    });
                });
        };

        let draw_insp_panel = |ui: &mut egui::Ui, quests: &mut QuestViewer, ask_ai: &mut Option<String>| {
            // Right column: "Capítulo X de Y" summary OR selected quest inspector
            egui::Frame::new()
                .fill(p.soft)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(12)
                .inner_margin(14)
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        let inner_insp_w = (insp_w - 30.0).max(190.0);
                        ui.set_width(inner_insp_w);
                        if side_by_side {
                            ui.set_min_height(panel_h);
                        }
                        let sel_pair = quests.selected_id.as_deref().and_then(|id| {
                            ch.quests.iter().enumerate().find(|(_, q)| q.id == id)
                        });
                        if let Some((q_idx, q)) = sel_pair {
                            egui::ScrollArea::vertical().id_salt(if embedded { "q_insp_emb" } else { "q_insp_full" }).max_height(panel_h - 8.0).show(ui, |ui| {
                                ui.set_width(inner_insp_w);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(format!("Missão #{} · {}", q_idx + 1, ch.name)).size(11.5).color(p.muted));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.add(egui::Button::new(RichText::new("← Capítulo").size(11.5).color(p.accent)).frame(false)).clicked() {
                                            quests.selected_id = None;
                                        }
                                    });
                                });
                                ui.add_space(2.0);
                                ui.label(RichText::new(&q.title).strong().size(17.0));
                                if !q.subtitle.is_empty() {
                                    ui.label(RichText::new(&q.subtitle).size(12.5).color(p.accent));
                                }
                                if !q.description.is_empty() {
                                    ui.add_space(6.0);
                                    for line in &q.description {
                                        if !line.trim().is_empty() {
                                            ui.add(egui::Label::new(RichText::new(line).size(12.5).color(p.secondary)).wrap());
                                        }
                                    }
                                }
                                if !q.tasks.is_empty() {
                                    ui.add_space(8.0);
                                    ui.label(RichText::new("O que pede").strong().size(13.5));
                                    for t in &q.tasks {
                                        ui.add(egui::Label::new(RichText::new(format!("•  {t}")).size(12.5)).wrap());
                                    }
                                }
                                if !q.rewards.is_empty() {
                                    ui.add_space(8.0);
                                    ui.label(RichText::new("O que dá").strong().size(13.5));
                                    for r in &q.rewards {
                                        ui.add(egui::Label::new(RichText::new(format!("★  {r}")).size(12.5).color(p.accent)).wrap());
                                    }
                                }
                                let unlocks: Vec<&crate::quests::QuestNodeView> = ch.quests.iter().filter(|other| other.depends_on.iter().any(|d| d == &q.id)).collect();
                                if !q.depends_on.is_empty() || !unlocks.is_empty() {
                                    ui.add_space(8.0);
                                    if !q.depends_on.is_empty() {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Depende de:").size(11.5).color(p.muted));
                                            for dep_id in &q.depends_on {
                                                if let Some(dq) = ch.quests.iter().find(|x| &x.id == dep_id) {
                                                    if ui.add(egui::Button::new(RichText::new(&dq.title).size(11.5).color(p.accent)).frame(false)).clicked() {
                                                        quests.selected_id = Some(dq.id.clone());
                                                    }
                                                }
                                            }
                                        });
                                    }
                                    if !unlocks.is_empty() {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Libera:").size(11.5).color(p.muted));
                                            for uq in unlocks.iter().take(6) {
                                                if ui.add(egui::Button::new(RichText::new(&uq.title).size(11.5).color(p.accent)).frame(false)).clicked() {
                                                    quests.selected_id = Some(uq.id.clone());
                                                }
                                            }
                                        });
                                    }
                                }
                                ui.add_space(12.0);
                                ui.horizontal_wrapped(|ui| {
                                    if ui.add(egui::Button::new(RichText::new("Mudar missão…").color(p.text)).fill(p.subtle).stroke(Stroke::new(1.0_f32, p.border))).clicked() {
                                        quests.edit_quest = Some(EditQuestModal {
                                            quest_id: q.id.clone(),
                                            source_file: ch.source_file.clone(),
                                            system: ch.system.clone(),
                                            chapter_name: ch.name.clone(),
                                            title: q.title.clone(),
                                            subtitle: q.subtitle.clone(),
                                            desc: q.description.join("\n"),
                                            ai_note: String::new(),
                                        });
                                    }
                                    if ui.add(egui::Button::new(RichText::new("★ Melhorar com IA").color(p.on_accent)).fill(p.accent)).clicked() {
                                        *ask_ai = Some(format!(
                                            "No capítulo \"{}\" do modpack em {chosen_dir}, quero melhorar/ajustar a missão \"{}\" (id {}). O que você sugere mudar nas tarefas ou recompensas?",
                                            ch.name, q.title, q.id
                                        ));
                                    }
                                });
                            });
                        } else {
                            // Chapter overview card (exact Modbot style!)
                            ui.label(RichText::new(format!("Capítulo {ch_idx_display} de {total_chapters}")).size(12.0).color(p.muted));
                            ui.add_space(2.0);
                            ui.label(RichText::new(&ch.name).strong().size(18.0));
                            ui.add_space(4.0);
                            egui::Frame::new().fill(p.accent_bg).stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.5))).corner_radius(10).inner_margin(egui::Margin::symmetric(8, 2)).show(ui, |ui| {
                                ui.label(RichText::new(&ch.system).size(11.0).color(p.accent));
                            });
                            ui.add_space(8.0);
                            let steps_est = ch.quests.iter().filter(|q| !q.depends_on.is_empty()).count().max(1);
                            ui.label(RichText::new(format!("{} missões · {} ligações", ch.quests.len(), steps_est)).size(13.0));
                            ui.add_space(8.0);
                            if let (Some(first), Some(last)) = (ch.quests.first(), ch.quests.last()) {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Começa em").size(12.5).color(p.muted));
                                    if ui.add(egui::Button::new(RichText::new(&first.title).size(12.5).color(p.accent)).frame(false)).clicked() {
                                        quests.selected_id = Some(first.id.clone());
                                    }
                                    if last.id != first.id {
                                        ui.label(RichText::new(", termina em").size(12.5).color(p.muted));
                                        if ui.add(egui::Button::new(RichText::new(&last.title).size(12.5).color(p.accent)).frame(false)).clicked() {
                                            quests.selected_id = Some(last.id.clone());
                                        }
                                    }
                                });
                            }
                            ui.add_space(8.0);
                            ui.label(RichText::new("Escolha uma missão na árvore ou na lista ao lado para ver o que ela pede e dá.").size(12.5).color(p.muted));
                            ui.add_space(14.0);
                            let edit_ch_btn = egui::Button::new(RichText::new("Editar este capítulo…").color(p.accent))
                                .fill(p.accent_bg)
                                .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.65)))
                                .corner_radius(CornerRadius::same(16));
                            if ui.add(edit_ch_btn).clicked() {
                                quests.edit_chapter = Some(EditChapterModal {
                                    chapter_name: ch.name.clone(),
                                    source_file: ch.source_file.clone(),
                                    system: ch.system.clone(),
                                    new_name: ch.name.clone(),
                                    ai_note: String::new(),
                                });
                            }
                        }
                    });
                });
        };

        if side_by_side {
            ui.horizontal_top(|ui| {
                draw_list_panel(ui, &mut self.quests);
                draw_insp_panel(ui, &mut self.quests, ask_ai);
            });
        } else {
            draw_insp_panel(ui, &mut self.quests, ask_ai);
            ui.add_space(10.0);
            draw_list_panel(ui, &mut self.quests);
        }
    }

    fn quest_modals(&mut self, ctx: &egui::Context, p: &Palette, game_dir: &str, ask_ai: &mut Option<String>) {
        if self.quests.add_chapter_open {
            let mut close = false;
            egui::Window::new("Adicionar capítulo de missões")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_min_width(390.0);
                    ui.label(RichText::new("Nome do novo capítulo").size(12.5).color(p.muted));
                    ui.add(egui::TextEdit::singleline(&mut self.quests.add_chapter_name).hint_text("ex.: Explorando o Nether").desired_width(370.0));
                    ui.add_space(8.0);
                    ui.label(RichText::new("O que você quer nesse capítulo? (opcional, para a IA montar)").size(12.5).color(p.muted));
                    ui.add(egui::TextEdit::multiline(&mut self.quests.add_chapter_prompt).hint_text("ex.: missões com itens do Create, chefes ou recompensas em XP").desired_rows(3).desired_width(370.0));
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        let name_clean = self.quests.add_chapter_name.trim().to_string();
                        if ui.add_enabled(!name_clean.is_empty(), egui::Button::new(RichText::new("★ Criar com a IA").color(p.on_accent)).fill(p.accent)).clicked() {
                            let extra = self.quests.add_chapter_prompt.trim();
                            let detail = if extra.is_empty() { String::new() } else { format!(" Detalhes: {extra}.") };
                            *ask_ai = Some(format!("Crie um novo capítulo de missões chamado \"{name_clean}\" para o modpack na pasta {game_dir}.{detail} Use itens e mods reais já instalados."));
                            self.quests.add_chapter_name.clear();
                            self.quests.add_chapter_prompt.clear();
                            close = true;
                        }
                        if ui.add_enabled(!name_clean.is_empty(), egui::Button::new("Criar capítulo inicial")).clicked() {
                            match crate::quests::create_chapter_starter(std::path::Path::new(game_dir), &name_clean) {
                                Ok(created) => {
                                    self.quests.notice = Some((true, format!("Capítulo \"{created}\" criado!")));
                                    self.quests.scanned.clear();
                                    self.quests.add_chapter_name.clear();
                                    self.quests.add_chapter_prompt.clear();
                                    close = true;
                                }
                                Err(e) => self.quests.notice = Some((false, e)),
                            }
                        }
                        if ui.button("Cancelar").clicked() {
                            close = true;
                        }
                    });
                });
            if close {
                self.quests.add_chapter_open = false;
            }
        }

        if let Some(mut eq) = self.quests.edit_quest.take() {
            let mut keep = true;
            egui::Window::new(format!("Editar missão · {}", eq.chapter_name))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_min_width(420.0);
                    ui.label(RichText::new("Título").size(12.0).color(p.muted));
                    ui.add(egui::TextEdit::singleline(&mut eq.title).desired_width(400.0));
                    ui.add_space(6.0);
                    ui.label(RichText::new("Subtítulo").size(12.0).color(p.muted));
                    ui.add(egui::TextEdit::singleline(&mut eq.subtitle).desired_width(400.0));
                    ui.add_space(6.0);
                    ui.label(RichText::new("Descrição").size(12.0).color(p.muted));
                    ui.add(egui::TextEdit::multiline(&mut eq.desc).desired_rows(3).desired_width(400.0));
                    ui.add_space(8.0);
                    ui.label(RichText::new("Ou peça para a IA mudar tarefas/recompensas:").size(12.0).color(p.muted));
                    ui.add(egui::TextEdit::singleline(&mut eq.ai_note).hint_text("ex.: trocar recompensa para diamante, traduzir…").desired_width(400.0));
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(egui::Button::new(RichText::new("Salvar alterações").color(p.on_accent)).fill(p.accent)).clicked() {
                            match crate::quests::update_quest_text(
                                std::path::Path::new(game_dir),
                                &eq.system,
                                &eq.source_file,
                                &eq.quest_id,
                                &eq.title,
                                &eq.subtitle,
                                &eq.desc,
                            ) {
                                Ok(()) => {
                                    self.quests.notice = Some((true, format!("Missão \"{}\" atualizada!", eq.title.trim())));
                                    self.quests.scanned.clear();
                                    keep = false;
                                }
                                Err(e) => self.quests.notice = Some((false, e)),
                            }
                        }
                        if ui.button("★ Pedir à IA").clicked() {
                            let instr = if eq.ai_note.trim().is_empty() {
                                "melhorar os objetivos e recompensas".to_string()
                            } else {
                                eq.ai_note.trim().to_string()
                            };
                            *ask_ai = Some(format!(
                                "No capítulo \"{}\" do modpack em {game_dir}, altere a missão \"{}\" (id {}): {instr}.",
                                eq.chapter_name, eq.title, eq.quest_id
                            ));
                            keep = false;
                        }
                        if ui.button("Cancelar").clicked() {
                            keep = false;
                        }
                    });
                });
            if keep {
                self.quests.edit_quest = Some(eq);
            }
        }

        if let Some(mut ec) = self.quests.edit_chapter.take() {
            let mut keep = true;
            egui::Window::new(format!("Editar capítulo · {}", ec.chapter_name))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_min_width(400.0);
                    ui.label(RichText::new("Nome do capítulo").size(12.0).color(p.muted));
                    ui.add(egui::TextEdit::singleline(&mut ec.new_name).desired_width(380.0));
                    ui.add_space(6.0);
                    ui.label(RichText::new("O que você quer mudar ou adicionar com a IA?").size(12.0).color(p.muted));
                    ui.add(egui::TextEdit::singleline(&mut ec.ai_note).hint_text("ex.: adicionar mais 5 missões de chefes…").desired_width(380.0));
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        if ec.system == "FTB Quests" && ui.add(egui::Button::new(RichText::new("Salvar nome").color(p.on_accent)).fill(p.accent)).clicked() {
                            match crate::quests::rename_chapter(std::path::Path::new(game_dir), &ec.system, &ec.source_file, &ec.new_name) {
                                Ok(()) => {
                                    self.quests.notice = Some((true, format!("Capítulo renomeado para \"{}\"!", ec.new_name.trim())));
                                    self.quests.scanned.clear();
                                    keep = false;
                                }
                                Err(e) => self.quests.notice = Some((false, e)),
                            }
                        }
                        if ui.button("★ Expandir com IA").clicked() {
                            let instr = if ec.ai_note.trim().is_empty() {
                                "adicionar novas missões e melhorar a progressão".to_string()
                            } else {
                                ec.ai_note.trim().to_string()
                            };
                            *ask_ai = Some(format!("No capítulo \"{}\" do modpack em {game_dir}, faça isto: {instr}.", ec.chapter_name));
                            keep = false;
                        }
                        if ui.button("🌐 Traduzir capítulo").clicked() {
                            *ask_ai = Some(format!("Traduza o capítulo \"{}\" das missões do modpack na pasta {game_dir} para português brasileiro.", ec.chapter_name));
                            keep = false;
                        }
                        if ui.button("Fechar").clicked() {
                            keep = false;
                        }
                    });
                });
            if keep {
                self.quests.edit_chapter = Some(ec);
            }
        }
    }

    // ---------- settings ----------

    fn settings_view(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        egui::ScrollArea::vertical().id_salt("settings_scroll").auto_shrink([false, false]).show(ui, |ui| {
            let width = ui.available_width().min(1100.0);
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
                                "Escolha um provedor instalado no computador, uma chave de API ou um modelo local.",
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
                                        RichText::new("Provedores via CLI")
                                            .size(13.5)
                                            .strong()
                                            .color(if cli_active { p.on_accent } else { p.text }),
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
                                            .color(if api_active { p.on_accent } else { p.text }),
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
                        .hint_text(RichText::new("Buscar provedor…").color(p.muted))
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
                    shell::bold(painter, title_pos, title_galley.clone(), p.text);

                    if is_active {
                        let tag = painter.layout_no_wrap("Em uso".into(), medium_font(ui.ctx(), 11.0), p.on_accent);
                        let tr = egui::Rect::from_min_size(
                            egui::pos2(title_pos.x + title_galley.size().x + 8.0, rect.min.y + 5.0),
                            Vec2::new(tag.size().x + 12.0, 16.0),
                        );
                        painter.rect_filled(tr, CornerRadius::same(8), p.accent);
                        painter.galley(egui::pos2(tr.min.x + 6.0, tr.center().y - tag.size().y / 2.0), tag, p.on_accent);
                    }

                    // Subtitle (email or availability)
                    let sub_max_w = (rect.width() - 98.0).max(120.0);
                    let sub_galley = clipped(ui, &subtitle, 11.5, p.muted, sub_max_w, 1, false);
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
                                let use_btn = egui::Button::new(RichText::new("Usar nas conversas").color(p.on_accent).strong())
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
                    hrow(ui, |ui| {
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

                        let test_btn = egui::Button::new(RichText::new("Testar conexão").color(p.on_accent)).fill(p.accent);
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
                                egui::Button::new(RichText::new(btn_txt).color(p.on_accent)).fill(p.accent)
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

        let mut editing_url = false;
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
            editing_url = ui.add(egui::TextEdit::singleline(&mut cfg.base_url).desired_width(420.0)).has_focus();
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
            if !matches!(self.settings.provider.as_str(),"ollama"|"lmstudio") && !self.models.is_empty() {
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
        let local=match self.settings.provider.as_str(){"ollama"=>Some("ollama"),"lmstudio"=>Some("lmstudio"),_=>None};
        if let Some(id) = local.filter(|_| !editing_url) { self.local_chips(ui, id); }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let busy = self.models_rx.is_some() || self.test_rx.is_some();
            if local.is_none() && ui.add_enabled(!busy, egui::Button::new("Carregar modelos")).clicked() {
                let cfg = self.ai_config();
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let _ = tx.send(ai::list_models(&cfg));
                });
                self.models_rx = Some(rx);
                self.status = Some((true, "Buscando os modelos…".into()));
            }
            let test = egui::Button::new(RichText::new("Testar conexão").color(p.on_accent)).fill(p.accent);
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
        // The animated spinner can repaint hundreds of times before a large pack is scanned.
        let busy = (self.view == View::Desk && self.desk.is_busy())
            || (self.view == View::Catalog && self.catalog.loading());
        if !self.shot_requested && busy && ctx.input(|i| i.time < 45.0) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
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
        if saved || self.frame > 2400 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        // The mod map / safety check / calendar / pack icons can take a moment to load.
        let cal_busy = self.view == View::Calendar && self.cal.screenshot_busy() && self.frame < 420;
        let pack_ico_busy = !self.pack_icons_rx.is_empty() && self.frame < 240;
        let extras_busy = self.ex.screenshot_busy() || (self.ex.show_map && !self.mod_visuals_rx.is_empty() && self.frame < 420) || cal_busy || pack_ico_busy;
        let ready_for_shot = self.frame >= 120
            && ((self.cli_probe_rx.is_none() && self.cli_models_rx.is_none() && self.srv.diag_rx.is_none() && !extras_busy)
                || (self.frame >= 480 && !extras_busy)
                || self.frame >= 1800);
        if ready_for_shot && !self.shot_requested {
            self.shot_requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
    }
}

/// A left-to-right row whose height is fixed up front, so short labels and taller combo boxes
/// share one centre line (`ui.horizontal` starts at 18 px and steps each later item down).
fn hrow<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    // As tall as the tallest thing such a row holds: a combo box (button text + padding + frame).
    let combo_h = ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y + 4.0;
    let h = combo_h.max(ui.spacing().interact_size.y).max(30.0);
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), h), Layout::left_to_right(Align::Center), |ui| {
        // A combo box lays itself out in its own inner row that starts at `interact_size.y`;
        // starting it at the full row height keeps the next items on the same centre line.
        ui.spacing_mut().interact_size.y = h;
        add(ui)
    })
}

fn card(ui: &mut egui::Ui, p: &Palette, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(p.soft).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(14).inner_margin(18).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

fn format_size(b: u64) -> String {
    if b >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", b as f64 / 1073741824.0)
    } else if b >= 1024 * 1024 {
        format!("{:.1} MB", b as f64 / 1048576.0)
    } else if b >= 1024 {
        format!("{} KB", b / 1024)
    } else {
        format!("{b} B")
    }
}

fn draw_cover_image(ui: &mut egui::Ui, rect: egui::Rect, tex_id: egui::TextureId, img_size: [usize; 2], corner: CornerRadius) {
    let rw = rect.width().max(1.0);
    let rh = rect.height().max(1.0);
    let iw = (img_size[0] as f32).max(1.0);
    let ih = (img_size[1] as f32).max(1.0);
    let box_aspect = rw / rh;
    let img_aspect = iw / ih;
    let uv = if img_aspect > box_aspect {
        let keep = box_aspect / img_aspect;
        let pad = (1.0 - keep) * 0.5;
        egui::Rect::from_min_max(egui::pos2(pad, 0.0), egui::pos2(1.0 - pad, 1.0))
    } else {
        let keep = img_aspect / box_aspect;
        let pad = (1.0 - keep) * 0.5;
        egui::Rect::from_min_max(egui::pos2(0.0, pad), egui::pos2(1.0, 1.0 - pad))
    };
    ui.put(
        rect,
        egui::Image::new(egui::load::SizedTexture::new(tex_id, rect.size()))
            .uv(uv)
            .corner_radius(corner),
    );
}

fn sample_preview_image(idx: usize) -> (usize, usize, Vec<u8>) {
    let w = 320usize;
    let h = 180usize;
    let mut px = Vec::with_capacity(w * h * 4);
    let (top, bot, island) = match idx % 3 {
        0 => ([32u8, 68, 128], [236u8, 152, 92], [86u8, 168, 82]),
        1 => ([28u8, 92, 138], [164u8, 212, 240], [108u8, 178, 98]),
        _ => ([42u8, 48, 88], [128u8, 98, 172], [92u8, 156, 78]),
    };
    for y in 0..h {
        let t = y as f32 / (h - 1) as f32;
        for x in 0..w {
            let nx = (x as f32 / w as f32) - 0.5;
            let ny = (y as f32 / h as f32) - 0.56;
            let in_island = (nx * nx) * 8.5 + (ny * ny) * 26.0 < 1.0 && ny < 0.14;
            let (r, g, b) = if in_island {
                if ny < -0.02 { (island[0], island[1], island[2]) } else { (112, 84, 58) }
            } else {
                (
                    (top[0] as f32 * (1.0 - t) + bot[0] as f32 * t) as u8,
                    (top[1] as f32 * (1.0 - t) + bot[1] as f32 * t) as u8,
                    (top[2] as f32 * (1.0 - t) + bot[2] as f32 * t) as u8,
                )
            };
            px.extend_from_slice(&[r, g, b, 255]);
        }
    }
    (w, h, px)
}

impl App {
    fn ensure_chat_image(&mut self, url: &str) -> Option<(egui::TextureId, [usize; 2])> {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(state) = self.chat_images.get(trimmed) {
            return match state {
                ChatImageState::Ready { tex, size } => Some((tex.id(), *size)),
                _ => None,
            };
        }
        if let Some(local_path) = trimmed.strip_prefix("file://") {
            let p_owned = local_path.to_string();
            let key = trimmed.to_string();
            self.chat_images.insert(key.clone(), ChatImageState::Loading);
            let tx = self.chat_image_tx.clone();
            std::thread::spawn(move || {
                let decoded = (|| {
                    let buf = std::fs::read(&p_owned).ok()?;
                    let img = image::load_from_memory(&buf).ok()?.thumbnail(1280, 720).to_rgba8();
                    Some((img.width() as usize, img.height() as usize, img.into_raw()))
                })();
                let _ = tx.send((key, decoded));
            });
            return None;
        }
        if !trimmed.starts_with("https://") {
            self.chat_images.insert(trimmed.to_string(), ChatImageState::Failed);
            return None;
        }
        self.chat_images.insert(trimmed.to_string(), ChatImageState::Loading);
        let u = trimmed.to_string();
        let tx = self.chat_image_tx.clone();
        std::thread::spawn(move || {
            use std::io::Read;
            let decoded = (|| {
                let resp = crate::http::agent(25).get(&u).call().ok()?;
                let mut buf = Vec::new();
                resp.into_reader().take(8 * 1024 * 1024).read_to_end(&mut buf).ok()?;
                let img = image::load_from_memory(&buf).ok()?.thumbnail(1280, 720).to_rgba8();
                Some((img.width() as usize, img.height() as usize, img.into_raw()))
            })();
            let _ = tx.send((u, decoded));
        });
        None
    }

    fn draw_item(&mut self, ui: &mut egui::Ui, ci:usize, idx: usize, item: &Item, p: &Palette, width: f32, replay:&mut Option<replay::Action>) -> Option<String> {
        let mut quick_prompt = None;
        match item {
            Item::User(t) => {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    egui::Frame::new().fill(p.accent_bg).stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.35))).corner_radius(14).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
                        ui.set_max_width(width * 0.72);
                        ui.add(egui::Label::new(RichText::new(t).size(15.0)).wrap());
                    });
                });
            }
            Item::UserMedia { text, images } => {
                let mut texs: Vec<Option<(egui::TextureId, [usize; 2])>> = Vec::with_capacity(images.len());
                for img in images {
                    texs.push(self.ensure_chat_image(&format!("file://{}", img.path)));
                }
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    egui::Frame::new()
                        .fill(p.accent_bg)
                        .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.35)))
                        .corner_radius(14)
                        .inner_margin(egui::Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.set_max_width(width * 0.72);
                            ui.vertical(|ui| {
                                if !images.is_empty() {
                                    ui.horizontal_wrapped(|ui| {
                                        for (pi, img) in images.iter().enumerate() {
                                            let sz = Vec2::new(180.0, 112.0);
                                            let (rect, resp) = ui.allocate_exact_size(sz, egui::Sense::click());
                                            ui.painter().rect_filled(rect, CornerRadius::same(9), p.subtle);
                                            if let Some((tid, isz)) = texs.get(pi).and_then(|x| *x) {
                                                draw_cover_image(ui, rect.shrink(1.0), tid, isz, CornerRadius::same(8));
                                            } else {
                                                let sp = egui::Rect::from_center_size(rect.center(), Vec2::splat(18.0));
                                                ui.put(sp, egui::Spinner::new().size(16.0).color(p.accent));
                                            }
                                            ui.painter().rect_stroke(
                                                rect,
                                                CornerRadius::same(9),
                                                Stroke::new(if resp.hovered() { 1.5_f32 } else { 1.0_f32 }, if resp.hovered() { p.accent } else { p.border }),
                                                egui::StrokeKind::Inside,
                                            );
                                            if resp
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .on_hover_text(format!("{} · clique para ampliar", img.name))
                                                .clicked()
                                            {
                                                let lb_photos: Vec<storage::ModpackPhoto> = images
                                                    .iter()
                                                    .map(|im| {
                                                        let u = format!("file://{}", im.path);
                                                        storage::ModpackPhoto {
                                                            url: u.clone(),
                                                            raw_url: u,
                                                            title: im.name.clone(),
                                                            description: String::new(),
                                                        }
                                                    })
                                                    .collect();
                                                self.lightbox = Some(LightboxState {
                                                    pack_title: "Imagem enviada".into(),
                                                    photos: lb_photos,
                                                    index: pi,
                                                });
                                            }
                                        }
                                    });
                                    if !text.trim().is_empty() {
                                        ui.add_space(6.0);
                                    }
                                }
                                if !text.trim().is_empty() {
                                    ui.add(egui::Label::new(RichText::new(text).size(15.0)).wrap());
                                }
                            });
                        });
                });
            }
            Item::Assistant(t) => {
                let body_w = width - 36.0;
                ui.horizontal_top(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::hover());
                    if let Some(tex) = &self.brand_tex {
                        ui.painter().image(tex.id(), r, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
                    } else {
                        shell::draw_icon(ui.painter(), r.center(), shell::Icon::Cube, p.accent);
                    }
                    ui.vertical(|ui| {
                        ui.set_max_width(body_w);
                        self.markdown_with_images(ui, t, p);
                        let copy_id = egui::Id::new(("msg_copied_at", idx));
                        let now = ui.input(|i| i.time);
                        let copied_at = ui.data(|d| d.get_temp::<f64>(copy_id));
                        let recently_copied = copied_at.map(|ts| now - ts < 2.0).unwrap_or(false);
                        let copy_lbl = if recently_copied { "Copiado ✔" } else { "Copiar" };
                        let copy_col = if recently_copied { p.accent } else { p.muted };
                        ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(RichText::new(copy_lbl).size(11.5).color(copy_col)).frame(false))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            ui.ctx().copy_text(t.clone());
                            ui.data_mut(|d| d.insert_temp(copy_id, now));
                        }
                        if self.running.is_none() && ui.add(egui::Button::new(RichText::new("Regenerar").size(11.5).color(p.muted)).frame(false)).on_hover_text("Reenviar a pergunta e substituir as respostas seguintes. Alterações no modpack serão mantidas.").clicked(){
                            *replay=Some((idx,None));
                        }
                        });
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
            Item::ModpackCard(preview) => {
                quick_prompt = self.draw_modpack_card(ui, idx, preview, p, width);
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
        if self.running.is_none(){
            if let Item::User(text)|Item::UserMedia{text,..}=item{
                replay::edit_ui(ui,&self.chats[ci].id,idx,text,p,replay);
            }
        }
        quick_prompt
    }

    fn draw_modpack_card(&mut self, ui: &mut egui::Ui, idx: usize, preview: &storage::ModpackPreview, p: &Palette, width: f32) -> Option<String> {
        let mut quick_prompt = None;
        let card_key = if !preview.id.is_empty() {
            format!("{idx}:{}", preview.id)
        } else {
            format!("{idx}:{}", preview.title)
        };
        let icon_tex = if !preview.icon_url.is_empty() {
            self.ensure_chat_image(&preview.icon_url)
        } else {
            None
        };
        // Pre-trigger downloads for gallery photos right away.
        let mut photo_texs: Vec<Option<(egui::TextureId, [usize; 2])>> = Vec::with_capacity(preview.photos.len());
        for ph in &preview.photos {
            photo_texs.push(self.ensure_chat_image(&ph.url));
        }

        egui::Frame::new()
            .fill(p.soft)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(14)
            .inner_margin(14)
            .show(ui, |ui| {
                ui.set_width((width - 28.0).max(260.0));
                // Header: icon + title + badges
                ui.horizontal_top(|ui| {
                    let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(44.0), egui::Sense::hover());
                    ui.painter().rect_filled(icon_rect, CornerRadius::same(10), p.subtle);
                    if let Some((tid, _)) = icon_tex {
                        ui.painter().image(
                            tid,
                            icon_rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        let initial: String = preview.title.chars().take(1).collect();
                        ui.painter().text(
                            icon_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            initial.to_uppercase(),
                            FontId::proportional(20.0),
                            p.accent,
                        );
                    }
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&preview.title).strong().size(15.5).color(p.text));
                            if !preview.mc_version.is_empty() || !preview.loader.is_empty() {
                                let badge = match (preview.mc_version.is_empty(), preview.loader.is_empty()) {
                                    (false, false) => format!("{} · {}", preview.mc_version, preview.loader),
                                    (false, true) => preview.mc_version.clone(),
                                    (true, false) => preview.loader.clone(),
                                    _ => String::new(),
                                };
                                egui::Frame::new()
                                    .fill(p.accent_bg)
                                    .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.45)))
                                    .corner_radius(6)
                                    .inner_margin(egui::Margin::symmetric(7, 2))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(badge).size(11.5).color(p.accent));
                                    });
                            }
                            if !preview.source.is_empty() {
                                egui::Frame::new()
                                    .fill(p.subtle)
                                    .stroke(Stroke::new(1.0_f32, p.border_soft))
                                    .corner_radius(6)
                                    .inner_margin(egui::Margin::symmetric(7, 2))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(&preview.source).size(11.5).color(p.secondary));
                                    });
                            }
                        });
                        let mut stats: Vec<String> = Vec::new();
                        if preview.downloads > 0 {
                            stats.push(format!("{} downloads", format_downloads(preview.downloads)));
                        }
                        if preview.total_files > 0 {
                            stats.push(format!("{} arquivos", preview.total_files));
                        }
                        if preview.total_mb > 0 {
                            stats.push(format!("~{} MB", preview.total_mb));
                        }
                        if !stats.is_empty() {
                            ui.label(RichText::new(stats.join(" · ")).size(12.0).color(p.muted));
                        }
                    });
                    if !preview.page_url.is_empty() {
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            let link_btn = egui::Button::new(RichText::new("Página ↗").size(12.0).color(p.secondary))
                                .fill(p.subtle)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(7);
                            if ui.add(link_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                ui.ctx().open_url(egui::OpenUrl::new_tab(&preview.page_url));
                            }
                        });
                    }
                });

                if !preview.description.is_empty() {
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(RichText::new(&preview.description).size(13.0).color(p.secondary)).wrap());
                }

                // Photo gallery strip
                if !preview.photos.is_empty() {
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("FOTOS DO MODPACK ({})", preview.photos.len()))
                                .size(11.0)
                                .color(p.muted),
                        );
                        ui.label(RichText::new("· clique para ampliar").size(11.5).color(p.muted));
                    });
                    ui.add_space(4.0);
                    egui::ScrollArea::horizontal()
                        .id_salt(format!("pack-gallery-{idx}"))
                        .max_height(138.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                for (pi, photo) in preview.photos.iter().enumerate() {
                                    let thumb_size = Vec2::new(224.0, 126.0);
                                    let (rect, resp) = ui.allocate_exact_size(thumb_size, egui::Sense::click());
                                    let hovered = resp.hovered();
                                    ui.painter().rect_filled(rect, CornerRadius::same(10), p.subtle);
                                    if let Some((tid, img_size)) = photo_texs.get(pi).and_then(|x| *x) {
                                        draw_cover_image(ui, rect.shrink(1.0), tid, img_size, CornerRadius::same(9));
                                    } else if matches!(self.chat_images.get(&photo.url), Some(ChatImageState::Failed)) {
                                        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "Imagem indisponível", FontId::proportional(11.5), p.muted);
                                    } else {
                                        let sp_rect = egui::Rect::from_center_size(rect.center(), Vec2::splat(20.0));
                                        ui.put(sp_rect, egui::Spinner::new().size(18.0).color(p.accent));
                                    }
                                    if !photo.title.is_empty() {
                                        let bar = egui::Rect::from_min_max(
                                            egui::pos2(rect.min.x + 1.0, rect.max.y - 24.0),
                                            egui::pos2(rect.max.x - 1.0, rect.max.y - 1.0),
                                        );
                                        ui.painter().rect_filled(bar, CornerRadius { nw: 0, ne: 0, sw: 9, se: 9 }, Color32::from_black_alpha(165));
                                        let cap = clipped(ui, &photo.title, 11.5, Color32::WHITE, rect.width() - 16.0, 1, false);
                                        ui.painter().galley(egui::pos2(bar.min.x + 8.0, bar.center().y - cap.size().y / 2.0), cap, Color32::WHITE);
                                    }
                                    ui.painter().rect_stroke(
                                        rect,
                                        CornerRadius::same(10),
                                        Stroke::new(if hovered { 1.6_f32 } else { 1.0_f32 }, if hovered { p.accent } else { p.border }),
                                        egui::StrokeKind::Inside,
                                    );
                                    let mut r = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if !photo.title.is_empty() || !photo.description.is_empty() {
                                        let tip = if photo.description.is_empty() {
                                            photo.title.clone()
                                        } else if photo.title.is_empty() {
                                            photo.description.clone()
                                        } else {
                                            format!("{}\n{}", photo.title, photo.description)
                                        };
                                        r = r.on_hover_text(tip);
                                    }
                                    if r.clicked() {
                                        self.lightbox = Some(LightboxState {
                                            pack_title: preview.title.clone(),
                                            photos: preview.photos.clone(),
                                            index: pi,
                                        });
                                    }
                                }
                            });
                        });
                }

                // Contents summary ("O que tem no modpack")
                let has_contents = preview.mods_count > 0
                    || preview.libraries_count > 0
                    || preview.shaders_count > 0
                    || preview.resourcepacks_count > 0
                    || !preview.quests_info.is_empty()
                    || !preview.contents.is_empty();
                if has_contents {
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("O QUE TEM NO MODPACK").size(11.0).color(p.muted));
                        let mut pill = |txt: String, accent: bool| {
                            egui::Frame::new()
                                .fill(if accent { p.accent_bg } else { p.subtle })
                                .stroke(Stroke::new(1.0_f32, if accent { p.accent.gamma_multiply(0.4) } else { p.border_soft }))
                                .corner_radius(6)
                                .inner_margin(egui::Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.label(RichText::new(txt).size(11.5).color(if accent { p.accent } else { p.secondary }));
                                });
                        };
                        if preview.mods_count > 0 {
                            pill(format!("{} mods principais", preview.mods_count), false);
                        }
                        if preview.libraries_count > 0 {
                            pill(format!("{} bibliotecas", preview.libraries_count), false);
                        }
                        if preview.shaders_count > 0 {
                            pill(format!("{} shader(s)", preview.shaders_count), false);
                        }
                        if preview.resourcepacks_count > 0 {
                            pill(format!("{} textura(s)", preview.resourcepacks_count), false);
                        }
                        if !preview.quests_info.is_empty() {
                            pill(preview.quests_info.clone(), true);
                        }
                    });

                    let expanded = self.expanded_pack_cards.contains(&card_key);
                    if !expanded {
                        let highlights: Vec<&storage::ModpackContentEntry> = preview
                            .contents
                            .iter()
                            .filter(|c| c.kind == "mod" || c.kind == "shader" || c.kind == "resourcepack")
                            .take(8)
                            .collect();
                        if !highlights.is_empty() {
                            ui.add_space(5.0);
                            ui.horizontal_wrapped(|ui| {
                                for h in highlights {
                                    egui::Frame::new()
                                        .fill(p.bg)
                                        .stroke(Stroke::new(1.0_f32, p.border_soft))
                                        .corner_radius(6)
                                        .inner_margin(egui::Margin::symmetric(7, 2))
                                        .show(ui, |ui| {
                                            ui.label(RichText::new(&h.name).size(11.5).color(p.text))
                                                .on_hover_text(if h.summary.is_empty() { h.name.clone() } else { h.summary.clone() });
                                        });
                                }
                            });
                        }
                    }

                    if !preview.contents.is_empty() {
                        ui.add_space(6.0);
                        let toggle_label = if expanded {
                            "Ocultar lista do modpack".to_string()
                        } else {
                            format!("Ver lista completa ({} itens)", preview.contents.len())
                        };
                        let idle = self.running.is_none();
                        ui.horizontal_wrapped(|ui| {
                            let btn = egui::Button::new(RichText::new(toggle_label).size(12.0).color(p.accent))
                                .fill(p.subtle)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(7);
                            if ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                if expanded {
                                    self.expanded_pack_cards.remove(&card_key);
                                } else {
                                    self.expanded_pack_cards.insert(card_key.clone());
                                }
                            }
                            if preview.source == "Instalado" {
                                let play_btn = egui::Button::new(RichText::new("▶ Jogar").strong().size(12.0).color(p.on_accent))
                                    .fill(p.accent)
                                    .corner_radius(7);
                                if ui.add_enabled(idle, play_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    quick_prompt = Some(format!("Abra o modpack {} no meu launcher para eu jogar", preview.title));
                                }
                                let health_btn = egui::Button::new(RichText::new("Verificar saúde e FPS").size(12.0).color(p.text))
                                    .fill(p.accent_bg)
                                    .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.45)))
                                    .corner_radius(7);
                                if ui.add_enabled(idle, health_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    quick_prompt = Some(format!("Verifique a saúde e o FPS do meu modpack {}", preview.title));
                                }
                                let exp_btn = egui::Button::new(RichText::new("Exportar .mrpack").size(12.0).color(p.secondary))
                                    .fill(p.subtle)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(7);
                                if ui.add_enabled(idle, exp_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    quick_prompt = Some(format!("Exporte o modpack {} para .mrpack", preview.title));
                                }
                            } else if preview.source == "Modrinth" || preview.source == ".mrpack" || preview.source == "CurseForge" {
                                let install_btn = egui::Button::new(RichText::new("Instalar este modpack").size(12.0).color(p.text))
                                    .fill(p.accent_bg)
                                    .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.45)))
                                    .corner_radius(7);
                                if ui.add_enabled(idle, install_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    let ver_info = if !preview.mc_version.is_empty() && !preview.loader.is_empty() {
                                        format!(" ({} {})", preview.mc_version, preview.loader)
                                    } else {
                                        String::new()
                                    };
                                    quick_prompt = Some(format!("Instale o modpack {}{} para mim", preview.title, ver_info));
                                }
                                let srv_btn = egui::Button::new(RichText::new("Criar servidor com ele").size(12.0).color(p.secondary))
                                    .fill(p.subtle)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(7);
                                if ui.add_enabled(idle, srv_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    quick_prompt = Some(format!("Crie um servidor dedicado para jogar o modpack {}", preview.title));
                                }
                            }
                        });

                        if expanded {
                            ui.add_space(6.0);
                            let active_tab = self.pack_card_tabs.get(&card_key).cloned().unwrap_or_default();
                            ui.horizontal_wrapped(|ui| {
                                let tab_defs = [
                                    ("", "Todos"),
                                    ("mod", "Mods"),
                                    ("shader", "Shaders"),
                                    ("resourcepack", "Texturas"),
                                    ("quest", "Missões"),
                                    ("library", "Bibliotecas"),
                                ];
                                for (tid, tlabel) in tab_defs {
                                    let count = if tid.is_empty() {
                                        preview.contents.len()
                                    } else {
                                        preview.contents.iter().filter(|c| c.kind == tid).count()
                                    };
                                    if !tid.is_empty() && count == 0 {
                                        continue;
                                    }
                                    let sel = active_tab == tid;
                                    let b = egui::Button::new(RichText::new(format!("{tlabel} ({count})")).size(11.5).color(if sel { p.accent } else { p.secondary }))
                                        .fill(if sel { p.accent_bg } else { p.bg })
                                        .stroke(Stroke::new(1.0_f32, if sel { p.accent.gamma_multiply(0.5) } else { p.border_soft }))
                                        .corner_radius(6);
                                    if ui.add(b).clicked() {
                                        self.pack_card_tabs.insert(card_key.clone(), tid.to_string());
                                    }
                                }
                            });
                            ui.add_space(4.0);
                            let filter = self.pack_card_filters.entry(card_key.clone()).or_default();
                            ui.horizontal_wrapped(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(filter)
                                        .hint_text("Filtrar mods, shaders ou texturas…")
                                        .desired_width(280.0),
                                );
                                if !filter.is_empty() && ui.button("Limpar busca").clicked() {
                                    filter.clear();
                                }
                            });
                            let normalize = |s: &str| s.to_lowercase().chars().map(|c| match c {
                                'á' | 'à' | 'ã' | 'â' => 'a',
                                'é' | 'ê' => 'e',
                                'í' => 'i',
                                'ó' | 'ô' | 'õ' => 'o',
                                'ú' | 'ü' => 'u',
                                'ç' => 'c',
                                _ => c,
                            }).collect::<String>();
                            let query_low = normalize(filter.trim());
                            let tab_now = self.pack_card_tabs.get(&card_key).cloned().unwrap_or_default();
                            ui.add_space(4.0);
                            egui::Frame::new()
                                .fill(p.bg)
                                .stroke(Stroke::new(1.0_f32, p.border_soft))
                                .corner_radius(10)
                                .inner_margin(10)
                                .show(ui, |ui| {
                                    egui::ScrollArea::vertical()
                                        .id_salt(format!("pack-contents-{idx}"))
                                        .max_height(240.0)
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            let mut shown = 0usize;
                                            for entry in &preview.contents {
                                                if !tab_now.is_empty() && entry.kind != tab_now {
                                                    continue;
                                                }
                                                if !query_low.is_empty() {
                                                    let searchable = normalize(&format!("{} {}", entry.name, entry.summary));
                                                    if !query_low.split_whitespace().all(|word| searchable.contains(word)) {
                                                        continue;
                                                    }
                                                }
                                                shown += 1;
                                                ui.horizontal_top(|ui| {
                                                    let kind_label = match entry.kind.as_str() {
                                                        "shader" => "Shader",
                                                        "resourcepack" => "Textura",
                                                        "quest" => "Missões",
                                                        "library" => "Lib",
                                                        _ => "Mod",
                                                    };
                                                    let kind_col = match entry.kind.as_str() {
                                                        "shader" | "quest" => p.accent,
                                                        "library" => p.muted,
                                                        _ => p.secondary,
                                                    };
                                                    ui.label(RichText::new(format!("[{kind_label}]")).size(11.0).color(kind_col));
                                                    ui.vertical(|ui| {
                                                        ui.label(RichText::new(&entry.name).strong().size(13.0).color(p.text));
                                                        if !entry.summary.is_empty() {
                                                            ui.add(egui::Label::new(RichText::new(&entry.summary).size(12.0).color(p.muted)).wrap());
                                                        }
                                                    });
                                                });
                                                ui.add_space(3.0);
                                            }
                                            if shown == 0 {
                                                ui.label(RichText::new("Nenhum item encontrado para esse filtro.").size(12.5).color(p.muted));
                                            }
                                        });
                                });
                        }
                    }
                }
            });
        quick_prompt
    }

    fn draw_lightbox(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(mut lb) = self.lightbox.clone() else { return };
        if lb.photos.is_empty() {
            self.lightbox = None;
            return;
        }
        if lb.index >= lb.photos.len() {
            lb.index = lb.photos.len() - 1;
        }
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) && lb.index > 0 {
            lb.index -= 1;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) && lb.index + 1 < lb.photos.len() {
            lb.index += 1;
        }

        let photo = lb.photos[lb.index].clone();
        let hi_url = if !photo.raw_url.is_empty() { &photo.raw_url } else { &photo.url };
        let tex = self.ensure_chat_image(hi_url).or_else(|| self.ensure_chat_image(&photo.url));

        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("modpack_photo_lightbox"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                let bg_resp = ui.allocate_rect(screen, egui::Sense::click());
                ui.painter().rect_filled(screen, CornerRadius::ZERO, Color32::from_black_alpha(210));
                if bg_resp.clicked() {
                    close = true;
                }

                let modal_w = (screen.width() - 64.0).clamp(380.0, 960.0);
                let modal_h = (screen.height() - 64.0).clamp(320.0, 680.0);
                let modal_rect = egui::Rect::from_center_size(screen.center(), Vec2::new(modal_w, modal_h));
                ui.scope_builder(egui::UiBuilder::new().max_rect(modal_rect), |ui| {
                    egui::Frame::new()
                        .fill(p.soft)
                        .stroke(Stroke::new(1.0_f32, p.border_focus))
                        .corner_radius(14)
                        .inner_margin(16)
                        .show(ui, |ui| {
                            ui.set_min_size(Vec2::new(modal_w - 32.0, modal_h - 32.0));
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&lb.pack_title).strong().size(15.5).color(p.text));
                                ui.label(RichText::new(format!("· Foto {} de {}", lb.index + 1, lb.photos.len())).size(13.0).color(p.muted));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.button(RichText::new("Fechar ×").size(13.0)).clicked() {
                                        close = true;
                                    }
                                });
                            });
                            ui.add_space(8.0);
                            let caption_reserve = if photo.title.is_empty() && photo.description.is_empty() { 10.0 } else { 58.0 };
                            let img_h = (modal_h - 108.0 - caption_reserve).max(160.0);
                            let img_w = (modal_w - 36.0).max(240.0);
                            let (stage_rect, _) = ui.allocate_exact_size(Vec2::new(img_w, img_h), egui::Sense::hover());
                            ui.painter().rect_filled(stage_rect, CornerRadius::same(10), p.bg);
                            if let Some((tid, img_size)) = tex {
                                let iw = (img_size[0] as f32).max(1.0);
                                let ih = (img_size[1] as f32).max(1.0);
                                let scale = (stage_rect.width() / iw).min(stage_rect.height() / ih);
                                let drawn = egui::Rect::from_center_size(stage_rect.center(), Vec2::new(iw * scale, ih * scale));
                                ui.painter().image(
                                    tid,
                                    drawn,
                                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            } else {
                                let sp_rect = egui::Rect::from_center_size(stage_rect.center(), Vec2::splat(26.0));
                                ui.put(sp_rect, egui::Spinner::new().size(24.0).color(p.accent));
                            }
                            if lb.photos.len() > 1 {
                                let nav_y = stage_rect.center().y;
                                if lb.index > 0 {
                                    let prev_rect = egui::Rect::from_center_size(egui::pos2(stage_rect.min.x + 24.0, nav_y), Vec2::splat(36.0));
                                    if ui.put(prev_rect, egui::Button::new(RichText::new("<").strong().size(18.0)).fill(Color32::from_black_alpha(165))).clicked() {
                                        lb.index -= 1;
                                    }
                                }
                                if lb.index + 1 < lb.photos.len() {
                                    let next_rect = egui::Rect::from_center_size(egui::pos2(stage_rect.max.x - 24.0, nav_y), Vec2::splat(36.0));
                                    if ui.put(next_rect, egui::Button::new(RichText::new(">").strong().size(18.0)).fill(Color32::from_black_alpha(165))).clicked() {
                                        lb.index += 1;
                                    }
                                }
                            }
                            if !photo.title.is_empty() || !photo.description.is_empty() {
                                ui.add_space(8.0);
                                if !photo.title.is_empty() {
                                    ui.label(RichText::new(&photo.title).strong().size(14.5).color(p.text));
                                }
                                if !photo.description.is_empty() {
                                    ui.add(egui::Label::new(RichText::new(&photo.description).size(13.0).color(p.secondary)).wrap());
                                }
                            }
                        });
                });
            });

        self.lightbox = if close { None } else { Some(lb) };
    }

    fn markdown_with_images(&mut self, ui: &mut egui::Ui, text: &str, p: &Palette) {
        let mut in_code = false;
        for raw in text.lines() {
            let line = raw.trim_end();
            if line.trim_start().starts_with("```") {
                in_code = !in_code;
                continue;
            }
            if !in_code {
                let trimmed = line.trim();
                if let Some((alt, url)) = parse_standalone_md_image(trimmed) {
                    let tex = self.ensure_chat_image(&url);
                    let thumb_size = Vec2::new(260.0, 146.0);
                    let (rect, resp) = ui.allocate_exact_size(thumb_size, egui::Sense::click());
                    ui.painter().rect_filled(rect, CornerRadius::same(10), p.subtle);
                    if let Some((tid, img_size)) = tex {
                        draw_cover_image(ui, rect.shrink(1.0), tid, img_size, CornerRadius::same(9));
                    } else {
                        let sp = egui::Rect::from_center_size(rect.center(), Vec2::splat(20.0));
                        ui.put(sp, egui::Spinner::new().size(18.0).color(p.accent));
                    }
                    ui.painter().rect_stroke(
                        rect,
                        CornerRadius::same(10),
                        Stroke::new(if resp.hovered() { 1.5_f32 } else { 1.0_f32 }, if resp.hovered() { p.accent } else { p.border }),
                        egui::StrokeKind::Inside,
                    );
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.lightbox = Some(LightboxState {
                            pack_title: if alt.is_empty() { "Imagem".into() } else { alt.clone() },
                            photos: vec![storage::ModpackPhoto { url: url.clone(), raw_url: url, title: alt, description: String::new() }],
                            index: 0,
                        });
                    }
                    ui.add_space(4.0);
                    continue;
                }
            }
            // Fallback to line-by-line markdown for regular lines.
            markdown_line(ui, raw, &mut in_code, p);
        }
    }
}

fn parse_standalone_md_image(trimmed: &str) -> Option<(String, String)> {
    let inner = trimmed.strip_prefix("![")?;
    let mid = inner.find("](")?;
    let alt = inner[..mid].trim().to_string();
    let rest = &inner[mid + 2..];
    let end = rest.find(')')?;
    if !rest[end + 1..].trim().is_empty() {
        return None;
    }
    let url = rest[..end].split_whitespace().next().unwrap_or("").trim().to_string();
    url.starts_with("https://").then_some((alt, url))
}

fn markdown_line(ui: &mut egui::Ui, raw: &str, in_code: &mut bool, p: &Palette) {
    let line = raw.trim_end();
    if line.trim_start().starts_with("```") {
        *in_code = !*in_code;
        return;
    }
    if *in_code {
        ui.label(RichText::new(line).monospace().size(13.0).color(p.text));
        return;
    }
    if line.trim().is_empty() {
        ui.add_space(4.0);
        return;
    }
    let trimmed = line.trim_start();
    let indent = (line.len() - trimmed.len()) as f32 * 4.0;
    if let Some(h) = trimmed.strip_prefix("### ").or_else(|| trimmed.strip_prefix("## ")).or_else(|| trimmed.strip_prefix("# ")) {
        ui.add_space(4.0);
        ui.add(egui::Label::new(inline_job(h, p, 17.0, true)).wrap());
        return;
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

/// A small Markdown reader: headings, bullets, numbered lists, **bold**, `code`, [links](url).
#[allow(dead_code)]
fn markdown(ui: &mut egui::Ui, text: &str, p: &Palette) {
    let mut in_code = false;
    for raw in text.lines() {
        markdown_line(ui, raw, &mut in_code, p);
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
fn draw_model_radio_row(ui: &mut egui::Ui, p: &Palette, label: &str, selected: bool) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), egui::Sense::click());
    let painter = ui.painter();
    if resp.hovered() {
        painter.rect_filled(rect, CornerRadius::same(7), p.subtle.gamma_multiply(0.8));
    }
    let cc = egui::pos2(rect.min.x + 12.0, rect.center().y);
    if selected {
        painter.circle_filled(cc, 7.5, p.accent);
        let s = Stroke::new(1.8_f32, p.on_accent);
        painter.line_segment([cc + Vec2::new(-3.2, 0.2), cc + Vec2::new(-0.8, 2.8)], s);
        painter.line_segment([cc + Vec2::new(-0.8, 2.8), cc + Vec2::new(3.6, -2.6)], s);
    } else {
        painter.circle_stroke(cc, 7.2, Stroke::new(1.2_f32, p.muted.gamma_multiply(0.65)));
    }
    let max_text_w = (rect.width() - 34.0).max(80.0);
    let color = if selected { p.accent } else { p.text };
    let galley = clipped(ui, label, 13.8, color, max_text_w, 1, false);
    let ty = rect.center().y - galley.size().y / 2.0;
    painter.galley(egui::pos2(rect.min.x + 28.0, ty), galley, color);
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

fn fallback_mod_color(name: &str) -> Color32 {
    const PALETTE: &[u32] = &[0x4f9cf9, 0x34d399, 0xf59e0b, 0xa78bfa, 0xf472b6, 0x38bdf8, 0xfb923c];
    let h = name.bytes().fold(5381u32, |acc, b| acc.wrapping_mul(33).wrapping_add(b as u32));
    hex(PALETTE[(h as usize) % PALETTE.len()])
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

fn medium_font(ctx: &egui::Context, size: f32) -> FontId {
    let family = if has_medium(ctx) { egui::FontFamily::Name(MEDIUM.into()) } else { egui::FontFamily::Proportional };
    FontId::new(size, family)
}

fn brand_galley(ui: &egui::Ui, color: Color32) -> std::sync::Arc<egui::Galley> {
    ui.painter().layout_no_wrap("Packpilot".to_owned(), medium_font(ui.ctx(), 19.0), color)
}

/// Width of the icon and wordmark drawn by `draw_brand`.
fn brand_width(ui: &egui::Ui) -> f32 {
    30.0 + 10.0 + brand_galley(ui, Color32::WHITE).size().x
}

/// The app's own icon and wordmark, centred on `center`.
fn draw_brand(ui: &egui::Ui, center: egui::Pos2, p: &Palette, icon_tex: Option<&egui::TextureHandle>) {
    let galley = brand_galley(ui, p.text);
    let mark = 30.0;
    let gap = 10.0;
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
    painter.galley(pos, galley, p.text);
}

/// Font family name of IBM Plex Sans Medium, the one heavier weight the interface uses.
pub(crate) const MEDIUM: &str = "medium";

/// True once `install_fonts` has run on this context (tests build bare contexts).
pub(crate) fn has_medium(ctx: &egui::Context) -> bool {
    ctx.fonts(|f| f.families().contains(&egui::FontFamily::Name(MEDIUM.into())))
}

/// IBM Plex Sans for the whole interface: Regular as the proportional family and Medium
/// as the `MEDIUM` family for titles and figures. egui's own fonts stay as fallbacks for
/// any glyph Plex lacks (emoji, symbols). License: assets/fonts/OFL-IBM-Plex.txt.
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let fallbacks = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    fonts.font_data.insert(
        "plex".into(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf"))),
    );
    fonts.font_data.insert(
        "plex-medium".into(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf"))),
    );
    fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "plex".into());
    let mut medium = vec!["plex-medium".to_string()];
    medium.extend(fallbacks);
    fonts.families.insert(egui::FontFamily::Name(MEDIUM.into()), medium);
    ctx.set_fonts(fonts);
}

/// Brazilian short number: "301,1 mi", "45,3 mil", "12 mil". Zero becomes a dash.
fn format_downloads(n: u64) -> String {
    let f = n as f64;
    let short = |v: f64, unit: &str| {
        let t = format!("{v:.1}");
        let t = t.strip_suffix(".0").unwrap_or(&t).replace('.', ",");
        format!("{t} {unit}")
    };
    // Thresholds sit just below each unit so 999.950 reads "1 mi", not "1000 mil".
    if f >= 999_950_000.0 {
        short(f / 1e9, "bi")
    } else if f >= 999_950.0 {
        short(f / 1e6, "mi")
    } else if f >= 999.5 {
        short(f / 1e3, "mil")
    } else if n == 0 {
        "—".to_string()
    } else {
        n.to_string()
    }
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
        if let Some(version) = e["version"].as_str().filter(|v| !v.is_empty()) {
            out.push(version.to_owned());
        }
    }
    out
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.apply_style(ctx);
        self.poll(ctx);
        self.desk_poll(ctx);
        self.cal_poll(ctx);
        self.extras_poll(ctx);
        let p = self.pal();
        if self.ex.map_share_pending {
            let captured = ctx.input(|i| {
                i.raw.events.iter().find_map(|e| {
                    if let egui::Event::Screenshot { image, .. } = e {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
            });
            if let Some(image) = captured {
                self.ex.map_share_pending = false;
                let iw = image.size[0] as usize;
                let ih = image.size[1] as usize;
                let ppp = ctx.pixels_per_point();
                let (x0, y0, x1, y1) = if let Some(r) = self.ex.map_last_rect {
                    (
                        ((r.min.x * ppp).round() as isize).clamp(0, iw as isize) as usize,
                        ((r.min.y * ppp).round() as isize).clamp(0, ih as isize) as usize,
                        ((r.max.x * ppp).round() as isize).clamp(0, iw as isize) as usize,
                        ((r.max.y * ppp).round() as isize).clamp(0, ih as isize) as usize,
                    )
                } else {
                    (0, 0, iw, ih)
                };
                let cw = x1.saturating_sub(x0).max(1);
                let ch = y1.saturating_sub(y0).max(1);
                let mut bytes = Vec::with_capacity(cw * ch * 4);
                for y in y0..(y0 + ch).min(ih) {
                    for x in x0..(x0 + cw).min(iw) {
                        bytes.extend_from_slice(&image.pixels[y * iw + x].to_srgba_unmultiplied());
                    }
                }
                #[cfg(any(windows, target_os = "macos"))]
                let dest = rfd::FileDialog::new()
                    .set_title("Salvar imagem do Mapa dos mods")
                    .set_file_name("mapa-dos-mods.png")
                    .add_filter("Imagem PNG", &["png"])
                    .save_file();
                #[cfg(not(any(windows, target_os = "macos")))]
                let dest = dirs::download_dir().map(|d| d.join("mapa-dos-mods.png"));
                if let Some(path) = dest {
                    if image::save_buffer(&path, &bytes, cw as u32, ch as u32, image::ColorType::Rgba8).is_ok() {
                        self.ex.map_share_notice = Some(format!("Mapa salvo em {}", path.display()));
                    }
                }
            }
        }
        if self.view == View::Installed && self.ex.show_map && self.ex.map_fullscreen {
            self.mod_map_fullscreen_view(ctx, &p);
            self.ai_confirm_dialog(ctx, &p);
            self.handle_screenshot(ctx);
            return;
        }
        if let Some(error) = self.settings_error.clone() {
            egui::TopBottomPanel::top("settings_error").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                    if !self.settings_readonly && ui.button("Tentar salvar novamente").clicked() {
                        self.settings_error = None;
                    }
                });
            });
        }
        self.sidebar(ctx, &p);
        self.update_banner(ctx, &p);
        if self.view == View::Chat {
            let active_chat = !self.chats[self.current].items.is_empty();
            if !active_chat && ctx.screen_rect().width() >= shell::RAIL_FROM {
                self.right_rail(ctx, &p);
            }
            if active_chat {
                egui::TopBottomPanel::bottom("composer_panel")
                    .show_separator_line(false)
                    .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin { left: 24, right: 24, top: 8, bottom: 10 }))
                    .show(ctx, |ui| self.composer(ui, &p, false));
            }
        }
        self.history_window(ctx);
        if self.kits.show(ctx){ self.installed=None;self.invalidate_pack_checks();self.desk.invalidate(); }
        self.ai_confirm_dialog(ctx, &p);
        egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::symmetric(24, 6))).show(ctx, |ui| match self.view {
            View::Desk => self.desk_view(ui),
            View::Catalog => self.catalog_view(ui),
            View::Chat => self.chat_view(ui),
            View::Installed => self.installed_view(ui),
            View::Calendar => self.calendar_view(ui),
            View::Port => self.port_view(ui),
            View::Server => self.server_view(ui),
            View::Quests => self.quests_view(ui),
            View::Settings => self.settings_view(ui),
        });
        self.srv_close_guard(ctx);
        self.draw_lightbox(ctx, &p);
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        let dropped:Vec<_> = dropped.into_iter().filter(|f|!self.route_drop(f)).collect();
        if !dropped.is_empty() {
            if let Some(pk) = self.shell.pack.current.clone().filter(|_| self.view == View::Installed) {
                self.pack_draft(&pk);
                self.shell.pack.open = Some(true);
            } else {
                self.main_draft();
                self.view = View::Chat;
            }
            for p_file in dropped {
                self.attach_path(&p_file);
            }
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
                "Solte o arquivo aqui",
                FontId::proportional(16.0),
                p.text,
            );
            painter.text(
                box_rect.center() + Vec2::new(0.0, 14.0),
                egui::Align2::CENTER_CENTER,
                "Modpack para importar, log para diagnosticar ou anexo para a IA",
                FontId::proportional(12.5),
                p.muted,
            );
        }
        if self.screenshot.is_none() && self.settings_error.is_none()
            && (self.migrate_settings || self.settings != self.saved_settings) {
            match storage::save_settings(&self.settings) {
                Ok(()) => {
                    self.saved_settings = self.settings.clone();
                    self.migrate_settings = false;
                }
                Err(e) => {
                    self.settings_error = Some(e);
                    ctx.request_repaint();
                }
            }
        }
        self.handle_screenshot(ctx);
    }
}

/// True while Ctrl+V is currently held on Windows (catches Ctrl+V even when egui-winit
/// intercepts and swallows Key::V pressed=true because the clipboard holds an image, not text).
fn is_windows_ctrl_v_down() -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
        // SAFETY: Read-only Win32 key state query.
        unsafe {
            let ctrl = (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
            let v = (GetAsyncKeyState(0x56) as u16 & 0x8000) != 0;
            ctrl && v
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Save raw RGBA clipboard pixel bytes into Packpilot's `attachments/` folder as a PNG.
fn save_rgba_clipboard_png(width: usize, height: usize, rgba: &[u8]) -> Option<storage::ImageAttachment> {
    if width == 0 || height == 0 || rgba.len() < width * height * 4 {
        return None;
    }
    let dir = storage::attachments_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let dest = dir.join(format!("print-{}-{nanos}.png", storage::now_secs()));
    image::save_buffer_with_format(
        &dest,
        &rgba[..width * height * 4],
        width as u32,
        height as u32,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .ok()?;
    Some(storage::ImageAttachment {
        name: "print-colado.png".into(),
        path: dest.to_string_lossy().to_string(),
        media_type: "image/png".into(),
    })
}

/// Grab image(s) from the OS clipboard natively (Win+Shift+S / PrintScreen / browser "Copy image" /
/// copied `.png`/`.jpg`/`.webp` files in File Explorer) and persist them in `attachments/`.
fn grab_clipboard_images() -> Vec<storage::ImageAttachment> {
    // 1. Native fast path via arboard (~5 ms, zero subprocess spawn): bitmap/PNG image or copied image files.
    if let Ok(mut cb) = arboard::Clipboard::new() {
        if let Ok(img) = cb.get_image() {
            if let Some(att) = save_rgba_clipboard_png(img.width, img.height, &img.bytes) {
                return vec![att];
            }
        }
        if let Ok(files) = cb.get().file_list() {
            let mut out = Vec::new();
            for f in files {
                if f.is_file()
                    && f.file_name()
                        .and_then(|n| n.to_str())
                        .map(storage::is_image_extension)
                        .unwrap_or(false)
                {
                    if let Ok(att) = storage::persist_image_attachment(&f) {
                        out.push(att);
                    }
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
    }

    // 2. Fallback on Windows (handles any non-standard .NET clipboard image / file-drop format).
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let dir = storage::attachments_dir();
        if std::fs::create_dir_all(&dir).is_err() {
            return Vec::new();
        }
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let dest = dir.join(format!("print-{}-{nanos}.png", storage::now_secs()));
        let dest_str = dest.to_string_lossy().to_string();
        let escaped = dest_str.replace('\'', "''");
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; Add-Type -AssemblyName System.Drawing; \
             if ([Windows.Forms.Clipboard]::ContainsImage()) {{ \
               $img = [Windows.Forms.Clipboard]::GetImage(); \
               $img.Save('{escaped}', [Drawing.Imaging.ImageFormat]::Png); \
               $img.Dispose(); Write-Output 'IMG:OK' \
             }} elseif ([Windows.Forms.Clipboard]::ContainsFileDropList()) {{ \
               foreach ($f in [Windows.Forms.Clipboard]::GetFileDropList()) {{ Write-Output ('FILE:' + $f) }} \
             }}"
        );
        if let Ok(out) = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", &script])
            .creation_flags(0x0800_0000)
            .output()
        {
            if out.status.success() {
                let stdout = String::from_utf8_lossy(&out.stdout);
                if stdout.contains("IMG:OK") && dest.is_file() {
                    return vec![storage::ImageAttachment {
                        name: "print-colado.png".into(),
                        path: dest_str,
                        media_type: "image/png".into(),
                    }];
                }
                let mut files_out = Vec::new();
                for line in stdout.lines() {
                    if let Some(p_str) = line.strip_prefix("FILE:").map(str::trim) {
                        let p = PathBuf::from(p_str);
                        if p.is_file()
                            && p.file_name()
                                .and_then(|n| n.to_str())
                                .map(storage::is_image_extension)
                                .unwrap_or(false)
                        {
                            if let Ok(att) = storage::persist_image_attachment(&p) {
                                files_out.push(att);
                            }
                        }
                    }
                }
                if !files_out.is_empty() {
                    let _ = std::fs::remove_file(&dest);
                    return files_out;
                }
            }
        }
        let _ = std::fs::remove_file(&dest);
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_never_follow_the_selected_profile() {
        let ctx = egui::Context::default();
        let (tx, rx) = channel();
        let mut task = Some(PackTask::new("pack A", rx));
        tx.send(42).unwrap();
        assert_eq!(PackTask::poll(&mut task, "pack B", &ctx), None);
        assert!(task.is_none());
        let (tx, rx) = channel();
        let mut task = Some(PackTask::new("pack B", rx));
        tx.send(99).unwrap();
        assert_eq!(PackTask::poll(&mut task, "pack B", &ctx), Some(99));
        assert!(task.is_none());
    }

    fn test_app() -> App {
        let settings = Settings::default();
        let chats = vec![Chat::new()];
        let (chat_image_tx, chat_image_rx) = channel();
        App {
            editor: Default::default(),
            kits: Default::default(),
            desk: Default::default(),
            saved_settings: settings.clone(),
            settings_readonly: false,
            settings_error: None,
            migrate_settings: false,
            settings,
            chats,
            current: 0,
            view: View::Chat,
            input: String::new(),
            attachments: vec![],
            draft_key: String::new(),
            drafts: Default::default(),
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
            new_mods: vec![],
            new_mods_rx: None,
            new_mods_tex: vec![],
            cal: calendar_page::CalendarPage::for_test(),
            catalog: catalog::Catalog::default(),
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
            installed_tab: InstalledTab::Mods,
            installed_filter: String::new(),
            installed_state_filter: ModStateFilter::All,
            quests_preload_rx: None,
            mod_visuals: std::collections::HashMap::new(),
            mod_visuals_dir: String::new(),
            mod_visuals_rx: vec![],
            pack_icons: std::collections::HashMap::new(),
            pack_icons_requested: std::collections::HashSet::new(),
            pack_icons_rx: vec![],
            installed_notice: None,
            installed_scroll_top: false,
            pending_remove: None,
            health_rx: None,
            health_report: None,
            libfix_rx: None,
            libfix_msg: None,
            update_check_rx: None,
            update_plan: None,
            selected_updates: Default::default(),
            update_apply_rx: None,
            backup_busy_rx: None,
            pending_restore: None,
            pending_purge: None,
            ram_shader_tier: minecraft::ShaderRamTier::Auto,
            ram_selected_gb: 0,
            ram_cached: None,
            installed_launchers: None,
            launch_rx: None,
            launch_progress_rx: None,
            launch_status: None,
            pending_delete_pack: None,
            delete_pack_rx: None,
            local_discovery:Default::default(),
            streaming:false,
            pending_ai_confirm: None,
            new_pack: None,
            import_pack_rx: None,
            import_pack_progress_rx: None,
            import_pack_status: None,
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
            ex: extras::Extras::new(false),
            shell: shell::Shell::new(),
            chat_images: std::collections::HashMap::new(),
            chat_image_tx,
            chat_image_rx,
            paste_img_rx: None,
            paste_notice: None,
            prev_ctrl_v: false,
            last_paste_instant: None,
            expanded_pack_cards: std::collections::HashSet::new(),
            pack_card_filters: std::collections::HashMap::new(),
            pack_card_tabs: std::collections::HashMap::new(),
            lightbox: None,
        }
    }

    #[test]
    fn ai_delete_request_shows_a_window_and_answers_from_its_buttons() {
        let ctx = egui::Context::default();
        let mut app = test_app();
        let window_id = egui::Id::new("ai_delete_pack_window");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1180.0, 760.0));
        let survey = minecraft::survey_delete_modpack(
            &minecraft::Env::Official { mc_dir: std::env::temp_dir() },
            &std::env::temp_dir().join("pp-no-such-pack"),
        );
        let run_frame = |app: &mut App, events: Vec<egui::Event>| {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(screen);
            raw.focused = true;
            raw.events = events;
            let _ = ctx.run(raw, |ctx| {
                app.apply_style(ctx);
                let p = app.pal();
                app.ai_confirm_dialog(ctx, &p);
            });
        };
        let start = |app: &mut App| {
            let (_tx, rx) = channel();
            let abort = Arc::new(AtomicBool::new(false));
            app.running = Some(Running { rx, abort: abort.clone(), chat_id: "c".into() });
            let (reply, answer) = channel();
            app.pending_ai_confirm = Some(PendingAiConfirm { request: crate::tools::Confirmation::DeleteModpack(survey.clone()), reply });
            (abort, answer)
        };

        // The window shows (whatever page is open) and nothing is answered until a button is pressed.
        let (_abort, answer) = start(&mut app);
        run_frame(&mut app, vec![]);
        run_frame(&mut app, vec![]);
        let rect = ctx.memory(|m| m.area_rect(window_id)).expect("confirmation window shown");
        assert!(answer.try_recv().is_err());
        assert!(app.pending_ai_confirm.is_some());

        // "Cancelar" (bottom-left button) answers no and closes the window.
        let cancel = egui::pos2(rect.left() + 34.0, rect.bottom() - 18.0);
        run_frame(&mut app, vec![
            egui::Event::PointerMoved(cancel),
            egui::Event::PointerButton { pos: cancel, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
        ]);
        run_frame(&mut app, vec![egui::Event::PointerButton { pos: cancel, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        assert_eq!(answer.try_recv(), Ok(vec![false]));
        assert!(app.pending_ai_confirm.is_none());

        // Stopping the run closes the window without a yes.
        let (abort, answer) = start(&mut app);
        abort.store(true, Ordering::SeqCst);
        run_frame(&mut app, vec![]);
        assert!(app.pending_ai_confirm.is_none());
        assert!(answer.try_recv().is_err_and(|e| e == std::sync::mpsc::TryRecvError::Disconnected));
    }

    #[test]
    fn ai_label_distinguishes_probing_login_and_ready_states() {
        let mut app = test_app();
        app.settings.provider = "cli_gemini".into();
        app.settings.current_mut().model = "gemini-4-neon-high".into();

        // No probe running, no status -> fallback
        assert_eq!(app.ai_label(), "Conectar minha IA");

        // Probe in flight before status arrives -> Verificando…
        let (_tx, rx) = channel();
        app.cli_probe_rx = Some(rx);
        assert!(app.ai_probing_current());
        assert_eq!(app.ai_label(), "Gemini · Verificando…");

        // Probe reports installed but not signed in -> Conectar Gemini
        app.cli_statuses.push(crate::cli::CliStatus {
            id: "cli_gemini".into(),
            installed: true,
            version: "1.6.5".into(),
            logged_in: false,
            account: String::new(),
        });
        assert!(!app.ai_probing_current());
        assert!(app.ai_needs_login());
        assert_eq!(app.ai_label(), "Conectar Gemini");

        // Signed in -> provider + model
        app.cli_statuses[0].logged_in = true;
        assert!(app.ai_ready_live());
        assert!(app.ai_label().starts_with("Gemini · "));
    }

    #[test]
    fn home_fits_long_model_names_and_keeps_shortcut_targets() {
        let mut app = test_app();
        app.settings.provider = "cli_chatgpt".into();
        app.settings.current_mut().model = "test-with-a-very-long-model-name".repeat(4);
        app.settings.loader = "neoforge".into();
        app.settings.mc_version = "1.21.1".into();
        app.mode = "custom_pack".into();
        app.popular = fallback_popular();
        let ctx = egui::Context::default();
        install_fonts(&ctx);

        for (width, height, dark) in [(616.0, 520.0, true), (695.0, 662.0, false), (1100.0, 900.0, true)] {
            app.settings.dark = dark;
            let mut render = |events| {
                let mut prompt = None;
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(width, height))),
                    events, ..Default::default()
                };
                let output = ctx.run(raw, |ctx| {
                    app.apply_style(ctx);
                    egui::CentralPanel::default().frame(egui::Frame::new()).show(ctx, |ui| {
                        prompt = app.home(ui, width, height);
                        assert!(ui.min_rect().right() <= width + 1.0, "layout exceeded {width} points");
                    });
                });
                (output, prompt)
            };
            let (output, _) = render(vec![]);
            let label_center = |label: &str| output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() / 2.0),
                _ => None,
            }).unwrap_or_else(|| panic!("missing label: {label}"));
            assert!(label_center("Entity Culling").x < width);
            for (label, target) in [("Mudar versão", PORT_CHIP), ("Enviar mundo", SHARE_CHIP)] {
                let pos = label_center(label);
                assert!(pos.y < height);
                let click = |pressed| egui::Event::PointerButton {
                    pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
                };
                render(vec![egui::Event::PointerMoved(pos), click(true)]);
                let (_, prompt) = render(vec![click(false)]);
                assert_eq!(prompt.as_deref(), Some(target));
            }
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
                            .show(ctx, |ui| app.composer(ui, &p, false));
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

    #[test]
    fn modpack_card_renders_photos_and_contents_and_parses_md_images() {
        assert_eq!(
            parse_standalone_md_image("![Ilha](https://cdn.modrinth.com/data/x/images/a.png)"),
            Some(("Ilha".into(), "https://cdn.modrinth.com/data/x/images/a.png".into()))
        );
        assert_eq!(parse_standalone_md_image("![local](http://insecure.local/a.png)"), None);

        let ctx = egui::Context::default();
        let mut app = test_app();
        let (w, h, px) = sample_preview_image(0);
        let tex = ctx.load_texture("t0", egui::ColorImage::from_rgba_unmultiplied([w, h], &px), egui::TextureOptions::LINEAR);
        app.chat_images.insert("sample://sky1".into(), ChatImageState::Ready { tex, size: [w, h] });
        app.chats[0].items = vec![Item::ModpackCard(storage::ModpackPreview {
            id: "modrinth:test".into(),
            title: "Isabel's Aeroscapes".into(),
            slug: "aeroscapes".into(),
            source: "Modrinth".into(),
            mc_version: "1.21.1".into(),
            loader: "NeoForge".into(),
            mods_count: 2,
            photos: vec![storage::ModpackPhoto {
                url: "sample://sky1".into(),
                raw_url: "sample://sky1".into(),
                title: "Vista".into(),
                description: "Nuvens".into(),
            }],
            contents: vec![
                storage::ModpackContentEntry { name: "Create: Aeronautics".into(), summary: "Dirigíveis".into(), kind: "mod".into() },
                storage::ModpackContentEntry { name: "Terralith".into(), summary: "Biomas".into(), kind: "mod".into() },
            ],
            ..Default::default()
        })];
        app.expanded_pack_cards.insert("0:modrinth:test".into());
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1100.0, 760.0)));
        let _ = ctx.run(raw, |ctx| {
            app.apply_style(ctx);
            let p = app.pal();
            egui::CentralPanel::default().show(ctx, |ui| app.chat_view(ui));
            app.draw_lightbox(ctx, &p);
        });
    }

    #[test]
    fn image_attachment_encoding_and_user_media_render() {
        assert_eq!(storage::base64_encode(b"Packpilot"), "UGFja3BpbG90");
        assert!(storage::is_image_extension("erro.PNG"));
        assert!(storage::is_image_extension("print.webp"));
        assert!(!storage::is_image_extension("latest.log"));

        let tmp = std::env::temp_dir().join(format!("pp-img-test-{}.png", std::process::id()));
        let (w, h, px) = sample_preview_image(0);
        image::save_buffer(&tmp, &px, w as u32, h as u32, image::ColorType::Rgba8).unwrap();
        let (mime, b64) = storage::encode_image_for_ai(&tmp).unwrap();
        assert_eq!(mime, "image/png");
        assert!(b64.len() > 100);

        let ctx = egui::Context::default();
        let mut app = test_app();
        app.chats[0].items = vec![Item::UserMedia {
            text: "Olha esse erro no Minecraft".into(),
            images: vec![storage::ImageAttachment {
                name: "erro.png".into(),
                path: tmp.to_string_lossy().to_string(),
                media_type: "image/png".into(),
            }],
        }];
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1000.0, 700.0)));
        let _ = ctx.run(raw, |ctx| {
            app.apply_style(ctx);
            egui::CentralPanel::default().show(ctx, |ui| app.chat_view(ui));
        });
        let _ = std::fs::remove_file(&tmp);

        // Verify native RGBA clipboard PNG saver works and produces valid PNG bytes
        let saved = save_rgba_clipboard_png(w, h, &px).expect("save_rgba_clipboard_png should succeed");
        let saved_path = PathBuf::from(&saved.path);
        assert!(saved_path.is_file());
        let (m2, b2) = storage::encode_image_for_ai(&saved_path).unwrap();
        assert_eq!(m2, "image/png");
        assert!(b2.len() > 100);
        let _ = std::fs::remove_file(&saved_path);

        // Verify Ctrl+V key-release (when egui-winit swallows pressed=true on non-text clipboard) triggers paste
        let mut app2 = test_app();
        let mut raw2 = egui::RawInput::default();
        raw2.focused = true;
        raw2.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1000.0, 700.0)));
        raw2.events.push(egui::Event::Key {
            key: egui::Key::V,
            physical_key: Some(egui::Key::V),
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        });
        let _ = ctx.run(raw2, |ctx| {
            app2.apply_style(ctx);
            egui::CentralPanel::default().show(ctx, |ui| app2.chat_view(ui));
        });
        assert!(app2.paste_img_rx.is_some(), "Ctrl+V release without text paste must trigger clipboard image grab");
    }

    #[test]
    fn separate_drafts_survive_switches_paste_and_missing_provider() {
        let mut app = test_app();
        app.settings = Settings::default();
        app.main_draft();
        app.input = "home".into();
        let origin = app.draft_key.clone();
        let (tx, rx) = channel();
        app.paste_img_rx = Some(rx);
        let pk = pack_chat::PackInfo { game_dir: "C:/pack".into(), ..Default::default() };
        app.pack_draft(&pk);
        assert!(app.input.is_empty());
        app.input = "draft".into();
        tx.send((origin, true, vec![storage::ImageAttachment {
            name: "test.png".into(), path: "missing.png".into(), media_type: "image/png".into(),
        }])).unwrap();
        app.poll(&egui::Context::default());
        assert!(app.attachments.is_empty());
        app.send_pack_message(app.input.clone(), &pk, true);
        assert_eq!(app.input, "draft");
        app.main_draft();
        assert_eq!(app.input, "home");
        assert_eq!(app.attachments.len(), 1);
        app.send_with(app.input.clone(), None, true);
        assert_eq!(app.input, "home");
        assert_eq!(app.attachments.len(), 1);
        app.pack_draft(&pk);
        assert_eq!(app.input, "draft");
        assert!(app.attachments.is_empty());
    }

    #[test]
    fn pack_chat_binds_to_modpack_renders_and_preserves_home_chat() {
        let ctx = egui::Context::default();
        let mut app = test_app();
        let pk = pack_chat::PackInfo {
            name: "Prominence™ II: Hasturian Era".into(),
            game_dir: r"C:\Games\Prism\instances\Prominence\.minecraft".into(),
            mods_dir: r"C:\Games\Prism\instances\Prominence\.minecraft\mods".into(),
            mc: Some("1.20.1".into()),
            loader: Some("fabric".into()),
            mods: 465,
        };

        // Existing conversation for this pack is matched regardless of path slashes/casing.
        let mut pc = Chat::new();
        pc.pack_dir = Some(pack_chat::norm("c:/games/prism/instances/prominence/.minecraft/"));
        pc.title = "Prominence™ II: explicar".into();
        pc.items.push(Item::User("O que tem nesse pack?".into()));
        pc.items.push(Item::Assistant("É um modpack RPG de Fabric 1.20.1.".into()));
        app.chats.insert(0, pc);
        app.current = 1; // home empty chat

        assert_eq!(app.pack_chat_index(&pk.game_dir), Some(0));

        // go_home must never pick an empty pack-bound chat.
        let mut empty_pack = Chat::new();
        empty_pack.pack_dir = Some(pack_chat::norm(r"C:\Games\Other"));
        app.chats.insert(0, empty_pack);
        app.current = 1; // non-empty pack chat
        app.go_home();
        assert!(app.chats[app.current].items.is_empty());
        assert!(app.chats[app.current].pack_dir.is_none());

        // Render active pack chat panel and verify typing into its composer works.
        let input_id = egui::Id::new("pack_chat_input");
        let mut te_rect = egui::Rect::NOTHING;
        let run_frame = |app: &mut App, events: Vec<egui::Event>, te_rect: &mut egui::Rect| {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1400.0, 900.0)));
            raw.events = events;
            let _ = ctx.run(raw, |ctx| {
                app.apply_style(ctx);
                let p = app.pal();
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::SidePanel::right("pack_chat")
                        .default_width(390.0)
                        .show_inside(ui, |ui| app.pack_chat_panel(ui, &p, &pk));
                });
                if let Some(r) = ctx.read_response(input_id) {
                    *te_rect = r.rect;
                }
            });
        };
        run_frame(&mut app, vec![], &mut te_rect);
        run_frame(&mut app, vec![], &mut te_rect);
        assert!(te_rect.width() > 150.0 && te_rect.height() >= 30.0);

        let click_pos = te_rect.center();
        run_frame(&mut app, vec![
            egui::Event::PointerMoved(click_pos),
            egui::Event::PointerButton { pos: click_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
        ], &mut te_rect);
        run_frame(&mut app, vec![
            egui::Event::PointerButton { pos: click_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ], &mut te_rect);
        assert!(ctx.memory(|m| m.has_focus(input_id)), "pack chat input should gain focus on click");

        run_frame(&mut app, vec![egui::Event::Text("adicione um minimapa".into())], &mut te_rect);
        assert_eq!(app.input, "adicione um minimapa");

        // Fresh empty state renders cleanly too.
        app.shell.pack.fresh = true;
        run_frame(&mut app, vec![], &mut te_rect);
    }
}

#[cfg(test)]
mod format_tests {
    use super::*;

    #[test]
    fn format_downloads_brazilian() {
        assert_eq!(format_downloads(301_100_000), "301,1 mi");
        assert_eq!(format_downloads(1_260_000_000), "1,3 bi");
        assert_eq!(format_downloads(45_300), "45,3 mil");
        assert_eq!(format_downloads(12_000), "12 mil");
        assert_eq!(format_downloads(999), "999");
        assert_eq!(format_downloads(999_950), "1 mi");
        assert_eq!(format_downloads(1_000), "1 mil");
        assert_eq!(format_downloads(0), "—");
    }
}

#[derive(Clone)]
struct RestorePreview(std::sync::Arc<std::sync::OnceLock<Result<crate::backup::SnapshotDiff, String>>>);

impl RestorePreview {
    fn start(root: &std::path::Path, id: &str) -> Self {
        let preview = Self(Default::default());
        let result = preview.0.clone();
        let root = root.to_owned();
        let id = id.to_owned();
        std::thread::spawn(move || {
            let _ = result.set(crate::backup::diff_snapshot(&root, &id));
        });
        preview
    }

    fn show(&self, ui: &mut egui::Ui) -> bool {
        let Some(result) = self.0.get() else {
            ui.label("Comparando os mods com o backup…");
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            return false;
        };
        match result {
            Err(e) => {
                ui.label(format!("Não foi possível comparar os mods. {e}"));
                false
            }
            Ok(diff) => {
                ui.strong(diff.summary());
                egui::ScrollArea::vertical().id_salt("snapshot_mod_changes").max_height(190.0).show(ui, |ui| {
                    ui.set_max_width(440.0);
                    for (title, names) in [("Restaurar", &diff.added), ("Remover", &diff.removed), ("Alterar", &diff.changed)] {
                        if !names.is_empty() {
                            ui.strong(title);
                            for name in names { ui.label(name); }
                        }
                    }
                });
                true
            }
        }
    }
}
