//! Installed-page extras: the mod safety check, the "Mapa dos mods" graph and the
//! "nova versão" notice. Mods come only from Modrinth (CurseForge was taken out).

use crate::i18n::tr;
use super::{card, hex, App, Palette, Pending};
use crate::app_update::{self, AppReleaseInfo};
use crate::modmap::{MapFilter, ModGraph, NodeKind};
use crate::security::{audit, PackSecurityReport, RiskLevel};
use egui::{Align, Color32, CornerRadius, FontId, Layout, RichText, Stroke, Vec2};
use std::sync::mpsc::{channel, Receiver};



use app_update::{Outcome, Progress};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

struct Install {
    rx: Receiver<Progress>,
    cancel: Arc<AtomicBool>,
    progress: (u64, Option<u64>),
}

fn check_worker(version: Option<String>) -> Receiver<Result<AppReleaseInfo, String>> {
    let (tx, rx) = channel();
    let lang = crate::i18n::ui_language();
    std::thread::spawn(move || {
        crate::i18n::set_ui(lang);
        let _ = tx.send(match version {
            Some(v) => app_update::check_version(&v),
            None => app_update::check_latest_release(),
        });
    });
    rx
}

pub(super) struct Extras {
    install:Option<Install>,
    status:String,
    version_query:String,
    pub support_open:bool,
    pub support_result:String,
    // safety check
    sec_rx: Option<Receiver<(String, PackSecurityReport)>>,
    sec_report: Option<(String, PackSecurityReport)>,
    sec_show_safe: bool,
    isolated: Result<Vec<audit::Isolated>, String>,
    audit_note: String,
    delete_id: Option<String>,
    /// PACKPILOT_VIEW=security starts the check when the Installed page opens (for screenshots).
    auto_scan: bool,
    // mod map
    pub show_map: bool,
    pub map_fullscreen: bool,
    map_rx: Option<Receiver<(String, ModGraph, std::collections::BTreeSet<String>)>>,
    map: Option<(String, ModGraph)>,
    map_pan: Vec2,
    map_zoom: f32,
    map_fit: bool,
    map_sel: Option<usize>,
    map_dragging: Option<usize>,
    map_alpha: f32,
    map_search: String,
    map_filter: MapFilter,
    map_pins: std::collections::BTreeSet<String>,
    map_changed: bool,
    map_error: Option<String>,
    pub map_last_rect: Option<egui::Rect>,
    pub map_share_pending: bool,
    pub map_share_notice: Option<String>,
    // Quests preview panel on the Installed page
    pub show_quests: bool,
    // new Packpilot release
    upd_rx: Option<Receiver<Result<AppReleaseInfo, String>>>,
    pub upd_info: Option<AppReleaseInfo>,
}

impl Extras {
    pub fn new(check_updates: bool) -> Self {
        // PACKPILOT_FAKE_UPDATE=v9.9.9 shows the notice without asking GitHub (for screenshots).
        let fake = crate::env_var("FAKE_UPDATE").map(|latest| AppReleaseInfo {
            current: env!("CARGO_PKG_VERSION").into(),
            has_update: true,
            release_url: app_update::REPO_RELEASES_PAGE.into(),
            download_url: None,
            checksums_url: None,
            sha256: None,
            asset_name: None,
            notes_preview: String::new(),
            latest,
        });
        Extras {
            sec_rx: None,
            sec_report: None,
            sec_show_safe: false,
            isolated: Ok(vec![]),
            audit_note: String::new(),
            delete_id: None,
            auto_scan: crate::env_var("VIEW").as_deref() == Some("security"),
            show_map: crate::env_var("VIEW").as_deref() == Some("modmap"),
            map_fullscreen: false,
            map_rx: None,
            map: None,
            map_pan: Vec2::ZERO,
            map_zoom: 1.0,
            map_fit: true,
            map_sel: None,
            map_dragging: None,
            map_alpha: 0.0,
            map_search: String::new(),
            map_filter: MapFilter::All,
            map_pins: Default::default(),
            map_changed: false,
            map_error: None,
            map_last_rect: None,
            map_share_pending: false,
            map_share_notice: None,
            show_quests: crate::env_var("VIEW").as_deref() == Some("installed-quests"),
            install:None,
            status:String::new(),
            version_query:String::new(),
            support_open:false,
            support_result:String::new(),
            upd_rx: (check_updates && fake.is_none()).then(||check_worker(None)),
            upd_info: fake,
        }
    }

    /// Still reading the mod map or running the safety check.
    pub fn screenshot_busy(&self) -> bool {
        self.map_rx.is_some() || self.sec_rx.is_some() || self.auto_scan
    }

    /// Forget results that belong to another profile.
    pub fn profile_changed(&mut self) {
        self.sec_report = None;
        self.audit_note.clear();
        self.delete_id = None;
        self.map = None;
        self.map_rx = None;
        self.map_sel = None;
        self.map_dragging = None;
        self.map_alpha = 0.0;
        self.map_fit = true;
    }
}

fn risk_color(p: &Palette, r: RiskLevel) -> Color32 {
    match r {
        RiskLevel::Safe => p.accent,
        RiskLevel::Warning => p.warning,
        RiskLevel::Critical => p.danger,
    }
}

