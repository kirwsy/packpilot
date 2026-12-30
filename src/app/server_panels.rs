use crate::i18n::tr;
use super::{card, hex, Palette};
use crate::hosting::{self, backups, players, plugins, upgrade, ServerCfg, State};
use crate::minecraft::Env;
use egui::{Button, RichText, Ui};
use std::{
    path::PathBuf,
    sync::mpsc::{channel, Receiver},
    time::{Duration, Instant},
};

enum Output {
    Message(String),
    Results(Vec<plugins::Choice>),
    Preview(upgrade::Preview),
}
enum Confirm {
    Restore(String),
    Remove(String),
    Upgrade(upgrade::Preview),
}
#[derive(Default)]
pub(super) struct Panels {
    dir: PathBuf,
    refreshed: Option<Instant>,
    lists: std::collections::HashMap<&'static str, Result<Vec<String>, String>>,
    whitelist: bool,
    query: String,
    hangar: bool,
    results: Vec<plugins::Choice>,
    client: String,
    radius: u32,
    chunky: bool,
    player: String,
    path: String,
    interval: u32,
    keep: usize,
    on_stop: bool,
    confirm: Option<Confirm>,
    rx: Option<Receiver<Result<Output, String>>>,
    message: Option<Result<String, String>>,
}
impl Panels {
    pub fn select(&mut self, c: &ServerCfg) {
        if self.dir != c.dir {
            *self = Self {
                dir: c.dir.clone(),
                radius: 1000,
                interval: c.backup_interval_mins,
                keep: c.backup_keep,
                on_stop: c.backup_on_stop,
                ..Default::default()
            };
        }
    }
    fn job(&mut self, f: impl FnOnce() -> Result<Output, String> + Send + 'static) {
        if self.rx.is_some() {
            return;
        }
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.message = None;
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
    }
    fn action(
        &mut self,
        c: &ServerCfg,
        f: impl FnOnce(&ServerCfg) -> Result<String, String> + Send + 'static,
    ) {
        let c = c.clone();
        self.job(move || f(&c).map(Output::Message));
    }
    pub fn metrics(&mut self, ui: &mut Ui, c: &ServerCfg, p: &Palette) {
        let h = hosting::handle(&c.dir);
        if !matches!(h.state(), State::Online) {
            return;
        }
        let m = *h.metrics.lock().unwrap();
        ui.horizontal_wrapped(|ui| {
            let mut badge = |s: String, ratio: f32| {
                let color = if ratio >= 0.95 {
                    p.danger
                } else if ratio >= 0.8 {
                    hex(0xd49a2a)
                } else {
                    hex(0x28a66a)
                };
                ui.label(RichText::new(s).strong().color(color));
            };
            if let Some(r) = m.ram {
                badge(
                    format!("RAM  {r} MB"),
                    r as f32 / (c.ram_gb.max(1) * 1024) as f32,
                )
            }
            if let Some(cpu) = m.cpu {
                badge(format!("CPU  {cpu:.1}%"), cpu / 100.)
            }
            if let Some(t) = m.tps {
                badge(
                    format!("{t:.1} TPS"),
                    if t < 15. {
                        1.
                    } else if t < 19. {
                        0.85
                    } else {
                        0.
                    },
                )
            }
            if let Some(ms) = m.mspt {
                badge(format!("{ms:.1} MSPT"), ms / 52.7)
            }
            if let Some(u) = h.uptime() {
                let s = u.as_secs();
                badge(
                    format!("Ligado há {:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60),
                    0.,
                );
            }
            if ui
                .add_enabled(self.rx.is_none(), Button::new(tr("Medir TPS", "Measure TPS")))
                .clicked()
            {
                self.action(c, |c| {
                    let cmd = match c.loader.as_str() {
                        "paper" | "purpur" => "tps",
                        "forge" => "forge tps",
                        _ => "tick query",
                    };
                    hosting::send_command(&c.dir, cmd)?;
                    Ok("Medição solicitada. Confira o resultado no topo.".into())
                });
            }
        });
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: &Palette,
        c: &ServerCfg,
        env: Env,
        clients: &[(String, String)],
    ) -> bool {
        let mut refresh = false;
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ui.ctx().request_repaint_after(Duration::from_millis(200))
                }
                result => {
                    self.rx = None;
                    match result.unwrap_or_else(|_| Err(tr("A operação foi interrompida.", "Operation interrupted.").into())) {
                        Ok(Output::Preview(v)) => self.confirm = Some(Confirm::Upgrade(v)),
                        Ok(Output::Results(v)) => self.results = v,
                        Ok(Output::Message(m)) => {
                            refresh = true;
                            self.message = Some(Ok(m));
                        }
                        Err(e) => self.message = Some(Err(e)),
                    }
                }
            }
        }
        if refresh
            || self
                .refreshed
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(2))
        {
            self.lists.clear();
            self.chunky = hosting::tuning::installed(c);
            self.whitelist = hosting::get_property(&c.dir, "white-list").as_deref() == Some("true");
            self.refreshed = Some(Instant::now());
        }
        let running = hosting::handle(&c.dir).is_running();
        card(ui, p, |ui| {
            ui.label(RichText::new(tr("Gerenciar servidor", "Manage server")).strong().size(16.));
            if self.rx.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr("Aguarde, processando…", "Processing…"));
                });
            }
            if let Some(msg) = &self.message {
                match msg {
                    Ok(s) => ui.colored_label(p.accent, s),
                    Err(e) => ui.colored_label(p.danger, e),
                };
            }
            ui.add_enabled_ui(self.rx.is_none(), |ui| {
                if matches!(c.loader.as_str(), "fabric" | "forge" | "neoforge") {
                    ui.collapsing(tr("Sincronizar clientes", "Sync clients"), |ui| {
                        self.sync_clients(ui, c, clients)
                    });
                    ui.separator();
                }
                if plugins::supported(&c.loader)
                    || matches!(c.loader.as_str(), "fabric" | "forge" | "neoforge")
                {
                    ui.collapsing(tr("Pré-geração de chunks (Chunky)", "Chunk pre-generation (Chunky)"), |ui| {
                        self.chunky_panel(ui, c, running)
                    });
                    ui.separator();
                }
                ui.collapsing(tr("Jogadores", "Players"), |ui| self.players(ui, c, running));
                ui.separator();
                ui.collapsing("Backups", |ui| self.backups(ui, c, running));
                if plugins::supported(&c.loader) {
                    ui.separator();
                    ui.collapsing("Plugins", |ui| self.plugins(ui, c));
                } else if c.loader != "vanilla" {
                    ui.separator();
                    ui.collapsing(tr("Atualizar modpack do servidor", "Update server modpack"), |ui| {
                        ui.label(crate::i18n::tr("Informe a pasta do modpack do cliente ou o arquivo .mrpack.", "Choose the client pack folder or a .mrpack file."));
                        ui.text_edit_singleline(&mut self.path);
                        ui.horizontal(|ui| {
                            if ui.button(tr("Escolher pasta", "Choose folder")).clicked() {
                                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                                    self.path = path.display().to_string()
                                }
                            }
                            if ui.button(tr("Abrir .mrpack", "Open .mrpack")).clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Modrinth", &["mrpack"])
                                    .pick_file()
                                {
                                    self.path = path.display().to_string()
                                }
                            }
                        });
                        if running {
                            ui.label(crate::i18n::tr("Desligue o servidor para atualizar.", "Stop the server before updating."));
                        }
                        if ui
                            .add_enabled(
                                !running && !self.path.trim().is_empty(),
                                Button::new(tr("Ver prévia", "Preview")),
                            )
                            .clicked()
                        {
                            let path = PathBuf::from(self.path.trim().trim_matches('"'));
                            let c = c.clone();
                            self.job(move || {
                                upgrade::preview_server_upgrade(&c, &env, &path)
                                    .map(Output::Preview)
                            });
                        }
                    });
                }
            });
        });
        self.modal(ui, c);
        refresh
    }
    fn modal(&mut self, ui: &Ui, c: &ServerCfg) {
        let Some(confirm) = self.confirm.take() else {
            return;
        };
        let mut yes = false;
        let mut cancel = false;
        let response=egui::Modal::new("server_confirmation".into()).show(ui.ctx(),|ui|{
 ui.set_max_width(540.);
 let (title,body,button)=match &confirm{
 Confirm::Restore(n)=>(tr("Restaurar backup?", "Restore backup?"),format!("{n}\nO mundo e as listas atuais serão substituídos. Antes, vamos fazer uma cópia de segurança."),"Restaurar"),
 Confirm::Remove(n)=>(tr("Remover plugin?", "Remove plugin?"),n.clone(),tr("Remover", "Remove")),
 Confirm::Upgrade(plan)=>(tr("Atualizar modpack do servidor?", "Update server modpack?"),format!("{}\n\nO backup automático inclui o mundo e as listas. As pastas do modpack serão substituídas.",plan.summary),"Aplicar atualização"),
 };
 ui.heading(title);egui::ScrollArea::vertical().max_height(360.).show(ui,|ui|{ui.label(body);});
 ui.horizontal(|ui|{cancel=ui.button(tr("Cancelar", "Cancel")).clicked();yes=ui.button(button).clicked();});
 });
        if yes {
            self.action(c, move |c| match confirm {
                Confirm::Restore(n) => backups::restore_server_backup(c, &n),
                Confirm::Remove(n) => plugins::change(c, &n, true),
                Confirm::Upgrade(plan) => upgrade::apply_server_upgrade(c, plan),
            });
        } else if !cancel && !response.should_close() {
            self.confirm = Some(confirm)
        }
    }
    fn backups(&mut self, ui: &mut Ui, c: &ServerCfg, running: bool) {
        if ui.button(tr("Fazer backup agora", "Back up now")).clicked() {
            self.action(c, |c| {
                backups::manual(c).map(|n| format!("Backup salvo: {n}"))
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Backup automático", "Automatic backup"));
            for (n, label) in [
                (0, tr("Desativado", "Disabled")),
                (30, "30 min"),
                (60, "1 h"),
                (180, "3 h"),
                (360, "6 h"),
            ] {
                ui.selectable_value(&mut self.interval, n, label);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.on_stop, tr("Ao desligar", "On shutdown"));
            ui.label(tr("Manter os últimos", "Keep latest"));
            ui.add(egui::DragValue::new(&mut self.keep).range(1..=100));
            if ui.button(tr("Salvar programação", "Save schedule")).clicked() {
                let (interval, keep, stop) = (self.interval, self.keep, self.on_stop);
                self.action(c, move |c| {
                    let mut cfg =
                        hosting::load_cfg(&c.dir).ok_or("Não consegui ler a configuração.")?;
                    cfg.backup_interval_mins = interval;
                    cfg.backup_keep = keep;
                    cfg.backup_on_stop = stop;
                    cfg.save()?;
                    Ok(tr("Programação salva.", "Schedule saved.").into())
                });
            }
        });
        if running {
            ui.small(crate::i18n::tr("Desligue o servidor para restaurar um backup.", "Stop the server before restoring a backup."));
        }
        match self
            .lists
            .entry("backups")
            .or_insert_with(|| backups::list(c))
            .clone()
        {
            Ok(rows) => {
                if rows.is_empty() {
                    ui.weak(tr("Ainda não há backups.", "No backups yet."));
                }
                for n in rows {
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(!running, Button::new(tr("Restaurar", "Restore"))).clicked() {
                            self.confirm = Some(Confirm::Restore(n.clone()));
                        }
                        let (stamp, reason) = n.split_once('-').unwrap_or(("0", &n));
                        let age = crate::backup::format_age(
                            stamp.parse::<u64>().unwrap_or(0) / 1_000_000_000,
                        );
                        let reason = reason.trim_end_matches(".zip").replace('-', " ");
                        ui.label(format!("{reason} · {age}")).on_hover_text(n);
                    });
                }
            }
            Err(e) => {
                ui.label(e);
            }
        }
    }
    fn plugins(&mut self, ui: &mut Ui, c: &ServerCfg) {
        ui.strong(tr("Instalados", "Installed"));
        match self
            .lists
            .entry("plugins")
            .or_insert_with(|| plugins::list(c))
            .clone()
        {
            Ok(rows) => {
                if rows.is_empty() {
                    ui.weak(tr("Nenhum plugin instalado.", "No plugins installed."));
                }
                for n in rows {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(&n);
                        if ui
                            .small_button(if n.ends_with(".disabled") {
                                tr("Ativar", "Enable")
                            } else {
                                tr("Desativar", "Disable")
                            })
                            .clicked()
                        {
                            let name = n.clone();
                            self.action(c, move |c| plugins::change(c, &name, false));
                        }
                        if ui.small_button(tr("Remover", "Remove")).clicked() {
                            self.confirm = Some(Confirm::Remove(n));
                        }
                    });
                }
            }
            Err(e) => {
                ui.label(e);
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.hangar, false, "Modrinth");
            ui.selectable_value(&mut self.hangar, true, "Hangar");
            ui.add(egui::TextEdit::singleline(&mut self.query).hint_text(tr("Nome do plugin", "Plugin name")));
            if ui.button(tr("Buscar plugins", "Search plugins")).clicked() {
                let source = if self.hangar { "Hangar" } else { "Modrinth" };
                let q = self.query.clone();
                let c = c.clone();
                self.results.clear();
                self.job(move || plugins::search(&c, &q, source).map(Output::Results));
            }
        });
        let mut install = None;
        for v in &self.results {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{} · {} · {}", v.title, v.label, v.source));
                if ui.small_button(tr("Instalar", "Install")).on_hover_text(&v.file).clicked() {
                    install = Some(v.clone());
                }
            });
        }
        if let Some(v) = install {
            self.action(c, move |c| plugins::install(c, &v));
        }
    }
    fn player(&mut self, c: &ServerCfg, cmd: &'static str, n: &str) {
        let name = n.to_string();
        self.action(c, move |c| players::action(c, cmd, &name));
    }
    fn players(&mut self, ui: &mut Ui, c: &ServerCfg, running: bool) {
        ui.strong(tr("Online agora", "Online now"));
        let online = hosting::handle(&c.dir).players();
        if online.is_empty() {
            ui.weak(tr("Ninguém online.", "Nobody online."));
        }
        let ops = self
            .lists
            .entry("ops.json")
            .or_insert_with(|| players::names(c, "ops.json"))
            .clone()
            .unwrap_or_default();
        for n in online {
            ui.horizontal_wrapped(|ui| {
                ui.label(&n);
                let op = ops.iter().any(|s| s.eq_ignore_ascii_case(&n));
                for (label, cmd) in [
                    (
                        if op { tr("Remover OP", "Revoke OP") } else { tr("Dar OP", "Grant OP") },
                        if op { "deop" } else { "op" },
                    ),
                    (tr("Expulsar", "Kick"), "kick"),
                    (tr("Banir", "Ban"), "ban"),
                ] {
                    if ui.small_button(label).clicked() {
                        self.player(c, cmd, &n)
                    }
                }
            });
        }
        for (title, file, cmd) in players::LISTS {
            ui.strong(title);
            if file == "whitelist.json" {
                ui.horizontal_wrapped(|ui| {
                    let mut enabled = self.whitelist;
                    if ui.checkbox(&mut enabled, tr("Ativa", "Enabled")).changed() {
                        self.player(
                            c,
                            if enabled {
                                "whitelist on"
                            } else {
                                "whitelist off"
                            },
                            "",
                        );
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.player)
                            .hint_text(tr("Nome no Minecraft", "Minecraft name"))
                            .desired_width(160.),
                    );
                    if ui
                        .add_enabled(running, Button::new(tr("Adicionar", "Add")))
                        .on_disabled_hover_text("Ligue o servidor para adicionar alguém.")
                        .clicked()
                    {
                        let name = self.player.clone();
                        self.player(c, "whitelist add", &name);
                    }
                });
            }
            match self
                .lists
                .entry(file)
                .or_insert_with(|| players::names(c, file))
                .clone()
            {
                Ok(rows) => {
                    if rows.is_empty() {
                        ui.weak(tr("Lista vazia.", "Empty list."));
                    }
                    for n in rows {
                        ui.horizontal(|ui| {
                            ui.label(&n);
                            if ui
                                .small_button(match cmd {
                                    "deop" => tr("Remover OP", "Revoke OP"),
                                    "pardon" => tr("Desbanir", "Unban"),
                                    _ => tr("Remover", "Remove"),
                                })
                                .clicked()
                            {
                                self.player(c, cmd, &n);
                            }
                        });
                    }
                }
                Err(e) => {
                    ui.label(e);
                }
            }
        }
    }
}

