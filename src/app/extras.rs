//! Installed-page extras: the mod safety check, the "Mapa dos mods" graph and CurseForge
//! search/install; the CurseForge card in Settings; and the "nova versão" notice.

use super::{card, hex, App, Palette, Pending, View};
use crate::app_update::{self, AppReleaseInfo};
use crate::modmap::{ModGraph, NodeKind};
use crate::security::{PackSecurityReport, RiskLevel};
use egui::{Align, Color32, CornerRadius, FontId, Layout, RichText, Stroke, Vec2};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

const CF_KEY_PAGE: &str = "https://console.curseforge.com/";
const WARN: u32 = 0xd99a2b;

pub(super) struct Extras {
    // safety check
    sec_rx: Option<Receiver<(String, PackSecurityReport)>>,
    sec_report: Option<(String, PackSecurityReport)>,
    sec_show_safe: bool,
    /// MBL_VIEW=security starts the check when the Installed page opens (for screenshots).
    auto_scan: bool,
    // mod map
    pub show_map: bool,
    pub map_fullscreen: bool,
    map_rx: Option<Receiver<(String, ModGraph)>>,
    map: Option<(String, ModGraph)>,
    map_pan: Vec2,
    map_zoom: f32,
    map_fit: bool,
    map_sel: Option<usize>,
    map_dragging: Option<usize>,
    map_alpha: f32,
    map_search: String,
    map_problems_only: bool,
    pub map_last_rect: Option<egui::Rect>,
    pub map_share_pending: bool,
    pub map_share_notice: Option<String>,
    // Quests preview panel on the Installed page
    pub show_quests: bool,
    // CurseForge on the Installed page
    pub show_cf: bool,
    cf_query: String,
    cf_type: usize,
    cf_search_rx: Option<Receiver<Result<Value, String>>>,
    cf_hits: Vec<Value>,
    cf_error: Option<String>,
    cf_install_rx: Option<Receiver<Result<Value, String>>>,
    cf_installing: Option<String>,
    // CurseForge card in Settings
    cf_show_key: bool,
    pub(super) cf_popup: bool,
    cf_test_rx: Option<Receiver<Result<String, String>>>,
    cf_status: Option<(bool, String)>,
    // new Packpilot release
    upd_rx: Option<Receiver<Result<AppReleaseInfo, String>>>,
    pub upd_info: Option<AppReleaseInfo>,
}

impl Extras {
    pub fn new(check_updates: bool) -> Self {
        let upd_rx = check_updates.then(|| {
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(app_update::check_latest_release());
            });
            rx
        });
        // MBL_FAKE_UPDATE=v9.9.9 shows the notice without asking GitHub (for screenshots).
        let fake = std::env::var("MBL_FAKE_UPDATE").ok().map(|latest| AppReleaseInfo {
            current: env!("CARGO_PKG_VERSION").into(),
            has_update: true,
            release_url: app_update::REPO_RELEASES_PAGE.into(),
            download_url: None,
            notes_preview: String::new(),
            latest,
        });
        Extras {
            sec_rx: None,
            sec_report: None,
            sec_show_safe: false,
            auto_scan: std::env::var("MBL_VIEW").ok().as_deref() == Some("security"),
            show_map: std::env::var("MBL_VIEW").ok().as_deref() == Some("modmap"),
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
            map_problems_only: false,
            map_last_rect: None,
            map_share_pending: false,
            map_share_notice: None,
            show_quests: std::env::var("MBL_VIEW").ok().as_deref() == Some("installed-quests"),
            show_cf: std::env::var("MBL_VIEW").ok().as_deref() == Some("curseforge"),
            cf_query: String::new(),
            cf_type: 0,
            cf_search_rx: None,
            cf_hits: vec![],
            cf_error: None,
            cf_install_rx: None,
            cf_installing: None,
            cf_show_key: false,
            cf_popup: false,
            cf_test_rx: None,
            cf_status: None,
            upd_rx: if fake.is_some() { None } else { upd_rx },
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
        self.map = None;
        self.map_sel = None;
        self.map_dragging = None;
        self.map_alpha = 0.0;
        self.map_fit = true;
        self.cf_hits.clear();
        self.cf_error = None;
    }
}