impl App {
    /// Results that arrive while any page is open.
    pub(super) fn extras_poll(&mut self, ctx: &egui::Context) {
        let mut busy = self.ex.upd_rx.is_some() || self.ex.install.is_some();
        if let Some(job) = &mut self.ex.install {
            while let Ok(event) = job.rx.try_recv() {
                match event {
                    Progress::Download { downloaded, total } => job.progress = (downloaded, total),
                    Progress::Verifying => {
                        self.ex.status = tr("Verificando SHA-256…", "Verifying SHA-256…").into()
                    }
                    Progress::Done(result) => {
                        match result {
                            #[cfg(not(target_os = "macos"))]
                            Ok(Outcome::Restart) => {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close)
                            }
                            Ok(Outcome::Manual(msg)) | Err(msg) => self.ex.status = msg,
                        }
                        self.ex.install = None;
                        break;
                    }
                }
            }
        }
        if let Some(rx) = &self.ex.upd_rx {
            if let Ok(res) = rx.try_recv() {
                match res {
                    Ok(info) => self.ex.upd_info = Some(info),
                    Err(msg) => self.ex.status = msg,
                }
                self.ex.upd_rx = None;
            }
        }
        if let Some(rx) = &self.ex.sec_rx {
            busy = true;
            if let Ok(r) = rx.try_recv() {
                self.ex.isolated = std::path::Path::new(&r.0)
                    .parent()
                    .ok_or_else(|| "Pasta de mods inválida.".to_owned())
                    .and_then(audit::list_quarantine);
                self.ex.delete_id = None;
                self.ex.sec_report = Some(r);
                self.ex.sec_rx = None;
            }
        }
        if let Some(rx) = &self.ex.map_rx {
            busy = true;
            if let Ok((dir, graph, pins)) = rx.try_recv() {
                self.ex.map = Some((dir, graph));
                self.ex.map_pins = pins;
                self.ex.map_error = None;
                self.ex.map_rx = None;
                self.ex.map_fit = true;
                self.ex.map_sel = None;
            }
        }
        if busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }

    // ---------------- "nova versão" notice ----------------

    pub(super) fn check_updates_now(&mut self) {
        if self.ex.install.is_some() || self.ex.upd_rx.is_some() {
            return;
        }
        self.settings.dismissed_release.clear();
        self.ex.status.clear();
        if crate::env_var("FAKE_UPDATE").is_some() {
            return;
        }
        self.ex.upd_info = None;
        self.ex.upd_rx = Some(check_worker(None));
    }

    pub(super) fn update_controls(&mut self, ui: &mut egui::Ui, settings: bool) {
        let ex = &mut self.ex;
        if settings {
            ui.strong(tr("Atualizações do Packpilot", "Packpilot updates"));
            ui.label(format!(
                "{} v{}",
                tr("Versão atual", "Current version"),
                env!("CARGO_PKG_VERSION")
            ));
            if ex.upd_rx.is_some() {
                ui.spinner();
            }
        }
        if let Some(info) = ex.upd_info.clone() {
            let downgrade = (settings || ex.install.is_some())
                && app_update::is_newer(&info.current, &info.latest);
            if info.has_update || downgrade {
                ui.strong(format!("Packpilot {} → {}", info.current, info.latest));
                if let Some(job) = &ex.install {
                    let (done, total) = job.progress;
                    let fraction = total
                        .filter(|n| *n > 0)
                        .map(|n| done as f32 / n as f32)
                        .unwrap_or_default();
                    ui.add(
                        egui::ProgressBar::new(fraction)
                            .desired_width(150.)
                            .animate(true)
                            .text(format!("{:.1} MiB", done as f64 / 1048576.)),
                    );
                    if ui.button(tr("Cancelar", "Cancel")).clicked() {
                        job.cancel.store(true, Ordering::Release);
                    }
                } else if ui
                    .add_enabled(
                        info.download_url.is_some(),
                        egui::Button::new(if downgrade {
                            tr("Rebaixar (SHA-256)", "Downgrade (SHA-256)")
                        } else {
                            tr("Atualizar agora (SHA-256)", "Update now (SHA-256)")
                        }),
                    )
                    .clicked()
                {
                    let (tx, rx) = channel();
                    let cancel = Arc::new(AtomicBool::new(false));
                    ex.install = Some(Install {
                        rx,
                        cancel: cancel.clone(),
                        progress: (0, None),
                    });
                    ex.status = tr("Baixando…", "Downloading…").into();
                    let lang = crate::i18n::ui_language();
                    let release = info.clone();
                    std::thread::spawn(move || {
                        crate::i18n::set_ui(lang);
                        let result = app_update::install(&release, cancel, |p| {
                            let _ = tx.send(p);
                        });
                        let _ = tx.send(Progress::Done(result));
                    });
                }
                if ui
                    .button(tr("Abrir release no GitHub", "Open release on GitHub"))
                    .on_hover_text(info.notes_preview)
                    .clicked()
                {
                    crate::hosting::open_url(&info.release_url);
                }
                if !settings
                    && ex.install.is_none()
                    && ui
                        .button("×")
                        .on_hover_text(tr("Ignorar esta versão", "Dismiss this version"))
                        .clicked()
                {
                    self.settings.dismissed_release = info.latest;
                }
            } else if settings {
                ui.label(tr(
                    "Você está na versão mais recente.",
                    "You are up to date.",
                ));
            }
        }
        if !ex.status.is_empty() {
            ui.label(&ex.status);
        }
        if settings
            && ex.upd_rx.is_none()
            && ex.install.is_none()
            && crate::env_var("FAKE_UPDATE").is_none()
        {
            ui.collapsing(
                tr(
                    "Instalar outra versão / Rebaixar",
                    "Install another version / Downgrade",
                ),
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut ex.version_query)
                                .desired_width(100.)
                                .hint_text("0.8.5"),
                        );
                        if ui.button(tr("Consultar versão", "Find version")).clicked() {
                            ex.status.clear();
                            ex.upd_info = None;
                            ex.upd_rx = Some(check_worker(Some(ex.version_query.clone())));
                        }
                    });
                },
            );
        }
        if settings
            && ui
                .add_enabled(
                    ex.upd_rx.is_none() && ex.install.is_none(),
                    egui::Button::new(tr("Verificar atualizações", "Check for updates")),
                )
                .clicked()
        {
            self.check_updates_now();
        }
    }

    pub(super) fn update_banner(&mut self, ctx: &egui::Context, p: &Palette) {
        if self.view == super::View::Settings
            || (self.ex.install.is_none()
                && !self
                    .ex
                    .upd_info
                    .as_ref()
                    .is_some_and(|i| i.has_update && i.latest != self.settings.dismissed_release))
        {
            return;
        }
        egui::TopBottomPanel::top("update_banner")
            .frame(egui::Frame::new().fill(p.accent_bg).inner_margin(8))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| self.update_controls(ui, false));
            });
    }

    // ---------------- Installed page helpers ----------------

    pub(super) fn trigger_auto_scan_if_pending(&mut self, mods_dir: &str) {
        if self.ex.auto_scan {
            self.ex.auto_scan = false;
            self.start_security_scan(mods_dir);
        }
    }

    pub(super) fn has_security_report(&self, mods_dir: &str) -> bool {
        self.ex.sec_report.as_ref().map(|(d, _)| d == mods_dir).unwrap_or(false)
    }

    pub(super) fn security_scan_busy(&self) -> bool {
        self.ex.sec_rx.is_some()
    }

    pub(super) fn start_security_scan(&mut self, mods_dir: &str) {
        let dir = mods_dir.to_string();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let rep = crate::security::scan_mods_folder(std::path::Path::new(&dir));
            let _ = tx.send((dir, rep));
        });
        self.ex.sec_rx = Some(rx);
    }

    pub(super) fn installed_extra_busy(&self) -> Option<&'static str> {
        if self.ex.sec_rx.is_some() {
            Some("Verificando a segurança de cada mod (vírus conhecidos, roubo de conta e arquivos oficiais do Modrinth)…")
        } else {
            None
        }
    }

    /// A small badge for one mod file after the safety check (verified / warning / danger).
    pub(super) fn sec_badge(&self, mods_dir: &str, file: &str) -> Option<(&'static str, RiskLevel, String)> {
        let (dir, rep) = self.ex.sec_report.as_ref()?;
        if dir != mods_dir {
            return None;
        }
        let it = rep.items.iter().find(|i| i.filename == file)?;
        Some(match it.level {
            RiskLevel::Critical => ("⛔ Perigo", RiskLevel::Critical, it.findings.iter().map(|f| f.message.clone()).collect::<Vec<_>>().join("\n")),
            RiskLevel::Warning => ("⚠ Atenção", RiskLevel::Warning, it.findings.iter().map(|f| f.message.clone()).collect::<Vec<_>>().join("\n")),
            RiskLevel::Safe if it.verified_modrinth => ("✔ Oficial", RiskLevel::Safe, "Arquivo idêntico ao oficial publicado no Modrinth, sem sinais de vírus.".into()),
            RiskLevel::Safe => ("✔ Limpo", RiskLevel::Safe, "Nenhum sinal de vírus encontrado (o arquivo não está no Modrinth para comparar).".into()),
        })
    }

    // ---------------- Installed page: panels ----------------

    pub(super) fn security_card(&mut self, ui: &mut egui::Ui, p: &Palette, mods_dir: &str, pack_name: &str) {
        let Some(game) = std::path::Path::new(mods_dir).parent() else {return};
        let mut change = None;
        let Some((dir, rep)) = self.ex.sec_report.clone() else { return };
        if dir != mods_dir {
            return;
        }
        ui.add_space(10.0);
        let mut remove: Option<String> = None;
        let mut close = false;
        card(ui, p, |ui| {
            let (title, col) = if rep.critical_count > 0 {
                (format!("⛔ {} mod(s) perigoso(s) encontrado(s)", rep.critical_count), p.danger)
            } else if rep.warning_count > 0 {
                (format!("🛡 Nenhum vírus conhecido · {} aviso(s) para conferir", rep.warning_count), p.warning)
            } else {
                ("🛡 Tudo limpo".to_string(), p.accent)
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).strong().size(16.0).color(col));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new("✖").size(12.0).color(p.muted)).frame(false)).clicked() {
                        close = true;
                    }
                    if ui.small_button(tr("Verificar de novo", "Check again")).clicked() {
                        self.start_security_scan(mods_dir);
                    }
                });
            });
            ui.label(RichText::new(&rep.summary).size(13.0).color(p.muted));
            ui.horizontal_wrapped(|ui| {
                for (n, label, c) in [
                    (rep.scanned_count, "verificados", p.text),
                    (rep.verified_modrinth_count, "idênticos ao oficial do Modrinth", p.accent),
                    (rep.warning_count, "com aviso", p.warning),
                    (rep.critical_count, "perigosos", p.danger),
                ] {
                    egui::Frame::new().fill(p.bg).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(8).inner_margin(egui::Margin::symmetric(9, 4)).show(ui, |ui| {
                        ui.label(RichText::new(format!("{n} {label}")).size(12.5).color(c));
                    });
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button(crate::i18n::tr("Exportar relatório", "Export report")).clicked() {
                    if let Some(path) = rfd::FileDialog::new().set_file_name("auditoria.md")
                        .add_filter("Markdown", &["md"]).add_filter("JSON", &["json"]).save_file() {
                        self.ex.audit_note = audit::export_audit_report(&path,pack_name,&rep)
                            .map(|_|"Relatório salvo.".to_string()).unwrap_or_else(|e|e);
                    }
                }
                ui.small(&self.ex.audit_note);
            });
            ui.strong(crate::i18n::tr("Quarentena", "Quarantine"));
            match &self.ex.isolated {
                Err(e)=>{ui.colored_label(p.danger,e);}
                Ok(items) if items.is_empty()=>{ui.small(crate::i18n::tr("Nenhum mod isolado.", "No quarantined mods."));}
                Ok(items)=>for item in items {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(&item.filename).on_hover_text(item.findings.iter().map(|f|f.message.as_str()).collect::<Vec<_>>().join("\n"));
                        if ui.small_button(tr("Restaurar", "Restore")).on_hover_text("O jogo poderá carregar este mod de novo. Restaure apenas se confiar nele.").clicked(){
                            change=Some(audit::restore_quarantined_mod(game,&item.id));
                        }
                        if self.ex.delete_id.as_ref()==Some(&item.id){
                            if ui.small_button(crate::i18n::tr("Excluir definitivamente", "Delete permanently")).clicked(){change=Some(audit::delete_quarantined_mod(game,&item.id));}
                            if ui.small_button(tr("Cancelar", "Cancel")).clicked(){self.ex.delete_id=None;}
                        }else if ui.small_button(crate::i18n::tr("Excluir", "Delete")).clicked(){self.ex.delete_id=Some(item.id.clone());}
                    });
                }
            }
            let flagged: Vec<_> = rep.items.iter().filter(|i| i.level != RiskLevel::Safe).collect();
            for it in &flagged {
                egui::Frame::new()
                    .fill(p.bg)
                    .stroke(Stroke::new(1.0_f32, risk_color(p, it.level).gamma_multiply(0.6)))
                    .corner_radius(10)
                    .inner_margin(10)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(it.level.label_pt()).strong().size(12.5).color(risk_color(p, it.level)));
                            ui.add(egui::Label::new(RichText::new(&it.filename).strong().size(13.0)).truncate());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("Quarentena").clicked() {
                                    change=Some(audit::quarantine_mod(game,it));
                                }
                                if ui.add(egui::Button::new(RichText::new(tr("Remover", "Remove")).size(12.5).color(p.danger)).frame(false)).clicked() {
                                    remove = Some(it.filename.clone());
                                }
                                if ui.add(egui::Button::new(RichText::new("VirusTotal").size(12.5)).frame(false)).on_hover_text("Ver o que 70 antivírus dizem deste arquivo (abre no navegador)").clicked() {
                                    crate::hosting::open_url(&it.virustotal_url());
                                }
                                if it.verified_modrinth {
                                    ui.label(RichText::new("✔ igual ao oficial do Modrinth").size(11.5).color(p.accent));
                                }
                            });
                        });
                        for f in &it.findings {
                            ui.label(RichText::new(format!("•  {}", f.message)).size(12.5).color(if f.level == RiskLevel::Critical { p.danger } else { p.secondary }));
                        }
                    });
                ui.add_space(4.0);
            }
            if rep.critical_count > 0 {
                ui.label(
                    RichText::new("Se você já abriu o jogo com um mod perigoso: remova-o, troque a senha da sua conta Microsoft/Minecraft e do Discord, e passe o antivírus do computador.")
                        .size(12.5)
                        .color(p.danger),
                );
            }
            let safe: Vec<_> = rep.items.iter().filter(|i| i.level == RiskLevel::Safe).collect();
            if !safe.is_empty() {
                let lbl = if self.ex.sec_show_safe { format!("− Esconder os {} limpos", safe.len()) } else { format!("+ Ver os {} limpos", safe.len()) };
                if ui.add(egui::Button::new(RichText::new(lbl).size(12.5).color(p.muted)).frame(false)).clicked() {
                    self.ex.sec_show_safe = !self.ex.sec_show_safe;
                }
                if self.ex.sec_show_safe {
                    for it in safe {
                        ui.horizontal(|ui| {
                            let (t, c) = if it.verified_modrinth { ("✔ Oficial", p.accent) } else { ("✔ Limpo", p.secondary) };
                            ui.label(RichText::new(t).size(11.5).color(c));
                            ui.add(egui::Label::new(RichText::new(&it.filename).size(12.5)).truncate());
                        });
                    }
                }
            }
            ui.label(
                RichText::new("A verificação procura assinaturas conhecidas (Fractureiser e cópias), webhooks de roubo, acesso a senhas e carteiras e scripts escondidos. Nenhuma verificação garante 100%: baixe mods só das páginas oficiais.")
                    .size(11.5)
                    .color(p.muted),
            );
        });
        if close {
            self.ex.sec_report = None;
        }
        if let Some(result)=change {
            match result {
                Ok(())=>{
                    self.invalidate_pack_checks();
                    self.installed=None;
                    self.ex.sec_report=None;
                    self.ex.audit_note="Quarentena atualizada.".into();
                    self.start_security_scan(mods_dir);
                }
                Err(e)=>self.ex.audit_note=e,
            }
        }
        if let Some(file) = remove {
            self.pending_remove = Some(Pending { dir: mods_dir.to_string(), file });
        }
    }

    // ---------------- Mapa dos mods ----------------

    fn finish_map_frame(&mut self, dir: String, graph: ModGraph) {
        if std::mem::take(&mut self.ex.map_changed) {
            self.invalidate_pack_checks();
            self.installed = None;
            self.ex.profile_changed();
        } else {
            self.ex.map = Some((dir, graph));
        }
    }

    fn ensure_mod_map_loaded(&mut self, mods_dir: &str) {
        let stale = self.ex.map.as_ref().map(|(d, _)| d != mods_dir).unwrap_or(true);
        if stale && self.ex.map_rx.is_none() {
            let dir = mods_dir.to_string();
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let g = crate::modmap::build(std::path::Path::new(&dir));
                let pins = std::path::Path::new(&dir).parent()
                    .and_then(|root| crate::packs::load(root).ok()).unwrap_or_default().pins;
                let _ = tx.send((dir, g, pins));
            });
            self.ex.map_rx = Some(rx);
        }
    }

    pub(super) fn mod_map_fullscreen_view(&mut self, ctx: &egui::Context, p: &Palette) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.ex.map_fullscreen = false;
            return;
        }
        let mods_dir = self.mod_visuals_dir.clone();
        if !mods_dir.is_empty() {
            self.ensure_mod_map_loaded(&mods_dir);
        }
        let fs_bg = if p.bg.r() < 64 { hex(0x101013) } else { p.bg };
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(fs_bg).inner_margin(egui::Margin::ZERO))
            .show(ctx, |ui| {
                let Some((dir_key, mut g)) = self.ex.map.take() else {
                    ui.centered_and_justified(|ui| {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().color(p.accent));
                            ui.label(RichText::new("Lendo os mods e as dependências de cada um…").color(p.muted));
                        });
                    });
                    return;
                };
                if g.nodes.is_empty() {
                    self.finish_map_frame(dir_key, g);
                    ui.centered_and_justified(|ui| {
                        ui.label(RichText::new("Nenhum mod nesta pasta ainda.").color(p.muted));
                    });
                    return;
                }
                let avail = ui.available_size();
                draw_map(ui, p, &mut g, &mut self.ex, &self.mod_visuals, &dir_key, avail.y.max(300.0), true);

                // Floating top-left controls (search + problem filter + fit)
                let screen = ctx.screen_rect();
                egui::Area::new(egui::Id::new("map_fs_left"))
                    .fixed_pos(screen.left_top() + Vec2::new(14.0, 14.0))
                    .order(egui::Order::Foreground)
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .fill(p.soft.gamma_multiply(0.92))
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(10)
                            .inner_margin(egui::Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add(egui::TextEdit::singleline(&mut self.ex.map_search).hint_text("procurar mod…").desired_width(145.0));
                                    map_filters(ui, &mut self.ex);
                                    if ui.small_button(tr("Centralizar", "Center")).clicked() {
                                        self.ex.map_fit = true;
                                    }
                                });
                            });
                    });

                // Floating selected mod inspector in bottom-left
                if let Some(sel) = self.ex.map_sel.filter(|&s| s < g.nodes.len()) {
                    let node_title = mod_display_name(&g.nodes[sel], &self.mod_visuals, &dir_key);
                    let node_kind = g.nodes[sel].kind;
                    let node_client_only = g.nodes[sel].client_only;
                    let node_file = g.nodes[sel].file.clone();
                    let (needs, used_by, conflicts) = g.relations(sel);
                    let mut jump_to: Option<usize> = None;
                    egui::Area::new(egui::Id::new("map_fs_info"))
                        .anchor(egui::Align2::LEFT_BOTTOM, Vec2::new(14.0, -34.0))
                        .order(egui::Order::Foreground)
                        .show(ctx, |ui| {
                            egui::Frame::new()
                                .fill(p.soft.gamma_multiply(0.94))
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(12)
                                .inner_margin(12)
                                .show(ui, |ui| {
                                    ui.set_max_width(390.0);
                                    jump_to = draw_selected_mod_details(
                                        &mut self.ex,
                                        ui,
                                        p,
                                        &g,
                                        &self.mod_visuals,
                                        &dir_key,
                                        &node_title,
                                        node_kind,
                                        node_client_only,
                                        &node_file,
                                        &needs,
                                        &used_by,
                                        &conflicts,
                                    );
                                });
                        });
                    if let Some(target) = jump_to {
                        focus_map_node(&mut self.ex, &g, target);
                    }
                }
                self.finish_map_frame(dir_key, g);
            });
    }

    pub(super) fn mod_map_card(&mut self, ui: &mut egui::Ui, p: &Palette, mods_dir: &str) {
        self.ensure_mod_map_loaded(mods_dir);
        card(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Mapa dos mods").strong().size(15.5));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button(tr("Centralizar", "Center")).clicked() {
                        self.ex.map_fit = true;
                    }
                    if ui.small_button("⟳").on_hover_text("Ler os mods de novo").clicked() {
                        self.ex.map = None;
                        self.ex.map_sel = None;
                        self.ex.map_fit = true;
                    }
                    ui.add(egui::TextEdit::singleline(&mut self.ex.map_search).hint_text("procurar mod").desired_width(130.0));
                });
            });
            ui.horizontal_wrapped(|ui| map_filters(ui, &mut self.ex));
            let Some((dir_key, mut g)) = self.ex.map.take() else {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().color(p.accent));
                    ui.label(RichText::new("Lendo os mods e as dependências de cada um…").color(p.muted));
                });
                return;
            };
            if g.nodes.is_empty() {
                self.finish_map_frame(dir_key, g);
                ui.label(RichText::new("Nenhum mod nesta pasta ainda.").color(p.muted));
                return;
            }
            let col = if g.missing_count > 0 || g.conflict_count > 0 { p.danger } else { p.muted };
            ui.label(RichText::new(g.summary()).size(12.5).color(col));
            if let Some(msg) = &self.ex.map_share_notice {
                ui.label(RichText::new(msg).size(12.0).color(p.accent));
            }
            ui.add_space(4.0);
            draw_map(ui, p, &mut g, &mut self.ex, &self.mod_visuals, &dir_key, 480.0, false);
            // legend
            ui.horizontal_wrapped(|ui| {
                let dot = |ui: &mut egui::Ui, c: Color32, t: &str| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 5.0, c);
                    ui.label(RichText::new(t).size(12.0).color(p.muted));
                };
                dot(ui, map_mod_color(), "mod");
                dot(ui, p.accent, "biblioteca (usada por outros)");
                dot(ui, p.danger, "faltando / conflito");
                ui.label(RichText::new("· arraste um mod para mexer igual Obsidian, clique para ver ligações").size(12.0).color(p.muted));
            });
            if let Some(sel) = self.ex.map_sel.filter(|&s| s < g.nodes.len()) {
                let node_title = mod_display_name(&g.nodes[sel], &self.mod_visuals, &dir_key);
                let node_kind = g.nodes[sel].kind;
                let node_client_only = g.nodes[sel].client_only;
                let node_file = g.nodes[sel].file.clone();
                let (needs, used_by, conflicts) = g.relations(sel);
                ui.add_space(6.0);
                let mut jump_to: Option<usize> = None;
                egui::Frame::new().fill(p.bg).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(10).inner_margin(10).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    jump_to = draw_selected_mod_details(
                        &mut self.ex,
                        ui,
                        p,
                        &g,
                        &self.mod_visuals,
                        &dir_key,
                        &node_title,
                        node_kind,
                        node_client_only,
                        &node_file,
                        &needs,
                        &used_by,
                        &conflicts,
                    );
                });
                if let Some(target) = jump_to {
                    focus_map_node(&mut self.ex, &g, target);
                }
            }
            self.finish_map_frame(dir_key, g);
        });
    }
}

