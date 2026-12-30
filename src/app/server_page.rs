//! The "Servidor" page: create and manage dedicated servers (like a small control panel),
//! play together without a server (the e4mc mod), and the connection (router first, firewall,
//! outside test, Playit when the provider uses CGNAT).

use crate::i18n::tr;
use super::{card, hrow, loader_label, App, Palette, View};
use crate::hosting::{self, ServerCfg, State};
use crate::{minecraft, net};
use egui::{Align, Color32, Layout, RichText, Stroke, Vec2};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const EULA_URL: &str = "https://aka.ms/MinecraftEULA";
const DOCKER_URL: &str = "https://www.docker.com/products/docker-desktop/";
const LOADERS: [&str; 6] = ["vanilla", "fabric", "forge", "neoforge", "paper", "purpur"];

#[derive(PartialEq, Clone, Copy, Default)]
pub(super) enum SrvTab {
    #[default]
    Servers,
    Lan,
    Network,
}

struct CreateForm {
    extra_pack: Option<(String,String)>,
    pack_version: Option<(String,String)>,
    /// 0 a pack I play, 1 Modrinth modpack, 2 .mrpack file, 3 new server.
    source: usize,
    profile: usize,
    modpack: String,
    mrpack: String,
    mc: String,
    loader: usize,
    name: String,
    world: String,
    worlds: Vec<String>,
    worlds_for: String,
    docker: bool,
    ram: u64,
    ram_auto: bool,
    host_only: bool,
    eula: bool,
    port: String,
    autostart: bool,
}

impl Default for CreateForm {
    fn default() -> Self {
        Self {
            extra_pack: None,
            pack_version: None,
            source: 0,
            profile: 0,
            modpack: String::new(),
            mrpack: String::new(),
            mc: String::new(),
            loader: 0,
            name: String::new(),
            world: String::new(),
            worlds: vec![],
            worlds_for: String::new(),
            docker: false,
            ram: 4,
            ram_auto: true,
            host_only: false,
            eula: false,
            port: "25565".into(),
            autostart: false,
        }
    }
}

struct SettingsForm {
    jvm_profile: String,
    dir: PathBuf,
    ram: u64,
    port: String,
    max_players: String,
    difficulty: String,
    gamemode: String,
    online_mode: bool,
    whitelist: bool,
    pvp: bool,
    view_distance: u32,
    motd: String,
    autostart: bool,
    auto_restart: bool,
    upnp: bool,
    public_address: String,
}

impl SettingsForm {
    fn load(cfg: &ServerCfg) -> Self {
        let pr = hosting::read_properties(&cfg.dir);
        let g = |k: &str, d: &str| pr.get(k).cloned().unwrap_or_else(|| d.to_string());
        SettingsForm {
            dir: cfg.dir.clone(),
            jvm_profile: cfg.jvm_profile.clone(),
            ram: cfg.ram_gb,
            port: cfg.port.to_string(),
            max_players: g("max-players", "20"),
            difficulty: g("difficulty", "easy"),
            gamemode: g("gamemode", "survival"),
            online_mode: g("online-mode", "true") == "true",
            whitelist: g("white-list", "false") == "true",
            pvp: g("pvp", "true") == "true",
            view_distance: g("view-distance", "10").parse().unwrap_or(10),
            motd: g("motd", ""),
            autostart: cfg.autostart,
            auto_restart: cfg.auto_restart,
            upnp: cfg.upnp,
            public_address: cfg.public_address.clone(),
        }
    }
}

#[derive(Default)]
pub(super) struct ServerPage {
    panels: super::server_panels::Panels,
    pub tab: SrvTab,
    list: Vec<ServerCfg>,
    listed_at: Option<Instant>,
    selected: Option<PathBuf>,
    creating: bool,
    form: CreateForm,
    create_rx: Option<Receiver<Result<Value, String>>>,
    create_progress: Arc<Mutex<String>>,
    create_msg: Option<(bool, String)>,
    docker: Option<hosting::DockerStatus>,
    docker_rx: Option<Receiver<hosting::DockerStatus>>,
    total_ram: u64,
    console_input: String,
    edit: Option<SettingsForm>,
    settings_msg: Option<(bool, String)>,
    launch_login: Option<bool>,
    history: Option<Vec<Value>>,
    diag: Option<Value>,
    pub(super) diag_rx: Option<Receiver<Value>>,
    action_log: Vec<String>,
    action_rx: Option<Receiver<(Result<String, String>, Vec<String>)>>,
    action_label: String,
    action_msg: Option<(bool, String)>,
    test_addr: String,
    tested: bool,
    playit_addr: String,
    lan_profile: usize,
    lan_rx: Option<Receiver<Result<Value, String>>>,
    lan_result: Option<Result<Value, String>>,
    confirm_remove: Option<PathBuf>,
    pub close_prompt: bool,
    pub closing: bool,
    pub allow_close: bool,
}

impl ServerPage {
    pub(super) fn with_tab(tab: SrvTab) -> Self {
        ServerPage { tab, ..Default::default() }
    }
}

fn state_color(s: &State, p: &Palette) -> Color32 {
    match s {
        State::Online => p.accent,
        State::Preparing(_) | State::Starting | State::Stopping => p.warning,
        State::Crashed(_) => p.danger,
        State::Stopped => p.muted,
    }
}

fn primary(label: &str, p: &Palette) -> egui::Button<'static> {
    egui::Button::new(RichText::new(label.to_string()).color(p.on_accent).strong()).fill(p.accent).min_size(Vec2::new(0.0, 32.0)).corner_radius(16)
}

fn ghost(label: &str, p: &Palette) -> egui::Button<'static> {
    egui::Button::new(RichText::new(label.to_string()).size(13.0)).fill(p.bg).stroke(Stroke::new(1.0_f32, p.border)).min_size(Vec2::new(0.0, 30.0)).corner_radius(15)
}

fn note(ui: &mut egui::Ui, p: &Palette, msg: &Option<(bool, String)>) {
    if let Some((ok, t)) = msg {
        ui.label(RichText::new(t).size(12.5).color(if *ok { p.accent } else { p.danger }));
    }
}

fn step_title(ui: &mut egui::Ui, n: &str, t: &str) {
    ui.label(RichText::new(format!("{n}  {t}")).strong().size(15.5));
}

fn copy_row(ui: &mut egui::Ui, p: &Palette, label: &str, value: Option<String>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(p.muted).size(13.0));
        match value {
            Some(v) if !v.is_empty() => {
                ui.label(RichText::new(&v).monospace().strong());
                if ui.small_button(tr("Copiar", "Copy")).clicked() {
                    ui.ctx().copy_text(v);
                }
            }
            _ => {
                ui.label(RichText::new("—").color(p.muted));
            }
        }
    });
}