fn fmt_downloads(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1} mi", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.0} mil", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn risk_color(p: &Palette, r: RiskLevel) -> Color32 {
    match r {
        RiskLevel::Safe => p.accent,
        RiskLevel::Warning => hex(WARN),
        RiskLevel::Critical => p.danger,
    }
}

impl App {
    /// Results that arrive while any page is open.
    pub(super) fn extras_poll(&mut self, ctx: &egui::Context) {
        let mut busy = false;
        if let Some(rx) = &self.ex.upd_rx {
            if let Ok(res) = rx.try_recv() {
                self.ex.upd_info = res.ok();
                self.ex.upd_rx = None;
            }
        }
        if let Some(rx) = &self.ex.sec_rx {
            busy = true;
            if let Ok(r) = rx.try_recv() {
                self.ex.sec_report = Some(r);
                self.ex.sec_rx = None;
            }
        }
        if let Some(rx) = &self.ex.map_rx {
            busy = true;
            if let Ok(m) = rx.try_recv() {
                self.ex.map = Some(m);
                self.ex.map_rx = None;
                self.ex.map_fit = true;
                self.ex.map_sel = None;
            }
        }
        if let Some(rx) = &self.ex.cf_search_rx {
            busy = true;
            if let Ok(res) = rx.try_recv() {
                match res {
                    Ok(v) => {
                        self.ex.cf_hits = v["hits"].as_array().cloned().unwrap_or_default();
                        self.ex.cf_error = self.ex.cf_hits.is_empty().then(|| "Nada encontrado no CurseForge para essa busca e versão.".to_string());
                    }
                    Err(e) => {
                        self.ex.cf_hits.clear();
                        self.ex.cf_error = Some(e);
                    }
                }
                self.ex.cf_search_rx = None;
            }
        }
        if let Some(rx) = &self.ex.cf_install_rx {
            busy = true;
            if let Ok(res) = rx.try_recv() {
                let name = self.ex.cf_installing.take().unwrap_or_default();
                self.installed_notice = Some(match res {
                    Ok(v) => {
                        let n = v["installed"].as_array().map(|a| a.len()).unwrap_or(0);
                        let failed: Vec<String> = v["failed"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                        let already = v["alreadyInstalled"].as_array().map(|a| a.len()).unwrap_or(0);
                        let mut msg = format!("{name}: {n} arquivo(s) instalado(s) do CurseForge e verificados contra vírus");
                        if already > 0 {
                            msg.push_str(&format!(", {already} já estava(m) instalado(s)"));
                        }
                        if !failed.is_empty() {
                            msg.push_str(&format!(". Não deu: {}", failed.join(" | ")));
                        }
                        (failed.is_empty(), msg + ".")
                    }
                    Err(e) => (false, e),
                });
                self.installed = None;
                self.ex.map = None;
                self.ex.sec_report = None;
                self.ex.cf_install_rx = None;
            }
        }
        if let Some(rx) = &self.ex.cf_test_rx {
            busy = true;
            if let Ok(res) = rx.try_recv() {
                self.ex.cf_status = Some(match res {
                    Ok(m) => (true, m),
                    Err(e) => (false, e),
                });
                self.ex.cf_test_rx = None;
            }
        }
        if busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }

    // ---------------- "nova versão" notice ----------------

    pub(super) fn update_banner(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(info) = self.ex.upd_info.clone() else { return };
        if !info.has_update || self.settings.dismissed_release == info.latest {
            return;
        }
        egui::TopBottomPanel::top("update_banner")
            .exact_height(34.0)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(p.accent_bg).inner_margin(egui::Margin::symmetric(22, 0)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(RichText::new("⬆").color(p.accent).size(14.0));
                    ui.label(
                        RichText::new(format!("Nova versão do Packpilot: {} (você está na {}).", info.latest, info.current))
                            .size(13.0)
                            .color(p.text),
                    );
                    let os = if cfg!(target_os = "macos") { "Mac" } else { "Windows" };
                    if ui
                        .add(egui::Button::new(RichText::new(format!("Baixar para {os}")).size(12.5).color(Color32::WHITE)).fill(p.accent).corner_radius(7))
                        .clicked()
                    {
                        crate::hosting::open_url(info.download_url.as_deref().unwrap_or(&info.release_url));
                    }
                    if ui.add(egui::Button::new(RichText::new("Ver novidades").size(12.5)).frame(false)).clicked() {
                        crate::hosting::open_url(&info.release_url);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new(RichText::new("✖").size(12.0).color(p.muted)).frame(false))
                            .on_hover_text("Não avisar sobre esta versão de novo")
                            .clicked()
                        {
                            self.settings.dismissed_release = info.latest.clone();
                        }
                    });
                });
            });
    }

    // ---------------- Installed page: toolbar buttons ----------------

    pub(super) fn installed_extra_buttons(&mut self, ui: &mut egui::Ui, p: &Palette, mods_dir: &str) {
        if self.ex.auto_scan {
            self.ex.auto_scan = false;
            self.start_security_scan(mods_dir);
        }
        let sec_busy = self.ex.sec_rx.is_some();
        if ui
            .add_enabled(!sec_busy, egui::Button::new("🛡 Segurança"))
            .on_hover_text("Procura vírus, cópias falsas e roubo de conta dentro de cada mod, e confere cada arquivo com o oficial do Modrinth")
            .clicked()
        {
            self.start_security_scan(mods_dir);
        }
        let map_btn = if self.ex.show_map { egui::Button::new(RichText::new("🕸 Mapa dos mods").color(p.accent)) } else { egui::Button::new("🕸 Mapa dos mods") };
        if ui.add(map_btn).on_hover_text("Veja como os mods se ligam: bibliotecas, dependências faltando e conflitos").clicked() {
            self.ex.show_map = !self.ex.show_map;
        }
        let quests_btn = if self.ex.show_quests { egui::Button::new(RichText::new("📜 Missões").color(p.accent)) } else { egui::Button::new("📜 Missões") };
        if ui.add(quests_btn).on_hover_text("Veja os capítulos e missões que este modpack possui").clicked() {
            self.ex.show_quests = !self.ex.show_quests;
        }
        let cf_btn = if self.ex.show_cf { egui::Button::new(RichText::new("+ CurseForge").color(p.accent)) } else { egui::Button::new("+ CurseForge") };
        if ui.add(cf_btn).on_hover_text("Buscar e instalar mods que só existem no CurseForge").clicked() {
            self.ex.show_cf = !self.ex.show_cf;
        }
    }

    fn start_security_scan(&mut self, mods_dir: &str) {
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
        } else if self.ex.cf_install_rx.is_some() {
            Some("Baixando do CurseForge e verificando cada arquivo contra vírus…")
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

    pub(super) fn installed_extra_panels(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        mods_dir: &str,
        sh_dir: &str,
        rp_dir: &str,
        mc: Option<String>,
        loader: Option<String>,
    ) {
        self.security_card(ui, p, mods_dir);
        if self.ex.show_cf {
            ui.add_space(10.0);
            self.curseforge_card(ui, p, [mods_dir, sh_dir, rp_dir], mc, loader);
        }
        if self.ex.show_map {
            ui.add_space(10.0);
            self.mod_map_card(ui, p, mods_dir);
        }
        if self.ex.show_quests {
            ui.add_space(10.0);
            let game_dir = std::path::Path::new(mods_dir)
                .parent()
                .map(|x| x.to_string_lossy().to_string())
                .unwrap_or_default();
            if !game_dir.is_empty() {
                self.modpack_quests_card(ui, p, &game_dir);
            }
        }
    }

    fn modpack_quests_card(&mut self, ui: &mut egui::Ui, _p: &Palette, game_dir: &str) {
        self.draw_quests_embedded(ui, game_dir);
    }

    fn security_card(&mut self, ui: &mut egui::Ui, p: &Palette, mods_dir: &str) {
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
                (format!("🛡 Nenhum vírus conhecido · {} aviso(s) para conferir", rep.warning_count), hex(WARN))
            } else {
                ("🛡 Tudo limpo".to_string(), p.accent)
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).strong().size(16.0).color(col));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new("✖").size(12.0).color(p.muted)).frame(false)).clicked() {
                        close = true;
                    }
                    if ui.small_button("Verificar de novo").clicked() {
                        self.start_security_scan(mods_dir);
                    }
                });
            });
            ui.label(RichText::new(&rep.summary).size(13.0).color(p.muted));
            ui.horizontal_wrapped(|ui| {
                for (n, label, c) in [
                    (rep.scanned_count, "verificados", p.text),
                    (rep.verified_modrinth_count, "idênticos ao oficial do Modrinth", p.accent),
                    (rep.warning_count, "com aviso", hex(WARN)),
                    (rep.critical_count, "perigosos", p.danger),
                ] {
                    egui::Frame::new().fill(p.bg).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(8).inner_margin(egui::Margin::symmetric(9, 4)).show(ui, |ui| {
                        ui.label(RichText::new(format!("{n} {label}")).size(12.5).color(c));
                    });
                }
            });
            ui.add_space(4.0);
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
                                if ui.add(egui::Button::new(RichText::new("Remover").size(12.5).color(p.danger)).frame(false)).clicked() {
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
                let lbl = if self.ex.sec_show_safe { format!("▾ Esconder os {} limpos", safe.len()) } else { format!("▸ Ver os {} limpos", safe.len()) };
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
        if let Some(file) = remove {
            self.pending_remove = Some(Pending { dir: mods_dir.to_string(), file, ext: ".jar" });
        }
    }

    fn curseforge_card(&mut self, ui: &mut egui::Ui, p: &Palette, dirs: [&str; 3], mc: Option<String>, loader: Option<String>) {
        let key = self.settings.curseforge_key();
        let mut open_settings = false;
        card(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Instalar do CurseForge").strong().size(15.5));
                ui.label(RichText::new("com verificação de vírus em cada arquivo").size(12.0).color(p.muted));
            });
            if key.is_empty() {
                ui.label(
                    RichText::new("Para instalar mods que só existem no CurseForge (como o FTB Quests), cole uma chave gratuita do CurseForge nas Configurações. Ela fica só neste computador.")
                        .size(13.0)
                        .color(p.muted),
                );
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("Abrir Configurações").color(Color32::WHITE)).fill(p.accent)).clicked() {
                        open_settings = true;
                    }
                    if ui.button("Criar chave grátis").clicked() {
                        crate::hosting::open_url(CF_KEY_PAGE);
                    }
                });
                return;
            }
            let target = match (&mc, &loader) {
                (Some(m), Some(l)) => format!("para {} {m}", super::loader_label(l)),
                (Some(m), None) => format!("para Minecraft {m}"),
                _ => "versão do perfil não identificada".to_string(),
            };
            ui.label(RichText::new(format!("Busca filtrada {target}. Prefira o Modrinth quando o mod existir lá.")).size(12.5).color(p.muted));
            let mut do_search = false;
            ui.horizontal(|ui| {
                const TYPES: [&str; 3] = ["Mods", "Shaders", "Pacotes de textura"];
                egui::ComboBox::from_id_salt("cf_type").width(130.0).selected_text(TYPES[self.ex.cf_type]).show_ui(ui, |ui| {
                    for (i, t) in TYPES.iter().enumerate() {
                        ui.selectable_value(&mut self.ex.cf_type, i, *t);
                    }
                });
                let r = ui.add(egui::TextEdit::singleline(&mut self.ex.cf_query).hint_text("ex.: FTB Quests").desired_width(300.0));
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    do_search = true;
                }
                let busy = self.ex.cf_search_rx.is_some();
                if ui.add_enabled(!busy && !self.ex.cf_query.trim().is_empty(), egui::Button::new("Buscar")).clicked() {
                    do_search = true;
                }
                if busy {
                    ui.add(egui::Spinner::new().color(p.accent));
                }
            });
            if do_search && !self.ex.cf_query.trim().is_empty() {
                let (k, q, m) = (key.clone(), self.ex.cf_query.trim().to_string(), mc.clone());
                let l = if self.ex.cf_type == 0 { loader.clone() } else { None };
                let pt = ["mod", "shader", "resourcepack"][self.ex.cf_type];
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let _ = tx.send(crate::curseforge::search(&k, &q, m.as_deref(), l.as_deref(), pt, 12));
                });
                self.ex.cf_search_rx = Some(rx);
                self.ex.cf_error = None;
            }
            if let Some(e) = &self.ex.cf_error {
                ui.label(RichText::new(e).size(12.5).color(p.danger));
            }
            let mut install: Option<(u64, String)> = None;
            for h in &self.ex.cf_hits {
                let risk = match h["safetyRisk"].as_str() {
                    Some("critical") => RiskLevel::Critical,
                    Some("warning") => RiskLevel::Warning,
                    _ => RiskLevel::Safe,
                };
                let name = h["name"].as_str().unwrap_or("").to_string();
                egui::Frame::new().fill(p.bg).stroke(Stroke::new(1.0_f32, if risk == RiskLevel::Critical { p.danger } else { p.border })).corner_radius(10).inner_margin(10).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&name).strong().size(13.5));
                        let authors: Vec<&str> = h["authors"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
                        ui.label(RichText::new(format!("por {} · {} downloads", authors.join(", "), fmt_downloads(h["downloads"].as_u64().unwrap_or(0)))).size(12.0).color(p.muted));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let busy = self.ex.cf_install_rx.is_some();
                            let can = risk != RiskLevel::Critical && mc.is_some() && !busy;
                            let btn = egui::Button::new(RichText::new("Instalar").color(Color32::WHITE)).fill(if can { p.accent } else { p.subtle });
                            let resp = ui.add_enabled(can, btn);
                            let resp = if risk == RiskLevel::Critical {
                                resp.on_disabled_hover_text("Bloqueado: parece uma cópia falsa de um mod famoso.")
                            } else {
                                resp.on_disabled_hover_text("Escolha um perfil com versão identificada.")
                            };
                            if resp.clicked() {
                                install = Some((h["modId"].as_u64().unwrap_or(0), name.clone()));
                            }
                            if ui.add(egui::Button::new(RichText::new("Página").size(12.5)).frame(false)).clicked() {
                                if let Some(u) = h["url"].as_str().filter(|u| u.starts_with("https://")) {
                                    crate::hosting::open_url(u);
                                }
                            }
                        });
                    });
                    let summary = h["summary"].as_str().unwrap_or("");
                    if !summary.is_empty() {
                        ui.label(RichText::new(summary).size(12.5).color(p.secondary));
                    }
                    for w in h["safetyWarnings"].as_array().cloned().unwrap_or_default() {
                        ui.label(RichText::new(format!("⚠ {}", w.as_str().unwrap_or(""))).size(12.0).color(risk_color(p, risk)));
                    }
                });
                ui.add_space(4.0);
            }
            if let Some((id, name)) = install {
                let dir = PathBuf::from(dirs[self.ex.cf_type]);
                let (k, m) = (key.clone(), mc.clone().unwrap_or_default());
                let l = if self.ex.cf_type == 0 { loader.clone().unwrap_or_default() } else { String::new() };
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = tx.send(crate::curseforge::install_with_deps(&k, id, &m, &l, &dir, false, &|_| {}));
                });
                self.ex.cf_install_rx = Some(rx);
                self.ex.cf_installing = Some(name);
                self.installed_notice = None;
            }
        });
        if open_settings {
            self.view = View::Settings;
        }
    }

    // ---------------- Mapa dos mods ----------------

    fn ensure_mod_map_loaded(&mut self, mods_dir: &str) {
        let stale = self.ex.map.as_ref().map(|(d, _)| d != mods_dir).unwrap_or(true);
        if stale && self.ex.map_rx.is_none() {
            let dir = mods_dir.to_string();
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let g = crate::modmap::build(std::path::Path::new(&dir));
                let _ = tx.send((dir, g));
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
                    self.ex.map = Some((dir_key, g));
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
                                    ui.checkbox(&mut self.ex.map_problems_only, "Só problemas");
                                    if ui.small_button("Centralizar").clicked() {
                                        self.ex.map_fit = true;
                                    }
                                });
                            });
                    });

                // Floating selected mod inspector in bottom-left
                if let Some(sel) = self.ex.map_sel.filter(|&s| s < g.nodes.len()) {
                    let node_title = mod_display_name(&g.nodes[sel], &self.mod_visuals, &dir_key);
                    let node_kind = g.nodes[sel].kind;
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
                                        ui,
                                        p,
                                        &g,
                                        &self.mod_visuals,
                                        &dir_key,
                                        &node_title,
                                        node_kind,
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
                self.ex.map = Some((dir_key, g));
            });
    }

    fn mod_map_card(&mut self, ui: &mut egui::Ui, p: &Palette, mods_dir: &str) {
        self.ensure_mod_map_loaded(mods_dir);
        card(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Mapa dos mods").strong().size(15.5));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Centralizar").clicked() {
                        self.ex.map_fit = true;
                    }
                    if ui.small_button("⟳").on_hover_text("Ler os mods de novo").clicked() {
                        self.ex.map = None;
                        self.ex.map_sel = None;
                        self.ex.map_fit = true;
                    }
                    ui.checkbox(&mut self.ex.map_problems_only, "Só problemas");
                    ui.add(egui::TextEdit::singleline(&mut self.ex.map_search).hint_text("procurar mod").desired_width(130.0));
                });
            });
            let Some((dir_key, mut g)) = self.ex.map.take() else {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().color(p.accent));
                    ui.label(RichText::new("Lendo os mods e as dependências de cada um…").color(p.muted));
                });
                return;
            };
            if g.nodes.is_empty() {
                self.ex.map = Some((dir_key, g));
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
                let node_file = g.nodes[sel].file.clone();
                let (needs, used_by, conflicts) = g.relations(sel);
                ui.add_space(6.0);
                let mut jump_to: Option<usize> = None;
                egui::Frame::new().fill(p.bg).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(10).inner_margin(10).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    jump_to = draw_selected_mod_details(
                        ui,
                        p,
                        &g,
                        &self.mod_visuals,
                        &dir_key,
                        &node_title,
                        node_kind,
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
            self.ex.map = Some((dir_key, g));
        });
    }

    // ---------------- Settings: CurseForge ----------------

    pub(super) fn settings_curseforge_card(&mut self, ui: &mut egui::Ui, p: &Palette) {
        card(ui, p, |ui| {
            ui.label(RichText::new("CurseForge (opcional)").strong().size(17.0));
            ui.label(
                RichText::new("Com a sua chave grátis do CurseForge, o Packpilot (e a sua IA) também buscam e instalam mods que só existem lá, como o FTB Quests. Cada arquivo baixado é conferido com o hash oficial e verificado contra vírus.")
                    .color(p.muted),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Chave da API");
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.curseforge_api_key)
                        .password(!self.ex.cf_show_key)
                        .hint_text("cole aqui a chave de console.curseforge.com")
                        .desired_width(330.0),
                );
                if ui.small_button(if self.ex.cf_show_key { "Esconder" } else { "Mostrar" }).clicked() {
                    self.ex.cf_show_key = !self.ex.cf_show_key;
                }
            });
            ui.horizontal(|ui| {
                let busy = self.ex.cf_test_rx.is_some();
                let key = self.settings.curseforge_key();
                if ui.add_enabled(!busy && !key.is_empty(), egui::Button::new("Testar chave")).clicked() {
                    let (tx, rx) = channel();
                    std::thread::spawn(move || {
                        let _ = tx.send(crate::curseforge::test_api_key(&key));
                    });
                    self.ex.cf_test_rx = Some(rx);
                    self.ex.cf_status = None;
                }
                if ui.button("Criar chave grátis").on_hover_text("Entre com sua conta, crie uma API key e cole acima").clicked() {
                    crate::hosting::open_url(CF_KEY_PAGE);
                }
                if busy {
                    ui.add(egui::Spinner::new().color(p.accent));
                }
            });
            if let Some((ok, msg)) = &self.ex.cf_status {
                ui.label(RichText::new(msg).size(12.5).color(if *ok { p.accent } else { p.danger }));
            } else if self.settings.curseforge_api_key.trim().is_empty() && !self.settings.curseforge_key().is_empty() {
                ui.label(RichText::new("Usando a chave da variável CURSEFORGE_API_KEY deste computador.").size(12.5).color(p.muted));
            }
            ui.label(RichText::new("A chave fica salva só neste computador e só é enviada para api.curseforge.com.").size(11.5).color(p.muted));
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
        return hex(0x38bdf8);
    }
    const RINGS: &[u32] = &[0xc084fc, 0x38bdf8, 0x34d399, 0xf472b6, 0xfbbf24, 0x60a5fa, 0xfb7185];
    let family = title.split(|c: char| !c.is_alphanumeric()).next().unwrap_or(title).to_ascii_lowercase();
    let h = family.bytes().fold(5381u32, |acc, b| acc.wrapping_mul(33).wrapping_add(b as u32));
    hex(RINGS[(h as usize) % RINGS.len()])
}