fn map_mod_color() -> Color32 {
    hex(0x5b8def)
}

fn mod_display_name<'a>(
    n: &'a crate::modmap::MapNode,
    visuals: &'a std::collections::HashMap<String, super::ModVisualItem>,
    mods_dir: &str,
) -> String {
    if !n.file.is_empty() {
        let key = format!("{mods_dir}\n{}", crate::mod_icons::canonical_filename(&n.file));
        if let Some(dn) = visuals.get(&key).and_then(|v| v.display_name.as_deref()).filter(|s| !s.is_empty()) {
            return dn.to_string();
        }
    }
    n.label.clone()
}

fn mod_circle_tex<'a>(
    n: &crate::modmap::MapNode,
    visuals: &'a std::collections::HashMap<String, super::ModVisualItem>,
    mods_dir: &str,
) -> Option<&'a egui::TextureHandle> {
    if n.file.is_empty() {
        return None;
    }
    let key = format!("{mods_dir}\n{}", crate::mod_icons::canonical_filename(&n.file));
    visuals.get(&key).and_then(|v| v.circle_texture.as_ref())
}

fn node_ring_color(n: &crate::modmap::MapNode, title: &str, p: &Palette, is_problem: bool) -> Color32 {
    if n.kind == NodeKind::Missing || is_problem {
        return p.danger;
    }
    if n.kind == NodeKind::Library {
        return p.info;
    }
    const RINGS: &[u32] = &[0xc084fc, 0x38bdf8, 0x34d399, 0xf472b6, 0xfbbf24, 0x60a5fa, 0xfb7185];
    let family = title.split(|c: char| !c.is_alphanumeric()).next().unwrap_or(title).to_ascii_lowercase();
    let h = family.bytes().fold(5381u32, |acc, b| acc.wrapping_mul(33).wrapping_add(b as u32));
    hex(RINGS[(h as usize) % RINGS.len()])
}

