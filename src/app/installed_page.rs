//! Redesigned, Modbot-inspired tabbed "Instalados" page:
//! clean pack header + segmented tabs with live counts (Mods · Shaders · Texturas · Missões · Mapa · Saúde & RAM),
//! virtualized O(visible) mod/resourcepack lists for 144Hz smoothness even with 465+ mods, and full responsiveness.

use crate::i18n::tr;
use super::PackTask;
use super::pack_chat;
use super::shell::{self, bold, fmt_int};
use super::{
    card, clipped, fallback_mod_color, format_size, App, InstalledTab, ModStateFilter, Palette, Pending,
    PortTab, View,
};
use crate::minecraft::{self, FileEntry};
use egui::{Align, Color32, CornerRadius, FontId, Layout, RichText, Sense, Stroke, TextFormat, Vec2};
use std::sync::mpsc::channel;

pub(super) struct InstalledCtx<'a> {
    pub p: Palette,
    pub options: &'a [(String, String, String, String, Option<String>, Option<String>)],
    pub profiles_count: usize,
    pub pack_name: String,
    pub cur_game_dir: String,
    pub mods_dir: String,
    pub sh_dir: String,
    pub rp_dir: String,
    pub cur_mc: Option<String>,
    pub cur_loader: Option<String>,
    pub is_real_profile: bool,
    pub cur_is_isolated: bool,
    pub has_pack_info: bool,
    pub pack_chat_shown: bool,
    pub pack_has_msgs: bool,
}

pub(super) struct InstalledOutcome {
    pub ask_ai_health: Option<String>,
    pub start_libfix: bool,
    pub ask_ai_inspect: Option<String>,
    pub ask_ai_crash: Option<String>,
    pub ask_ai_new_pack: bool,
    pub ask_ai_prompt: Option<String>,
}

pub(super) enum PackSource {
    Local(std::path::PathBuf),
    Modrinth(String),
    CurseForge(crate::packs::Build),
    New(minecraft::NewPack),
}

impl App {
    pub(super) fn start_pack_import(&mut self, source: PackSource) {
        if self.import_pack_rx.is_some() { return; }
        let mut prefs = self.prefs();
        let launcher = self.settings.play_launcher.clone();
        let (tx, rx) = channel();
        let (ptx, prx) = channel();
        self.import_pack_rx = Some(rx);
        self.import_pack_progress_rx = Some(prx);
        self.import_pack_status = Some(tr("Preparando o modpack…", "Preparing modpack…").into());
        self.installed_notice = None;
        std::thread::spawn(move || {
            let progress = |s: String| { let _ = ptx.send(s); };
            if let PackSource::New(pack)=&source {prefs.launcher=pack.launcher.clone();}
            let env=minecraft::resolve_env(&prefs);
            let res = match source {
                PackSource::New(pack)=>pack.create(&env,&progress),
                PackSource::CurseForge(build)=>crate::curseforge::import_catalog_file(&prefs,&launcher,&build,&progress),
                PackSource::Local(file) => crate::modrinth::import_local_modpack_archive(&prefs, &launcher, &file, &progress),
                PackSource::Modrinth(version) => crate::modrinth::import_catalog_pack(&prefs, &launcher, &version, &progress),
            };
            let _ = tx.send(res.map(|v|(v,minecraft::detect_profiles(&env))));
        });
    }

    pub(super) fn begin_new_pack(&mut self){
        let launcher=match self.settings.play_launcher.as_str(){
            "official"|"prism"=>self.settings.play_launcher.clone(),
            _=>match minecraft::resolve_env(&self.prefs()){
                minecraft::Env::Official{..}=>"official".into(),
                minecraft::Env::Prism{..}=>"prism".into(),
            },
        };
        self.new_pack=Some(minecraft::NewPack{launcher,mc:self.versions.first().cloned().unwrap_or_default(),
            loader:"fabric".into(),..Default::default()});
    }

    fn new_pack_dialog(&mut self,ctx:&egui::Context,p:&Palette){
        let Some(pack)=self.new_pack.as_mut() else{return};
        let mut create=false;
        let mut cancel=false;
        let dialog=egui::Modal::new(egui::Id::new("new_pack")).show(ctx,|ui|{
            ui.set_width(392.0);
            ui.spacing_mut().item_spacing.y=8.0;
            ui.heading(tr("Novo modpack", "New modpack"));
            ui.label(tr("Nome", "Name"));
            ui.add(egui::TextEdit::singleline(&mut pack.name).desired_width(f32::INFINITY).char_limit(80).hint_text(tr("Meu mundo", "My world")));
            ui.label(tr("Versão do Minecraft", "Minecraft version"));
            egui::ComboBox::from_id_salt("new_mc").width(ui.available_width()).selected_text(&pack.mc).show_ui(ui,|ui|{
                for v in &self.versions {ui.selectable_value(&mut pack.mc,v.clone(),v);}
            });
            ui.label("Loader");
            ui.horizontal_wrapped(|ui|{
                for (id,label) in [("fabric","Fabric"),("forge","Forge"),("neoforge","NeoForge"),("vanilla","Vanilla")]{
                    ui.selectable_value(&mut pack.loader,id.into(),label);
                }
            });
            ui.label("Launcher");
            ui.horizontal(|ui|{
                ui.selectable_value(&mut pack.launcher,"official".into(),tr("Minecraft Launcher oficial", "Official Minecraft Launcher"));
                ui.selectable_value(&mut pack.launcher,"prism".into(),"Prism Launcher");
            });
            ui.label(tr("Memória RAM (GB)", "RAM (GB)"));
            static RAM_LIMIT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
            let limit = *RAM_LIMIT.get_or_init(|| minecraft::safe_client_ram_max_gb(crate::hosting::total_ram_gb()));
            egui::ComboBox::from_id_salt("new_ram").width(ui.available_width())
                .selected_text(pack.ram.map_or(tr("Padrão do launcher", "Launcher default").into(),|n|format!("{n} GB"))).show_ui(ui,|ui|{
                    ui.selectable_value(&mut pack.ram,None,tr("Padrão do launcher", "Launcher default"));
                    for n in 2..=limit {ui.selectable_value(&mut pack.ram,Some(n),format!("{n} GB"));}
                });
            let valid=pack.validate();
            if let Err(msg)=&valid {ui.colored_label(p.muted,msg);}
            ui.horizontal(|ui|{
                cancel=ui.button(tr("Cancelar", "Cancel")).clicked();
                create=ui.add_enabled(valid.is_ok() && self.import_pack_rx.is_none(),egui::Button::new(RichText::new(tr("Criar modpack", "Create modpack")).color(p.on_accent)).fill(p.accent)).clicked();
            });
        });
        if cancel || dialog.should_close(){self.new_pack=None;}
        else if create {if let Some(pack)=self.new_pack.take(){self.start_pack_import(PackSource::New(pack));}}
    }