fn focus_map_node(ex: &mut Extras, g: &ModGraph, idx: usize) {
    if idx < g.nodes.len() {
        ex.map_sel = Some(idx);
        let pos = g.nodes[idx].pos;
        ex.map_zoom = ex.map_zoom.max(1.1);
        ex.map_pan = -Vec2::new(pos[0], pos[1]) * ex.map_zoom;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_selected_mod_details(
    ui: &mut egui::Ui,
    p: &Palette,
    g: &ModGraph,
    visuals: &std::collections::HashMap<String, super::ModVisualItem>,
    mods_dir: &str,
    title: &str,
    kind: NodeKind,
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
        if !file.is_empty() {
            ui.label(RichText::new(file).size(11.5).color(p.muted));
        }
    });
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
        ui.label(RichText::new("Remover este faz os mods de \"Usado por\" pararem de abrir.").size(11.5).color(hex(WARN)));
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
    let visible: Vec<bool> = (0..g.nodes.len()).map(|i| !ex.map_problems_only || problems.contains(&i)).collect();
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
            let (a, b, c) = g.relations(f);
            a.into_iter().chain(b).chain(c).chain(std::iter::once(f)).collect()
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
        let alpha = if focus.is_some() { if on_focus { 0.9 } else { 0.06 } } else if e.conflict || missing { 0.8 } else { 0.22 };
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
        painter.circle_filled(c, r, hex(0x16161a).gamma_multiply(a.max(0.35)));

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
