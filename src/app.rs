//! The window, laid out like a dashboard: a sidebar with the pages, recent
//! conversations, the person's Minecraft instances and the AI in use (shell.rs),
//! a home screen with a landscape, the message box, quick actions and
//! popular mods, and a Monitor column on wide windows. Settings is where the
//! person picks their own AI.

mod theme;
mod port_page;
mod quests_page;
mod settings_page;
mod modpack_card;
mod ai_picker;
mod dialogs;
mod installed_view;
#[cfg(test)]
mod tests;

use theme::*;
use port_page::*;
use quests_page::*;
use modpack_card::*;
use dialogs::*;

mod calendar_page;
mod catalog;
mod chat;
mod local_models;
mod replay;
mod desk;
mod editors;
mod quests_editor;
mod preferences;
mod kits;
mod extras;
mod onboarding;
mod recovery;
mod home;
mod installed_page;
mod pack_chat;
mod server_page;
mod server_panels;
mod shell;
mod palette_cmd;
use crate::i18n::{Lang, tr};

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
fn modes() -> [(&'static str, &'static str, &'static str); 8] { [
    ("", "Auto", tr("Quais mods vamos instalar?", "Which mods should we install?")),
    ("mods", "Mods", tr("Quais mods vamos instalar?", "Which mods should we install?")),
    ("modpack", "Modpack", tr("Qual modpack vamos instalar?", "Which modpack should we install?")),
    ("custom_pack", tr("Pack personalizado", "Custom pack"), tr("Que pack vamos montar?", "What kind of pack should we build?")),
    ("shaders", "Shaders", tr("Quais shaders vamos usar?", "Which shaders should we use?")),
    ("resourcepack", tr("Pacotes de textura", "Resource packs"), tr("Quais texturas vamos usar?", "Which textures should we use?")),
    ("settings", tr("Configurações e configs", "Settings and configs"), tr("O que vamos configurar?", "What should we configure?")),
    ("crash", tr("Corrigir crash", "Fix a crash"), tr("Qual erro vamos corrigir?", "Which error should we fix?")),
] }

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
    commands: Option<palette_cmd::Commands>,
    editor: editors::Editor,
    kits: kits::Kits,
    desk: desk::Desk,
    guide: onboarding::Guide,
    recovery: recovery::Recovery,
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
    style_key: Option<(bool, bool, u16)>,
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
        let isolated = screenshot.is_some() && crate::env_var("VISUAL_TEST").as_deref() == Some("1");
        if isolated {
            settings.prism_dir = "prism".into();
            if let Some(lang) = crate::env_var("LANGUAGE") {
                settings.language = lang;
            }
        }
        if screenshot.is_some() {
            if let Some(value) = crate::env_var("HIGH_CONTRAST") {
                settings.high_contrast = value == "1";
            }
            match crate::env_var("THEME").as_deref() {
                Some("light") => settings.dark = false,
                Some("dark") => settings.dark = true,
                _ => {}
            }
        }
        // Test switch, screenshots only: show a scratch Minecraft folder (same as for `--tool`).
        if let Some(d) = screenshot.as_ref().and_then(|_| crate::env_var("MCDIR")) {
            settings.launcher = "official".into();
            settings.minecraft_dir = d;
        }
        // Documentation screenshots must never include personal conversation titles.
        let mut chats = if screenshot.is_some() { Vec::new() } else { storage::load_chats() };
        chats.insert(0, Chat::new());
        let (tx, rx) = channel();
        let (ptx, prx) = channel();
        let (ntx, nrx) = channel();
        if !isolated {
            std::thread::spawn(move || {
                let _ = tx.send(fetch_game_versions());
            });
            std::thread::spawn(move || {
                let _ = ptx.send(fetch_popular());
            });
            std::thread::spawn(move || {
                let _ = ntx.send(crate::calendar::fetch_home_new_mods(4));
            });
        }
        let crx_cli = (!isolated).then(crate::cli::probe_stream);
        let crx_models = (!isolated).then(crate::cli::fetch_live_models_stream);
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
        let env_view = crate::env_var("VIEW");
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
            let cache_mb = settings.clamped_cache_limit_mb();
            std::thread::spawn(move || {
                let _ = crate::storage::cache::enforce_limit(cache_mb);
            });
        }
        let initial_picker_prov = crate::env_var("PICKER").unwrap_or_else(|| initial_cli_sel.clone());
        // Ask GitHub once per start for a newer Packpilot (never during a screenshot check).
        let check_release = screenshot.is_none() && crate::env_var("NO_UPDATE_CHECK").is_none();
        App {
            commands: None,
            editor: Default::default(),
            kits: Default::default(),
            desk: Default::default(),
            recovery: Default::default(),
            guide: onboarding::Guide::new(
                (screenshot.is_some() && crate::env_var("ONBOARDING").as_deref() == Some("1"))
                || !settings.onboarding_done && settings_error.is_none()
                && screenshot.is_none() && crate::env_var("SKIP_ONBOARDING").as_deref() != Some("1")),
            saved_settings: settings.clone(),
            settings_readonly: settings_error.is_some(),
            settings_error,
            migrate_settings,
            settings,
            chats,
            current: 0,
            view: match env_view.as_deref() {
                Some("desk" | "diagnose") => View::Desk,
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
            versions_rx: (!isolated).then_some(rx),
            mode: String::new(),
            show_history: env_view.as_deref() == Some("history"),
            popular: fallback_popular(),
            popular_rx: (!isolated).then_some(prx),
            popular_tex: vec![],
            new_mods: vec![],
            new_mods_rx: (!isolated).then_some(nrx),
            new_mods_tex: vec![],
            catalog: if isolated { catalog::Catalog::offline() } else {
                catalog::Catalog::new(env_view.as_deref() == Some("catalog-packs"))
            },
            cal: {
                let mut cp = calendar_page::CalendarPage::new(env_view.as_deref() == Some("calendar-new"));
                if env_view.as_deref() == Some("calendar-week") {
                    cp.layout = calendar_page::CalLayout::Week;
                }
                cp
            },
            // PACKPILOT_PORT_DIR preselects a pack folder on the Portar/Quests page (for screenshots).
            port: PortForm {
                preselect: crate::env_var("PORT_DIR"),
                tab: match env_view.as_deref() {
                    Some("share") => PortTab::Share,
                    Some("export") => PortTab::Export,
                    Some("serverpack") => PortTab::Server,
                    _ => PortTab::Port,
                },
                ..PortForm::default()
            },
            quests: QuestViewer {
                other: crate::env_var("PORT_DIR").unwrap_or_default(),
                source: if crate::env_var("PORT_DIR").is_some() { usize::MAX } else { 0 },
                ..QuestViewer::default()
            },
            show_ai_switcher: env_view.as_deref() == Some("picker"),
            fav_name_input: String::new(),
            // Never merge profiles from other launchers into the visual fixture.
            detection: isolated.then(|| minecraft::detect_official(std::path::Path::new("minecraft"))),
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
            installed_launchers: isolated.then(Vec::new),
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
            cli_probe_rx: crx_cli,
            cli_update_rx: None,
            picker_provider: initial_picker_prov,
            picker_search: String::new(),
            picker_show_legacy: false,
            cli_models_catalog,
            cli_models_rx: crx_models,
            screenshot,
            frame: 0,
            shot_requested: false,
            style_key: None,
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
        Palette::for_settings(self.settings.dark, self.settings.high_contrast)
    }

    pub(super) fn step_ui_scale(&mut self, delta: i16) {
        const STEPS: [u16; 5] = [90, 100, 110, 120, 125];
        let cur = self.settings.clamped_ui_scale_pct();
        let idx = STEPS.iter().position(|&v| v >= cur).unwrap_or(STEPS.len() - 1);
        let next = (idx as isize + delta as isize).clamp(0, (STEPS.len() - 1) as isize) as usize;
        self.settings.ui_scale_pct = STEPS[next];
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
    modes().iter().find(|m| m.0 == id).map(|m| m.1).unwrap_or("Auto")
}

fn loader_label(id: &str) -> &'static str {
    match id {
        "paper" => "Paper",
        "purpur" => "Purpur",
        "fabric" => "Fabric",
        "forge" => "Forge",
        "neoforge" => "NeoForge",
        "quilt" => "Quilt",
        _ => "Auto",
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
        self.draw_frame(ctx);
        if self.screenshot.is_none() && self.settings_error.is_none()
            && (self.migrate_settings || self.settings != self.saved_settings) {
            match storage::save_settings(&self.settings, &self.saved_settings, self.migrate_settings) {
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

impl App {
    fn draw_frame(&mut self, ctx: &egui::Context) {
        crate::i18n::set_ui(Lang::resolve(&self.settings.language));
        if !self.guide.open() && !self.ex.support_open { self.shortcuts(ctx); }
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
                let dest = rfd::FileDialog::new()
                    .set_title("Salvar imagem do Mapa dos mods")
                    .set_file_name("mapa-dos-mods.png")
                    .add_filter("Imagem PNG", &["png"])
                    .save_file();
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
            self.command_palette(ctx);
            return;
        }
        if let Some(error) = self.settings_error.clone() {
            egui::TopBottomPanel::top("settings_error").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                    if !self.settings_readonly && ui.button(tr("Tentar salvar novamente", "Retry saving")).clicked() {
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
        self.command_palette(ctx);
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
                tr("Solte o arquivo aqui", "Drop file here"),
                FontId::proportional(16.0),
                p.text,
            );
            painter.text(
                box_rect.center() + Vec2::new(0.0, 14.0),
                egui::Align2::CENTER_CENTER,
                tr("Modpack para importar, log para diagnosticar ou anexo para a IA", "Import a modpack, diagnose a log or attach a file for the AI"),
                FontId::proportional(12.5),
                p.muted,
            );
        }
        self.support_dialog(ctx);
        self.setup_guide(ctx);
        self.recovery_dialog(ctx);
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