fn focus_map_node(ex: &mut Extras, g: &ModGraph, idx: usize) {
    if idx < g.nodes.len() {
        ex.map_filter = MapFilter::All;
        ex.map_sel = Some(idx);
        let pos = g.nodes[idx].pos;
        ex.map_zoom = ex.map_zoom.max(1.1);
        ex.map_pan = -Vec2::new(pos[0], pos[1]) * ex.map_zoom;
    }
}

#[allow(clippy::too_many_arguments)]
fn map_filters(ui: &mut egui::Ui, ex: &mut Extras) {
    for (value, label) in [(MapFilter::All, tr("Todos", "All")), (MapFilter::Libraries, tr("Bibliotecas", "Libraries")),
        (MapFilter::Client, "Só cliente"), (MapFilter::Problems, "Problemas")] {
        if ui.selectable_value(&mut ex.map_filter, value, label).changed() {
            ex.map_sel = None;
            ex.map_fit = true;
        }
    }
}

fn draw_selected_mod_details(
    ex: &mut Extras,
    ui: &mut egui::Ui,
    p: &Palette,
    g: &ModGraph,
    visuals: &std::collections::HashMap<String, super::ModVisualItem>,
    mods_dir: &str,
    title: &str,
    kind: NodeKind,
    client_only: bool,
    file: &str,
    needs: &[usize],
    used_by: &[usize],
    conflicts: &[usize],
) -> Option<usize> {
    let mut jump = None;
    let kind_lbl = match kind {
        NodeKind::Mod => "mod",
        NodeKind::Library => "biblioteca",
        NodeKind::Missing => "FALTANDO — nenhum mod instalado fornece isso",
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(title).strong().size(14.0));
        ui.label(RichText::new(kind_lbl).size(12.0).color(if kind == NodeKind::Missing { p.danger } else { p.muted }));
        if client_only && kind != NodeKind::Missing {
            ui.label(RichText::new("· só cliente").size(11.5).color(p.info));
        }
        if !file.is_empty() {
            ui.label(RichText::new(file).size(11.5).color(p.muted));
        }
    });
    ui.horizontal_wrapped(|ui| {
        if let Some(root) = std::path::Path::new(mods_dir).parent().filter(|_| kind != NodeKind::Missing && !file.is_empty()) {
            let pinned = ex.map_pins.contains(file);
            if ui.small_button(if pinned { "Desfixar mod" } else { "Fixar mod" }).clicked() {
                let result = crate::packs::change(root, |notes| {
                    if pinned { notes.pins.remove(file); } else { notes.pins.insert(file.into()); }
                });
                if result.is_ok() {
                    if pinned { ex.map_pins.remove(file); } else { ex.map_pins.insert(file.into()); }
                }
                ex.map_error = result.err();
            }
            let disabled = file.to_ascii_lowercase().ends_with(".disabled");
            if ui.add_enabled(!ex.map_pins.contains(file), egui::Button::new(if disabled { "Ativar mod" } else { "Desativar mod" }).small())
                .on_disabled_hover_text("Desfixe o mod antes de alterar o arquivo.").clicked() {
                match crate::minecraft::toggle_mod_file(mods_dir, file) {
                    Ok(_) => ex.map_changed = true,
                    Err(e) => ex.map_error = Some(e),
                }
            }
        }
        ui.hyperlink_to("Buscar no Modrinth", format!("https://modrinth.com/mods?q={}", crate::http::url_encode(title)));
    });
    if let Some(e) = &ex.map_error { ui.colored_label(p.danger, e); }
    let mut chip_row = |label: &str, list: &[usize], col: Color32| {
        if list.is_empty() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(label).size(12.0).color(col));
            for &idx in list.iter().take(18) {
                let name = mod_display_name(&g.nodes[idx], visuals, mods_dir);
                let btn = egui::Button::new(RichText::new(name).size(11.5).color(p.text))
                    .fill(p.subtle)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(7));
                if ui.add(btn).on_hover_text("Ir para este mod no mapa").clicked() {
                    jump = Some(idx);
                }
            }
            if list.len() > 18 {
                ui.label(RichText::new(format!("+{}", list.len() - 18)).size(11.5).color(p.muted));
            }
        });
    };
    chip_row("Precisa de:", needs, p.muted);
    chip_row(&format!("Usado por ({}):", used_by.len()), used_by, p.accent);
    chip_row("Conflita com:", conflicts, p.danger);
    if needs.is_empty() && used_by.is_empty() && conflicts.is_empty() && kind != NodeKind::Missing {
        ui.label(RichText::new("Não depende de outros mods e nenhum mod depende dele.").size(12.0).color(p.muted));
    }
    if kind != NodeKind::Missing && !used_by.is_empty() {
        ui.label(RichText::new("Remover este faz os mods de \"Usado por\" pararem de abrir.").size(11.5).color(p.warning));
    }
    jump
}