impl Panels {
    fn sync_clients(&mut self, ui: &mut Ui, c: &ServerCfg, clients: &[(String, String)]) {
        let selected = clients.iter().find(|v| v.1 == self.client);
        egui::ComboBox::from_id_salt("sync_client")
            .selected_text(selected.map_or(tr("Escolha um modpack", "Choose a modpack"), |v| v.0.as_str()))
            .show_ui(ui, |ui| {
                for (name, path) in clients {
                    ui.selectable_value(&mut self.client, path.clone(), name)
                        .on_hover_text(path);
                }
            });
        ui.small(crate::i18n::tr("Mods exclusivos do cliente são opcionais.", "Client-only mods are optional."));
        if ui
            .add_enabled(selected.is_some(), Button::new(tr("Comparar mods", "Compare mods")))
            .clicked()
        {
            let root = PathBuf::from(&self.client);
            self.action(c, move |c| hosting::sync::compare(c, &root));
        }
        ui.small(crate::i18n::tr("Revise scripts e configurações antes de compartilhar o pacote.", "Review scripts and settings before sharing this pack."));
        if ui.button(tr("Gerar pacote para amigos (.mrpack)", "Create a pack for friends (.mrpack)")).clicked() {
            self.action(c, |c| {
                hosting::sync::export_pack(c, &serde_json::Value::Null)
                    .map(|file| format!("Pacote salvo em {file}"))
            });
        }
    }
    fn chunky_panel(&mut self, ui: &mut Ui, c: &ServerCfg, running: bool) {
        if !self.chunky {
            if running {
                ui.label(crate::i18n::tr("Desligue o servidor para instalar o Chunky.", "Stop the server before installing Chunky."));
            }
            if ui
                .add_enabled(!running, Button::new(tr("Instalar Chunky (Modrinth)", "Install Chunky (Modrinth)")))
                .clicked()
            {
                self.action(c, hosting::tuning::install);
            }
            return;
        }
        if hosting::handle(&c.dir).state() != State::Online {
            ui.label(crate::i18n::tr("Chunky instalado. Ligue o servidor para preparar o terreno.", "Chunky is installed. Start the server to generate terrain."));
            return;
        }
        ui.small(crate::i18n::tr("Raios maiores exigem mais espaço em disco e tempo de processamento.", "Larger radii require more disk space and processing time."));
        ui.add(egui::Slider::new(&mut self.radius, 500..=5000).text(tr("Raio em blocos", "Radius in blocks")));
        ui.horizontal_wrapped(|ui| {
            for (label, action) in [
                (tr("Iniciar", "Start"), "start"),
                (tr("Pausar", "Pause"), "pause"),
                (tr("Continuar", "Resume"), "continue"),
                (tr("Cancelar", "Cancel"), "cancel"),
            ] {
                if ui.button(label).clicked() {
                    let radius = self.radius;
                    self.action(c, move |c| {
                        for cmd in hosting::tuning::commands(action, radius)? {
                            hosting::send_command(&c.dir, &cmd)?;
                        }
                        Ok("Comando enviado ao Chunky. Confira o progresso no console.".into())
                    });
                }
            }
        });
    }
}