fn worlds_of(game_dir: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(Path::new(game_dir).join("saves"))
        .map(|rd| rd.flatten().filter(|e| e.path().join("level.dat").is_file()).map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn jar_count(game_dir: &str) -> usize {
    std::fs::read_dir(Path::new(game_dir).join("mods"))
        .map(|rd| rd.flatten().filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("jar")).count())
        .unwrap_or(0)
}

impl App {
    pub(super) fn select_server(&mut self, dir: PathBuf) {
        self.srv.tab = SrvTab::Servers;
        self.srv_refresh(true);
        self.srv.selected = Some(dir);
        self.srv.creating = false;
        self.srv.edit = None;
        self.srv.settings_msg = None;
    }

    fn srv_refresh(&mut self, force: bool) {
        let stale = self.srv.listed_at.map(|t| t.elapsed() > Duration::from_secs(3)).unwrap_or(true);
        if force || stale {
            self.srv.list = hosting::list_servers();
            self.srv.listed_at = Some(Instant::now());
            let still = self.srv.selected.as_ref().map(|s| self.srv.list.iter().any(|c| &c.dir == s)).unwrap_or(false);
            if !still {
                self.srv.selected = self.srv.list.first().map(|c| c.dir.clone());
            }
        }
        if self.srv.total_ram == 0 {
            self.srv.total_ram = hosting::total_ram_gb();
        }
        if self.srv.launch_login.is_none() {
            self.srv.launch_login = Some(hosting::launch_at_login());
        }
    }

    fn srv_poll(&mut self, ctx: &egui::Context) {
        let mut busy = false;
        if let Some(rx) = &self.srv.create_rx {
            busy = true;
            if let Ok(r) = rx.try_recv() {
                self.srv.create_rx = None;
                match r {
                    Ok(v) => {
                        let dir = PathBuf::from(v["folder"].as_str().unwrap_or(""));
                        self.srv.create_msg = Some((true, format!("Servidor \"{}\" criado. Agora é só clicar em Ligar.", v["name"].as_str().unwrap_or(""))));
                        self.srv.creating = false;
                        self.srv.selected = Some(dir);
                        self.srv.edit = None;
                        self.srv.form = CreateForm::default();
                        self.srv_refresh(true);
                    }
                    Err(e) => self.srv.create_msg = Some((false, e)),
                }
            }
        }
        if let Some(rx) = &self.srv.docker_rx {
            busy = true;
            if let Ok(d) = rx.try_recv() {
                self.srv.docker = Some(d);
                self.srv.docker_rx = None;
            }
        }
        if let Some(rx) = &self.srv.diag_rx {
            busy = true;
            if let Ok(d) = rx.try_recv() {
                if self.srv.test_addr.is_empty() {
                    self.srv.test_addr = d["internetAddress"].as_str().unwrap_or("").to_string();
                }
                self.srv.history = None;
                self.srv.diag = Some(d);
                self.srv.diag_rx = None;
            }
        }
        if let Some(rx) = &self.srv.action_rx {
            busy = true;
            if let Ok((r, extra_log)) = rx.try_recv() {
                self.srv.action_msg = Some(match r {
                    Ok(t) => (true, t),
                    Err(e) => (false, e),
                });
                if !extra_log.is_empty() {
                    self.srv.action_log = extra_log;
                }
                self.srv.history = None;
                self.srv.action_rx = None;
                self.srv.action_label.clear();
            }
        }
        if let Some(rx) = &self.srv.lan_rx {
            busy = true;
            if let Ok(r) = rx.try_recv() {
                self.srv.lan_result = Some(r);
                self.srv.lan_rx = None;
            }
        }
        if busy || hosting::any_native_running() || self.srv.list.iter().any(|c| hosting::handle(&c.dir).is_running()) {
            ctx.request_repaint_after(Duration::from_millis(400));
        }
    }

    fn srv_action(&mut self, label: &str, f: impl FnOnce() -> Result<String, String> + Send + 'static) {
        self.srv_action_with_log(label, move || (f(), Vec::new()));
    }

    fn srv_action_with_log(&mut self, label: &str, f: impl FnOnce() -> (Result<String, String>, Vec<String>) + Send + 'static) {
        if self.srv.action_rx.is_some() {
            return;
        }
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        self.srv.action_rx = Some(rx);
        self.srv.action_label = label.to_string();
        self.srv.action_msg = None;
    }

    fn srv_diagnose(&mut self, port: u16) {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut v = net::diagnose_full(port);
            v["playitInstalled"] = json!(hosting::playit_installed());
            let _ = tx.send(v);
        });
        self.srv.diag_rx = Some(rx);
    }

    fn selected_cfg(&self) -> Option<ServerCfg> {
        let s = self.srv.selected.as_ref()?;
        self.srv.list.iter().find(|c| &c.dir == s).cloned()
    }

    pub(super) fn server_view(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        self.srv_refresh(false);
        self.srv_poll(ui.ctx());
        egui::ScrollArea::vertical().id_salt("server_scroll").auto_shrink([false, false]).show(ui, |ui| {
            let width = ui.available_width().min(1240.0);
            let pad = ((ui.available_width() - width) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.add_space(20.0);
                    ui.horizontal(|ui| {
                        ui.heading(RichText::new(tr("Servidores", "Servers")).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            egui::Frame::new().fill(p.soft).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(18).inner_margin(egui::Margin::same(3)).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    for (label, tab) in [(tr("Conexão e portas", "Connection and ports"), SrvTab::Network), (tr("Jogar sem servidor", "Play without a server"), SrvTab::Lan), (tr("Meus servidores", "My servers"), SrvTab::Servers)] {
                                        let sel = self.srv.tab == tab;
                                        let b = egui::Button::new(RichText::new(label).size(13.0).color(if sel { p.accent } else { p.secondary }))
                                            .fill(if sel { p.accent_bg } else { Color32::TRANSPARENT })
                                            .stroke(Stroke::NONE)
                                            .corner_radius(15)
                                            .min_size(Vec2::new(0.0, 28.0));
                                        if ui.add(b).clicked() {
                                            self.srv.tab = tab;
                                        }
                                    }
                                });
                            });
                        });
                    });
                    let intro = match self.srv.tab {
                        SrvTab::Servers => "Crie um servidor dedicado neste computador (Windows, Linux ou Mac), ligue, desligue e cuide dele por aqui: console, jogadores, configurações e religar sozinho se cair. A IA do chat também sabe criar e cuidar dos servidores.",
                        SrvTab::Lan => "O jeito mais simples: você abre o seu mundo e os amigos entram pela internet, sem servidor e sem mexer no roteador. O mundo fica aberto só enquanto você estiver jogando.",
                        SrvTab::Network => "Para amigos de fora da sua casa entrarem: primeiro pelo roteador (mais estável). Se a sua operadora usa CGNAT, use o Playit.",
                    };
                    ui.label(RichText::new(intro).color(p.muted));
                    ui.add_space(10.0);
                    match self.srv.tab {
                        SrvTab::Servers => self.srv_servers_tab(ui, &p, width),
                        SrvTab::Lan => self.srv_lan_tab(ui, &p, width),
                        SrvTab::Network => self.srv_network_tab(ui, &p, width),
                    }
                    ui.add_space(30.0);
                });
            });
        });
    }

    // ------------------------------------------------------------------ servers

    fn srv_servers_tab(&mut self, ui: &mut egui::Ui, p: &Palette, width: f32) {
        // Server chips + "new" button
        ui.horizontal_wrapped(|ui| {
            for c in self.srv.list.clone() {
                let st = hosting::handle(&c.dir).state();
                let sel = !self.srv.creating && self.srv.selected.as_ref() == Some(&c.dir);
                let b = egui::Button::new(RichText::new(format!("     {}", c.name)).size(13.5).color(if sel { p.text } else { p.secondary }))
                    .fill(if sel { p.subtle } else { p.soft })
                    .stroke(Stroke::new(1.0_f32, if sel { p.border_focus } else { p.border }))
                    .corner_radius(15)
                    .min_size(Vec2::new(0.0, 30.0));
                let r = ui.add(b);
                // colour the dot by state
                let dot = r.rect.left_center() + Vec2::new(15.0, 0.0);
                ui.painter().circle_filled(dot, 4.5, state_color(&st, p));
                if r.on_hover_text(st.label()).clicked() {
                    self.srv.selected = Some(c.dir.clone());
                    self.srv.creating = false;
                    self.srv.edit = None;
                    self.srv.settings_msg = None;
                }
            }
            if ui.add(ghost(tr("+  Novo servidor", "+  New server"), p)).clicked() {
                self.srv.creating = true;
                self.srv.create_msg = None;
            }
        });
        ui.add_space(8.0);
        if self.srv.creating || self.srv.list.is_empty() {
            if self.srv.list.is_empty() && !self.srv.creating {
                card(ui, p, |ui| {
                    ui.label(RichText::new(tr("Nenhum servidor ainda", "No servers yet")).strong().size(16.0));
                    ui.label(RichText::new("Crie um a partir do modpack que você joga, de um modpack do Modrinth ou do zero. Leva poucos minutos e o app baixa tudo sozinho (inclusive o Java certo).").color(p.muted));
                    ui.add_space(6.0);
                    if ui.add(primary(tr("Criar servidor", "Create server"), p)).clicked() {
                        self.srv.creating = true;
                    }
                });
                note(ui, p, &self.srv.create_msg);
            } else {
                self.srv_create_card(ui, p, width);
            }
            return;
        }
        note(ui, p, &self.srv.create_msg);
        if let Some(cfg) = self.selected_cfg() {
            self.srv_detail(ui, p, &cfg, width);
        }
    }

    pub(super) fn host_world(&mut self, root: String, world: String, mc: String, loader: String) {
        let title = self.port_sources().into_iter().find(|s| s.1 == root)
            .map(|s|s.0).unwrap_or_else(||root.clone());
        self.srv.form = CreateForm {
            pack_version: Some((mc,loader)),
            extra_pack: Some((title,root.clone())), worlds: worlds_of(&root), worlds_for: root,
            name: world.clone(), world, ..Default::default()
        };
        self.srv.tab = SrvTab::Servers;
        self.srv.creating = true;
        self.srv.create_msg = None;
        self.view = View::Server;
    }

    fn srv_create_card(&mut self, ui: &mut egui::Ui, p: &Palette, width: f32) {
        let mut sources = if self.srv.form.source == 0 { self.port_sources() } else { vec![] };
        if let Some(pack) = &self.srv.form.extra_pack {
            sources.retain(|s| s.1 != pack.1);
            sources.insert(0, pack.clone());
        }
        let versions = self.versions.clone();
        let total = self.srv.total_ram;
        let busy = self.srv.create_rx.is_some();
        if self.srv.form.docker && self.srv.docker.is_none() && self.srv.docker_rx.is_none() {
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(hosting::docker_status());
            });
            self.srv.docker_rx = Some(rx);
        }
        let f = &mut self.srv.form;
        if f.source == 0 && f.profile >= sources.len() {
            f.profile = 0;
        }
        let profile_dir = if f.source == 0 { sources.get(f.profile).map(|s| s.1.clone()).unwrap_or_default() } else { String::new() };
        if f.worlds_for != profile_dir {
            f.worlds_for = profile_dir.clone();
            f.worlds = if profile_dir.is_empty() { vec![] } else { worlds_of(&profile_dir) };
            f.world.clear();
            if f.name.is_empty() {
                if let Some(s) = sources.get(f.profile) {
                    f.name = s.0.split(" (").next().unwrap_or("").to_string();
                }
            }
        }
        let mods = match f.source {
            0 => jar_count(&profile_dir),
            3 => {
                if f.loader == 0 {
                    0
                } else {
                    10
                }
            }
            _ => 200,
        };
        let rec = hosting::recommended_ram_gb(total, mods, f.host_only);
        if f.ram_auto {
            f.ram = rec;
        }
        let mut start = false;
        let mut cancel = false;
        card(ui, p, |ui| {
            ui.label(RichText::new(tr("Novo servidor", "New server")).strong().size(17.0));
            ui.add_space(6.0);
            step_title(ui, "1.", tr("De onde vêm os mods?", "Where are the mods from?"));
            let src_labels = [tr("Um modpack que eu jogo", "A modpack I play"), "Modpack do Modrinth (pelo nome)", "Arquivo .mrpack", "Servidor novo (sem modpack ou só Fabric/Forge)"];
            egui::ComboBox::from_id_salt("srv_src").width(ui.available_width()).selected_text(src_labels[f.source]).show_ui(ui, |ui| {
                for (i, l) in src_labels.iter().enumerate() {
                    ui.selectable_value(&mut f.source, i, *l);
                }
            });
            ui.add_space(4.0);
            match f.source {
                0 => {
                    if sources.is_empty() {
                        ui.label(RichText::new("Não achei modpacks no seu Minecraft. Use outra opção.").color(p.muted));
                    } else {
                        let cur = sources.get(f.profile).map(|s| s.0.clone()).unwrap_or_default();
                        egui::ComboBox::from_id_salt("srv_prof").width(ui.available_width()).selected_text(cur).show_ui(ui, |ui| {
                            for (i, (l, _)) in sources.iter().enumerate() {
                                ui.selectable_value(&mut f.profile, i, l);
                            }
                        });
                        let wl = if f.world.is_empty() { tr("Mundo novo", "New world").to_string() } else { f.world.clone() };
                        hrow(ui, |ui| {
                            ui.label(tr("Mundo do servidor:", "Server world:"));
                            egui::ComboBox::from_id_salt("srv_world2").width(280.0).selected_text(wl).show_ui(ui, |ui| {
                                ui.selectable_value(&mut f.world, String::new(), tr("Mundo novo", "New world"));
                                for w in &f.worlds {
                                    ui.selectable_value(&mut f.world, w.clone(), w);
                                }
                            });
                        });
                        ui.label(RichText::new(format!("{mods} mod(s). Mods só visuais (shaders, minimapa, HUD) ficam de fora do servidor automaticamente.")).size(12.0).color(p.muted));
                    }
                }
                1 => {
                    ui.add(egui::TextEdit::singleline(&mut f.modpack).hint_text(tr("nome ou link do modpack no Modrinth (ex.: Fabulously Optimized não serve, é só cliente)", "Modrinth modpack name or link (client-only packs are unsupported)")).desired_width(width - 60.0));
                    ui.add(egui::TextEdit::singleline(&mut f.mc).hint_text(tr("versão do Minecraft (opcional: a mais nova do pack)", "Minecraft version (optional, defaults to latest for pack)")).desired_width(260.0));
                }
                2 => {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut f.mrpack).hint_text(tr("caminho do arquivo .mrpack", ".mrpack file path")).desired_width(width - 200.0));
                        if ui.button(tr("Escolher arquivo…", "Choose file…")).clicked() {
                            if let Some(fp) = rfd::FileDialog::new().add_filter("Modpack", &["mrpack"]).pick_file() {
                                f.mrpack = fp.to_string_lossy().to_string();
                            }
                        }
                    });
                }
                _ => {
                    hrow(ui, |ui| {
                        ui.label("Minecraft");
                        let cur = if f.mc.is_empty() { versions.first().cloned().unwrap_or_else(|| "1.21.1".into()) } else { f.mc.clone() };
                        if f.mc.is_empty() {
                            f.mc = cur.clone();
                        }
                        egui::ComboBox::from_id_salt("srv_mc").width(120.0).selected_text(cur).show_ui(ui, |ui| {
                            for v in &versions {
                                ui.selectable_value(&mut f.mc, v.clone(), v);
                            }
                        });
                        ui.label(tr("Tipo", "Type"));
                        let names = [tr("Vanilla (sem mods)", "Vanilla (no mods)"), "Fabric", "Forge", "NeoForge", "Paper", "Purpur"];
                        egui::ComboBox::from_id_salt("srv_loader").width(160.0).selected_text(names[f.loader]).show_ui(ui, |ui| {
                            for (i, n) in names.iter().enumerate() {
                                ui.selectable_value(&mut f.loader, i, *n);
                            }
                        });
                    });
                }
            }
            ui.add_space(8.0);
            step_title(ui, "2.", tr("Nome e onde ele roda", "Name and hosting location"));
            ui.add(egui::TextEdit::singleline(&mut f.name).hint_text(tr("nome do servidor", "server name")).desired_width(320.0));
            ui.horizontal(|ui| {
                ui.radio_value(&mut f.docker, false, "Direto no computador (recomendado)");
                ui.radio_value(&mut f.docker, true, "Docker");
            });
            if f.docker {
                match &self.srv.docker {
                    None => {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().color(p.accent));
                            ui.label(RichText::new(tr("Procurando o Docker…", "Looking for Docker…")).size(12.5).color(p.muted));
                        });
                    }
                    Some(d) if d.running => {
                        ui.label(RichText::new(format!("Docker pronto ({}).", d.version)).size(12.5).color(p.accent));
                    }
                    Some(d) => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(if d.installed { "O Docker Desktop está instalado, mas fechado: abra ele antes de ligar o servidor." } else { "O Docker não está instalado neste computador." }).size(12.5).color(p.danger));
                            if !d.installed && ui.small_button(tr("Baixar Docker Desktop", "Download Docker Desktop")).clicked() {
                                hosting::open_url(DOCKER_URL);
                            }
                        });
                    }
                }
            } else {
                ui.label(RichText::new("O app baixa o Java certo sozinho e mantém o computador acordado enquanto o servidor estiver ligado.").size(12.0).color(p.muted));
            }
            ui.add_space(8.0);
            step_title(ui, "3.", tr("Memória e porta", "Memory and port"));
            ui.checkbox(&mut f.host_only, "Este computador vai ser só o servidor (ninguém joga nele)");
            ui.horizontal(|ui| {
                let max = total.saturating_sub(2).max(4).min(32);
                if ui.add(egui::Slider::new(&mut f.ram, 2..=max).suffix(" GB")).changed() {
                    f.ram_auto = false;
                }
                let txt = if total > 0 { format!("Recomendado: {rec} GB (o computador tem {total} GB)") } else { format!("Recomendado: {rec} GB") };
                ui.label(RichText::new(txt).size(12.0).color(p.muted));
                if !f.ram_auto && ui.small_button(tr("Usar recomendado", "Use recommended")).clicked() {
                    f.ram_auto = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label(tr("Porta", "Port"));
                ui.add(egui::TextEdit::singleline(&mut f.port).desired_width(70.0));
                ui.label(RichText::new("(25565 é a padrão do Minecraft)").size(12.0).color(p.muted));
            });
            ui.checkbox(&mut f.autostart, "Ligar sozinho quando o Packpilot abrir");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.checkbox(&mut f.eula, "Concordo com o EULA do Minecraft");
                if ui.link(tr("ler o EULA", "read the EULA")).clicked() {
                    hosting::open_url(EULA_URL);
                }
            });
            ui.add_space(8.0);
            let valid = match f.source {
                0 => !profile_dir.is_empty(),
                1 => !f.modpack.trim().is_empty(),
                2 => !f.mrpack.trim().is_empty(),
                _ => true,
            };
            ui.horizontal(|ui| {
                if ui.add_enabled(valid && !busy, primary(tr("Criar servidor", "Create server"), p)).clicked() {
                    start = true;
                }
                if ui.add_enabled(!busy, ghost(tr("Cancelar", "Cancel"), p)).clicked() {
                    cancel = true;
                }
                if busy {
                    ui.add(egui::Spinner::new().color(p.accent));
                    let t = self.srv.create_progress.lock().map(|g| g.clone()).unwrap_or_default();
                    ui.label(RichText::new(if t.is_empty() { tr("Montando o servidor…", "Setting up server…").to_string() } else { t }).size(12.5).color(p.muted));
                }
            });
            note(ui, p, &self.srv.create_msg);
        });
        if cancel {
            self.srv.creating = false;
            self.srv.create_msg = None;
        }
        if start {
            let f = &self.srv.form;
            let source = ["profile", "modrinth", "mrpack", "blank"][f.source];
            let mut args = json!({
                "source": source,
                "name": f.name.trim(),
                "mode": if f.docker { "docker" } else { "native" },
                "ram_gb": f.ram,
                "host_only": f.host_only,
                "port": f.port.trim().parse::<u64>().unwrap_or(25565),
                "accept_eula": f.eula,
                "autostart": f.autostart,
            });
            match f.source {
                0 => {
                    args["profile"] = json!(profile_dir);
                    if f.profile == 0 {
                        if let Some((mc,loader)) = &f.pack_version {
                            if !mc.is_empty() { args["mc_version"] = json!(mc); }
                            if matches!(loader.as_str(),"fabric"|"forge"|"neoforge"|"vanilla") { args["loader"] = json!(loader); }
                        }
                    }
                    if !f.world.is_empty() {
                        args["world"] = json!(f.world);
                    }
                }
                1 => {
                    let m = f.modpack.trim().trim_end_matches('/');
                    args["modpack"] = json!(m.rsplit('/').next().unwrap_or(m));
                    if !f.mc.trim().is_empty() {
                        args["mc_version"] = json!(f.mc.trim());
                    }
                }
                2 => args["mrpack_path"] = json!(f.mrpack.trim()),
                _ => {
                    args["mc_version"] = json!(f.mc);
                    args["loader"] = json!(LOADERS[f.loader]);
                }
            }
            let env = minecraft::resolve_env(&self.prefs());
            let prog = self.srv.create_progress.clone();
            if let Ok(mut g) = prog.lock() {
                g.clear();
            }
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let pr = prog.clone();
                let report = move |m: String| {
                    if let Ok(mut g) = pr.lock() {
                        *g = m;
                    }
                };
                let _ = tx.send(hosting::create_server(&env, &args, &report));
            });
            self.srv.create_rx = Some(rx);
            self.srv.create_msg = None;
        }
    }

    fn srv_detail(&mut self, ui: &mut egui::Ui, p: &Palette, cfg: &ServerCfg, width: f32) {
        let h = hosting::handle(&cfg.dir);
        self.srv.panels.select(cfg);
        let st = h.state();
        let running = h.is_running();
        let mut msg: Option<(bool, String)> = None;
        let mut ask_ai = false;
        card(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&cfg.name).strong().size(18.0));
                let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 5.0, state_color(&st, p));
                ui.label(RichText::new(st.label()).color(state_color(&st, p)).strong());
            });
            let facts = vec![
                format!("{} {}", if cfg.loader == "vanilla" { "Vanilla".to_string() } else { loader_label(&cfg.loader).to_string() }, cfg.mc_version),
                format!("{} GB de RAM", cfg.ram_gb),
                format!("porta {}", cfg.port),
                cfg.mode_label().to_string(),
            ];
            self.srv.panels.metrics(ui, cfg, p);
            ui.label(RichText::new(facts.join("  ·  ")).color(p.muted).size(13.0));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if !running {
                    if ui.add(primary(tr("▶  Ligar", "▶  Start"), p)).clicked() {
                        msg = Some(match hosting::start_server(&cfg.dir) {
                            Ok(()) => (true, "Ligando… acompanhe no console abaixo.".into()),
                            Err(e) => (false, e),
                        });
                    }
                } else {
                    let stopping = matches!(st, State::Stopping);
                    if ui.add_enabled(!stopping, egui::Button::new(RichText::new(tr("⏹  Desligar", "⏹  Stop")).color(p.on_danger).strong()).fill(p.danger).min_size(Vec2::new(0.0, 32.0)).corner_radius(16)).clicked() {
                        msg = Some(match hosting::stop_server(&cfg.dir) {
                            Ok(()) => (true, tr("Salvando o mundo e desligando…", "Saving world and stopping…").into()),
                            Err(e) => (false, e),
                        });
                    }
                    if ui.add_enabled(!stopping, ghost(tr("🔄  Reiniciar", "🔄  Restart"), p)).clicked() {
                        let d = cfg.dir.clone();
                        std::thread::spawn(move || {
                            let _ = hosting::restart_server(&d);
                        });
                        msg = Some((true, tr("Reiniciando…", "Restarting…").into()));
                    }
                }
                if ui.add(ghost(tr("📂  Abrir pasta", "📂  Open folder"), p)).clicked() {
                    minecraft::open_folder(&cfg.dir.to_string_lossy());
                }
                if ui.add(ghost(tr("💬  Pedir ajuda à IA", "💬  Ask AI for help"), p)).on_hover_text("Manda o estado e o fim do console para a IA do chat").clicked() {
                    ask_ai = true;
                }
                if !running {
                    if self.srv.confirm_remove.as_ref() == Some(&cfg.dir) {
                        if ui.add(egui::Button::new(RichText::new(tr("Tirar da lista (a pasta fica)", "Remove from list (keep folder)")).color(p.danger)).min_size(Vec2::new(0.0, 30.0))).clicked() {
                            hosting::unregister(&cfg.dir);
                            // Folders inside the servers folder are found again by scanning: hide them by renaming the settings file.
                            let _ = std::fs::rename(cfg.dir.join(hosting::CFG_FILE), cfg.dir.join(format!("{}.removido", hosting::CFG_FILE)));
                            self.srv.confirm_remove = None;
                            self.srv.selected = None;
                            self.srv.listed_at = None;
                        }
                    } else if ui.add(ghost(tr("Remover", "Remove"), p)).clicked() {
                        self.srv.confirm_remove = Some(cfg.dir.clone());
                    }
                }
            });
            if let Some(hint) = h.hint() {
                ui.add_space(4.0);
                ui.label(RichText::new(format!("⚠ {hint}")).color(p.danger).size(13.0));
            }
            if !hosting::eula_accepted(&cfg.dir) {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Para ligar, aceite o EULA do Minecraft:").color(p.danger).size(13.0));
                    if ui.link("ler").clicked() {
                        hosting::open_url(EULA_URL);
                    }
                    if ui.small_button(tr("Concordo com o EULA", "I agree to the EULA")).clicked() {
                        msg = Some(match hosting::edit_settings(&cfg.dir, &json!({"accept_eula": true})) {
                            Ok(_) => (true, tr("EULA aceito.", "EULA accepted.").into()),
                            Err(e) => (false, e),
                        });
                        self.srv.edit = None;
                    }
                });
            }
        });
        if let Some(m) = msg {
            self.srv.settings_msg = Some(m);
            self.srv.listed_at = None;
        }
        note(ui, p, &self.srv.settings_msg);
        ui.add_space(8.0);

        // How friends join + players
        let players = h.players();
        card(ui, p, |ui| {
            ui.label(RichText::new(tr("Como os amigos entram", "How friends can join")).strong().size(16.0));
            ui.label(RichText::new("No Minecraft: Multijogador > Adicionar servidor > cole o endereço. Eles precisam da mesma versão e dos mesmos mods.").size(12.5).color(p.muted));
            ui.add_space(4.0);
            let lan_ip = self
                .srv
                .diag
                .as_ref()
                .and_then(|d| d["localIp"].as_str().map(|s| s.to_string()))
                .or_else(|| net::local_ip().map(|i| i.to_string()));
            copy_row(ui, p, tr("Na mesma casa (Wi-Fi):", "At home (Wi-Fi):"), lan_ip.map(|i| if cfg.port == 25565 { i } else { format!("{i}:{}", cfg.port) }));
            let internet = if !cfg.public_address.is_empty() {
                Some(cfg.public_address.clone())
            } else {
                self.srv.diag.as_ref().and_then(|d| d["internetAddress"].as_str().map(|s| s.to_string()))
            };
            ui.horizontal(|ui| {
                copy_row(ui, p, tr("De qualquer lugar:", "From anywhere:"), internet.clone());
                if internet.is_none() && ui.link("descobrir na aba Conexão e portas").clicked() {
                    self.srv.tab = SrvTab::Network;
                }
            });
            ui.add_space(4.0);
            ui.label(RichText::new(if players.is_empty() { tr("Ninguém online agora.", "Nobody online right now.").to_string() } else { format!("Online ({}): {}", players.len(), players.join(", ")) }).size(13.0));
        });
        ui.add_space(8.0);

        let env = minecraft::resolve_env(&self.prefs());
        let clients = if matches!(cfg.loader.as_str(),"fabric"|"forge"|"neoforge") { self.port_sources() } else { vec![] };
        if self.srv.panels.show(ui, p, cfg, env, &clients) {
            self.srv.listed_at = None;
            self.srv.edit = None;
        }
        ui.add_space(8.0);

        // Console (virtualized for smooth 60+ FPS even with 3,000 log lines)
        card(ui, p, |ui| {
            let lines = h.tail(3000);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Console").strong().size(16.0));
                ui.label(RichText::new(format!("{} {}", h.log_len(), tr("linha(s)", "line(s)"))).size(12.0).color(p.muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !lines.is_empty() && ui.small_button(tr("Copiar log", "Copy log")).clicked() {
                        ui.ctx().copy_text(lines.join("\n"));
                    }
                });
            });
            egui::Frame::new().fill(p.bg).stroke(Stroke::new(1.0_f32, p.border_soft)).corner_radius(8).inner_margin(8).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if lines.is_empty() {
                    ui.label(RichText::new(tr("O console aparece aqui quando o servidor ligar.", "The console appears here once the server starts.")).monospace().size(12.0).color(p.muted));
                } else {
                    let row_h = 16.5_f32;
                    egui::ScrollArea::vertical()
                        .id_salt("srv_console")
                        .max_height(340.0)
                        .stick_to_bottom(true)
                        .auto_shrink([false, false])
                        .show_rows(ui, row_h, lines.len(), |ui, range| {
                            ui.spacing_mut().item_spacing.y = 1.5;
                            for l in &lines[range] {
                                let c = if l.starts_with("[Packpilot]") {
                                    p.accent
                                } else if l.contains("ERROR") || l.contains("Exception") {
                                    p.danger
                                } else if l.contains("WARN") {
                                    p.warning
                                } else {
                                    p.secondary
                                };
                                let resp = ui.add(
                                    egui::Label::new(RichText::new(l).monospace().size(11.5).color(c))
                                        .truncate(),
                                );
                                if l.len() > 110 {
                                    resp.on_hover_text(l);
                                }
                            }
                        });
                }
            });
            ui.add_space(4.0);
            let mut send: Option<String> = None;
            ui.horizontal(|ui| {
                let r = ui.add_enabled(running, egui::TextEdit::singleline(&mut self.srv.console_input).hint_text(tr("comando (ex.: op SeuNick, whitelist add Amigo, say Olá)", "command (e.g. op YourName, whitelist add Friend, say Hello)")).desired_width(width - 170.0));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.add_enabled(running, ghost(tr("Enviar", "Send"), p)).clicked() || enter) && !self.srv.console_input.trim().is_empty() {
                    send = Some(std::mem::take(&mut self.srv.console_input));
                    r.request_focus();
                }
            });
            ui.horizontal_wrapped(|ui| {
                for (label, cmd) in [(tr("Quem está online", "Who is online"), "list"), (tr("Salvar o mundo", "Save world"), "save-all"), (tr("Virar dia", "Set daytime"), "time set day"), (tr("Tirar a chuva", "Clear weather"), "weather clear")] {
                    if ui.add_enabled(running, egui::Button::new(RichText::new(label).size(12.0)).corner_radius(12)).clicked() {
                        send = Some(cmd.to_string());
                    }
                }
            });
            if let Some(c) = send {
                if let Err(e) = hosting::send_command(&cfg.dir, &c) {
                    self.srv.settings_msg = Some((false, e));
                }
            }
        });
        ui.add_space(8.0);
        self.srv_settings_card(ui, p, cfg, running);
        if ask_ai {
            let st = hosting::status_json(cfg, 80);
            let lines: Vec<String> = st["console"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
            let msg = format!(
                "Me ajuda com o meu servidor \"{}\" ({} {}, modo {}, {} GB de RAM, porta {}). Estado: {}.{}\nFim do console:\n```\n{}\n```",
                cfg.name,
                cfg.loader,
                cfg.mc_version,
                cfg.mode_label(),
                cfg.ram_gb,
                cfg.port,
                st["stateText"].as_str().unwrap_or(""),
                st["hint"].as_str().map(|h| format!(" Aviso: {h}")).unwrap_or_default(),
                lines.join("\n")
            );
            self.view = View::Chat;
            self.send(msg);
        }
    }

    fn srv_settings_card(&mut self, ui: &mut egui::Ui, p: &Palette, cfg: &ServerCfg, running: bool) {
        if self.srv.edit.as_ref().map(|e| e.dir != cfg.dir).unwrap_or(true) {
            self.srv.edit = Some(SettingsForm::load(cfg));
        }
        let mut save = false;
        let mut login_change: Option<bool> = None;
        let total = self.srv.total_ram;
        let mut login = self.srv.launch_login.unwrap_or(false);
        let e = self.srv.edit.as_mut().unwrap();
        card(ui, p, |ui| {
            egui::CollapsingHeader::new(RichText::new(tr("Configurações do servidor", "Server settings")).strong().size(16.0)).id_salt("srv_settings").default_open(false).show(ui, |ui| {
                egui::Grid::new("srv_set_grid").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    ui.label(tr("Mensagem (MOTD)", "Message (MOTD)"));
                    ui.add(egui::TextEdit::singleline(&mut e.motd).desired_width(320.0));
                    ui.end_row();
                    ui.label(tr("Memória RAM", "RAM"));
                    ui.add(egui::Slider::new(&mut e.ram, 2..=total.saturating_sub(2).max(4).min(32)).suffix(" GB"));
                    ui.end_row();
                    ui.label(tr("Perfil da JVM", "JVM profile"));
                    let profiles = [("default",tr("Padrão (G1GC)", "Default (G1GC)")),("aikar","Aikar (G1GC)"),("zgc",tr("ZGC geracional (Java 21+)", "Generational ZGC (Java 21+)"))];
                    let selected = profiles.iter().find(|(id,_)| *id == e.jvm_profile).unwrap_or(&profiles[0]).1;
                    egui::ComboBox::from_id_salt("jvm_profile").selected_text(selected).show_ui(ui, |ui| {
                        for (id,label) in profiles { ui.selectable_value(&mut e.jvm_profile, id.into(), label); }
                    });
                    ui.end_row();
                    ui.label(tr("Jogadores no máximo", "Max players"));
                    ui.add(egui::TextEdit::singleline(&mut e.max_players).desired_width(60.0));
                    ui.end_row();
                    ui.label(tr("Dificuldade", "Difficulty"));
                    egui::ComboBox::from_id_salt("srv_diff").selected_text(match e.difficulty.as_str() {
                        "peaceful" => tr("Pacífico", "Peaceful"),
                        "easy" => tr("Fácil", "Easy"),
                        "hard" => tr("Difícil", "Hard"),
                        _ => "Normal",
                    }).show_ui(ui, |ui| {
                        for (v, l) in [("peaceful", tr("Pacífico", "Peaceful")), ("easy", tr("Fácil", "Easy")), ("normal", "Normal"), ("hard", tr("Difícil", "Hard"))] {
                            ui.selectable_value(&mut e.difficulty, v.to_string(), l);
                        }
                    });
                    ui.end_row();
                    ui.label(tr("Modo de jogo", "Game mode"));
                    egui::ComboBox::from_id_salt("srv_gm").selected_text(match e.gamemode.as_str() {
                        "creative" => tr("Criativo", "Creative"),
                        "adventure" => tr("Aventura", "Adventure"),
                        "spectator" => tr("Espectador", "Spectator"),
                        _ => tr("Sobrevivência", "Survival"),
                    }).show_ui(ui, |ui| {
                        for (v, l) in [("survival", tr("Sobrevivência", "Survival")), ("creative", tr("Criativo", "Creative")), ("adventure", tr("Aventura", "Adventure"))] {
                            ui.selectable_value(&mut e.gamemode, v.to_string(), l);
                        }
                    });
                    ui.end_row();
                    ui.label(tr("Distância de visão", "View distance"));
                    ui.add(egui::Slider::new(&mut e.view_distance, 4..=20).suffix(" chunks"));
                    ui.end_row();
                    ui.label(tr("Porta", "Port"));
                    ui.add(egui::TextEdit::singleline(&mut e.port).desired_width(70.0));
                    ui.end_row();
                });
                ui.checkbox(&mut e.pvp, "PvP (jogadores podem se atacar)");
                ui.checkbox(&mut e.whitelist, "Só quem está na lista branca entra (whitelist)");
                ui.checkbox(&mut e.online_mode, "Só contas originais (online-mode)");
                ui.add_space(4.0);
                ui.checkbox(&mut e.auto_restart, tr("Religar sozinho se cair", "Automatically restart after a crash"));
                ui.checkbox(&mut e.autostart, "Ligar sozinho quando o Packpilot abrir");
                ui.checkbox(&mut e.upnp, "Abrir a porta no roteador toda vez que ligar (UPnP)");
                if ui.checkbox(&mut login, "Abrir o Packpilot junto com o computador").changed() {
                    login_change = Some(login);
                }
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::tr("Endereço para os amigos (Playit ou outro)", "Address for friends (Playit or another service)"));
                    ui.add(egui::TextEdit::singleline(&mut e.public_address).hint_text("ex.: algo.joinmc.link").desired_width(240.0));
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(primary(tr("Salvar", "Save"), p)).clicked() {
                        save = true;
                    }
                    if running {
                        ui.label(RichText::new("Reinicie o servidor para aplicar.").size(12.0).color(p.muted));
                    }
                });
            });
        });
        if let Some(on) = login_change {
            match hosting::set_launch_at_login(on) {
                Ok(()) => self.srv.launch_login = Some(on),
                Err(err) => self.srv.settings_msg = Some((false, err)),
            }
        }
        if save {
            let e = self.srv.edit.as_ref().unwrap();
            let args = json!({
                "ram_gb": e.ram,
                "jvm_profile": e.jvm_profile,
                "port": e.port.trim().parse::<u64>().unwrap_or(cfg.port as u64),
                "auto_restart": e.auto_restart,
                "autostart": e.autostart,
                "upnp": e.upnp,
                "public_address": e.public_address,
                "properties": {
                    "motd": e.motd,
                    "max-players": e.max_players.trim().parse::<u32>().unwrap_or(20).to_string(),
                    "difficulty": e.difficulty,
                    "gamemode": e.gamemode,
                    "pvp": e.pvp.to_string(),
                    "white-list": e.whitelist.to_string(),
                    "online-mode": e.online_mode.to_string(),
                    "view-distance": e.view_distance.to_string(),
                }
            });
            self.srv.settings_msg = Some(match hosting::edit_settings(&cfg.dir, &args) {
                Ok(_) => (true, if running { "Salvo. Reinicie o servidor para aplicar.".into() } else { tr("Salvo.", "Saved.").into() }),
                Err(err) => (false, err),
            });
            self.srv.listed_at = None;
            self.srv.edit = None;
        }
    }

    // ------------------------------------------------------------------ play without a server

    fn srv_lan_tab(&mut self, ui: &mut egui::Ui, p: &Palette, _width: f32) {
        if self.detection.is_none() {
            self.detection = Some(minecraft::detect_profiles(&minecraft::resolve_env(&self.prefs())));
            self.installed = None;
        }
        let profiles: Vec<(String, String, String, String)> = self
            .detection
            .as_ref()
            .map(|d| {
                d.profiles
                    .iter()
                    .filter(|pr| pr.loader != "vanilla")
                    .map(|pr| (pr.title(), pr.mods_dir.clone(), pr.mc_version.clone().unwrap_or_default(), pr.loader.clone()))
                    .collect()
            })
            .unwrap_or_default();
        if self.srv.lan_profile >= profiles.len() {
            self.srv.lan_profile = 0;
        }
        let busy = self.srv.lan_rx.is_some();
        let mut go = false;
        card(ui, p, |ui| {
            step_title(ui, "1.", tr("Em qual modpack?", "Which modpack?"));
            if profiles.is_empty() {
                ui.label(RichText::new("Não achei perfis com Fabric, Forge ou NeoForge. Crie um no chat (ex.: \"instala o Fabric 1.21.1\").").color(p.muted));
            } else {
                egui::ComboBox::from_id_salt("lan_prof").width(ui.available_width()).selected_text(profiles[self.srv.lan_profile].0.clone()).show_ui(ui, |ui| {
                    for (i, pr) in profiles.iter().enumerate() {
                        ui.selectable_value(&mut self.srv.lan_profile, i, &pr.0);
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!busy, primary(tr("Colocar o e4mc neste modpack", "Add e4mc to this modpack"), p)).clicked() {
                        go = true;
                    }
                    if busy {
                        ui.add(egui::Spinner::new().color(p.accent));
                        ui.label(RichText::new(tr("Baixando do Modrinth…", "Downloading from Modrinth…")).size(12.5).color(p.muted));
                    }
                });
                ui.label(RichText::new("O e4mc é um mod gratuito que abre o seu mundo na internet sem servidor e sem abrir porta. Só quem hospeda precisa dele; os amigos só precisam do mesmo modpack.").size(12.0).color(p.muted));
            }
            match &self.srv.lan_result {
                Some(Ok(v)) => {
                    let inst: Vec<String> = v["installed"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
                    ui.add_space(4.0);
                    ui.label(RichText::new(if inst.is_empty() { "O e4mc já estava neste modpack.".to_string() } else { format!("Instalado: {}", inst.join(", ")) }).color(p.accent));
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e).color(p.danger));
                }
                None => {}
            }
        });
        if go {
            let (_, mods_dir, mc, loader) = profiles[self.srv.lan_profile].clone();
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(hosting::install_lan_mod(Path::new(&mods_dir), &mc, &loader));
            });
            self.srv.lan_rx = Some(rx);
            self.srv.lan_result = None;
        }
        ui.add_space(8.0);
        card(ui, p, |ui| {
            step_title(ui, "2.", tr("Como jogar junto", "How to play together"));
            for (n, t) in [
                ("1", "Abra o Minecraft com esse modpack e entre no seu mundo."),
                ("2", "Aperte Esc > \"Abrir para LAN\" > \"Iniciar mundo em LAN\"."),
                ("3", "No chat aparece um endereço que termina em e4mc.link: clique nele para copiar."),
                ("4", "Mande para os amigos. Eles vão em Multijogador > Conexão direta e colam o endereço."),
            ] {
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new(n).strong().color(p.accent));
                    ui.add(egui::Label::new(t).wrap());
                });
            }
            ui.add_space(4.0);
            ui.label(RichText::new("Quer que o mundo fique ligado mesmo quando você não está jogando, ou usar outro computador (como um Mac) só de servidor? Use \"Meus servidores\".").size(12.5).color(p.muted));
        });
    }

    // ------------------------------------------------------------------ connection

    fn srv_network_tab(&mut self, ui: &mut egui::Ui, p: &Palette, _width: f32) {
        let cfg = self.selected_cfg();
        let port = cfg.as_ref().map(|c| c.port).unwrap_or(hosting::DEFAULT_PORT);
        if self.srv.diag.as_ref().is_some_and(|d| d["port"] != port) {
            self.srv.diag = None;
            self.srv.test_addr.clear();
        }
        if self.srv.diag.is_none() && self.srv.diag_rx.is_none() {
            self.srv_diagnose(port);
        }
        let diagnosing = self.srv.diag_rx.is_some();
        let acting = self.srv.action_rx.is_some();
        let d = self.srv.diag.clone().unwrap_or(Value::Null);
        let verdict = d["verdict"].as_str().unwrap_or("");
        let local = d["localIp"].as_str().unwrap_or("?").to_string();
        let router = d["routerIp"].as_str().unwrap_or("").to_string();
        let mut rerun = false;
        // Result
        card(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(crate::i18n::fmt!("Sua conexão (porta {port})", "Your connection (port {port})")).strong().size(16.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add_enabled(!diagnosing, ghost(tr("Testar de novo", "Test again"), p)).clicked() {
                        rerun = true;
                    }
                    if diagnosing {
                        ui.add(egui::Spinner::new().color(p.accent));
                    }
                });
            });
            if d.is_null() {
                ui.label(RichText::new("Testando o roteador e a internet…").color(p.muted));
                return;
            }
            let upnp_ok = d["upnp"].as_bool() == Some(true);
            let (title, color) = match verdict {
                "router_ok" if upnp_ok => ("Dá para abrir a porta no roteador", p.accent),
                "router_ok" => ("Sem CGNAT: o redirecionamento manual no roteador funciona", p.accent),
                "cgnat" if d["publicIpv6"].is_string() => ("CGNAT no IPv4 · IPv6 disponível", p.accent),
                "cgnat" => ("CGNAT no IPv4 · veja as alternativas abaixo", p.danger),
                "double_nat" => (tr("Há dois roteadores no caminho", "Two routers detected"), p.warning),
                _ => ("Não deu para confirmar o tipo de conexão", p.warning),
            };
            ui.label(RichText::new(title).strong().color(color).size(15.0));
            ui.add(egui::Label::new(RichText::new(d["advice"].as_str().unwrap_or("")).size(13.0)).wrap());
            ui.add_space(4.0);
            if let Some(ip) = d["publicIpv6"].as_str() {
                let addr = format!("[{ip}]:{port}");
                ui.horizontal_wrapped(|ui| {
                    ui.monospace(&addr);
                    if ui.button(tr("Copiar IPv6", "Copy IPv6")).clicked() { ui.ctx().copy_text(addr); }
                });
            }
            if d["historyError"] == true { ui.label(crate::i18n::tr("Não consegui salvar o histórico desta verificação.", "Could not save the results of this check.")); }
            let listener = &d["listener"];
            egui::Grid::new("net_grid").num_columns(2).spacing([14.0, 4.0]).show(ui, |ui| {
                let row = |ui: &mut egui::Ui, k: &str, v: String, c: Option<Color32>| {
                    ui.label(RichText::new(k).color(p.muted).size(12.5));
                    let mut t = RichText::new(v).size(12.5);
                    if let Some(c) = c {
                        t = t.color(c);
                    }
                    ui.add(egui::Label::new(t).wrap());
                    ui.end_row();
                };
                row(ui, tr("Este computador na rede", "This computer on the network"), local.clone(), None);
                row(ui, tr("Roteador", "Router"), if router.is_empty() { "?".into() } else { router.clone() }, None);
                let upnp_text = d["upnpText"].as_str().unwrap_or("");
                row(ui, tr("Pedido automático (UPnP)", "Automatic request (UPnP)"), format!("{}: {upnp_text}", if upnp_ok { "sim" } else { "não" }), None);
                if let Some(m) = d["routerMapping"].as_object() {
                    row(ui, tr("Redirecionamento no roteador", "Router port forwarding"), format!("porta {port} -> {}:{}", m.get("internalClient").and_then(|v| v.as_str()).unwrap_or("?"), m.get("internalPort").map(|v| v.to_string()).unwrap_or_default()), None);
                }
                let wan = d["routerWanText"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .or_else(|| d["routerWanIp"].as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "?".into());
                row(ui, "Endereço do roteador na internet", wan, None);
                row(ui, tr("Seu endereço na internet", "Your internet address"), d["publicIp"].as_str().unwrap_or("?").into(), None);
                if !listener.is_null() {
                    let c = match listener["kind"].as_str() {
                        Some("none") => p.danger,
                        _ if listener["onlyLoopback"].as_bool() == Some(true) => p.danger,
                        _ => p.accent,
                    };
                    row(ui, &format!("Porta {port} neste computador"), listener["text"].as_str().unwrap_or("").into(), Some(c));
                }
            });
        });
        if rerun {
            self.srv.diag = None;
            self.srv_diagnose(port);
        }
        ui.add_space(8.0);
        let mut action: Option<u8> = None;
        // Step 1: router
        card(ui, p, |ui| {
            step_title(ui, "1.", "Abrir a porta no roteador (o jeito mais estável)");
            if verdict == "cgnat" {
                ui.label(RichText::new("Com CGNAT isso não funciona: pule para o Playit abaixo (ou peça um IP público à operadora).").size(12.5).color(p.muted));
            } else if !d.is_null() && d["upnp"].as_bool() != Some(true) {
                ui.add(egui::Label::new(RichText::new(d["manualForwardNote"].as_str().unwrap_or("")).size(12.5)).wrap());
            }
            ui.horizontal(|ui| {
                if ui.add_enabled(!acting, primary(tr("Abrir porta automaticamente", "Open port automatically"), p)).clicked() {
                    action = Some(1);
                }
                if !router.is_empty() && ui.add(ghost(tr("Abrir página do roteador", "Open router page"), p)).clicked() {
                    hosting::open_url(&format!("http://{router}"));
                }
            });
            egui::CollapsingHeader::new("Passo a passo para abrir manualmente").id_salt("router_steps").default_open(!d.is_null() && d["upnp"].as_bool() != Some(true) && verdict != "cgnat").show(ui, |ui| {
                let steps = [
                    format!("No navegador, abra http://{} (o endereço do roteador).", if router.is_empty() { "192.168.0.1" } else { &router }),
                    "Entre com o usuário e a senha do roteador (normalmente estão na etiqueta embaixo dele).".to_string(),
                    "Procure \"Encaminhamento de porta\", \"Port Forwarding\", \"Servidor virtual\" ou \"NAT\" (às vezes dentro de \"Avançado\").".to_string(),
                    format!("Crie uma regra: nome Minecraft, protocolo TCP, porta externa {port}, porta interna {port}, IP interno {local}."),
                    format!("Para o IP {local} nunca mudar: em \"DHCP\" / \"Reserva de endereço\", reserve esse IP para este computador."),
                    "Salve, volte aqui e use \"Testar de fora\" (passo 3).".to_string(),
                ];
                for (i, s) in steps.iter().enumerate() {
                    ui.horizontal_top(|ui| {
                        ui.label(RichText::new(format!("{}", i + 1)).strong().color(p.accent));
                        ui.add(egui::Label::new(s.as_str()).wrap());
                    });
                }
                ui.label(RichText::new("Se o roteador da operadora não tiver essa opção, peça a ela para colocar o modem em \"modo bridge\" ou liberar a porta — ou use o Playit.").size(12.0).color(p.muted));
            });
        });
        ui.add_space(8.0);
        // Step 2: firewall
        card(ui, p, |ui| {
            step_title(ui, "2.", "Liberar no firewall do computador");
            if cfg!(windows) {
                let fw = &d["firewall"];
                let covered = fw["covered"].as_bool() == Some(true);
                if d.is_null() {
                    ui.label(RichText::new(tr("Lendo as regras do firewall…", "Reading firewall rules…")).color(p.muted));
                } else {
                    ui.add(egui::Label::new(RichText::new(fw["text"].as_str().unwrap_or("")).size(12.5).color(if covered { p.accent } else { p.text })).wrap());
                }
                let rules: Vec<&Value> = fw["portRules"].as_array().into_iter().flatten().chain(fw["programRules"].as_array().into_iter().flatten()).collect();
                if !rules.is_empty() {
                    egui::CollapsingHeader::new(format!("Regras que já existem ({})", rules.len())).id_salt("fw_rules").show(ui, |ui| {
                        for r in rules {
                            let who = r["program"].as_str().map(|s| s.to_string()).unwrap_or_else(|| format!("porta {}", r["localPort"].as_str().unwrap_or("?")));
                            let mut flags = Vec::new();
                            if r["enabled"].as_bool() != Some(true) {
                                flags.push("desativada");
                            }
                            if r["programExists"].as_bool() == Some(false) {
                                flags.push("programa não existe mais");
                            }
                            if r["coversThisNetwork"].as_bool() != Some(true) {
                                flags.push("não vale para esta rede");
                            }
                            let action_s = if r["action"].as_str() == Some("Block") { "bloqueia" } else { "libera" };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "• {} — {action_s}, redes: {}, {who}{}",
                                        r["name"].as_str().unwrap_or(""),
                                        r["profiles"].as_str().unwrap_or(""),
                                        if flags.is_empty() { String::new() } else { format!(" ({})", flags.join(", ")) }
                                    ))
                                    .size(12.0),
                                )
                                .wrap(),
                            );
                        }
                    });
                }
                if !d.is_null() && !covered && fw["blockedBy"].as_array().map(|a| a.is_empty()).unwrap_or(true) {
                    if ui.add_enabled(!acting, primary(tr("Liberar no firewall do Windows", "Allow through Windows Firewall"), p)).clicked() {
                        action = Some(2);
                    }
                    ui.label(RichText::new("Cria uma regra para a porta (qualquer programa, inclusive Docker), nas redes Pública, Particular e Domínio. O Windows pede permissão numa janela: clique em Sim.").size(12.0).color(p.muted));
                }
            } else {
                ui.label(RichText::new("No Mac o firewall vem desligado. Se estiver ligado, na primeira vez que o servidor abrir o Mac pergunta: clique em Permitir.").size(12.5));
            }
        });
        ui.add_space(8.0);
        // Step 3: outside test
        card(ui, p, |ui| {
            step_title(ui, "3.", tr("Testar de fora da sua casa", "Test from outside your home"));
            ui.label(RichText::new("Primeiro o Packpilot confere se o servidor está ligado neste computador; depois um serviço da internet tenta entrar nele (se o resultado guardado for antigo, ele pergunta de novo).").size(12.5).color(p.muted));
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.srv.test_addr).hint_text(tr("endereço (IP público ou do Playit)", "address (public IP or Playit)")).desired_width(300.0));
                let label = if self.srv.tested { tr("Testar de novo", "Test again") } else { tr("Testar de fora", "Test externally") };
                if ui.add_enabled(!acting && !self.srv.test_addr.trim().is_empty(), primary(label, p)).clicked() {
                    action = Some(3);
                }
            });
        });
        // Technical details: every step of the check, to copy into a support message.
        let mut log_lines: Vec<String> = d["log"]
            .as_array()
            .map(|a| a.iter().filter_map(|l| l.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        if !self.srv.action_log.is_empty() {
            if !log_lines.is_empty() {
                log_lines.push("--- Última ação (abrir porta) ---".into());
            }
            log_lines.extend(self.srv.action_log.iter().cloned());
        }
        if !log_lines.is_empty() {
            ui.add_space(8.0);
            card(ui, p, |ui| {
                egui::CollapsingHeader::new(tr("Detalhes técnicos (log)", "Technical details (log)")).id_salt("net_log").show(ui, |ui| {
                    let text = log_lines.join("\n");
                    if ui.small_button(tr("Copiar log", "Copy log")).clicked() {
                        ui.ctx().copy_text(text.clone());
                    }
                    ui.label(RichText::new(&text).monospace().size(11.0).color(p.secondary));
                    ui.label(RichText::new("Também fica salvo em logs/rede.log, na pasta de dados do Packpilot.").size(11.5).color(p.muted));
                });
            });
        }
        ui.add_space(8.0);
        card(ui,p,|ui| {
            ui.collapsing("Histórico da rede · últimas 10 verificações", |ui| {
                let rows = self.srv.history.get_or_insert_with(net::v2::history);
                if rows.is_empty() { ui.label(crate::i18n::tr("Ainda não há verificações salvas.", "No checks saved yet.")); }
                for row in rows {
                    let flag = |key:&str| match row[key].as_bool() {Some(true)=>"sim",Some(false)=>"não",None=>"—"};
                    let nat = match row["verdict"].as_str() {Some("cgnat")=>"CGNAT",Some("router_ok")=>tr("Sem CGNAT", "No CGNAT"),Some("double_nat")=>tr("NAT duplo", "Double NAT"),_=>tr("NAT indefinido", "Unknown NAT")};
                    ui.strong(format!("{} · porta {} · {nat}",crate::backup::format_age(row["timestamp"].as_u64().unwrap_or_default()),row["port"]));
                    ui.label(format!("IPv4 {} · IPv6 {}",row["ipv4"].as_str().unwrap_or("—"),row["ipv6"].as_str().unwrap_or("—")));
                    ui.small(format!("UPnP {} · Firewall {} · Escuta local {} · Acesso externo {}",flag("upnp"),flag("firewall"),flag("listening"),flag("reachable")));
                    ui.separator();
                }
                ui.small(crate::i18n::tr("Um traço indica que o resultado não está disponível. O teste de fora é manual.", "A dash means no result is available. Run the external test manually."));
            });
        });
        // Playit
        let playit = d["playitInstalled"].as_bool() == Some(true);
        card(ui, p, |ui| {
            step_title(ui, "⭐", "Alternativas para jogar com CGNAT");
            ui.strong(tr("Mundo aberto para LAN", "World open to LAN"));
            if ui.button(tr("Jogar sem servidor com e4mc", "Play without a server using e4mc")).clicked() { self.srv.tab = SrvTab::Lan; }
            ui.strong(tr("Rede privada com Tailscale ou ZeroTier", "Private network with Tailscale or ZeroTier"));
            ui.label(crate::i18n::tr("Instalem o mesmo aplicativo, entrem na mesma rede e autorizem os dispositivos dos amigos. Compartilhe o IP da rede privada com a porta do servidor.", "Install the same app, join the same network and approve your friends' devices. Share the private IP and server port."));
            for addr in d["mesh"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                ui.monospace(format!("{addr}:{port}"));
            }
            ui.separator();
            ui.strong(tr("Túnel com Playit", "Playit tunnel"));
            ui.label(RichText::new("O Playit é um túnel gratuito: os amigos entram por um endereço do Playit e ele leva até o seu computador, sem abrir porta. Ele roda em segundo plano e liga junto com o computador.").size(12.5));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if playit {
                    ui.label(RichText::new(tr("Playit instalado.", "Playit installed.")).color(p.accent));
                } else if ui.add_enabled(!acting, primary(tr("Instalar o Playit (oficial)", "Install Playit (official)"), p)).clicked() {
                    action = Some(4);
                }
                if ui.add(ghost(tr("Abrir o site do Playit", "Open Playit website"), p)).clicked() {
                    hosting::open_url("https://playit.gg/account/agents");
                }
            });
            for (i, s) in [
                "Instale e entre (ou crie uma conta grátis) quando ele abrir o site.".to_string(),
                "Ligue este computador ao Playit (\"Add agent\") seguindo o site.".to_string(),
                format!("Crie um túnel \"Minecraft Java\" para o endereço local 127.0.0.1 e a porta {port}."),
                "Copie o endereço que aparece e cole abaixo: ele vira o endereço dos amigos.".to_string(),
            ]
            .iter()
            .enumerate()
            {
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new(format!("{}", i + 1)).strong().color(p.accent));
                    ui.add(egui::Label::new(s.as_str()).wrap());
                });
            }
            if let Some(c) = &cfg {
                ui.horizontal(|ui| {
                    if self.srv.playit_addr.is_empty() && !c.public_address.is_empty() {
                        self.srv.playit_addr = c.public_address.clone();
                    }
                    ui.add(egui::TextEdit::singleline(&mut self.srv.playit_addr).hint_text(tr("endereço do Playit", "Playit address")).desired_width(260.0));
                    if ui.add(ghost(&format!("Salvar no servidor \"{}\"", c.name), p)).clicked() {
                        action = Some(5);
                    }
                });
            }
        });
        ui.add_space(8.0);
        if acting {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().color(p.accent));
                ui.label(RichText::new(format!("{}…", self.srv.action_label)).color(p.muted));
            });
        }
        note(ui, p, &self.srv.action_msg);
        ui.add_space(8.0);
        card(ui, p, |ui| {
            step_title(ui, "💡", "Computador ligado 24h como servidor (Mac ou PC)");
            for t in [
                "Deixe na tomada e, se der, no cabo de rede (Ethernet): fica bem mais estável que Wi-Fi.",
                "Mac: Ajustes do Sistema > Bateria (ou Energia) > Opções > ligue \"Evitar repouso automático quando a tela estiver desligada\". Pode fechar a tampa só com monitor externo; senão deixe aberta com a tela apagada.",
                "Enquanto um servidor estiver ligado, o Packpilot impede o computador de dormir e religa o servidor se ele cair.",
                "Marque \"Ligar sozinho quando o Packpilot abrir\" e \"Abrir o Packpilot junto com o computador\" nas configurações do servidor: se o computador reiniciar, o servidor volta sozinho.",
                "Um MacBook Air de 24 GB só como servidor aguenta modpacks grandes: dê 8 a 10 GB ao servidor.",
            ] {
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new("•").color(p.accent));
                    ui.add(egui::Label::new(RichText::new(t).size(12.5)).wrap());
                });
            }
        });
        match action {
            Some(1) => self.srv_action_with_log("Abrindo a porta no roteador", move || match net::open_port(port) {
                Ok(v) => {
                    let extra = v["log"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|l| l.as_str().map(|s| s.to_string())).collect())
                        .unwrap_or_default();
                    let msg = if v["manualRuleConflict"].as_bool() == Some(true) {
                        v["note"].as_str().unwrap_or("Já existe uma regra manual para essa porta no roteador.").to_string()
                    } else if v["alreadyOpen"].as_bool() == Some(true) {
                        format!("O roteador já manda a porta {port} para {}.", v["forwardedTo"].as_str().unwrap_or(""))
                    } else {
                        format!("Porta {port} aberta no roteador para {}. {}", v["forwardedTo"].as_str().unwrap_or(""), v["note"].as_str().unwrap_or(""))
                    };
                    (Ok(msg), extra)
                }
                Err(e) => (Err(e), Vec::new()),
            }),
            Some(2) => {
                self.srv_action("Liberando no firewall", move || net::allow_firewall(port).map(|v| v["text"].as_str().unwrap_or("Liberado no firewall.").to_string()));
                self.srv.diag = None;
            }
            Some(3) => {
                let a = self.srv.test_addr.trim().to_string();
                // Only check the local port when the address is this connection's (not someone else's server).
                let mine = [d["internetAddress"].as_str(), d["publicIp"].as_str(), cfg.as_ref().map(|c| c.public_address.as_str())]
                    .iter()
                    .flatten()
                    .any(|m| !m.is_empty() && (a == *m || a.starts_with(&format!("{m}:"))));
                let local_port = if mine { Some(port) } else { None };
                self.srv.tested = true;
                let snapshot = d.clone();
                self.srv_action("Testando de fora", move || {
                    let v = net::test_reachable(&a, local_port)?;
                    let ok = v["reachableFromInternet"].as_bool() == Some(true);
                    if mine && snapshot["port"] == port { net::v2::external(&snapshot, ok).map_err(|_| "Teste concluído, mas não consegui gravar o histórico.")?; }
                    let mut n = v["note"].as_str().unwrap_or("").to_string();
                    if let (Some(s), Some(age)) = (v["service"].as_str(), v["checkedSecondsAgo"].as_u64()) {
                        n.push_str(&if age <= 10 { format!(" (verificado agora por {s})") } else { format!(" (resposta guardada pelo {s} há {age} s)") });
                    }
                    if ok {
                        Ok(n)
                    } else {
                        Err(n)
                    }
                });
            }
            Some(4) => {
                self.srv_action("Baixando o Playit", || {
                    hosting::install_playit(&|_| {}).map(|v| v["next"].as_str().or(v["note"].as_str()).unwrap_or("").to_string())
                });
                self.srv.diag = None;
            }
            Some(5) => {
                if let Some(c) = &cfg {
                    let addr = self.srv.playit_addr.trim().to_string();
                    self.srv.action_msg = Some(match hosting::edit_settings(&c.dir, &json!({"public_address": addr})) {
                        Ok(_) => (true, "Endereço salvo: ele aparece em \"Como os amigos entram\".".into()),
                        Err(e) => (false, e),
                    });
                    self.srv.listed_at = None;
                    self.srv.edit = None;
                }
            }
            _ => {}
        }
    }

    /// Closing the window while a server runs directly on this computer: ask first.
    pub(super) fn srv_close_guard(&mut self, ctx: &egui::Context) {
        let p = self.pal();
        if ctx.input(|i| i.viewport().close_requested()) && !self.srv.allow_close && hosting::any_native_running() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.srv.close_prompt = true;
        }
        if self.srv.closing && !hosting::any_native_running() {
            self.srv.allow_close = true;
            self.srv.closing = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if !self.srv.close_prompt && !self.srv.closing {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(300));
        egui::Window::new(tr("Servidor ligado", "Server running"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(egui::Frame::window(&ctx.style()).fill(p.soft))
            .show(ctx, |ui| {
                ui.set_width(380.0);
                if self.srv.closing {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().color(p.accent));
                        ui.label(crate::i18n::tr("Salvando o mundo e desligando o servidor…", "Saving the world and stopping the server…"));
                    });
                    return;
                }
                ui.label(crate::i18n::tr("Um servidor está ligado neste computador. Se o Packpilot fechar, o servidor desliga e os amigos caem.", "Closing Packpilot will stop this local server and disconnect all players."));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.add(primary(tr("Minimizar (servidor continua)", "Minimize (keep server running)"), &p)).clicked() {
                        self.srv.close_prompt = false;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                    if ui.add(ghost(tr("Desligar e fechar", "Stop and close"), &p)).clicked() {
                        self.srv.close_prompt = false;
                        self.srv.closing = true;
                        std::thread::spawn(|| hosting::stop_all_native_blocking(hosting::STOP_GRACE + Duration::from_secs(5)));
                    }
                    if ui.small_button(tr("Cancelar", "Cancel")).clicked() {
                        self.srv.close_prompt = false;
                    }
                });
            });
    }
}