/// Obsidian-style interactive mod graph: circular mod icons with colored rings, drag any node
/// with live spring physics, drag background to pan, wheel to zoom, hover/click to trace links.
fn draw_map(
    ui: &mut egui::Ui,
    p: &Palette,
    g: &mut ModGraph,
    ex: &mut Extras,
    visuals: &std::collections::HashMap<String, super::ModVisualItem>,
    mods_dir: &str,
    height: f32,
    fullscreen: bool,
) {
    let map_h = if fullscreen {
        height
    } else {
        (ui.ctx().screen_rect().height() * 0.62).clamp(440.0, 720.0)
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), map_h), egui::Sense::click_and_drag());
    ex.map_last_rect = Some(rect);
    let painter = ui.painter_at(rect);
    let is_dark = p.bg.r() < 64;
    let bg = if is_dark { hex(0x101013) } else { p.bg };
    if fullscreen {
        painter.rect_filled(rect, CornerRadius::ZERO, bg);
    } else {
        painter.rect(rect, CornerRadius::same(10), bg, Stroke::new(1.0_f32, p.border), egui::StrokeKind::Inside);
    }

    let problems = g.problem_nodes();
    let visible: Vec<bool> = (0..g.nodes.len()).map(|i| ex.map_filter.includes(&g.nodes[i], problems.contains(&i))).collect();
    let mut used_by = vec![0usize; g.nodes.len()];
    let mut has_link = vec![false; g.nodes.len()];
    for e in g.edges.iter().filter(|e| !e.conflict) {
        used_by[e.to] += 1;
        has_link[e.from] = true;
        has_link[e.to] = true;
    }
    if ex.map_fit {
        let conn_pts: Vec<[f32; 2]> = g
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, _)| visible[*i] && has_link[*i])
            .map(|(_, n)| n.pos)
            .collect();
        let pts: Vec<[f32; 2]> = if conn_pts.len() >= 6 {
            conn_pts
        } else {
            g.nodes.iter().enumerate().filter(|(i, _)| visible[*i]).map(|(_, n)| n.pos).collect()
        };
        if !pts.is_empty() {
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for q in &pts {
                x0 = x0.min(q[0]);
                y0 = y0.min(q[1]);
                x1 = x1.max(q[0]);
                y1 = y1.max(q[1]);
            }
            let bw = (x1 - x0).max(120.0);
            let bh = (y1 - y0).max(120.0);
            ex.map_zoom = ((rect.width() - 90.0) / bw).min((rect.height() - 80.0) / bh).clamp(0.42, 2.2);
            ex.map_pan = -Vec2::new((x0 + x1) / 2.0, (y0 + y1) / 2.0) * ex.map_zoom;
        }
        ex.map_fit = false;
    }

    let radius = |i: usize, z: f32| (13.0 + (used_by[i].min(36) as f32).sqrt() * 2.0) * z.clamp(0.42, 1.45);

    let to_screen = |pos: [f32; 2], pan: Vec2, z: f32| rect.center() + pan + Vec2::new(pos[0], pos[1]) * z;
    let hit_node = |g_ref: &ModGraph, m: egui::Pos2, pan: Vec2, z: f32| {
        (0..g_ref.nodes.len())
            .rev()
            .filter(|&i| visible[i])
            .find(|&i| to_screen(g_ref.nodes[i].pos, pan, z).distance(m) <= radius(i, z) + 5.0)
    };

    if resp.drag_started() {
        ex.map_dragging = resp.interact_pointer_pos().and_then(|m| hit_node(g, m, ex.map_pan, ex.map_zoom));
    }
    if resp.dragged() {
        let delta = resp.drag_delta();
        if let Some(di) = ex.map_dragging {
            if di < g.nodes.len() {
                g.nodes[di].pos[0] += delta.x / ex.map_zoom;
                g.nodes[di].pos[1] += delta.y / ex.map_zoom;
                ex.map_alpha = 0.55;
            }
        } else {
            ex.map_pan += delta;
        }
    }
    if resp.drag_stopped() {
        ex.map_dragging = None;
    }
    if ex.map_alpha > 0.01 {
        g.step_live(ex.map_dragging, ex.map_alpha);
        ex.map_alpha *= if ex.map_dragging.is_some() { 0.96 } else { 0.88 };
        ui.ctx().request_repaint();
    }

    if resp.double_clicked() {
        ex.map_fit = true;
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            let old = ex.map_zoom;
            let new = (old * (1.0 + scroll * 0.0018)).clamp(0.12, 4.5);
            if let Some(mouse) = resp.hover_pos() {
                let rel = mouse - rect.center() - ex.map_pan;
                ex.map_pan -= rel * (new / old - 1.0);
            }
            ex.map_zoom = new;
        }
    }
    let zoom = ex.map_zoom;
    let to_screen = |pos: [f32; 2]| rect.center() + ex.map_pan + Vec2::new(pos[0], pos[1]) * zoom;
    let hover_node = ex.map_dragging.or_else(|| resp.hover_pos().and_then(|m| hit_node(g, m, ex.map_pan, zoom)));
    if hover_node.is_some() {
        ui.ctx().set_cursor_icon(if ex.map_dragging.is_some() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::PointingHand });
    }
    if resp.clicked() {
        ex.map_sel = hover_node;
    }

    let names_cache: Vec<String> = g.nodes.iter().map(|n| mod_display_name(n, visuals, mods_dir)).collect();
    let search = ex.map_search.trim().to_lowercase();
    let matches = |i: usize| {
        !search.is_empty()
            && (names_cache[i].to_lowercase().contains(&search)
                || g.nodes[i].id.contains(&search)
                || g.nodes[i].file.to_lowercase().contains(&search))
    };

    let focus = ex.map_dragging.or(hover_node).or(ex.map_sel);
    let related: std::collections::BTreeSet<usize> = match focus {
        Some(f) if f < g.nodes.len() => {
            g.chain(f)
        }
        _ => Default::default(),
    };
    let dim = |i: usize| focus.is_some() && !related.contains(&i);

    // Subtle radial halo background like Modbot / Obsidian
    painter.circle_filled(rect.center() + ex.map_pan * 0.25, rect.width().min(rect.height()) * 0.48, p.soft.gamma_multiply(0.32));

    // Edges
    for e in &g.edges {
        if !visible[e.from] || !visible[e.to] {
            continue;
        }
        let a = to_screen(g.nodes[e.from].pos);
        let b = to_screen(g.nodes[e.to].pos);
        let on_focus = focus.map(|f| e.from == f || e.to == f).unwrap_or(false);
        let missing = g.nodes[e.to].kind == NodeKind::Missing;
        let base = if e.conflict || missing { p.danger } else if on_focus { hex(0x94a3b8) } else { p.muted };
        let alpha = if focus.is_some() { if on_focus { 0.9 } else if related.contains(&e.from) && related.contains(&e.to) { 0.55 } else { 0.06 } } else if e.conflict || missing { 0.8 } else { 0.22 };
        let col = base.gamma_multiply(alpha);
        let w = if on_focus { 1.7_f32 } else { 1.0_f32 };
        if e.conflict {
            let len = a.distance(b).max(1.0);
            let dir = (b - a) / len;
            let mut t = 0.0;
            while t < len {
                let s = a + dir * t;
                let f = a + dir * (t + 6.0).min(len);
                painter.line_segment([s, f], Stroke::new(w + 0.4, col));
                t += 10.0;
            }
        } else {
            painter.line_segment([a, b], Stroke::new(w, col));
            let len = a.distance(b);
            let r_to = radius(e.to, zoom);
            if len > r_to + 8.0 && (on_focus || zoom > 1.05) {
                let dir = (b - a) / len;
                let tip = b - dir * (r_to + 2.0);
                let side = Vec2::new(-dir.y, dir.x);
                let s = 4.2;
                painter.add(egui::Shape::convex_polygon(
                    vec![tip, tip - dir * s * 1.6 + side * s, tip - dir * s * 1.6 - side * s],
                    col,
                    Stroke::NONE,
                ));
            }
        }
    }

    // Nodes (circular mod icons with colored outer rings)
    let mut label_candidates: Vec<(usize, egui::Pos2, f32, Color32, u8)> = vec![];
    let mut node_boxes: Vec<(usize, egui::Rect)> = Vec::new();
    for (i, n) in g.nodes.iter().enumerate() {
        if !visible[i] {
            continue;
        }
        let c = to_screen(n.pos);
        let r = radius(i, zoom);
        if !rect.expand(r + 30.0).contains(c) {
            continue;
        }
        node_boxes.push((i, egui::Rect::from_center_size(c, Vec2::splat(r * 2.0))));
        let is_prob = problems.contains(&i);
        let ring_col = node_ring_color(n, &names_cache[i], p, is_prob);
        let a: f32 = if dim(i) { 0.16 } else if n.disabled { 0.45 } else { 1.0 };

        if Some(i) == focus || matches(i) {
            painter.circle_filled(c, r + 6.5, ring_col.gamma_multiply(0.22));
        }
        painter.circle_filled(c, r, p.soft.gamma_multiply(a.max(0.35)));

        if let Some(tex) = mod_circle_tex(n, visuals, mods_dir) {
            let img_rect = egui::Rect::from_center_size(c, Vec2::splat((r - 1.2).max(4.0) * 2.0));
            let tint = Color32::WHITE.gamma_multiply(a);
            painter.image(
                tex.id(),
                img_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                tint,
            );
        } else {
            let fill = ring_col.gamma_multiply(a * 0.25);
            painter.circle_filled(c, (r - 1.5).max(3.0), fill);
            if r >= 9.0 {
                let letter: String = names_cache[i].chars().take(1).collect::<String>().to_uppercase();
                painter.text(c, egui::Align2::CENTER_CENTER, letter, FontId::proportional((r * 0.85).clamp(9.0, 16.0)), ring_col.gamma_multiply(a));
            }
        }

        let ring_w = if Some(i) == focus || matches(i) { 2.4_f32 } else { 1.5_f32 };
        painter.circle_stroke(c, r, Stroke::new(ring_w, ring_col.gamma_multiply(a)));

        let prio = if Some(i) == focus {
            3
        } else if matches(i) || related.contains(&i) || n.kind == NodeKind::Missing {
            2
        } else if used_by[i] >= 4 {
            1
        } else {
            0
        };
        if prio >= 2 || (!dim(i) && zoom >= 0.35) {
            let lcol = if dim(i) {
                p.muted.gamma_multiply(0.35)
            } else if n.kind == NodeKind::Missing {
                p.danger
            } else if Some(i) == focus || related.contains(&i) {
                p.text
            } else {
                p.secondary
            };
            label_candidates.push((i, c + Vec2::new(0.0, r + 9.0), r, lcol, prio));
        }
    }

    // Draw labels by priority, skipping overlapping ones so names stay crisp like picture-8.
    label_candidates.sort_by(|a, b| b.4.cmp(&a.4).then(used_by[b.0].cmp(&used_by[a.0])));
    let mut placed: Vec<egui::Rect> = Vec::new();
    for (i, pos, _r, col, prio) in label_candidates {
        let mut t = names_cache[i].clone();
        if t.chars().count() > 24 {
            t = t.chars().take(23).collect::<String>() + "…";
        }
        let font = FontId::proportional(if prio >= 2 { 11.5 } else { 10.5 });
        let gal = painter.layout_no_wrap(t.clone(), font.clone(), col);
        let lrect = egui::Rect::from_center_size(pos, gal.size() + Vec2::new(6.0, 2.0));
        if prio < 3 && placed.iter().any(|r| r.intersects(lrect)) {
            continue;
        }
        if prio < 2 && node_boxes.iter().any(|(nid, nr)| *nid != i && nr.intersects(lrect)) {
            continue;
        }
        placed.push(lrect);
        let shadow = painter.layout_no_wrap(t, font, Color32::BLACK.gamma_multiply(0.75));
        painter.galley(lrect.min + Vec2::new(4.0, 2.0), shadow, Color32::BLACK);
        painter.galley(lrect.min + Vec2::new(3.0, 1.0), gal, col);
    }

    // Floating top-right action pills ("Tela cheia" / "Sair da tela cheia" + "Compartilhar")
    // Use `new_child` so the parent `ui` cursor stays at `rect.max.y` below the canvas.
    let actions_rect = egui::Rect::from_min_max(
        egui::pos2((rect.max.x - 290.0).max(rect.min.x + 10.0), rect.min.y + 12.0),
        egui::pos2(rect.max.x - 12.0, rect.min.y + 42.0),
    );
    let mut actions_ui = ui.new_child(egui::UiBuilder::new().max_rect(actions_rect));
    actions_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let pill = |label: &str| {
            egui::Button::new(RichText::new(label).size(12.0).color(p.text))
                .fill(p.soft.gamma_multiply(0.9))
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(14))
        };
        if ui
            .add(pill("Compartilhar"))
            .on_hover_text("Salvar uma imagem deste mapa para compartilhar com amigos")
            .clicked()
        {
            ex.map_share_pending = true;
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        if ui
            .add(pill(if fullscreen { "Sair da tela cheia" } else { "Tela cheia" }))
            .on_hover_text(if fullscreen { "Voltar (Esc)" } else { "Expandir o mapa na janela inteira" })
            .clicked()
        {
            ex.map_fullscreen = !ex.map_fullscreen;
            ex.map_fit = true;
        }
    });

    if let Some(h) = hover_node {
        let (needs, used, conf) = g.relations(h);
        let mut tip = format!("{}  ·  precisa de {} · usado por {}", names_cache[h], needs.len(), used.len());
        if !conf.is_empty() {
            tip.push_str(&format!(" · {} conflito(s)", conf.len()));
        }
        let tip_y = if fullscreen { rect.min.y + 62.0 } else { rect.min.y + 18.0 };
        painter.text(egui::pos2(rect.min.x + 14.0, tip_y), egui::Align2::LEFT_CENTER, tip, FontId::proportional(12.0), p.text);
    }

    if fullscreen {
        painter.text(
            egui::pos2(rect.center().x, rect.max.y - 14.0),
            egui::Align2::CENTER_CENTER,
            "role para aproximar · arraste um mod para mexer · arraste o fundo para mover · clique duplo para centralizar · Esc para sair",
            FontId::proportional(11.5),
            p.muted,
        );
    }
}