    pub(super) fn installed_central_ui(&mut self, ui: &mut egui::Ui, ic: InstalledCtx<'_>) -> InstalledOutcome {
        let p = ic.p;
        self.ex.show_map = self.installed_tab == InstalledTab::Map;
        self.ex.show_quests = self.installed_tab == InstalledTab::Quests;
        self.trigger_auto_scan_if_pending(&ic.mods_dir);

        let mut out = InstalledOutcome {
            ask_ai_health: None,
            start_libfix: false,
            ask_ai_inspect: None,
            ask_ai_crash: None,
            ask_ai_new_pack: false,
            ask_ai_prompt: None,
        };

        if self.installed_launchers.is_none() {
            self.installed_launchers = Some(minecraft::detect_installed_launchers());
        }
        let launchers_list = self.installed_launchers.clone().unwrap_or_default();
        if self.settings.play_launcher.trim().is_empty() {
            self.settings.play_launcher = "auto".into();
        }

        let selected_profile_label = ic.options[self.profile_idx].0.clone();
        let play_busy = self.launch_rx.is_some() || self.delete_pack_rx.is_some() || self.import_pack_rx.is_some();

        let mut changed = false;
        let approved_play = self.desk.play.take().as_deref() == Some(ic.cur_game_dir.as_str());
        let mut start_play = approved_play;
        let mut start_import = false;
        let mut new_requested=false;
        let mut pick_folder = std::mem::take(&mut self.desk.pick_folder);
        let mut do_refresh = false;
        let mut start_delete_survey = false;
        let mut start_health_check = false;
        let mut start_update_check = self.desk.check_updates_for.take().is_some_and(|p|
            p == std::path::Path::new(&ic.cur_game_dir) && ic.cur_mc.is_some() && ic.cur_loader.is_some());
        let mut start_security_scan = false;

        let full_rect = ui.available_rect_before_wrap();
        let viewport_w = (full_rect.width() - 8.0).max(260.0);
        let width = match self.installed_tab {
            InstalledTab::Quests | InstalledTab::Map => viewport_w,
            _ => viewport_w.min(1320.0),
        };
        let pad = ((full_rect.width() - width) * 0.5).max(0.0);
        let content_rect = egui::Rect::from_min_max(
            egui::pos2(full_rect.min.x + pad, full_rect.min.y),
            egui::pos2(full_rect.min.x + pad + width, full_rect.max.y),
        );

        let (mods_n, shaders_n, packs_n, snaps_count) = self
            .installed
            .as_ref()
            .map(|c| (c.mods.len(), c.shaders.len(), c.packs.len(), c.snaps_count))
            .unwrap_or((0, 0, 0, 0));

        let (quests_count, quests_system) = if self.quests.scanned == ic.cur_game_dir {
            if let Some(tree) = &self.quests.tree {
                let n: usize = tree.chapters.iter().map(|c| c.quests.len()).sum();
                let sys = tree.chapters.first().map(|c| c.system.clone());
                (Some(n), sys)
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

        let active_ico_key = self
            .detection
            .as_ref()
            .and_then(|d| d.profiles.get(self.profile_idx))
            .map(Self::pack_icon_key)
            .unwrap_or_else(|| ic.cur_game_dir.replace('\\', "/").to_ascii_lowercase());
        let active_tex = self.pack_icons.get(&active_ico_key).and_then(|o| o.as_ref()).cloned();

        let mut subtitle_parts: Vec<String> = Vec::new();
        if let Some(ld) = ic.cur_loader.as_deref().filter(|s| !s.trim().is_empty()) {
            subtitle_parts.push(shell::loader_name(ld));
        }
        if let Some(mc) = ic.cur_mc.as_deref().filter(|s| !s.trim().is_empty()) {
            subtitle_parts.push(format!("Minecraft {mc}"));
        }
        let active = self.installed.as_ref().map_or(0,|c|c.mods.iter().filter(|m|!m.name.to_lowercase().ends_with(".disabled")).count());
        subtitle_parts.push(format!("{active} ativos de {mods_n} mods"));
        if self.settings.play_launcher != "auto" {
            subtitle_parts.push(minecraft::launcher_display_name(&self.settings.play_launcher).to_string());
        }
        let subtitle_line = subtitle_parts.join(" · ");

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(content_rect), |ui| {
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.set_max_width(width);
                ui.add_space(12.0);

                // =========================================================
                // 1. CLEAN MODBOT-STYLE PACK HEADER (pinned at top)
                // =========================================================
                let compact_header = width < 620.0;
                let draw_title_block = |ui: &mut egui::Ui, max_title_w: f32| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        let (ico_r, _) = ui.allocate_exact_size(Vec2::splat(42.0), Sense::hover());
                        shell::draw_pack_icon(
                            ui,
                            ico_r,
                            &ic.pack_name,
                            ic.cur_loader.as_deref().unwrap_or(""),
                            active_tex.as_ref(),
                            9,
                            &p,
                        );
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let tw = (max_title_w - 56.0).max(120.0);
                            let g = clipped(ui, &ic.pack_name, 20.5, p.text, tw, 1, false);
                            let (tr, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
                            resp.on_hover_text(format!("{}\n{subtitle_line}", ic.pack_name));
                            bold(ui.painter(), tr.min, g, p.text);
                            let sg = clipped(ui, &subtitle_line, 12.5, p.muted, tw, 1, false);
                            let (sr, _) = ui.allocate_exact_size(sg.size(), Sense::hover());
                            ui.painter().galley(sr.min, sg, p.muted);
                        });
                    });
                };

