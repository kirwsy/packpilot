//! The window, laid out like the original Modbot: a top bar (settings, Chat |
//! Instalados, the mark, Histórico and Nova conversa), the version/loader/mode
//! row, the home screen with idea chips and popular mods, and the message box.
//! Settings is where the person picks their own AI.

mod extras;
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

struct InstalledCache {
    mods: Vec<FileEntry>,
    shaders: Vec<FileEntry>,
    packs: Vec<FileEntry>,
    snaps_count: usize,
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
    ext: &'static str,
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
    installed_filter: String,
    mod_visuals: std::collections::HashMap<String, ModVisualItem>,
    mod_visuals_dir: String,
    mod_visuals_rx: Vec<(String, Receiver<Vec<crate::mod_icons::ModVisualMeta>>)>,
    installed_notice: Option<(bool, String)>,
    installed_scroll_top: bool,
    pending_remove: Option<Pending>,
    health_rx: Option<Receiver<crate::health::HealthReport>>,
    health_report: Option<(String, crate::health::HealthReport)>,
    /// "Completar sozinho": missing libraries being installed in the background, and its result line.
    libfix_rx: Option<Receiver<Result<serde_json::Value, String>>>,
    libfix_msg: Option<(String, bool)>,
    // 1-click Modrinth updater + snapshot backups (Installed page)
    update_check_rx: Option<Receiver<Result<crate::updater::UpdatePlan, String>>>,
    update_plan: Option<(String, crate::updater::UpdatePlan)>,
    update_apply_rx: Option<Receiver<Result<crate::updater::UpdateApplyResult, String>>>,
    show_backups: bool,
    backup_busy_rx: Option<Receiver<Result<String, String>>>,
    pending_restore: Option<(String, String, String)>,
    ram_shader_tier: minecraft::ShaderRamTier,
    ram_selected_gb: u64,
    ram_cached: Option<(String, minecraft::ShaderRamTier, minecraft::RamPlan)>,
    installed_launchers: Option<Vec<minecraft::DetectedLauncher>>,
    launch_rx: Option<Receiver<Result<serde_json::Value, String>>>,
    launch_progress_rx: Option<Receiver<String>>,
    launch_status: Option<String>,
    pending_delete_pack: Option<minecraft::DeleteModpackSurvey>,
    delete_pack_rx: Option<Receiver<Result<serde_json::Value, String>>>,
    import_pack_rx: Option<Receiver<Result<serde_json::Value, String>>>,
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
    // Safety check, mod map, CurseForge and the "nova versão" notice
    ex: extras::Extras,
    // Chat modpack photo gallery & lightbox
    chat_images: std::collections::HashMap<String, ChatImageState>,
    chat_image_tx: std::sync::mpsc::Sender<(String, Option<(usize, usize, Vec<u8>)>)>,
    chat_image_rx: Receiver<(String, Option<(usize, usize, Vec<u8>)>)>,
    paste_img_rx: Option<Receiver<(bool, Vec<storage::ImageAttachment>)>>,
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
            saved_settings: settings.clone(),
            settings,
            chats,
            current: 0,
            view: match env_view.as_deref() {
                Some("settings") => View::Settings,
                Some("installed") | Some("modmap") | Some("curseforge") | Some("security") | Some("installed-quests") => View::Installed,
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
            installed_filter: String::new(),
            mod_visuals: std::collections::HashMap::new(),
            mod_visuals_dir: String::new(),
            mod_visuals_rx: vec![],
            installed_notice: None,
            installed_scroll_top: false,
            pending_remove: None,
            health_rx: None,
            health_report: None,
            libfix_rx: None,
            libfix_msg: None,
            update_check_rx: None,
            update_plan: None,
            update_apply_rx: None,
            show_backups: false,
            backup_busy_rx: None,
            pending_restore: None,
            ram_shader_tier: minecraft::ShaderRamTier::Auto,
            ram_selected_gb: 0,
            ram_cached: None,
            installed_launchers: None,
            launch_rx: None,
            launch_progress_rx: None,
            launch_status: None,
            pending_delete_pack: None,
            delete_pack_rx: None,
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
            if let Ok((explicit, imgs)) = rx.try_recv() {
                if !imgs.is_empty() {
                    self.paste_notice = None;
                    for img in imgs {
                        let key = format!("file://{}", img.path);
                        self.ensure_chat_image(&key);
                        self.attachments.push(ChatAttachment {
                            name: img.name.clone(),
                            path: img.path.clone(),
                            is_mrpack: false,
                            content: None,
                            image: Some(img),
                        });
                    }
                    ctx.request_repaint();
                } else if explicit {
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
                    Event::Text(t) => chat.items.push(Item::Assistant(t)),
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
        if storage::is_image_extension(&name) {
            if let Ok(img) = storage::persist_image_attachment(path) {
                let key = format!("file://{}", img.path);
                self.ensure_chat_image(&key);
                self.attachments.push(ChatAttachment {
                    name: img.name.clone(),
                    path: img.path.clone(),
                    is_mrpack: false,
                    content: None,
                    image: Some(img),
                });
            }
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
        self.attachments.push(ChatAttachment { name, path: path_str, is_mrpack, content, image: None });
    }

    fn try_paste_clipboard_image(&mut self, ctx: &egui::Context, explicit: bool) {
        if self.paste_img_rx.is_some() {
            return;
        }
        self.paste_notice = None;
        let (tx, rx) = channel();
        self.paste_img_rx = Some(rx);
        let repaint_ctx = ctx.clone();
        ctx.request_repaint();
        std::thread::spawn(move || {
            let imgs = grab_clipboard_images();
            let _ = tx.send((explicit, imgs));
            repaint_ctx.request_repaint();
        });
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
        let img_atts: Vec<storage::ImageAttachment> = attached.iter().filter_map(|a| a.image.clone()).collect();
        let non_img: Vec<&ChatAttachment> = attached.iter().filter(|a| a.image.is_none()).collect();
        if text.is_empty() {
            if !img_atts.is_empty() {
                text = "Analise esta imagem/print de erro e me diga o que aconteceu e como resolver.".into();
            } else if non_img.iter().any(|a| a.is_mrpack) {
                text = "Analise este modpack (.mrpack) anexado e me diga se quer importar.".into();
            } else {
                text = "Analise o arquivo anexado e me diga o que aconteceu ou como resolver.".into();
            }
        }
        let mut visible_msg = text.clone();
        let mut model_msg = text.clone();
        if !non_img.is_empty() {
            let names: Vec<&str> = non_img.iter().map(|a| a.name.as_str()).collect();
            visible_msg.push_str(&format!("\n\nAnexos: {}", names.join(", ")));
            for a in &non_img {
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
        if img_atts.is_empty() {
            chat.items.push(Item::User(visible_msg));
        } else {
            chat.items.push(Item::UserMedia { text: visible_msg, images: img_atts.clone() });
        }
        let (tx, rx) = channel();
        let abort = Arc::new(AtomicBool::new(false));
        let input = RunInput {
            cfg,
            history: chat.history.clone(),
            user_message: model_msg,
            images: img_atts,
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
        // Space the left (gear + tabs) and right (history + new chat) groups leave for the logo.
        let mut left_edge = full.min.x;
        let mut right_edge = full.max.x;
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
                                if v == View::Installed {
                                    self.installed_scroll_top = true;
                                }
                                if v == View::Quests {
                                    self.quests.scanned.clear();
                                }
                            }
                            self.view = v;
                        }
                    }
                });
            });
            left_edge = ui.min_rect().max.x;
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
                let cf_on = !self.settings.curseforge_key().is_empty();
                let cfb = egui::Button::new(
                    RichText::new(if cf_on { "● CurseForge" } else { "○ CurseForge" })
                        .size(13.0)
                        .color(if cf_on { p.accent } else { hex(0xd99a2b) }),
                )
                .fill(if self.ex.cf_popup { p.subtle } else { Color32::TRANSPARENT })
                .stroke(Stroke::NONE)
                .corner_radius(8)
                .min_size(Vec2::new(0.0, 30.0));
                if ui
                    .add(cfb)
                    .on_hover_text(if cf_on { "CurseForge conectado: a IA instala mods e modpacks de lá." } else { "Conecte sua chave grátis do CurseForge para a IA instalar mods e modpacks completos de lá." })
                    .clicked()
                {
                    self.ex.cf_popup = !self.ex.cf_popup;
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
                right_edge = r.rect.min.x;
            });
        });
        // Centred logo when it fits between the two groups; otherwise centred in the gap, or
        // hidden when the window is too narrow (it used to sit under the tabs).
        let bw = brand_width(ui);
        let pad = 12.0;
        let gap = (left_edge + pad, right_edge - pad);
        if gap.1 - gap.0 >= bw {
            let half = bw / 2.0;
            let cx = full.center().x.clamp(gap.0 + half, gap.1 - half);
            draw_brand(ui, egui::pos2(cx, full.center().y), &p, self.brand_tex.as_ref());
        }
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
        hrow(ui, |ui| {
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
        egui::ScrollArea::vertical().id_salt("chat_scroll").auto_shrink([false, false]).stick_to_bottom(!empty).show(ui, |ui| {
            let width = ui.available_width().min(if empty { 920.0 } else { 1100.0 });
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
                    for (idx, item) in items.iter().enumerate() {
                        if let Some(prompt) = self.draw_item(ui, idx, item, &p, width) {
                            picked = Some(prompt);
                        }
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
        // Short windows (the default size) get tighter spacing so the popular cards fit whole.
        let compact = viewport_h < 700.0;
        let sp = |full: f32, tight: f32| if compact { tight } else { full };
        ui.data_mut(|d| d.insert_temp(egui::Id::new("composer_compact"), compact));
        ui.add_space(((viewport_h - 600.0) * 0.5).clamp(sp(10.0, 14.0), 110.0));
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
            let f = |c: Color32| TextFormat { font_id: FontId::proportional(sp(32.0, 28.0)), color: c, ..Default::default() };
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
        ui.add_space(sp(20.0, 14.0));
        self.composer(ui, &p);
        ui.data_mut(|d| d.insert_temp(egui::Id::new("composer_compact"), false));
        ui.add_space(sp(16.0, 12.0));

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
                        .min_size(Vec2::new(w, sp(34.0, 30.0)));
                    if ui.add(button).clicked() {
                        picked = Some((*s).to_string());
                    }
                }
            });
            ui.add_space(2.0);
        }

        ui.add_space(sp(18.0, 12.0));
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
                    if popular_card(ui, m, tex, Vec2::new(cw, sp(158.0, 150.0)), &p) {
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
        let empty = self.chats[self.current].items.is_empty();
        let width = ui.available_width().min(if empty { 780.0 } else { 1100.0 });
        let mut send_now = false;
        let mut stop_now = false;
        let mut toggle_switcher = false;
        let mut pill_rect = egui::Rect::NOTHING;
        let compact = ui.data(|d| d.get_temp::<bool>(egui::Id::new("composer_compact")).unwrap_or(false));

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
                        // Ctrl+V clipboard screenshot paste (Win+Shift+S / PrintScreen / Copy image / Explorer Ctrl+C).
                        // Note: egui-winit swallows Key::V pressed=true on Ctrl+V when the clipboard has no text,
                        // so we detect BOTH the Win32 Ctrl+V rising edge AND egui's Key::V press/release events.
                        let (win_focused, has_text_paste, egui_paste_key) = ui.input(|i| {
                            let focused_win = i.focused;
                            let text_pasted = i.events.iter().any(|e| matches!(e, egui::Event::Paste(s) if !s.is_empty()));
                            let key_v = i.events.iter().any(|e| {
                                matches!(e, egui::Event::Key { key: egui::Key::V, modifiers, .. } if modifiers.command)
                            });
                            (focused_win, text_pasted, key_v)
                        });
                        let win_ctrl_v_now = if win_focused { is_windows_ctrl_v_down() } else { false };
                        let win_ctrl_v_edge = win_ctrl_v_now && !self.prev_ctrl_v;
                        self.prev_ctrl_v = win_ctrl_v_now;
                        if has_text_paste {
                            self.last_paste_instant = Some(std::time::Instant::now());
                        } else if win_focused && (win_ctrl_v_edge || egui_paste_key) {
                            let debounce_ok = self
                                .last_paste_instant
                                .map(|t| t.elapsed().as_millis() > 280)
                                .unwrap_or(true);
                            if debounce_ok {
                                self.last_paste_instant = Some(std::time::Instant::now());
                                self.try_paste_clipboard_image(ui.ctx(), false);
                            }
                        }
                        if let Some(notice) = self.paste_notice.clone() {
                            ui.label(RichText::new(notice).size(11.5).color(p.muted));
                            ui.add_space(4.0);
                        }
                        if !self.attachments.is_empty() {
                            let mut remove_att: Option<usize> = None;
                            let att_snapshot: Vec<ChatAttachment> = self.attachments.clone();
                            let mut img_texs: Vec<Option<(egui::TextureId, [usize; 2])>> = Vec::with_capacity(att_snapshot.len());
                            for att in &att_snapshot {
                                if let Some(img) = &att.image {
                                    img_texs.push(self.ensure_chat_image(&format!("file://{}", img.path)));
                                } else {
                                    img_texs.push(None);
                                }
                            }
                            ui.horizontal_wrapped(|ui| {
                                for (i, att) in att_snapshot.iter().enumerate() {
                                    if att.image.is_some() {
                                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(64.0, 54.0), egui::Sense::hover());
                                        ui.painter().rect_filled(rect, CornerRadius::same(8), p.subtle);
                                        if let Some((tid, sz)) = img_texs.get(i).and_then(|x| *x) {
                                            draw_cover_image(ui, rect.shrink(1.0), tid, sz, CornerRadius::same(7));
                                        }
                                        ui.painter().rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0_f32, p.border), egui::StrokeKind::Inside);
                                        let x_rect = egui::Rect::from_min_size(egui::pos2(rect.max.x - 18.0, rect.min.y + 2.0), Vec2::splat(16.0));
                                        ui.painter().circle_filled(x_rect.center(), 8.0, Color32::from_black_alpha(180));
                                        if ui
                                            .put(x_rect, egui::Button::new(RichText::new("×").size(11.0).color(Color32::WHITE)).frame(false))
                                            .on_hover_text("Remover imagem")
                                            .clicked()
                                        {
                                            remove_att = Some(i);
                                        }
                                        resp.on_hover_text(&att.name);
                                    } else {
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
                                .hint_text(RichText::new("Diga quais mods você quer... (ou cole um print de erro com Ctrl+V)").color(p.muted))
                                .desired_rows(if compact { 1 } else { 2 })
                                .min_size(Vec2::new(0.0, if compact { 40.0 } else { 58.0 }))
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
                                    .on_hover_text("Anexar print de erro (imagem), log, config ou .mrpack — ou cole um print com Ctrl+V / arraste para a janela")
                                    .clicked()
                                {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .set_title("Anexar imagem ou arquivo ao chat")
                                        .add_filter(
                                            "Imagens, logs, configs e modpacks",
                                            &["png", "jpg", "jpeg", "webp", "txt", "log", "mrpack", "toml", "json", "cfg", "properties", "snbt"],
                                        )
                                        .add_filter("Imagens (prints de erro)", &["png", "jpg", "jpeg", "webp"])
                                        .pick_file()
                                    {
                                        self.paste_notice = None;
                                        self.attach_path(&path);
                                    }
                                }
                                ui.add_space(2.0);
                            }
                            // Direct 1-click button to paste a screenshot / image from clipboard (also works via Ctrl+V)
                            let paste_btn = egui::Button::new(RichText::new("Colar print").size(11.5).color(p.secondary))
                                .fill(p.subtle)
                                .stroke(Stroke::new(1.0_f32, p.border_soft))
                                .corner_radius(7)
                                .min_size(Vec2::new(0.0, 24.0));
                            if ui
                                .add_enabled(self.paste_img_rx.is_none(), paste_btn)
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text("Colar imagem ou print de erro da área de transferência (atalho: Ctrl+V)")
                                .clicked()
                            {
                                self.try_paste_clipboard_image(ui.ctx(), true);
                            }
                            ui.add_space(2.0);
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
        if self.installed.is_none() {
            let mods = minecraft::list_files(&mods_dir, ".jar").1;
            let shaders = minecraft::list_files(&sh_dir, ".zip").1;
            let packs = minecraft::list_files(&rp_dir, ".zip").1;
            let snaps_count = crate::backup::list_snapshots(std::path::Path::new(&cur_game_dir)).len();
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
            self.installed = Some(InstalledCache {
                mods,
                shaders,
                packs,
                snaps_count,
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
        if let Some(rx) = &self.libfix_rx {
            if let Ok(res) = rx.try_recv() {
                self.libfix_rx = None;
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
                self.health_rx = Some(rx);
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            }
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
        if let Some(prx) = &self.launch_progress_rx {
            while let Ok(msg) = prx.try_recv() {
                self.launch_status = Some(msg);
            }
        }
        if let Some(rx) = &self.launch_rx {
            if let Ok(res) = rx.try_recv() {
                match res {
                    Ok(v) => {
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
            if let Ok(res) = rx.try_recv() {
                match res {
                    Ok(v) => {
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
                        let env = minecraft::resolve_env(&self.prefs());
                        let fresh = minecraft::detect_profiles(&env);
                        if !new_gd.is_empty() {
                            let target = new_gd.trim_end_matches(['/', '\\']).to_lowercase().replace('\\', "/");
                            if let Some(idx) = fresh.profiles.iter().position(|pr| {
                                pr.game_dir
                                    .as_deref()
                                    .map(|g| g.trim_end_matches(['/', '\\']).to_lowercase().replace('\\', "/") == target)
                                    .unwrap_or(false)
                            }) {
                                self.profile_idx = idx;
                            }
                        }
                        self.detection = Some(fresh);
                        self.installed = None;
                        self.ram_cached = None;
                        self.ex.profile_changed();
                    }
                    Err(e) => self.installed_notice = Some((false, e)),
                }
                self.import_pack_rx = None;
                self.import_pack_progress_rx = None;
                self.import_pack_status = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
            }
        }

        let mut ask_ai_health: Option<String> = None;
        let mut start_libfix = false;
        let mut ask_ai_inspect: Option<String> = None;
        let mut ask_ai_crash: Option<String> = None;
        let mut ask_ai_new_pack = false;
        let is_real_profile = self.profile_idx + 1 < options.len();
        let cur_is_isolated = self
            .detection
            .as_ref()
            .and_then(|d| d.profiles.get(self.profile_idx))
            .map(|pr| pr.isolated)
            .unwrap_or(is_real_profile);
        let mut installed_scroll = egui::ScrollArea::vertical()
            .id_salt("installed_scroll")
            .auto_shrink([false, false]);
        if self.installed_scroll_top {
            installed_scroll = installed_scroll.vertical_scroll_offset(0.0);
            self.installed_scroll_top = false;
        }
        installed_scroll.show(ui, |ui| {
            let width = if self.ex.show_quests || self.ex.show_map {
                ui.available_width()
            } else {
                ui.available_width().min(1360.0)
            };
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
                    if self.installed_launchers.is_none() {
                        self.installed_launchers = Some(minecraft::detect_installed_launchers());
                    }
                    let launchers_list = self.installed_launchers.clone().unwrap_or_default();
                    let selected_profile_label = options[self.profile_idx].0.clone();
                    hrow(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let short_profile_label = if selected_profile_label.chars().count() > 34 {
                            format!("{}…", selected_profile_label.chars().take(33).collect::<String>())
                        } else {
                            selected_profile_label.clone()
                        };
                        egui::ComboBox::from_id_salt("profile").width(230.0).selected_text(short_profile_label).show_ui(ui, |ui| {
                            for (i, o) in options.iter().enumerate() {
                                if ui.selectable_label(i == self.profile_idx, &o.0).clicked() {
                                    self.profile_idx = i;
                                    changed = true;
                                }
                            }
                        });
                        ui.label(RichText::new("Launcher:").size(12.5).color(p.muted));
                        if self.settings.play_launcher.trim().is_empty() {
                            self.settings.play_launcher = "auto".into();
                        }
                        let prev_play_launcher = self.settings.play_launcher.clone();
                        let cur_play_label = minecraft::launcher_display_name(&self.settings.play_launcher);
                        egui::ComboBox::from_id_salt("play_launcher_pick")
                            .width(132.0)
                            .selected_text(cur_play_label)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.settings.play_launcher, "auto".to_string(), "Auto (do pack)");
                                for l in &launchers_list {
                                    let lbl = if l.installed {
                                        l.label.to_string()
                                    } else {
                                        format!("{} (não instalado)", l.label)
                                    };
                                    ui.add_enabled_ui(l.installed, |ui| {
                                        ui.selectable_value(&mut self.settings.play_launcher, l.id.to_string(), lbl);
                                    });
                                }
                            });
                        if self.settings.play_launcher != prev_play_launcher {
                            let _ = storage::save_settings(&self.settings);
                            self.saved_settings = self.settings.clone();
                        }
                        let play_busy = self.launch_rx.is_some() || self.delete_pack_rx.is_some() || self.import_pack_rx.is_some();
                        let play_btn = egui::Button::new(RichText::new(if self.launch_rx.is_some() { "Preparando…" } else { "▶ Jogar" }).strong().size(13.5).color(Color32::WHITE))
                            .fill(p.accent)
                            .corner_radius(8);
                        if ui
                            .add_enabled(!cur_game_dir.is_empty() && !play_busy, play_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Preparar e executar este modpack no launcher escolhido (no Prism, cria a instância com mods, loader e RAM automaticamente)")
                            .clicked()
                        {
                            let env = minecraft::resolve_env(&self.prefs());
                            let gd = std::path::PathBuf::from(&cur_game_dir);
                            let chosen = self.settings.play_launcher.clone();
                            let lv_hint = self
                                .detection
                                .as_ref()
                                .and_then(|d| d.profiles.get(self.profile_idx))
                                .and_then(|pr| pr.loader_version.clone());
                            let hints = minecraft::LaunchHints {
                                name: Some(selected_profile_label.clone()),
                                mc_version: cur_mc.clone(),
                                loader: cur_loader.clone(),
                                loader_version: lv_hint,
                            };
                            let (tx, rx) = channel();
                            let (ptx, prx) = channel();
                            self.launch_rx = Some(rx);
                            self.launch_progress_rx = Some(prx);
                            self.launch_status = Some("Preparando o modpack no launcher escolhido…".into());
                            self.installed_notice = None;
                            std::thread::spawn(move || {
                                let progress = |s: String| {
                                    let _ = ptx.send(s);
                                };
                                let res = minecraft::launch_profile_with_hints(&env, &gd, &chosen, &hints, &progress);
                                let _ = tx.send(res);
                            });
                        }
                        #[cfg(any(windows, target_os = "macos"))]
                        if ui
                            .add_enabled(!play_busy, egui::Button::new("Importar pack…"))
                            .on_hover_text("Instalar e deixar pronto para jogar um modpack já baixado (.mrpack do Modrinth ou .zip do CurseForge)")
                            .clicked()
                        {
                            if let Some(file) = rfd::FileDialog::new()
                                .set_title("Escolha o modpack baixado (.mrpack ou .zip)")
                                .add_filter("Modpack (.mrpack, .zip)", &["mrpack", "zip"])
                                .pick_file()
                            {
                                let prefs = self.prefs();
                                let play_l = self.settings.play_launcher.clone();
                                let (tx, rx) = channel();
                                let (ptx, prx) = channel();
                                self.import_pack_rx = Some(rx);
                                self.import_pack_progress_rx = Some(prx);
                                self.import_pack_status = Some("Lendo o arquivo do modpack…".into());
                                self.installed_notice = None;
                                std::thread::spawn(move || {
                                    let progress = |s: String| {
                                        let _ = ptx.send(s);
                                    };
                                    let res = crate::modrinth::import_local_modpack_archive(&prefs, &play_l, &file, &progress);
                                    let _ = tx.send(res);
                                });
                            }
                        }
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
                            self.installed_launchers = None;
                            self.mod_visuals.clear();
                            self.mod_visuals_dir.clear();
                            self.mod_visuals_rx.clear();
                            changed = true;
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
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
                        let snaps_count = self.installed.as_ref().map(|c| c.snaps_count).unwrap_or(0);
                        let bak_label = if snaps_count > 0 { format!("Backups ({snaps_count})") } else { "Backups".into() };
                        let bak_btn = if self.show_backups {
                            egui::Button::new(RichText::new(bak_label).color(p.accent))
                        } else {
                            egui::Button::new(bak_label)
                        };
                        if ui.add(bak_btn).clicked() {
                            self.show_backups = !self.show_backups;
                        }
                        self.installed_extra_buttons(ui, &p, &mods_dir);
                        if !cur_game_dir.is_empty() && ui.add_enabled(self.running.is_none(), egui::Button::new("O que tem no pack?")).on_hover_text("Mostra fotos e um resumo explicado do que está instalado neste modpack").clicked() {
                            ask_ai_inspect = Some(cur_game_dir.clone());
                        }
                        if !cur_game_dir.is_empty() && ui.add_enabled(self.running.is_none(), egui::Button::new("Corrigir crash")).on_hover_text("Lê o último relatório de crash/log deste modpack e explica como corrigir").clicked() {
                            ask_ai_crash = Some(cur_game_dir.clone());
                        }
                        if is_real_profile && ui.add(egui::Button::new(RichText::new("Portar / Exportar").color(Color32::WHITE)).fill(p.accent)).clicked() {
                            self.port.preselect = Some(cur_game_dir.clone());
                            self.port.tab = PortTab::Port;
                            self.view = View::Port;
                        }
                        let del_busy = self.delete_pack_rx.is_some() || self.launch_rx.is_some() || self.import_pack_rx.is_some();
                        let del_btn = egui::Button::new(RichText::new("Excluir modpack").color(p.danger))
                            .fill(p.soft)
                            .stroke(Stroke::new(1.0_f32, p.danger.gamma_multiply(0.55)));
                        if ui
                            .add_enabled(is_real_profile && cur_is_isolated && !cur_game_dir.is_empty() && !del_busy, del_btn)
                            .on_hover_text("Remover este modpack do computador e do launcher para liberar espaço (mostra confirmação e avisa sobre mundos antes)")
                            .on_disabled_hover_text("Apenas modpacks isolados podem ser excluídos (a pasta compartilhada .minecraft é protegida).")
                            .clicked()
                        {
                            let env = minecraft::resolve_env(&self.prefs());
                            let survey = minecraft::survey_delete_modpack(&env, std::path::Path::new(&cur_game_dir));
                            if survey.can_delete {
                                self.pending_delete_pack = Some(survey);
                            } else {
                                self.installed_notice = Some((
                                    false,
                                    survey.block_reason.unwrap_or_else(|| "Não é possível excluir esta pasta.".into()),
                                ));
                            }
                        }
                    });
                    if changed {
                        self.installed = None;
                        self.health_report = None;
                        self.update_plan = None;
                        self.installed_notice = None;
                        self.ram_cached = None;
                        self.ram_selected_gb = 0;
                        self.installed_scroll_top = true;
                        self.ex.profile_changed();
                    }
                    if !cur_game_dir.is_empty() && !self.ex.show_quests && !self.ex.show_map {
                        let needs_refresh = self
                            .ram_cached
                            .as_ref()
                            .map(|(gd, tier, _)| gd != &cur_game_dir || *tier != self.ram_shader_tier)
                            .unwrap_or(true);
                        if needs_refresh {
                            let env = minecraft::resolve_env(&self.prefs());
                            let plan = minecraft::recommend_profile_ram(&env, std::path::Path::new(&cur_game_dir), None, self.ram_shader_tier, None);
                            self.ram_selected_gb = plan.recommended_gb;
                            self.ram_cached = Some((cur_game_dir.clone(), self.ram_shader_tier, plan));
                        }
                        if let Some((_, _, plan)) = self.ram_cached.clone() {
                            ui.add_space(8.0);
                            egui::Frame::new()
                                .fill(p.soft)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(12)
                                .inner_margin(egui::Margin::symmetric(14, 10))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    let mut apply_gb: Option<u64> = None;
                                    let mut tier_changed = false;
                                    hrow(ui, |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        ui.label(RichText::new("RAM do Minecraft").strong().size(13.5).color(p.text));
                                        let cur_txt = match plan.current_ram_gb() {
                                            Some(g) => format!("Atual: {g} GB"),
                                            None => "Atual: padrão".into(),
                                        };
                                        egui::Frame::new()
                                            .fill(p.subtle)
                                            .stroke(Stroke::new(1.0_f32, p.border_soft))
                                            .corner_radius(6)
                                            .inner_margin(egui::Margin::symmetric(8, 2))
                                            .show(ui, |ui| {
                                                ui.label(RichText::new(cur_txt).size(12.0).color(p.secondary));
                                            });
                                        egui::Frame::new()
                                            .fill(p.accent_bg)
                                            .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.45)))
                                            .corner_radius(6)
                                            .inner_margin(egui::Margin::symmetric(8, 2))
                                            .show(ui, |ui| {
                                                ui.label(RichText::new(format!("Recomendado: {} GB", plan.recommended_gb)).size(12.0).color(p.accent))
                                                    .on_hover_text(plan.reasons.join("\n"));
                                            });
                                        ui.label(RichText::new("Shaders:").size(12.0).color(p.muted));
                                        let tier_label = |t: minecraft::ShaderRamTier| match t {
                                            minecraft::ShaderRamTier::Auto => "Automático",
                                            minecraft::ShaderRamTier::None => "Sem shader",
                                            minecraft::ShaderRamTier::Standard => "Normal (+2 GB)",
                                            minecraft::ShaderRamTier::Heavy => "Pesado (+4 GB)",
                                        };
                                        let before_tier = self.ram_shader_tier;
                                        egui::ComboBox::from_id_salt("ram_shader_tier")
                                            .width(126.0)
                                            .selected_text(tier_label(self.ram_shader_tier))
                                            .show_ui(ui, |ui| {
                                                for t in [
                                                    minecraft::ShaderRamTier::Auto,
                                                    minecraft::ShaderRamTier::None,
                                                    minecraft::ShaderRamTier::Standard,
                                                    minecraft::ShaderRamTier::Heavy,
                                                ] {
                                                    ui.selectable_value(&mut self.ram_shader_tier, t, tier_label(t));
                                                }
                                            });
                                        if self.ram_shader_tier != before_tier {
                                            tier_changed = true;
                                        }
                                        ui.label(RichText::new("Alocar:").size(12.0).color(p.muted));
                                        let mut choices: Vec<u64> = vec![4, 6, 8, 10, 12, 14, 16];
                                        if plan.recommended_gb >= 2 && !choices.contains(&plan.recommended_gb) {
                                            choices.push(plan.recommended_gb);
                                            choices.sort_unstable();
                                        }
                                        if self.ram_selected_gb < 2 {
                                            self.ram_selected_gb = plan.recommended_gb;
                                        }
                                        egui::ComboBox::from_id_salt("ram_gb_pick")
                                            .width(72.0)
                                            .selected_text(format!("{} GB", self.ram_selected_gb))
                                            .show_ui(ui, |ui| {
                                                for g in &choices {
                                                    if plan.system_ram_gb == 0 || *g <= plan.system_ram_gb.saturating_sub(2).max(4) {
                                                        let lbl = if *g == plan.recommended_gb {
                                                            format!("{g} GB (rec.)")
                                                        } else {
                                                            format!("{g} GB")
                                                        };
                                                        ui.selectable_value(&mut self.ram_selected_gb, *g, lbl);
                                                    }
                                                }
                                            });
                                        let can_save = plan.launcher != "unknown";
                                        let already_set = plan.current_ram_gb() == Some(self.ram_selected_gb);
                                        let btn_lbl = if already_set {
                                            format!("✔ {} GB ativo", self.ram_selected_gb)
                                        } else {
                                            format!("Aplicar {} GB", self.ram_selected_gb)
                                        };
                                        let btn = egui::Button::new(RichText::new(btn_lbl).size(12.5).color(if can_save && !already_set { Color32::WHITE } else { p.secondary }))
                                            .fill(if can_save && !already_set { p.accent } else { p.subtle })
                                            .corner_radius(7);
                                        if ui
                                            .add_enabled(can_save && !already_set, btn)
                                            .on_disabled_hover_text(if !can_save {
                                                "Esta pasta não está ligada a um launcher reconhecido (Oficial, Prism, Modrinth ou CurseForge)."
                                            } else {
                                                "Este perfil já está configurado com essa quantidade de RAM."
                                            })
                                            .clicked()
                                        {
                                            apply_gb = Some(self.ram_selected_gb);
                                        }
                                    });
                                    ui.add_space(3.0);
                                    let mut summary = plan.reasons.join(" · ");
                                    if plan.system_ram_gb > 0 {
                                        summary.push_str(&format!(" · Seu PC: {} GB (máx. seguro: {} GB)", plan.system_ram_gb, plan.safe_max_gb));
                                    }
                                    ui.label(RichText::new(summary).size(11.5).color(p.muted));
                                    if tier_changed {
                                        self.ram_cached = None;
                                    }
                                    if let Some(gb) = apply_gb {
                                        let env = minecraft::resolve_env(&self.prefs());
                                        match minecraft::set_profile_ram(&env, std::path::Path::new(&cur_game_dir), gb) {
                                            Ok(res) => {
                                                let msg = match res["previousRamGb"].as_u64() {
                                                    Some(prev) if prev != gb => format!(
                                                        "Pronto! RAM alterada de {prev} GB para {gb} GB — na próxima vez que abrir o Minecraft já entra com {gb} GB. {}",
                                                        res["note"].as_str().unwrap_or("")
                                                    ),
                                                    _ => format!(
                                                        "Pronto! RAM definida em {gb} GB — na próxima vez que abrir o Minecraft já entra com {gb} GB. {}",
                                                        res["note"].as_str().unwrap_or("")
                                                    ),
                                                };
                                                self.installed_notice = Some((true, msg));
                                                self.ram_cached = None;
                                            }
                                            Err(e) => {
                                                self.installed_notice = Some((false, e));
                                            }
                                        }
                                    }
                                });
                        }
                    }
                    if let Some((ok, msg)) = &self.installed_notice {
                        ui.add_space(6.0);
                        ui.label(RichText::new(msg).size(13.0).color(if *ok { p.accent } else { p.danger }));
                    }
                    let extra_busy = self.installed_extra_busy();
                    if self.import_pack_rx.is_some() || self.delete_pack_rx.is_some() || self.launch_rx.is_some() || self.health_rx.is_some() || self.update_check_rx.is_some() || self.update_apply_rx.is_some() || self.backup_busy_rx.is_some() || extra_busy.is_some() {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().color(p.accent));
                            let busy_msg = if self.import_pack_rx.is_some() {
                                self.import_pack_status.as_deref().unwrap_or("Importando modpack baixado…")
                            } else if self.delete_pack_rx.is_some() {
                                "Excluindo modpack e limpando o perfil no launcher…"
                            } else if self.launch_rx.is_some() {
                                self.launch_status.as_deref().unwrap_or("Preparando o modpack no launcher…")
                            } else if let Some(m) = extra_busy {
                                m
                            } else if self.update_apply_rx.is_some() {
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
                                    self.installed = None;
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
                                if !rep.missing.is_empty() || self.libfix_rx.is_some() {
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        let busy = self.libfix_rx.is_some();
                                        let label = if busy { "Instalando o que falta…" } else { "🔧 Completar sozinho (sem chave)" };
                                        if ui
                                            .add_enabled(!busy, egui::Button::new(RichText::new(label).color(Color32::WHITE).strong()).fill(p.accent))
                                            .on_hover_text("Baixa as bibliotecas que faltam (mods da FTB direto do servidor da FTB, o resto do Modrinth). Não remove nada.")
                                            .clicked()
                                        {
                                            start_libfix = true;
                                        }
                                        if busy {
                                            ui.spinner();
                                        } else {
                                            ui.label(RichText::new(format!("{} biblioteca(s) faltando — o jogo fecha ao abrir sem elas.", rep.missing.len())).size(12.5).color(p.danger));
                                        }
                                    });
                                }
                                if let Some((msg, ok)) = &self.libfix_msg {
                                    ui.label(RichText::new(msg).size(13.0).color(if *ok { p.accent } else { hex(0xd99a2b) }));
                                }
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

                    self.installed_extra_panels(ui, &p, &mods_dir, &sh_dir, &rp_dir, cur_mc.clone(), cur_loader.clone());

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
                    let mut filter = std::mem::take(&mut self.installed_filter);
                    let q_filter = filter.trim().to_ascii_lowercase();
                    let cache = self.installed.as_ref();
                    let sections: [(&str, &Vec<FileEntry>, &String, &'static str, bool, bool); 3] = match cache {
                        Some(c) => [
                            ("Mods", &c.mods, &mods_dir, ".jar", true, true),
                            ("Shaders", &c.shaders, &sh_dir, ".zip", false, false),
                            ("Pacotes de textura", &c.packs, &rp_dir, ".zip", false, true),
                        ],
                        None => {
                            self.installed_filter = filter;
                            return;
                        }
                    };
                    let mut remove = None;
                    let mut toggle_mod: Option<(String, String)> = None;
                    for (title, files, dir, ext, allow_toggle, show_icons) in sections {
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
                                    if files.len() > 6 {
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if !filter.is_empty()
                                                && ui.add(egui::Button::new(RichText::new("×").size(14.0).color(p.muted)).frame(false)).clicked()
                                            {
                                                filter.clear();
                                            }
                                            ui.add(
                                                egui::TextEdit::singleline(&mut filter)
                                                    .hint_text("Filtrar mods…")
                                                    .desired_width(175.0),
                                            );
                                        });
                                    }
                                }
                            });
                            if files.is_empty() {
                                ui.label(RichText::new("Nada aqui ainda.").color(p.muted));
                            }
                            if show_icons && !files.is_empty() {
                                ui.add_space(6.0);
                                let filtered: Vec<&FileEntry> = if allow_toggle && !q_filter.is_empty() {
                                    files
                                        .iter()
                                        .filter(|f| {
                                            let vis_key = format!("{dir}\n{}", crate::mod_icons::canonical_filename(&f.name));
                                            let dn = self
                                                .mod_visuals
                                                .get(&vis_key)
                                                .and_then(|v| v.display_name.as_deref())
                                                .unwrap_or("");
                                            f.name.to_ascii_lowercase().contains(&q_filter)
                                                || dn.to_ascii_lowercase().contains(&q_filter)
                                        })
                                        .collect()
                                } else {
                                    files.iter().collect()
                                };
                                if filtered.is_empty() {
                                    ui.label(RichText::new("Nenhum mod encontrado com esse filtro.").color(p.muted));
                                }
                                const ROW_H: f32 = 46.0;
                                let row_w = ui.available_width();
                                let total = filtered.len();
                                for (row_idx, f) in filtered.into_iter().enumerate() {
                                    let disabled = allow_toggle && f.name.to_lowercase().ends_with(".disabled");
                                    let shown_name = if disabled {
                                        f.name[..f.name.len() - ".disabled".len()].to_string()
                                    } else {
                                        f.name.clone()
                                    };
                                    let (row_rect, _) = ui.allocate_exact_size(Vec2::new(row_w, ROW_H), egui::Sense::hover());
                                    if !ui.is_rect_visible(row_rect) {
                                        continue;
                                    }
                                    let painter = ui.painter();
                                    if ui.rect_contains_pointer(row_rect) {
                                        painter.rect_filled(
                                            row_rect.shrink2(Vec2::new(0.0, 1.0)),
                                            CornerRadius::same(8),
                                            p.subtle.gamma_multiply(0.55),
                                        );
                                    }
                                    if row_idx + 1 < total {
                                        painter.line_segment(
                                            [
                                                egui::pos2(row_rect.min.x + 4.0, row_rect.max.y),
                                                egui::pos2(row_rect.max.x - 4.0, row_rect.max.y),
                                            ],
                                            Stroke::new(1.0_f32, p.border_soft),
                                        );
                                    }

                                    // Right-aligned controls first so we know exact available width for mod name/file.
                                    let mut right_left_x = row_rect.max.x - 8.0;
                                    let right_rect = egui::Rect::from_min_max(
                                        egui::pos2((row_rect.min.x + 120.0).min(row_rect.max.x - 10.0), row_rect.min.y),
                                        egui::pos2(row_rect.max.x - 6.0, row_rect.max.y),
                                    );
                                    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if ui.add(egui::Button::new(RichText::new("Remover").size(12.5).color(p.danger)).frame(false)).clicked() {
                                                remove = Some(Pending { dir: dir.clone(), file: f.name.clone(), ext });
                                            }
                                            ui.add_space(6.0);
                                            // Fixed-width size column so the "Ativo" pills line up.
                                            let sz = ui.add_sized([58.0, 20.0], egui::Label::new(RichText::new(format_size(f.size)).size(12.0).color(p.muted)));
                                            right_left_x = sz.rect.min.x;
                                            if allow_toggle {
                                                ui.add_space(6.0);
                                                let pill_lbl = if disabled { "Desligado" } else { "Ativo" };
                                                let pill_fill = if disabled { p.subtle } else { p.accent_bg };
                                                let pill_fg = if disabled { p.muted } else { p.accent };
                                                let pill_stroke = if disabled { p.border } else { p.accent.gamma_multiply(0.55) };
                                                let btn = egui::Button::new(RichText::new(pill_lbl).size(11.5).color(pill_fg))
                                                    .fill(pill_fill)
                                                    .stroke(Stroke::new(1.0_f32, pill_stroke))
                                                    .corner_radius(CornerRadius::same(10))
                                                    .min_size(Vec2::new(66.0, 20.0));
                                                let pill_resp = ui
                                                    .add(btn)
                                                    .on_hover_text(if disabled { "Clique para ativar este mod" } else { "Clique para desativar sem apagar" });
                                                right_left_x = pill_resp.rect.min.x;
                                                if pill_resp.clicked() {
                                                    toggle_mod = Some((dir.clone(), f.name.clone()));
                                                }
                                                if let Some((txt, lvl, why)) = self.sec_badge(dir, &f.name) {
                                                    ui.add_space(6.0);
                                                    let col = match lvl {
                                                        crate::security::RiskLevel::Critical => p.danger,
                                                        crate::security::RiskLevel::Warning => hex(0xd99a2b),
                                                        crate::security::RiskLevel::Safe => p.accent,
                                                    };
                                                    let sb = ui.label(RichText::new(txt).size(11.5).color(col)).on_hover_text(why);
                                                    right_left_x = sb.rect.min.x;
                                                }
                                            }
                                        });
                                    });

                                    let vis_key = format!("{dir}\n{}", crate::mod_icons::canonical_filename(&f.name));
                                    let vis = self.mod_visuals.get(&vis_key);
                                    let title_text = vis
                                        .and_then(|v| v.display_name.as_deref())
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or(&shown_name);
                                    let version_text = vis.and_then(|v| v.version.as_deref());
                                    let tex = vis.and_then(|v| v.texture.as_ref());

                                    let icon_rect = egui::Rect::from_min_size(
                                        egui::pos2(row_rect.min.x + 6.0, row_rect.center().y - 16.0),
                                        Vec2::splat(32.0),
                                    );
                                    let painter = ui.painter();
                                    if let Some(t) = tex {
                                        painter.rect(icon_rect, CornerRadius::same(7), p.bg, Stroke::new(1.0_f32, p.border_soft), egui::StrokeKind::Inside);
                                        let tint = if disabled { Color32::from_white_alpha(125) } else { Color32::WHITE };
                                        painter.image(
                                            t.id(),
                                            icon_rect.shrink(1.0),
                                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                            tint,
                                        );
                                    } else {
                                        let accent_col = fallback_mod_color(title_text);
                                        let fill = if disabled { p.subtle } else { accent_col.gamma_multiply(0.22) };
                                        let stroke_col = if disabled { p.border_soft } else { accent_col.gamma_multiply(0.45) };
                                        let letter_col = if disabled { p.muted } else { accent_col };
                                        painter.rect(icon_rect, CornerRadius::same(7), fill, Stroke::new(1.0_f32, stroke_col), egui::StrokeKind::Inside);
                                        let initials: String = title_text
                                            .split(|c: char| !c.is_alphanumeric())
                                            .filter(|w| !w.is_empty())
                                            .take(2)
                                            .filter_map(|w| w.chars().next())
                                            .collect::<String>()
                                            .to_uppercase();
                                        let initials = if initials.is_empty() { "M".into() } else { initials };
                                        painter.text(icon_rect.center(), egui::Align2::CENTER_CENTER, initials, FontId::proportional(12.5), letter_col);
                                    }

                                    let text_x = row_rect.min.x + 48.0;
                                    let max_text_w = (right_left_x - text_x - 12.0).max(60.0);
                                    let name_col = if disabled { p.muted } else { p.text };
                                    let has_distinct_title = title_text != shown_name;
                                    if has_distinct_title {
                                        let g_title = clipped(ui, title_text, 13.5, name_col, max_text_w, 1, false);
                                        let sub = match version_text {
                                            Some(ver) if !shown_name.contains(ver) => format!("v{ver} · {shown_name}"),
                                            _ => shown_name.clone(),
                                        };
                                        let g_sub = clipped(ui, &sub, 11.5, p.muted, max_text_w, 1, false);
                                        let top_y = row_rect.center().y - (g_title.size().y + g_sub.size().y + 1.0) / 2.0;
                                        let painter = ui.painter();
                                        painter.galley(egui::pos2(text_x, top_y), g_title.clone(), name_col);
                                        painter.galley(egui::pos2(text_x + 0.3, top_y), g_title, name_col);
                                        painter.galley(egui::pos2(text_x, top_y + 17.0), g_sub, p.muted);
                                    } else {
                                        let g_title = clipped(ui, &shown_name, 13.5, name_col, max_text_w, 1, false);
                                        let y = row_rect.center().y - g_title.size().y / 2.0;
                                        ui.painter().galley(egui::pos2(text_x, y), g_title, name_col);
                                    }
                                }
                            } else {
                                for f in files.iter() {
                                    ui.horizontal(|ui| {
                                        ui.add(egui::Label::new(RichText::new(&f.name).color(p.text)).truncate());
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if ui.add(egui::Button::new(RichText::new("Remover").size(12.5).color(p.danger)).frame(false)).clicked() {
                                                remove = Some(Pending { dir: dir.clone(), file: f.name.clone(), ext });
                                            }
                                            ui.label(RichText::new(format_size(f.size)).size(12.0).color(p.muted));
                                        });
                                    });
                                }
                            }
                        });
                        ui.add_space(10.0);
                    }
                    self.installed_filter = filter;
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
            self.libfix_rx = Some(rx);
            self.libfix_msg = None;
        }
        if let Some(msg) = ask_ai_health {
            self.view = View::Chat;
            self.send(msg);
        } else if let Some(dir) = ask_ai_inspect {
            self.view = View::Chat;
            self.send(format!("Mostre fotos e me diga o que tem no meu modpack instalado em {dir}"));
        } else if let Some(dir) = ask_ai_crash {
            self.view = View::Chat;
            self.send(format!("Leia o último crash report e log do meu modpack em {dir}, me explique o motivo do erro e me ajude a corrigir."));
        } else if ask_ai_new_pack {
            self.view = View::Chat;
            self.input = "Quero montar um modpack novo para o meu Minecraft — me sugira algumas ideias legais!".into();
        }
    }

    fn delete_pack_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(survey) = self.pending_delete_pack.clone() else { return };
        let mut close = false;
        let mut confirm = false;
        let size_txt = if survey.size_mb() >= 1024.0 {
            format!("{:.2} GB", survey.size_mb() / 1024.0)
        } else {
            format!("{:.0} MB", survey.size_mb())
        };
        let launcher_lbl = minecraft::launcher_display_name(&survey.launcher);
        egui::Window::new("Excluir modpack?")
            .collapsible(false)
            .resizable(false)
            .max_width(460.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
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
            let env = minecraft::resolve_env(&self.prefs());
            let gd = std::path::PathBuf::from(survey.game_dir);
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(minecraft::delete_modpack(&env, &gd, true));
            });
            self.delete_pack_rx = Some(rx);
            self.pending_delete_pack = None;
            self.installed_notice = None;
        } else if close {
            self.pending_delete_pack = None;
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
        let mut open_full = false;
        card(ui, &p, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Missões do modpack").strong().size(15.5));
                if let Some(tree) = &self.quests.tree {
                    let total_q: usize = tree.chapters.iter().map(|c| c.quests.len()).sum();
                    if !tree.chapters.is_empty() {
                        let sys = tree.chapters.first().map(|c| c.system.as_str()).unwrap_or("Quests");
                        ui.label(RichText::new(format!("{} capítulo(s) · {} missões · {sys}", tree.chapters.len(), total_q)).size(12.5).color(p.muted));
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new("Abrir aba completa").color(Color32::WHITE)).fill(p.accent)).clicked() {
                        open_full = true;
                    }
                    if ui.button("+ Adicionar capítulo…").clicked() {
                        self.quests.add_chapter_open = true;
                    }
                    if ui.small_button("⟳").on_hover_text("Ler missões de novo").clicked() {
                        self.quests.scanned.clear();
                    }
                });
            });
            if let Some((ok, msg)) = &self.quests.notice {
                ui.label(RichText::new(msg).size(12.0).color(if *ok { p.accent } else { p.danger }));
            }
            ui.add_space(6.0);
            self.draw_quests_body(ui, &p, game_dir, true, &mut ask_ai);
        });
        self.quest_modals(ui.ctx(), &p, game_dir, &mut ask_ai);
        if open_full {
            let sources = self.port_sources();
            if let Some(pos) = sources.iter().position(|(_, d)| d == game_dir) {
                self.quests.source = pos;
            } else {
                self.quests.source = sources.len();
                self.quests.other = game_dir.to_string();
            }
            self.view = View::Quests;
        }
        if let Some(msg) = ask_ai {
            self.view = View::Chat;
            self.send(msg);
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
                if !chosen_dir.is_empty() && ui.add(egui::Button::new(RichText::new("+ Adicionar capítulo…").color(Color32::WHITE)).fill(p.accent)).clicked() {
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
                                if ui.add(egui::Button::new(RichText::new("Criar modpack com missões no Chat").color(Color32::WHITE).strong()).fill(p.accent)).clicked() {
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
                    if ui.add(egui::Button::new(RichText::new("✨ Pedir à IA para criar missões").color(Color32::WHITE).strong()).fill(p.accent)).clicked() {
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
                    if !embedded {
                        ui.add_space(4.0);
                        if ui
                            .add(egui::Button::new(RichText::new("Adicionar capítulo…").size(12.5).underline().color(p.muted)).frame(false))
                            .on_hover_text("Criar um novo capítulo vazio ou pedir para a IA montar um")
                            .clicked()
                        {
                            self.quests.add_chapter_open = true;
                        }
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
        if resp.drag_started() {
            let (z, pan) = (self.quests.zoom, self.quests.pan);
            self.quests.dragging_quest = resp.interact_pointer_pos().and_then(|mp| {
                ch.quests.iter().rev().find(|q| {
                    let c = quest_pos(&self.quests.drag_offsets, z, pan, &q.id, q.x, q.y);
                    egui::Rect::from_center_size(c, Vec2::splat(box_sz + 8.0)).contains(mp)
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
                egui::Rect::from_center_size(c, Vec2::splat(box_sz + 8.0)).contains(mp)
            }).map(|(idx, q)| (idx, q.id.as_str()))
        });
        let focus_id = hover_q.map(|(_, id)| id).or(self.quests.selected_id.as_deref());

        // Dependency arrows
        for q in &ch.quests {
            let Some(&to) = pos_map.get(q.id.as_str()) else { continue };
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
                if dir.length_sq() > 0.5 && from.distance(to) > box_sz + 6.0 {
                    let tip = to - dir * (box_sz * 0.5 + 3.0);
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
            if !rect.expand(box_sz + 18.0).contains(c) {
                continue;
            }
            let nr = egui::Rect::from_center_size(c, Vec2::splat(box_sz));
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
                if box_sz >= 18.0 {
                    let letter: String = q.title.chars().take(1).collect::<String>().to_uppercase();
                    painter.text(c, egui::Align2::CENTER_CENTER, letter, FontId::proportional((box_sz * 0.42).clamp(8.0, 14.0)), col);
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

        // 3. Two-column organized split below the tree — fills remaining width & height dynamically
        let total_w = ui.available_width();
        let gap = ui.spacing().item_spacing.x;
        let insp_w = (total_w * 0.34).clamp(250.0, 460.0);
        let list_w = (total_w - insp_w - gap).max(240.0);
        let panel_h = if embedded {
            (ui.ctx().screen_rect().height() * 0.46).clamp(340.0, 540.0)
        } else {
            (ui.available_height() - 32.0).max(220.0)
        };

        ui.horizontal_top(|ui| {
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
                                if !self.quests.search.is_empty() && ui.add(egui::Button::new(RichText::new("×").color(p.muted)).frame(false)).clicked() {
                                    self.quests.search.clear();
                                }
                                ui.add(egui::TextEdit::singleline(&mut self.quests.search).hint_text("procurar missão…").desired_width(165.0));
                            });
                        });
                        ui.add_space(6.0);
                        let qf = self.quests.search.trim().to_ascii_lowercase();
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
                                let sel = self.quests.selected_id.as_deref() == Some(q.id.as_str());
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
                                if let Some(tex) = self.quests.item_textures.get(&icon_key) {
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
                                    self.quests.selected_id = Some(q.id.clone());
                                }
                            }
                            if !any {
                                ui.label(RichText::new("Nenhuma missão encontrada com esse filtro.").color(p.muted));
                            }
                        });
                        if let Some(qidx) = open_edit_q {
                            let q = &ch.quests[qidx];
                            self.quests.edit_quest = Some(EditQuestModal {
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

            // Right column: "Capítulo X de Y" summary OR selected quest inspector (matching picture-11)
            egui::Frame::new()
                .fill(p.soft)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(12)
                .inner_margin(14)
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        let inner_insp_w = (insp_w - 30.0).max(190.0);
                        ui.set_width(inner_insp_w);
                        ui.set_min_height(panel_h);
                        let sel_pair = self.quests.selected_id.as_deref().and_then(|id| {
                            ch.quests.iter().enumerate().find(|(_, q)| q.id == id)
                        });
                        if let Some((q_idx, q)) = sel_pair {
                            egui::ScrollArea::vertical().id_salt(if embedded { "q_insp_emb" } else { "q_insp_full" }).max_height(panel_h - 8.0).show(ui, |ui| {
                                ui.set_width(inner_insp_w);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(format!("Missão #{} · {}", q_idx + 1, ch.name)).size(11.5).color(p.muted));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.add(egui::Button::new(RichText::new("← Capítulo").size(11.5).color(p.accent)).frame(false)).clicked() {
                                            self.quests.selected_id = None;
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
                                                        self.quests.selected_id = Some(dq.id.clone());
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
                                                    self.quests.selected_id = Some(uq.id.clone());
                                                }
                                            }
                                        });
                                    }
                                }
                                ui.add_space(12.0);
                                ui.horizontal_wrapped(|ui| {
                                    if ui.add(egui::Button::new(RichText::new("Mudar missão…").color(p.text)).fill(p.subtle).stroke(Stroke::new(1.0_f32, p.border))).clicked() {
                                        self.quests.edit_quest = Some(EditQuestModal {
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
                                    if ui.add(egui::Button::new(RichText::new("✨ Melhorar com IA").color(Color32::WHITE)).fill(p.accent)).clicked() {
                                        *ask_ai = Some(format!(
                                            "No capítulo \"{}\" do modpack em {chosen_dir}, quero melhorar/ajustar a missão \"{}\" (id {}). O que você sugere mudar nas tarefas ou recompensas?",
                                            ch.name, q.title, q.id
                                        ));
                                    }
                                });
                            });
                        } else {
                            // Chapter overview card (exact Modbot picture-11 style!)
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
                                        self.quests.selected_id = Some(first.id.clone());
                                    }
                                    if last.id != first.id {
                                        ui.label(RichText::new(", termina em").size(12.5).color(p.muted));
                                        if ui.add(egui::Button::new(RichText::new(&last.title).size(12.5).color(p.accent)).frame(false)).clicked() {
                                            self.quests.selected_id = Some(last.id.clone());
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
                                self.quests.edit_chapter = Some(EditChapterModal {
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
        });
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
                        if ui.add_enabled(!name_clean.is_empty(), egui::Button::new(RichText::new("✨ Criar com a IA").color(Color32::WHITE)).fill(p.accent)).clicked() {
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
                        if ui.add(egui::Button::new(RichText::new("Salvar alterações").color(Color32::WHITE)).fill(p.accent)).clicked() {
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
                        if ui.button("✨ Pedir à IA").clicked() {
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
                        if ec.system == "FTB Quests" && ui.add(egui::Button::new(RichText::new("Salvar nome").color(Color32::WHITE)).fill(p.accent)).clicked() {
                            match crate::quests::rename_chapter(std::path::Path::new(game_dir), &ec.system, &ec.source_file, &ec.new_name) {
                                Ok(()) => {
                                    self.quests.notice = Some((true, format!("Capítulo renomeado para \"{}\"!", ec.new_name.trim())));
                                    self.quests.scanned.clear();
                                    keep = false;
                                }
                                Err(e) => self.quests.notice = Some((false, e)),
                            }
                        }
                        if ui.button("✨ Expandir com IA").clicked() {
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
                    self.settings_curseforge_card(ui, &p);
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
        if saved || self.frame > 2400 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        // The mod map / safety check (only when a screenshot asks for them) can take longer.
        let extras_busy = self.ex.screenshot_busy() || (self.ex.show_map && !self.mod_visuals_rx.is_empty() && self.frame < 420);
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

    fn draw_item(&mut self, ui: &mut egui::Ui, idx: usize, item: &Item, p: &Palette, width: f32) -> Option<String> {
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
                    ui.painter().rect_filled(r, CornerRadius::same(6), p.accent);
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "M", FontId::proportional(13.0), Color32::WHITE);
                    ui.vertical(|ui| {
                        ui.set_max_width(body_w);
                        self.markdown_with_images(ui, t, p);
                        let copy_id = egui::Id::new(("msg_copied_at", idx));
                        let now = ui.input(|i| i.time);
                        let copied_at = ui.data(|d| d.get_temp::<f64>(copy_id));
                        let recently_copied = copied_at.map(|ts| now - ts < 2.0).unwrap_or(false);
                        let copy_lbl = if recently_copied { "Copiado ✔" } else { "Copiar" };
                        let copy_col = if recently_copied { p.accent } else { p.muted };
                        if ui.add(egui::Button::new(RichText::new(copy_lbl).size(11.5).color(copy_col)).frame(false))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            ui.ctx().copy_text(t.clone());
                            ui.data_mut(|d| d.insert_temp(copy_id, now));
                        }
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
                                let play_btn = egui::Button::new(RichText::new("▶ Jogar").strong().size(12.0).color(Color32::WHITE))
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
                            } else if preview.source == "Modrinth" || preview.source == ".mrpack" {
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
                            ui.add(
                                egui::TextEdit::singleline(filter)
                                    .hint_text("Filtrar mods, shaders ou texturas…")
                                    .desired_width(280.0),
                            );
                            let query_low = filter.trim().to_ascii_lowercase();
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
                                                if !query_low.is_empty()
                                                    && !entry.name.to_ascii_lowercase().contains(&query_low)
                                                    && !entry.summary.to_ascii_lowercase().contains(&query_low)
                                                {
                                                    continue;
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

/// Width of the icon and wordmark drawn by `draw_brand`.
fn brand_width(ui: &egui::Ui) -> f32 {
    let mut job = egui::text::LayoutJob::default();
    let f = TextFormat { font_id: FontId::proportional(15.0), extra_letter_spacing: 2.5, ..Default::default() };
    job.append("PACKPILOT", 0.0, f);
    30.0 + 9.0 + ui.fonts(|fo| fo.layout_job(job)).size().x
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
            self.handle_screenshot(ctx);
            return;
        }
        egui::TopBottomPanel::top("header")
            .exact_height(54.0)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(p.bar).inner_margin(egui::Margin::symmetric(22, 0)))
            .show(ctx, |ui| self.header(ui));
        self.update_banner(ctx, &p);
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
        self.draw_lightbox(ctx, &p);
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
                "Prints de erro (PNG/JPG/WEBP), logs de crash, configs ou modpacks (.mrpack)",
                FontId::proportional(12.5),
                p.muted,
            );
        }
        if self.ex.cf_popup {
            let p = self.pal();
            let mut open = true;
            egui::Window::new("Chave do CurseForge")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(520.0)
                .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 70.0))
                .show(ctx, |ui| {
                    ui.label(RichText::new("1. Clique em \"Criar chave grátis\" e entre com sua conta.\n2. Crie uma API key e copie.\n3. Cole abaixo e clique em \"Testar chave\". Pronto: salva sozinha.").size(13.0));
                    ui.add_space(6.0);
                    self.settings_curseforge_card(ui, &p);
                });
            if !open {
                self.ex.cf_popup = false;
            }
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

    fn test_app() -> App {
        let settings = Settings::default();
        let chats = vec![Chat::new()];
        let (chat_image_tx, chat_image_rx) = channel();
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
            installed_filter: String::new(),
            mod_visuals: std::collections::HashMap::new(),
            mod_visuals_dir: String::new(),
            mod_visuals_rx: vec![],
            installed_notice: None,
            installed_scroll_top: false,
            pending_remove: None,
            health_rx: None,
            health_report: None,
            libfix_rx: None,
            libfix_msg: None,
            update_check_rx: None,
            update_plan: None,
            update_apply_rx: None,
            show_backups: false,
            backup_busy_rx: None,
            pending_restore: None,
            ram_shader_tier: minecraft::ShaderRamTier::Auto,
            ram_selected_gb: 0,
            ram_cached: None,
            installed_launchers: None,
            launch_rx: None,
            launch_progress_rx: None,
            launch_status: None,
            pending_delete_pack: None,
            delete_pack_rx: None,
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
}