                let mut draw_header_actions = |ui: &mut egui::Ui,
                                           profile_idx: &mut usize,
                                           changed: &mut bool,
                                           start_play: &mut bool,
                                           start_import: &mut bool,
                                           pick_folder: &mut bool,
                                           start_delete_survey: &mut bool,
                                           settings: &mut crate::storage::Settings,
                                           pack_open: &mut Option<bool>,
                                           out: &mut InstalledOutcome,
                                           port_preselect: &mut Option<String>,
                                           port_tab: &mut PortTab,
                                           view: &mut View,
                                           running_idle: bool| {
                    ui.spacing_mut().item_spacing.x = 7.0;

                    // Primary green Play CTA
                    let play_lbl = if self.launch_rx.is_some() { tr("Preparando…", "Preparing…") } else { tr("▶ Jogar", "▶ Play") };
                    let play_btn = egui::Button::new(RichText::new(play_lbl).strong().size(13.0).color(p.on_accent))
                        .fill(p.accent)
                        .corner_radius(14)
                        .min_size(Vec2::new(82.0, 29.0));
                    if ui
                        .add_enabled(!ic.cur_game_dir.is_empty() && !play_busy, play_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(format!(
                            "Abrir este modpack ({})",
                            minecraft::launcher_display_name(&settings.play_launcher)
                        ))
                        .clicked()
                    {
                        *start_play = true;
                    }

                    if ui.add_enabled(!play_busy,egui::Button::new(RichText::new(tr("+ Novo modpack", "+ New modpack")).size(13.0).color(p.accent))
                        .fill(p.accent_bg).corner_radius(14).min_size(Vec2::new(112.0,29.0))).clicked(){new_requested=true;}

                    // Pack Chat toggle pill
                    if ic.has_pack_info && pack_chat::toggle_button(ui, &p, ic.pack_chat_shown, ic.pack_has_msgs) {
                        *pack_open = Some(!ic.pack_chat_shown);
                    }

                    // Compact "Opções" menu replacing the old 12-button wall
                    ui.menu_button(RichText::new(tr("Opções", "Options")).size(12.5).color(p.secondary), |ui| {
                        ui.set_min_width(220.0);
                        if ic.options.len() > 1 {
                            ui.menu_button(tr("Trocar instância", "Switch instance"), |ui| {
                                for (i, o) in ic.options.iter().enumerate() {
                                    if ui.selectable_label(i == *profile_idx, &o.0).clicked() {
                                        *profile_idx = i;
                                        *changed = true;
                                        ui.close_menu();
                                    }
                                }
                            });
                        }
                        ui.menu_button(
                            format!("Launcher: {}", minecraft::launcher_display_name(&settings.play_launcher)),
                            |ui| {
                                let prev = settings.play_launcher.clone();
                                ui.selectable_value(&mut settings.play_launcher, "auto".to_string(), tr("Auto (do pack)", "Auto (from pack)"));
                                for l in &launchers_list {
                                    let lbl = if l.installed {
                                        l.label.to_string()
                                    } else {
                                        format!("{} (não instalado)", l.label)
                                    };
                                    ui.add_enabled_ui(l.installed, |ui| {
                                        ui.selectable_value(&mut settings.play_launcher, l.id.to_string(), lbl);
                                    });
                                }
                                if settings.play_launcher != prev {
                                    ui.close_menu();
                                }
                            },
                        );
                        ui.separator();
                        if ui
                            .add_enabled(!play_busy, egui::Button::new(tr("Importar pack (.mrpack / .zip)…", "Import pack (.mrpack / .zip)…")))
                            .clicked()
                        {
                            *start_import = true;
                            ui.close_menu();
                        }
                        if ui.button(tr("Escolher outra pasta…", "Choose another folder…")).clicked() {
                            *pick_folder = true;
                            ui.close_menu();
                        }
                        if ui.button(tr("Abrir pasta de mods", "Open mods folder")).clicked() {
                            minecraft::open_folder(&ic.mods_dir);
                            ui.close_menu();
                        }
                        if !ic.cur_game_dir.is_empty() {
                            ui.separator();
                            if ui.add_enabled(running_idle, egui::Button::new(tr("O que tem no pack? (IA)", "What's in this pack? (AI)"))).clicked() {
                                out.ask_ai_inspect = Some(ic.cur_game_dir.clone());
                                ui.close_menu();
                            }
                            if ui.add_enabled(running_idle, egui::Button::new(tr("Corrigir crash (IA)", "Fix crash (AI)"))).clicked() {
                                out.ask_ai_crash = Some(ic.cur_game_dir.clone());
                                ui.close_menu();
                            }
                        }
                        if ic.is_real_profile {
                            if ui.button(tr("Portar / Exportar modpack", "Migrate / Export modpack")).clicked() {
                                *port_preselect = Some(ic.cur_game_dir.clone());
                                *port_tab = PortTab::Port;
                                *view = View::Port;
                                ui.close_menu();
                            }
                            ui.separator();
                            let can_del = ic.cur_is_isolated && !ic.cur_game_dir.is_empty() && !play_busy;
                            let del_btn = egui::Button::new(RichText::new(tr("Excluir modpack…", "Delete modpack…")).color(if can_del { p.danger } else { p.muted }));
                            if ui
                                .add_enabled(can_del, del_btn)
                                .on_disabled_hover_text(tr("Apenas modpacks isolados podem ser excluídos.", "Only isolated modpacks can be deleted."))
                                .clicked()
                            {
                                *start_delete_survey = true;
                                ui.close_menu();
                            }
                        }
                    });
                };

                let running_idle = self.running.is_none();
                if compact_header {
                    draw_title_block(ui, width);
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        draw_header_actions(
                            ui,
                            &mut self.profile_idx,
                            &mut changed,
                            &mut start_play,
                            &mut start_import,
                            &mut pick_folder,
                            &mut start_delete_survey,
                            &mut self.settings,
                            &mut self.shell.pack.open,
                            &mut out,
                            &mut self.port.preselect,
                            &mut self.port.tab,
                            &mut self.view,
                            running_idle,
                        );
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.set_width(width);
                        let actions_reserve = if ic.has_pack_info { 430.0 } else { 307.0 };
                        draw_title_block(ui, (width - actions_reserve).max(180.0));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            draw_header_actions(
                                ui,
                                &mut self.profile_idx,
                                &mut changed,
                                &mut start_play,
                                &mut start_import,
                                &mut pick_folder,
                                &mut start_delete_survey,
                                &mut self.settings,
                                &mut self.shell.pack.open,
                                &mut out,
                                &mut self.port.preselect,
                                &mut self.port.tab,
                                &mut self.view,
                                running_idle,
                            );
                        });
                    });
                }

                ui.add_space(10.0);

                // =========================================================
                // 2. MODBOT-STYLE SEGMENTED TAB BAR WITH LIVE COUNTS
                // =========================================================
                let health_badge: Option<String> = self
                    .health_report
                    .as_ref()
                    .filter(|(gd, _)| gd == &ic.cur_game_dir)
                    .map(|(_, rep)| format!("{}", rep.score))
                    .or_else(|| (snaps_count > 0).then(|| format!("{snaps_count}")));

                let tabs: [(InstalledTab, &str, Option<String>); 7] = [
                    (InstalledTab::Mods, "Mods", Some(fmt_int(mods_n))),
                    (InstalledTab::Shaders, "Shaders", Some(fmt_int(shaders_n))),
                    (InstalledTab::ResourcePacks, tr("Texturas", "Textures"), Some(fmt_int(packs_n))),
                    (InstalledTab::Quests, tr("Missões", "Quests"), quests_count.map(fmt_int)),
                    (InstalledTab::Map, tr("Mapa", "Map"), None),
                    (InstalledTab::Configs, "Configs", None),
                    (InstalledTab::HealthAndTools, tr("Saúde & RAM", "Health & RAM"), health_badge),
                ];

                let draw_tab_pills = |ui: &mut egui::Ui, current_tab: &mut InstalledTab| {
                    egui::Frame::new()
                        .fill(p.soft)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(15)
                        .inner_margin(egui::Margin::symmetric(4, 3))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
                                for (tab, label, count) in &tabs {
                                    let sel = *current_tab == *tab;
                                    let mut job = egui::text::LayoutJob::default();
                                    job.append(
                                        label,
                                        0.0,
                                        TextFormat {
                                            font_id: FontId::proportional(12.5),
                                            color: if sel { p.accent } else { p.secondary },
                                            ..Default::default()
                                        },
                                    );
                                    if let Some(cnt) = count {
                                        job.append(
                                            &format!("  {cnt}"),
                                            0.0,
                                            TextFormat {
                                                font_id: FontId::proportional(11.0),
                                                color: if sel { p.accent } else { p.muted },
                                                ..Default::default()
                                            },
                                        );
                                    }
                                    let b = egui::Button::new(job)
                                        .fill(if sel { p.accent_bg } else { Color32::TRANSPARENT })
                                        .stroke(Stroke::NONE)
                                        .corner_radius(9)
                                        .min_size(Vec2::new(0.0, 26.0));
                                    if ui.add(b).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                        *current_tab = *tab;
                                    }
                                }
                            });
                        });
                };

                let draw_refresh_btn = |ui: &mut egui::Ui, do_refresh: &mut bool| {
                    let ref_btn = egui::Button::new(RichText::new(tr("Recarregar", "Reload")).size(12.0).color(p.secondary))
                        .fill(p.soft)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(12)
                        .min_size(Vec2::new(0.0, 28.0));
                    if ui
                        .add(ref_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(tr("Recarregar arquivos, ícones e missões deste modpack", "Reload files, icons and quests for this modpack"))
                        .clicked()
                    {
                        *do_refresh = true;
                    }
                };

                let show_quest_sys = self.installed_tab == InstalledTab::Quests && quests_system.is_some();
                let wide_tab_row = width >= if show_quest_sys { 810.0 } else { 730.0 };
                if wide_tab_row {
                    ui.horizontal(|ui| {
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                        draw_tab_pills(ui, &mut self.installed_tab);
                        if show_quest_sys {
                            if let Some(sys) = &quests_system {
                                ui.label(RichText::new(sys).size(12.0).color(p.muted));
                            }
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            draw_refresh_btn(ui, &mut do_refresh);
                        });
                    });
                } else {
                    draw_tab_pills(ui, &mut self.installed_tab);
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                        draw_refresh_btn(ui, &mut do_refresh);
                        if show_quest_sys {
                            if let Some(sys) = &quests_system {
                                ui.label(RichText::new(sys).size(12.0).color(p.muted));
                            }
                        }
                    });
                }

                // Transient notice / busy indicator (0px when idle)
                if let Some((ok, msg)) = &self.installed_notice {
                    ui.add_space(6.0);
                    ui.label(RichText::new(msg).size(12.5).color(if *ok { p.accent } else { p.danger }));
                }
                let extra_busy = self.installed_extra_busy();
                if self.import_pack_rx.is_some()
                    || self.delete_pack_rx.is_some()
                    || self.launch_rx.is_some()
                    || self.health_rx.is_some()
                    || self.update_check_rx.is_some()
                    || self.update_apply_rx.is_some()
                    || self.backup_busy_rx.is_some()
                    || extra_busy.is_some()
                {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(14.0).color(p.accent));
                        let busy_msg = if self.import_pack_rx.is_some() {
                            self.import_pack_status.as_deref().unwrap_or(tr("Importando modpack baixado…", "Importing downloaded modpack…"))
                        } else if self.delete_pack_rx.is_some() {
                            tr("Excluindo modpack e limpando o perfil no launcher…", "Deleting modpack and removing launcher profile…")
                        } else if self.launch_rx.is_some() {
                            self.launch_status.as_deref().unwrap_or(tr("Preparando o modpack no launcher…", "Preparing modpack in the launcher…"))
                        } else if let Some(m) = extra_busy {
                            m
                        } else if self.update_apply_rx.is_some() {
                            tr("Salvando backup automático e atualizando mods no Modrinth…", "Backing up and updating mods from Modrinth…")
                        } else if self.update_check_rx.is_some() {
                            tr("Consultando versões mais novas no Modrinth…", "Checking Modrinth for newer versions…")
                        } else if self.backup_busy_rx.is_some() {
                            tr("Cuidando dos backups…", "Managing backups…")
                        } else {
                            tr("Analisando mods, dependências e otimização de FPS…", "Checking mods, dependencies and FPS optimization…")
                        };
                        ui.label(RichText::new(busy_msg).size(12.5).color(p.muted));
                    });
                }

                ui.add_space(10.0);

                // =========================================================
                // 3. DEDICATED TAB BODY (fills remaining height cleanly!)
                // =========================================================
                let mut remove: Option<Pending> = None;
                let mut toggle_mod: Option<(String, String)> = None;

                match self.installed_tab {
                    InstalledTab::Configs => self.editor.configs(ui, std::path::Path::new(&ic.cur_game_dir)),
                    InstalledTab::Mods => {
                        if ui.button(tr("Coleções", "Collections")).clicked() {
                            self.kits.open(Some(super::desk::Target{name:ic.pack_name.clone(),root:ic.cur_game_dir.clone().into(),mc:ic.cur_mc.clone().unwrap_or_default(),loader:ic.cur_loader.clone().unwrap_or_default(),..Default::default()}),None);
                        }
                        self.draw_installed_mods_tab(
                            ui,
                            &p,
                            width,
                            &ic,
                            &mut start_update_check,
                            &mut start_security_scan,
                            &mut pick_folder,
                            &mut start_import,
                            &mut remove,
                            &mut toggle_mod,
                            &mut out,
                        );
                    }
                    InstalledTab::Shaders => {
                        self.editor.shader(ui,std::path::Path::new(&ic.cur_game_dir));
                        self.draw_installed_shaders_tab(ui, &p, width, &ic, &mut remove, &mut out);
                    }
                    InstalledTab::ResourcePacks => {
                        self.draw_installed_resourcepacks_tab(ui, &p, width, &ic, &mut remove, &mut out);
                    }
                    InstalledTab::Quests => {
                        egui::ScrollArea::vertical()
                            .id_salt(("inst_quests_scroll", &ic.cur_game_dir))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width((width - 10.0).max(240.0));
                                if !ic.cur_game_dir.is_empty() {
                                    self.draw_quests_embedded(ui, &ic.cur_game_dir);
                                } else {
                                    ui.label(RichText::new(tr("Selecione um modpack para ver suas missões.", "Select a modpack to view its quests.")).color(p.muted));
                                }
                                ui.add_space(14.0);
                            });
                    }
                    InstalledTab::Map => {
                        egui::ScrollArea::vertical()
                            .id_salt(("inst_map_scroll", &ic.mods_dir))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width((width - 10.0).max(240.0));
                                self.mod_map_card(ui, &p, &ic.mods_dir);
                                ui.add_space(14.0);
                            });
                    }
                    InstalledTab::HealthAndTools => {
                        egui::ScrollArea::vertical()
                            .id_salt(("inst_tools_scroll", &ic.cur_game_dir))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let inner_w = (width - 12.0).max(240.0);
                                ui.set_width(inner_w);
                                ui.set_max_width(inner_w);
                                self.draw_installed_health_and_tools_tab(
                                    ui,
                                    &p,
                                    inner_w,
                                    &ic,
                                    &mut start_health_check,
                                    &mut start_security_scan,
                                    &mut out,
                                );
                                ui.add_space(16.0);
                            });
                    }
                }

                if let Some((dir, file)) = toggle_mod {
                    match minecraft::toggle_mod_file(&dir, &file) {
                        Ok(new_name) => {
                            let state = if new_name.ends_with(".disabled") { "desativado" } else { "ativado" };
                            self.invalidate_pack_checks();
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

        // ---- Deferred actions ----
        if start_play && !approved_play {
            self.desk_from_pack(&ic, super::desk::Tab::Diagnose);
        } else if start_play && !play_busy {
            self.desk.launch_target=Some(ic.cur_game_dir.clone());
            let env = minecraft::resolve_env(&self.prefs());
            let gd = std::path::PathBuf::from(&ic.cur_game_dir);
            let chosen = self.settings.play_launcher.clone();
            let lv_hint = self
                .detection
                .as_ref()
                .and_then(|d| d.profiles.get(self.profile_idx))
                .and_then(|pr| pr.loader_version.clone());
            let hints = minecraft::LaunchHints {
                name: Some(selected_profile_label),
                mc_version: ic.cur_mc.clone(),
                loader: ic.cur_loader.clone(),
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
        if start_import || self.desk.import.is_some() {
            if let Some(file) = self.desk.import.take().or_else(||rfd::FileDialog::new()
                .set_title(tr("Escolha o modpack baixado (.mrpack ou .zip do CurseForge)", "Choose a downloaded modpack (.mrpack or CurseForge .zip)"))
                .add_filter("Modpacks (.mrpack, .zip)", &["mrpack", "zip"])
                .pick_file())
            {
                self.start_pack_import(PackSource::Local(file));
            }
        }
        if pick_folder {
            if let Some(d) = rfd::FileDialog::new().set_title(tr("Escolha a pasta do modpack", "Choose modpack folder")).pick_folder() {
                self.installed_custom_dir = d.to_string_lossy().to_string();
                self.profile_idx = ic.profiles_count;
                changed = true;
            }
        }
        if new_requested {self.begin_new_pack();}
        self.new_pack_dialog(ui.ctx(),&p);
        if start_delete_survey {
            let env = minecraft::resolve_env(&self.prefs());
            let survey = minecraft::survey_delete_modpack(&env, std::path::Path::new(&ic.cur_game_dir));
            if survey.can_delete {
                self.pending_delete_pack = Some(survey);
            } else {
                self.installed_notice = Some((
                    false,
                    survey.block_reason.unwrap_or_else(|| "Não é possível excluir esta pasta.".into()),
                ));
            }
        }
        if start_health_check && self.health_rx.is_none() && !ic.cur_game_dir.is_empty() {
            let gd = std::path::PathBuf::from(&ic.cur_game_dir);
            let ld = ic.cur_loader.clone();
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(crate::health::check_modpack_health(&gd, ld.as_deref()));
            });
            self.health_rx = Some(PackTask::new(&ic.cur_game_dir, rx));
        }
        if start_update_check && self.update_check_rx.is_none() && self.update_apply_rx.is_none() {
            let md = std::path::PathBuf::from(&ic.mods_dir);
            let mc = ic.cur_mc.clone().unwrap_or_default();
            let ld = ic.cur_loader.clone().unwrap_or_default();
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(crate::updater::check_updates(&md, &mc, &ld));
            });
            self.update_check_rx = Some(PackTask::new(&ic.cur_game_dir, rx));
            self.update_plan = None;
            self.installed_notice = None;
        }
        if start_security_scan && !self.security_scan_busy() {
            self.start_security_scan(&ic.mods_dir);
        }
        if do_refresh {
            self.editor.refresh();
            self.detection = None;
            self.installed_launchers = None;
            self.mod_visuals.clear();
            self.mod_visuals_dir.clear();
            self.mod_visuals_rx.clear();
            self.pack_icons.clear();
            self.pack_icons_requested.clear();
            self.pack_icons_rx.clear();
            self.quests.scanned.clear();
            self.quests_preload_rx = None;
            changed = true;
        }
        if changed {
            self.installed = None;
            self.invalidate_pack_checks();
            self.installed_notice = None;
            self.ram_cached = None;
            self.ram_selected_gb = 0;
            self.installed_scroll_top = true;
            self.installed_state_filter = ModStateFilter::All;
            self.shell.pack.fresh = false;
            self.ex.profile_changed();
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_installed_mods_tab(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        width: f32,
        ic: &InstalledCtx<'_>,
        start_update_check: &mut bool,
        start_security_scan: &mut bool,
        pick_folder: &mut bool,
        start_import: &mut bool,
        remove: &mut Option<Pending>,
        toggle_mod: &mut Option<(String, String)>,
        out: &mut InstalledOutcome,
    ) {
        let Some(cache) = self.installed.as_ref() else { return };
        let mods_all = cache.mods.clone();
        let all_empty = !ic.is_real_profile && !self.has_security_report(&ic.mods_dir) && ic.options.len() == 1 && cache.mods.is_empty() && cache.shaders.is_empty() && cache.packs.is_empty();

        if all_empty {
            card(ui, p, |ui| {
                ui.label(RichText::new(tr("Nenhum modpack detectado ainda", "No modpacks detected yet")).strong().size(15.5));
                ui.label(
                    RichText::new(tr("O Packpilot procura automaticamente no Launcher oficial, Prism, Modrinth App, ATLauncher e CurseForge. Você também pode importar um modpack ou montar um novo no Chat.", "Packpilot checks the official launcher, Prism, Modrinth App, ATLauncher and CurseForge. You can also import a modpack or build one in Chat."))
                        .size(13.0)
                        .color(p.muted),
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(self.import_pack_rx.is_none(),egui::Button::new(tr("+ Novo modpack", "+ New modpack"))).clicked(){self.begin_new_pack();}
                    if ui.add(egui::Button::new(RichText::new(tr("Criar meu primeiro pack no Chat", "Build my first pack in Chat")).color(p.on_accent).strong()).fill(p.accent)).clicked() {
                        out.ask_ai_new_pack = true;
                    }
                    if ui.button(tr("Importar pack (.mrpack / .zip)…", "Import pack (.mrpack / .zip)…")).clicked() {
                        *start_import = true;
                    }
                    if ui.button(tr("Escolher pasta…", "Choose folder…")).clicked() {
                        *pick_folder = true;
                    }
                });
            });
            return;
        }

        ui.horizontal_wrapped(|ui|{
            if ui.button(tr("+ Adicionar mods", "+ Add mods")).clicked(){
                let target=super::desk::Target{name:ic.pack_name.clone(),root:ic.cur_game_dir.clone().into(),
                    mc:ic.cur_mc.clone().unwrap_or_default(),loader:ic.cur_loader.clone().unwrap_or_default(),..Default::default()};
                self.open_catalog((!ic.cur_game_dir.is_empty()).then_some(target),String::new(),false);
            }
            for (label,tab) in [(tr("Diagnóstico", "Diagnostics"),super::desk::Tab::Diagnose),(tr("Mundos", "Worlds"),super::desk::Tab::Worlds),(tr("Memória e ajustes", "Memory and settings"),super::desk::Tab::Memory)] {
                if ui.button(label).clicked(){self.desk_from_pack(ic,tab);}
            }
        });
        ui.add_space(6.0);
        let disabled_cnt = mods_all.iter().filter(|f| f.name.to_lowercase().ends_with(".disabled")).count();
        let enabled_cnt = mods_all.len().saturating_sub(disabled_cnt);

        // Responsive Mods toolbar: single row on wide widths, clean wrap on narrow widths (zero overlap)
        let sec_busy = self.security_scan_busy();
        let upd_busy = self.update_check_rx.is_some() || self.update_apply_rx.is_some();
        let can_upd = ic.cur_mc.is_some() && ic.cur_loader.is_some() && !upd_busy;
        let search_hint = if width < 500.0 { tr("Filtrar mods…", "Filter mods…") } else { tr("Filtrar mods por nome…", "Filter mods by name…") };
        let search_w = (width * 0.34).clamp(135.0, 280.0);
        let wide_mods_bar = width >= if disabled_cnt > 0 { 680.0 } else { 440.0 };

        let draw_mods_left = |ui: &mut egui::Ui,
                              filter: &mut String,
                              state_filter: &mut ModStateFilter| {
            ui.add_sized(
                [search_w, 28.0],
                egui::TextEdit::singleline(filter)
                    .hint_text(RichText::new(search_hint).color(p.muted))
                    .margin(egui::Margin::symmetric(10, 5)),
            );
            if !filter.is_empty() {
                if ui.add(egui::Button::new(RichText::new(tr("Limpar", "Clear")).size(11.5).color(p.muted)).fill(p.soft).corner_radius(8)).clicked() {
                    filter.clear();
                }
            }
            if disabled_cnt > 0 {
                for (st, lbl) in [
                    (ModStateFilter::All, crate::i18n::fmt!("Todos ({})", "All ({})", mods_all.len())),
                    (ModStateFilter::Enabled, crate::i18n::fmt!("Ativos ({enabled_cnt})", "Enabled ({enabled_cnt})")),
                    (ModStateFilter::Disabled, crate::i18n::fmt!("Desligados ({disabled_cnt})", "Disabled ({disabled_cnt})")),
                ] {
                    let sel = *state_filter == st;
                    let b = egui::Button::new(RichText::new(lbl).size(11.5).color(if sel { p.accent } else { p.muted }))
                        .fill(if sel { p.accent_bg } else { p.soft })
                        .stroke(Stroke::new(1.0_f32, if sel { p.accent.gamma_multiply(0.6) } else { p.border }))
                        .corner_radius(10);
                    if ui.add(b).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        *state_filter = st;
                    }
                }
            }
        };

        let draw_mods_right = |ui: &mut egui::Ui,
                               start_update_check: &mut bool,
                               start_security_scan: &mut bool,
                               reverse_order: bool| {
            let mut draw_sec = |ui: &mut egui::Ui| {
                let sec_btn = egui::Button::new(RichText::new(tr("Segurança", "Safety")).size(12.0).color(p.secondary))
                    .fill(p.soft)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(9)
                    .min_size(Vec2::new(0.0, 27.0));
                if ui
                    .add_enabled(!sec_busy, sec_btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Procura vírus, cópias falsas e confere os arquivos no Modrinth")
                    .clicked()
                {
                    *start_security_scan = true;
                }
            };
            let mut draw_upd = |ui: &mut egui::Ui| {
                let upd_btn = egui::Button::new(RichText::new(tr("Atualizar mods", "Update mods")).size(12.0).color(p.secondary))
                    .fill(p.soft)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(9)
                    .min_size(Vec2::new(0.0, 27.0));
                if ui
                    .add_enabled(can_upd, upd_btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_disabled_hover_text("Selecione um modpack com versão e loader identificados.")
                    .clicked()
                {
                    *start_update_check = true;
                }
            };
            if reverse_order {
                draw_sec(ui);
                draw_upd(ui);
            } else {
                draw_upd(ui);
                draw_sec(ui);
            }
        };

        if wide_mods_bar {
            ui.horizontal(|ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                draw_mods_left(ui, &mut self.installed_filter, &mut self.installed_state_filter);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    draw_mods_right(ui, start_update_check, start_security_scan, true);
                });
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                draw_mods_left(ui, &mut self.installed_filter, &mut self.installed_state_filter);
                draw_mods_right(ui, start_update_check, start_security_scan, false);
            });
        }

        // Inline update banner when updates are ready
        let mut review=None;
        if let Some((gd, plan)) = self.update_plan.as_ref() {
            if gd == &ic.cur_game_dir && !plan.available.is_empty()
                && ic.cur_mc.as_deref().map(str::trim) == Some(plan.mc_version.as_str())
                && ic.cur_loader.as_deref().is_some_and(|l| l.trim().eq_ignore_ascii_case(&plan.loader)) {
                ui.add_space(8.0);
                card(ui, p, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("{} atualização(ões) disponível(is) no Modrinth", plan.available.len()))
                                .strong()
                                .size(14.0)
                                .color(p.accent),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let applying = upd_busy || self.backup_busy_rx.is_some() || self.libfix_rx.is_some();
                            let count = self.selected_updates.len();
                            let btn = egui::Button::new(
                                RichText::new(format!("Atualizar ({count})"))
                                    .color(p.on_accent)
                                    .strong()
                                    .size(12.0),
                            )
                            .fill(p.accent)
                            .corner_radius(9);
                            if ui.add_enabled(!applying && count > 0, btn).clicked() {
                                review=Some(plan.available.iter().filter(|u|self.selected_updates.contains(&u.old_filename)).cloned().collect());
                            }
                        });
                    });
                    ui.label(
                        RichText::new("Um backup automático é salvo antes de atualizar. Seus mundos nunca são alterados.")
                            .size(11.5)
                            .color(p.muted),
                    );
                    egui::ScrollArea::vertical()
                        .id_salt("available_updates")
                        .max_height(160.0)
                        .auto_shrink([false, false])
                        .show_rows(ui, 22.0, plan.available.len(), |ui, range| {
                            for u in &plan.available[range] {
                                let mut checked = self.selected_updates.contains(&u.old_filename);
                                let label = format!("{}  ·  {} → {}  ·  {}", u.old_filename, u.old_version, u.new_version, format_size(u.size_bytes));
                                if ui.add_enabled(!upd_busy, egui::Checkbox::new(&mut checked, RichText::new(label).size(12.5))).changed() {
                                    if checked {
                                        self.selected_updates.insert(u.old_filename.clone());
                                    } else {
                                        self.selected_updates.remove(&u.old_filename);
                                    }
                                }
                            }
                        });
                });
            }
        }

        if let Some(list)=review{ self.review_updates(ic,list); }

        // Inline security report if the user just ran it from the Mods tab
        if self.has_security_report(&ic.mods_dir) {
            self.security_card(ui, p, &ic.mods_dir, &ic.pack_name);
        }

        ui.add_space(8.0);

        if mods_all.is_empty() {
            card(ui, p, |ui| {
                ui.label(RichText::new(tr("Nenhum mod instalado neste perfil ainda.", "No mods installed in this profile yet.")).strong().size(14.5));
                ui.add_space(4.0);
                ui.label(RichText::new("Descreva os mods que você quer no chat e a sua IA procura no Modrinth ou CurseForge (sem chave de API) e instala com todas as dependências.").size(12.5).color(p.muted));
                ui.add_space(8.0);
                let btn = egui::Button::new(RichText::new(tr("Pedir mods para minha IA", "Ask my AI for mods")).color(p.on_accent).strong())
                    .fill(p.accent)
                    .corner_radius(10);
                if ui.add(btn).clicked() {
                    out.ask_ai_prompt = Some("Me sugira bons mods de otimização e qualidade de vida para instalar nesta instância.".into());
                }
            });
            return;
        }

        let q = self.installed_filter.trim().to_ascii_lowercase();
        let filtered: Vec<&FileEntry> = mods_all
            .iter()
            .filter(|f| {
                let is_dis = f.name.to_lowercase().ends_with(".disabled");
                match self.installed_state_filter {
                    ModStateFilter::All => true,
                    ModStateFilter::Enabled => !is_dis,
                    ModStateFilter::Disabled => is_dis,
                }
            })
            .filter(|f| {
                if q.is_empty() {
                    return true;
                }
                let vis_key = format!("{}\n{}", ic.mods_dir, crate::mod_icons::canonical_filename(&f.name));
                let dn = self
                    .mod_visuals
                    .get(&vis_key)
                    .and_then(|v| v.display_name.as_deref())
                    .unwrap_or("");
                f.name.to_ascii_lowercase().contains(&q) || dn.to_ascii_lowercase().contains(&q)
            })
            .collect();

        self.draw_virtual_file_list(
            ui,
            p,
            width,
            &ic.mods_dir,
            true,
            &filtered,
            "Nenhum mod encontrado com esse filtro.",
            remove,
            toggle_mod,
        );
    }

    fn draw_installed_shaders_tab(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        width: f32,
        ic: &InstalledCtx<'_>,
        remove: &mut Option<Pending>,
        out: &mut InstalledOutcome,
    ) {
        let Some(cache) = self.installed.as_ref() else { return };
        let shaders = cache.shaders.clone();

        let draw_shader_cta = |ui: &mut egui::Ui, out: &mut InstalledOutcome| {
            let btn = egui::Button::new(RichText::new(tr("+ Instalar shader com IA", "+ Install shader with AI")).size(12.0).color(p.accent))
                .fill(p.accent_bg)
                .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.55)))
                .corner_radius(10)
                .min_size(Vec2::new(0.0, 27.0));
            if ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                out.ask_ai_prompt = Some("Me recomende e instale um bom shader compatível com este modpack e com o meu PC.".into());
            }
        };
        if width >= 460.0 {
            ui.horizontal(|ui| {
                ui.set_width(width);
                if shaders.len() > 6 {
                    let sw = (width * 0.34).clamp(140.0, 260.0);
                    ui.add_sized(
                        [sw, 28.0],
                        egui::TextEdit::singleline(&mut self.installed_filter)
                            .hint_text(tr("Filtrar shaders…", "Filter shaders…"))
                            .margin(egui::Margin::symmetric(10, 5)),
                    );
                } else {
                    ui.label(RichText::new("Pacotes de shader instalados nesta instância").size(12.5).color(p.muted));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    draw_shader_cta(ui, out);
                });
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                if shaders.len() > 6 {
                    let sw = (width * 0.45).clamp(130.0, 220.0);
                    ui.add_sized(
                        [sw, 28.0],
                        egui::TextEdit::singleline(&mut self.installed_filter)
                            .hint_text(tr("Filtrar shaders…", "Filter shaders…"))
                            .margin(egui::Margin::symmetric(10, 5)),
                    );
                }
                draw_shader_cta(ui, out);
            });
        }

        ui.add_space(8.0);

        if shaders.is_empty() {
            card(ui, p, |ui| {
                ui.label(RichText::new(tr("Nenhum shader instalado ainda", "No shaders installed yet")).strong().size(14.5));
                ui.add_space(4.0);
                ui.label(RichText::new("Peça para a sua IA instalar Iris/Oculus e um shader como Complementary, BSL ou Solas — ela ajusta até a RAM recomendada automaticamente.").size(12.5).color(p.muted));
            });
            return;
        }

        let q = self.installed_filter.trim().to_ascii_lowercase();
        let filtered: Vec<&FileEntry> = shaders
            .iter()
            .filter(|f| q.is_empty() || f.name.to_ascii_lowercase().contains(&q))
            .collect();

        let mut no_toggle = None;
        self.draw_virtual_file_list(
            ui,
            p,
            width,
            &ic.sh_dir,
            false,
            &filtered,
            "Nenhum shader encontrado com esse filtro.",
            remove,
            &mut no_toggle,
        );
    }

    fn draw_installed_resourcepacks_tab(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        width: f32,
        ic: &InstalledCtx<'_>,
        remove: &mut Option<Pending>,
        out: &mut InstalledOutcome,
    ) {
        let Some(cache) = self.installed.as_ref() else { return };
        let packs = cache.packs.clone();

        let draw_rp_cta = |ui: &mut egui::Ui, out: &mut InstalledOutcome| {
            let btn = egui::Button::new(RichText::new(tr("+ Instalar textura com IA", "+ Install textures with AI")).size(12.0).color(p.accent))
                .fill(p.accent_bg)
                .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.55)))
                .corner_radius(10)
                .min_size(Vec2::new(0.0, 27.0));
            if ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                out.ask_ai_prompt = Some("Me sugira e instale bons pacotes de textura (como Fresh Animations ou texturas mais nítidas) para este modpack.".into());
            }
        };
        if width >= 460.0 {
            ui.horizontal(|ui| {
                ui.set_width(width);
                if packs.len() > 6 {
                    let sw = (width * 0.34).clamp(140.0, 260.0);
                    ui.add_sized(
                        [sw, 28.0],
                        egui::TextEdit::singleline(&mut self.installed_filter)
                            .hint_text(tr("Filtrar texturas…", "Filter textures…"))
                            .margin(egui::Margin::symmetric(10, 5)),
                    );
                    if !self.installed_filter.is_empty() && ui.small_button(tr("Limpar", "Clear")).clicked() {
                        self.installed_filter.clear();
                    }
                } else {
                    ui.label(RichText::new("Pacotes de textura instalados nesta instância").size(12.5).color(p.muted));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    draw_rp_cta(ui, out);
                });
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                if packs.len() > 6 {
                    let sw = (width * 0.45).clamp(130.0, 220.0);
                    ui.add_sized(
                        [sw, 28.0],
                        egui::TextEdit::singleline(&mut self.installed_filter)
                            .hint_text(tr("Filtrar texturas…", "Filter textures…"))
                            .margin(egui::Margin::symmetric(10, 5)),
                    );
                    if !self.installed_filter.is_empty() && ui.small_button(tr("Limpar", "Clear")).clicked() {
                        self.installed_filter.clear();
                    }
                }
                draw_rp_cta(ui, out);
            });
        }

        ui.add_space(8.0);

        if packs.is_empty() {
            card(ui, p, |ui| {
                ui.label(RichText::new(tr("Nenhum pacote de textura instalado ainda", "No resource packs installed yet")).strong().size(14.5));
                ui.add_space(4.0);
                ui.label(RichText::new("Você pode adicionar texturas HD, animações de mobs ou interfaces estilizadas pedindo para a sua IA.").size(12.5).color(p.muted));
            });
            return;
        }

        let q = self.installed_filter.trim().to_ascii_lowercase();
        let filtered: Vec<&FileEntry> = packs
            .iter()
            .filter(|f| {
                if q.is_empty() {
                    return true;
                }
                let vis_key = format!("{}\n{}", ic.rp_dir, crate::mod_icons::canonical_filename(&f.name));
                let dn = self
                    .mod_visuals
                    .get(&vis_key)
                    .and_then(|v| v.display_name.as_deref())
                    .unwrap_or("");
                f.name.to_ascii_lowercase().contains(&q) || dn.to_ascii_lowercase().contains(&q)
            })
            .collect();

        let mut no_toggle = None;
        self.draw_virtual_file_list(
            ui,
            p,
            width,
            &ic.rp_dir,
            false,
            &filtered,
            "Nenhum pacote de textura encontrado com esse filtro.",
            remove,
            &mut no_toggle,
        );
    }

    /// High-performance virtualized file list (`ScrollArea::show_rows`) that only lays out visible rows (~12/frame)
    /// even when a modpack has 465+ mods or 160+ resource packs.
    #[allow(clippy::too_many_arguments)]
    fn draw_virtual_file_list(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        width: f32,
        dir: &str,
        allow_toggle: bool,
        filtered: &[&FileEntry],
        empty_filter_msg: &str,
        remove: &mut Option<Pending>,
        toggle_mod: &mut Option<(String, String)>,
    ) {
        let total = filtered.len();
        let list_h = (ui.available_height() - 12.0).max(200.0);

        egui::Frame::new()
            .fill(p.soft)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(12)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                let inner_w = (width - 22.0).max(220.0);
                ui.set_width(inner_w);
                ui.set_min_height((list_h - 16.0).max(160.0));

                if total == 0 {
                    ui.add_space(14.0);
                    ui.label(RichText::new(empty_filter_msg).size(13.0).color(p.muted));
                    return;
                }

                const ROW_H: f32 = 46.0;
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt(("inst_vlist", dir, allow_toggle))
                    .max_height((list_h - 18.0).max(160.0))
                    .auto_shrink([false, false]);
                if self.installed_scroll_top {
                    scroll = scroll.vertical_scroll_offset(0.0);
                    self.installed_scroll_top = false;
                }

                // Match the virtual scroll stride to the actual spacing between rows.
                ui.spacing_mut().item_spacing.y = 0.0;
                scroll.show_rows(ui, ROW_H, total, |ui, row_range| {
                    let row_w = (ui.available_width() - 4.0).max(200.0);
                    for row_idx in row_range {
                        let f = filtered[row_idx];
                        let disabled = allow_toggle && f.name.to_lowercase().ends_with(".disabled");
                        let shown_name = if disabled {
                            f.name[..f.name.len() - ".disabled".len()].to_string()
                        } else {
                            f.name.clone()
                        };
                        let (row_rect, _) = ui.allocate_exact_size(Vec2::new(row_w, ROW_H), Sense::hover());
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

                        // Right-aligned controls first so text truncates cleanly without overlapping buttons
                        let mut right_left_x = row_rect.max.x - 8.0;
                        let right_rect = egui::Rect::from_min_max(
                            egui::pos2((row_rect.min.x + 120.0).min(row_rect.max.x - 10.0), row_rect.min.y),
                            egui::pos2(row_rect.max.x - 6.0, row_rect.max.y),
                        );
                        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (trash, response) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
                                let hot = response.hovered() || response.has_focus();
                                if hot {
                                    ui.painter().rect_filled(trash, 7, p.danger.gamma_multiply(0.12));
                                }
                                shell::draw_icon(ui.painter(), trash.center(), shell::Icon::Trash, if hot { p.danger } else { p.muted });
                                if response.on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(format!("Remover {shown_name}")).clicked() {
                                    *remove = Some(Pending { dir: dir.to_string(), file: f.name.clone() });
                                }
                                ui.add_space(6.0);
                                let sz = ui.add_sized([56.0, 20.0], egui::Label::new(RichText::new(format_size(f.size)).size(11.5).color(p.muted)));
                                right_left_x = sz.rect.min.x;
                                if self.installed_tab == InstalledTab::Shaders && f.name.to_lowercase().ends_with(".zip") {
                                    let response=ui.button(tr("Configurar", "Configure"));
                                    right_left_x=response.rect.min.x;
                                    if response.clicked() {
                                        if let Some(root)=std::path::Path::new(dir).parent(){self.editor.open_shader(root,&f.name);}
                                    }
                                }
                                if allow_toggle {
                                    ui.add_space(6.0);
                                    let pill_lbl = if disabled { tr("Desligado", "Off") } else { tr("Ativo", "Active") };
                                    let pill_fill = if disabled { p.subtle } else { p.accent_bg };
                                    let pill_fg = if disabled { p.muted } else { p.accent };
                                    let pill_stroke = if disabled { p.border } else { p.accent_bg };
                                    let btn = egui::Button::new(RichText::new(pill_lbl).size(12.0).color(pill_fg))
                                        .fill(pill_fill)
                                        .stroke(Stroke::new(1.0_f32, pill_stroke))
                                        .corner_radius(CornerRadius::same(10))
                                        .min_size(Vec2::new(66.0, 20.0));
                                    let pill_resp = ui
                                        .add(btn)
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(if disabled { tr("Clique para ativar este mod", "Click to enable this mod") } else { "Clique para desativar sem apagar" });
                                    right_left_x = pill_resp.rect.min.x;
                                    if pill_resp.clicked() {
                                        *toggle_mod = Some((dir.to_string(), f.name.clone()));
                                    }
                                    if let Some((txt, lvl, why)) = self.sec_badge(dir, &f.name) {
                                        ui.add_space(6.0);
                                        let col = match lvl {
                                            crate::security::RiskLevel::Critical => p.danger,
                                            crate::security::RiskLevel::Warning => p.warning,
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
                            egui::Image::new(egui::load::SizedTexture::new(t.id(), icon_rect.size()))
                                .corner_radius(6).tint(tint).paint_at(ui, icon_rect.shrink(1.0));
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
                            painter.text(icon_rect.center(), egui::Align2::CENTER_CENTER, initials, FontId::proportional(12.0), letter_col);
                        }

                        let text_x = row_rect.min.x + 48.0;
                        let max_text_w = (right_left_x - text_x - 10.0).max(60.0);
                        let name_col = if disabled { p.muted } else { p.text };
                        if title_text != shown_name {
                            let g_title = clipped(ui, title_text, 13.5, name_col, max_text_w, 1, false);
                            let sub = match version_text {
                                Some(ver) if !shown_name.contains(ver) => format!("v{ver} · {shown_name}"),
                                _ => shown_name.clone(),
                            };
                            let g_sub = clipped(ui, &sub, 11.5, p.muted, max_text_w, 1, false);
                            let top_y = row_rect.center().y - (g_title.size().y + g_sub.size().y + 1.0) / 2.0;
                            let painter = ui.painter();
                            bold(painter, egui::pos2(text_x, top_y), g_title, name_col);
                            painter.galley(egui::pos2(text_x, top_y + 17.0), g_sub, p.muted);
                        } else {
                            let g_title = clipped(ui, &shown_name, 13.5, name_col, max_text_w, 1, false);
                            let y = row_rect.center().y - g_title.size().y / 2.0;
                            ui.painter().galley(egui::pos2(text_x, y), g_title, name_col);
                        }
                    }
                });
            });
    }

    fn draw_installed_health_and_tools_tab(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        width: f32,
        ic: &InstalledCtx<'_>,
        start_health_check: &mut bool,
        start_security_scan: &mut bool,
        out: &mut InstalledOutcome,
    ) {
        // ---- 1. RAM do Minecraft card ----
        if !ic.cur_game_dir.is_empty() {
            let cache_state = self.ram_cached.as_ref().map(|(gd, tier, _)| (gd == &ic.cur_game_dir, *tier == self.ram_shader_tier));
            let needs_refresh = !matches!(cache_state, Some((true, true)));
            if needs_refresh {
                let switched_pack = !matches!(cache_state, Some((true, _)));
                let tier_switched = matches!(cache_state, Some((true, false)));
                let env = minecraft::resolve_env(&self.prefs());
                let plan = minecraft::recommend_profile_ram(&env, std::path::Path::new(&ic.cur_game_dir), None, self.ram_shader_tier, None);
                if tier_switched {
                    self.ram_selected_gb = plan.recommended_gb;
                } else if switched_pack || self.ram_selected_gb < 2 {
                    self.ram_selected_gb = plan.current_ram_gb().unwrap_or(plan.recommended_gb);
                }
                self.ram_cached = Some((ic.cur_game_dir.clone(), self.ram_shader_tier, plan));
            }
            if let Some((_, _, plan)) = self.ram_cached.clone() {
                egui::Frame::new()
                    .fill(p.soft)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(12)
                    .inner_margin(egui::Margin::symmetric(14, 12))
                    .show(ui, |ui| {
                        let card_inner_w = (width - 28.0).max(200.0);
                        ui.set_width(card_inner_w);
                        ui.set_max_width(card_inner_w);
                        let mut apply_gb: Option<u64> = None;
                        let mut tier_changed = false;

                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                            ui.label(RichText::new(tr("RAM do Minecraft", "Minecraft RAM")).strong().size(14.5).color(p.text));
                            let cur_txt = match plan.current_ram_gb() {
                                Some(g) => format!("Atual: {g} GB"),
                                None => tr("Atual: padrão", "Current: default").into(),
                            };
                            {
                                let g = ui.fonts(|f| f.layout_no_wrap(cur_txt, FontId::proportional(12.0), p.secondary));
                                let (r, _) = ui.allocate_exact_size(Vec2::new(g.size().x + 16.0, 22.0), Sense::hover());
                                ui.painter().rect(r, CornerRadius::same(6), p.subtle, Stroke::new(1.0_f32, p.border_soft), egui::StrokeKind::Inside);
                                ui.painter().galley(egui::pos2(r.min.x + 8.0, r.center().y - g.size().y / 2.0), g, p.secondary);
                            }
                            {
                                let rec_txt = format!("Recomendado: {} GB", plan.recommended_gb);
                                let g = ui.fonts(|f| f.layout_no_wrap(rec_txt, FontId::proportional(12.0), p.accent));
                                let (r, resp) = ui.allocate_exact_size(Vec2::new(g.size().x + 16.0, 22.0), Sense::hover());
                                ui.painter().rect(r, CornerRadius::same(6), p.accent_bg, Stroke::new(1.0_f32, p.accent.gamma_multiply(0.45)), egui::StrokeKind::Inside);
                                ui.painter().galley(egui::pos2(r.min.x + 8.0, r.center().y - g.size().y / 2.0), g, p.accent);
                                resp.on_hover_text(plan.reasons.join("\n"));
                            }
                        });

                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                            ui.label(RichText::new("Shaders:").size(12.0).color(p.muted));
                            let tier_label = |t: minecraft::ShaderRamTier| match t {
                                minecraft::ShaderRamTier::Auto => tr("Automático", "Automatic"),
                                minecraft::ShaderRamTier::None => tr("Sem shader", "No shaders"),
                                minecraft::ShaderRamTier::Standard => "Normal (+2 GB)",
                                minecraft::ShaderRamTier::Heavy => tr("Pesado (+4 GB)", "Heavy (+4 GB)"),
                            };
                            let before_tier = self.ram_shader_tier;
                            egui::ComboBox::from_id_salt("ram_shader_tier")
                                .width(118.0)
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
                            ui.label(RichText::new(tr("Alocar:", "Allocate:")).size(12.0).color(p.muted));
                            let mut choices: Vec<u64> = vec![2, 4, 6, 8, 10, 12, 14, 16];
                            if plan.system_ram_gb >= 24 {
                                choices.extend([18, 20, 24]);
                            }
                            for extra in [Some(plan.recommended_gb), plan.current_ram_gb(), Some(self.ram_selected_gb)] {
                                if let Some(v) = extra {
                                    if (2..=64).contains(&v) && !choices.contains(&v) {
                                        choices.push(v);
                                    }
                                }
                            }
                            choices.sort_unstable();
                            if self.ram_selected_gb < 2 {
                                self.ram_selected_gb = plan.current_ram_gb().unwrap_or(plan.recommended_gb);
                            }
                            let max_pick = if plan.system_ram_gb == 0 {
                                64
                            } else {
                                plan.system_ram_gb.saturating_sub(2).max(4)
                            };
                            egui::ComboBox::from_id_salt("ram_gb_pick")
                                .width(72.0)
                                .selected_text(format!("{} GB", self.ram_selected_gb))
                                .show_ui(ui, |ui| {
                                    for g in &choices {
                                        if *g <= max_pick || Some(*g) == plan.current_ram_gb() {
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
                            let has_mirror_mismatch = plan.mirrored_mismatch.is_some();
                            let needs_reapply_warn = matches!(&self.installed_notice, Some((false, m)) if m.contains("está aberto agora"));
                            let already_set = plan.current_ram_gb() == Some(self.ram_selected_gb) && !has_mirror_mismatch && !needs_reapply_warn;
                            let btn_lbl = if already_set {
                                format!("✔ {} GB ativo", self.ram_selected_gb)
                            } else if needs_reapply_warn {
                                format!("Aplicar {} GB de novo", self.ram_selected_gb)
                            } else if plan.current_ram_gb() == Some(self.ram_selected_gb) && has_mirror_mismatch {
                                format!("Sincronizar {} GB", self.ram_selected_gb)
                            } else {
                                format!("Aplicar {} GB", self.ram_selected_gb)
                            };
                            let btn = egui::Button::new(
                                RichText::new(btn_lbl)
                                    .size(12.5)
                                    .color(if can_save && !already_set { p.on_accent } else { p.secondary }),
                            )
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
                        if let Some((other_launcher, other_gb)) = &plan.mirrored_mismatch {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "Aviso: o {other_launcher} ainda está com {other_gb} GB — clique em Sincronizar/Aplicar para igualar os dois."
                                ))
                                .size(11.5)
                                .color(p.warning),
                            );
                        }
                        ui.add_space(4.0);
                        let mut summary = plan.reasons.join(" · ");
                        if plan.system_ram_gb > 0 {
                            summary.push_str(&format!(" · Seu PC: {} GB (máx. seguro: {} GB)", plan.system_ram_gb, plan.safe_max_gb));
                        }
                        ui.label(RichText::new(summary).size(11.5).color(p.muted));
                        if tier_changed {
                            // Keep cached entry with the previous tier so next frame sees `tier_switched == true`
                            // and updates `ram_selected_gb` to the new recommendation.
                        }
                        if let Some(gb) = apply_gb {
                            let env = minecraft::resolve_env(&self.prefs());
                            match minecraft::set_profile_ram(&env, std::path::Path::new(&ic.cur_game_dir), gb) {
                                Ok(res) => {
                                    let launcher_running = res["launcherRunning"].as_bool() == Some(true);
                                    let note = res["note"].as_str().unwrap_or("");
                                    let msg = if launcher_running {
                                        note.to_string()
                                    } else {
                                        match res["previousRamGb"].as_u64() {
                                            Some(prev) if prev != gb => format!("Pronto! RAM alterada de {prev} GB para {gb} GB. {note}"),
                                            _ => format!("Pronto! RAM definida em {gb} GB. {note}"),
                                        }
                                    };
                                    self.installed_notice = Some((!launcher_running, msg));
                                    self.ram_selected_gb = gb;
                                    let refreshed = minecraft::recommend_profile_ram(
                                        &env,
                                        std::path::Path::new(&ic.cur_game_dir),
                                        None,
                                        self.ram_shader_tier,
                                        None,
                                    );
                                    self.ram_cached = Some((ic.cur_game_dir.clone(), self.ram_shader_tier, refreshed));
                                }
                                Err(e) => self.installed_notice = Some((false, e)),
                            }
                        }
                    });
                ui.add_space(10.0);
            }
        }

        // ---- 2. Saúde e FPS card ----
        let has_health = self.health_report.as_ref().map(|(gd, _)| gd == &ic.cur_game_dir).unwrap_or(false);
        if let Some((_, rep)) = self.health_report.clone().filter(|(gd, _)| gd == &ic.cur_game_dir) {
            card(ui, p, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let badge_col = if !rep.issues.is_empty() {
                        p.danger
                    } else if !rep.warnings.is_empty() {
                        p.warning
                    } else {
                        p.accent
                    };
                    ui.label(RichText::new(crate::i18n::fmt!("Saúde do modpack · {}/100", "Modpack health · {}/100", rep.score)).strong().size(15.5).color(badge_col));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add_enabled(self.health_rx.is_none(), egui::Button::new(tr("Verificar de novo", "Check again"))).clicked() {
                            *start_health_check = true;
                        }
                        if (!rep.issues.is_empty() || !rep.warnings.is_empty() || !rep.fps_suggestions.is_empty())
                            && ui
                                .add(egui::Button::new(RichText::new("★ Pedir à IA para corrigir / otimizar").color(p.on_accent)).fill(p.accent))
                                .clicked()
                        {
                            out.ask_ai_health = Some(format!(
                                "Verifique a saúde e o FPS do meu perfil na pasta {} e corrija os problemas ou instale as otimizações recomendadas (nota atual {}/100).",
                                ic.cur_game_dir, rep.score
                            ));
                        }
                    });
                });
                ui.label(RichText::new(&rep.summary).color(p.muted).size(12.5));
                if !rep.missing.is_empty() || self.libfix_rx.is_some() {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        let busy = self.libfix_rx.is_some();
                        let label = if busy { tr("Instalando o que falta…", "Installing missing files…") } else { tr("Completar sozinho (sem chave)", "Auto-complete (no key)") };
                        if ui
                            .add_enabled(!busy, egui::Button::new(RichText::new(label).color(p.on_accent).strong()).fill(p.accent))
                            .on_hover_text("Baixa as bibliotecas que faltam (FTB, Modrinth ou CurseForge sem chave). Não remove nada.")
                            .clicked()
                        {
                            out.start_libfix = true;
                        }
                        if busy {
                            ui.spinner();
                        } else {
                            ui.label(RichText::new(format!("{} biblioteca(s) faltando — o jogo fecha ao abrir sem elas.", rep.missing.len())).size(12.5).color(p.danger));
                        }
                    });
                }
                if let Some((msg, ok)) = &self.libfix_msg {
                    ui.label(RichText::new(msg).size(12.5).color(if *ok { p.accent } else { p.warning }));
                }
                for iss in &rep.issues {
                    ui.label(RichText::new(format!("✖  {iss}")).color(p.danger).size(12.5));
                }
                for warn in &rep.warnings {
                    ui.label(RichText::new(format!("•  {warn}")).color(p.warning).size(12.5));
                }
                if !rep.fps_suggestions.is_empty() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr("Dicas para ganhar mais FPS:", "Tips for higher FPS:")).strong().size(13.0));
                    for (m, reason) in &rep.fps_suggestions {
                        ui.label(RichText::new(format!("•  {m} — {reason}")).color(p.accent).size(12.5));
                    }
                }
            });
        } else if !has_health {
            card(ui, p, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(tr("Saúde do modpack e FPS", "Modpack health and FPS")).strong().size(14.5));
                        ui.label(RichText::new("Procura bibliotecas faltando, mods duplicados, conflitos de loader e sugestões para ganhar FPS.").size(12.5).color(p.muted));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let btn = egui::Button::new(RichText::new(tr("Verificar saúde e FPS", "Check health and FPS")).color(p.on_accent).strong())
                            .fill(p.accent)
                            .corner_radius(9);
                        if ui.add_enabled(self.health_rx.is_none() && !ic.cur_game_dir.is_empty(), btn).clicked() {
                            *start_health_check = true;
                        }
                    });
                });
            });
        }

        // ---- 3. Segurança dos mods ----
        if self.has_security_report(&ic.mods_dir) {
            self.security_card(ui, p, &ic.mods_dir, &ic.pack_name);
        } else {
            ui.add_space(10.0);
            card(ui, p, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(tr("Segurança dos mods", "Mod safety")).strong().size(14.5));
                        ui.label(RichText::new("Analisa todos os .jar procurando sinais de vírus, roubo de conta e compara o hash com o oficial do Modrinth.").size(12.5).color(p.muted));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let btn = egui::Button::new(RichText::new(tr("Verificar segurança", "Check safety")).color(p.text))
                            .fill(p.subtle)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(9);
                        if ui.add_enabled(!self.security_scan_busy(), btn).clicked() {
                            *start_security_scan = true;
                        }
                    });
                });
            });
        }

        // ---- 4. Backups e restauração rápida ----
        ui.add_space(10.0);
        card(ui, p, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr("Backups e restauração rápida", "Backups and quick restore")).strong().size(14.5));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let busy = self.backup_busy_rx.is_some();
                    let btn = egui::Button::new(RichText::new(tr("+ Criar ponto de restauração", "+ Create restore point")).color(p.on_accent).size(12.5))
                        .fill(p.accent)
                        .corner_radius(9);
                    if ui.add_enabled(!busy && !ic.cur_game_dir.is_empty(), btn).clicked() {
                        let g_path = std::path::PathBuf::from(&ic.cur_game_dir);
                        let (tx, rx) = channel();
                        std::thread::spawn(move || {
                            let r = crate::backup::create_snapshot(&g_path, tr("Backup manual", "Manual backup"))
                                .map(|s| format!("Backup salvo ({} mod(s)). Você pode restaurar quando quiser.", s.mod_count));
                            let _ = tx.send(r);
                        });
                        self.backup_busy_rx = Some(PackTask::new(&ic.cur_game_dir, rx));
                    }
                });
            });
            ui.label(
                RichText::new("Guarda os mods e configurações atuais (até 8 pontos) para desfazer mudanças com 1 clique. Os seus mundos salvos nunca são mexidos.")
                    .size(12.0)
                    .color(p.muted),
            );
            ui.add_space(6.0);
            let snaps = self.installed.as_ref().map(|c|c.snapshots.as_slice()).unwrap_or_default();
            if snaps.is_empty() {
                ui.label(RichText::new("Nenhum ponto de restauração salvo para este perfil ainda.").size(12.5).color(p.muted));
            } else {
                let mut del_id: Option<String> = None;
                for s in snaps {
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
                            if ui.small_button(tr("Restaurar", "Restore")).clicked() {
                                self.pending_restore = Some((ic.cur_game_dir.clone(), s.id.clone(), s.label.clone(), super::RestorePreview::start(std::path::Path::new(&ic.cur_game_dir), &s.id)));
                            }
                        });
                    });
                }
                if let Some(id) = del_id {
                    if let Err(e)=crate::backup::delete_snapshot(std::path::Path::new(&ic.cur_game_dir), &id){self.installed_notice=Some((false,e));}
                    self.installed = None;
                }
            }
        });

        self.removed_files_card(ui, p, &ic.cur_game_dir);
    }

    /// What was removed from this profile and can still be put back. Hidden when there is nothing.
    fn removed_files_card(&mut self, ui: &mut egui::Ui, p: &Palette, game_dir: &str) {
        let removals = self.installed.as_ref().map(|c| c.removals.clone()).unwrap_or_default();
        if removals.is_empty() {
            return;
        }
        let busy = self.backup_busy_rx.is_some();
        let mut restore: Option<String> = None;
        ui.add_space(10.0);
        card(ui, p, |ui| {
            ui.label(RichText::new(tr("Arquivos removidos", "Removed files")).strong().size(14.5));
            ui.label(
                RichText::new("O que você ou a IA tirou deste modpack fica guardado aqui por pelo menos 7 dias.")
                    .size(12.0)
                    .color(p.muted),
            );
            ui.add_space(6.0);
            for r in &removals {
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add_enabled(!busy, egui::Button::new(RichText::new(tr("Apagar de vez", "Delete permanently")).size(12.0).color(p.muted)).small()).clicked() {
                            self.pending_purge = Some((game_dir.to_string(), r.clone()));
                        }
                        if ui.add_enabled(!busy, egui::Button::new(RichText::new(tr("Restaurar", "Restore")).size(12.0)).small()).clicked() {
                            restore = Some(r.id.clone());
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.label(RichText::new(r.title()).strong().size(13.0));
                            let names = r.files.join(", ");
                            let line = format!("· {} · {} · {names}", crate::backup::format_age(r.created_unix), format_size(r.size_bytes));
                            ui.add(egui::Label::new(RichText::new(line).size(12.0).color(p.muted)).truncate());
                        });
                    });
                });
            }
        });
        if let Some(id) = restore {
            let gd = std::path::PathBuf::from(game_dir);
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(crate::backup::restore_removal(&gd, &id, &[]).and_then(|r| r.message()));
            });
            self.backup_busy_rx = Some(PackTask::new(game_dir, rx));
        }
    }
}
