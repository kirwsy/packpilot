use super::*;

pub(super) struct EditQuestModal {
    pub(super) root: String,
    pub(super) chapter: crate::quests::QuestChapterView,
    pub(super) quest: crate::quests::QuestNodeView,
    pub(super) fields: crate::quests::edit::Fields,
    pub(super) ai_note: String,
}

pub(super) struct EditChapterModal {
    chapter_name: String,
    source_file: String,
    system: String,
    new_name: String,
    ai_note: String,
}

/// In-app quest tree viewer ("Missões" tab & "Instalados -> Missões").
pub(super) struct QuestViewer {
    pub(super) source: usize,
    pub(super) other: String,
    pub(super) scanned: String,
    pub(super) tree: Option<crate::quests::QuestTreeView>,
    pub(super) chapter_idx: usize,
    pub(super) selected_id: Option<String>,
    pub(super) pan: Vec2,
    pub(super) zoom: f32,
    pub(super) fit_needed: bool,
    pub(super) drag_offsets: std::collections::HashMap<String, Vec2>,
    pub(super) dragging_quest: Option<String>,
    pub(super) search: String,
    pub(super) notice: Option<(bool, String)>,
    pub(super) item_textures: std::collections::HashMap<String, egui::TextureHandle>,
    pub(super) item_icons_dir: String,
    pub(super) item_icons_rx: Option<Receiver<Vec<(String, usize, usize, Vec<u8>)>>>,
    pub(super) item_icons_requested: std::collections::HashSet<String>,
    pub(super) add_chapter_open: bool,
    pub(super) add_chapter_name: String,
    pub(super) add_chapter_prompt: String,
    pub(super) translator: quests_editor::Translator,
    pub(super) edit_quest: Option<EditQuestModal>,
    pub(super) edit_chapter: Option<EditChapterModal>,
    /// Show every chapter tab instead of the first two rows.
    pub(super) chapters_expanded: bool,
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
            translator: Default::default(),
            edit_quest: None,
            edit_chapter: None,
            chapters_expanded: false,
        }
    }
}

impl App {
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
            self.quests.translator.plan = None;
            self.quests.edit_quest = None;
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

    pub(super) fn quests_view(&mut self, ui: &mut egui::Ui) {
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
            self.quests.translator.plan = None;
            self.quests.edit_quest = None;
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
                ui.heading(RichText::new(tr("Missões", "Quests")).strong());
                ui.add_space(8.0);
                let cur_label = if self.quests.source < sources.len() { sources[self.quests.source].0.clone() } else { tr("Outra pasta…", "Other folder…").into() };
                egui::ComboBox::from_id_salt("quests_src").width(260.0).selected_text(cur_label).show_ui(ui, |ui| {
                    for (i, (lbl, _)) in sources.iter().enumerate() {
                        ui.selectable_value(&mut self.quests.source, i, lbl);
                    }
                    ui.selectable_value(&mut self.quests.source, sources.len(), tr("Outra pasta…", "Other folder…"));
                });
                if self.quests.source == sources.len() {
                    ui.add(egui::TextEdit::singleline(&mut self.quests.other).hint_text(tr("pasta do modpack", "modpack folder")).desired_width(220.0));
                    if ui.button(tr("Escolher…", "Choose…")).clicked() {
                        if let Some(d) = rfd::FileDialog::new().set_title(tr("Escolha a pasta do modpack", "Choose modpack folder")).pick_folder() {
                            self.quests.other = d.to_string_lossy().to_string();
                        }
                    }
                }
                if ui.button(tr("⟳  Atualizar", "⟳  Refresh")).clicked() {
                    self.quests.scanned.clear();
                }
                if !chosen_dir.is_empty() && ui.add(egui::Button::new(RichText::new(tr("+ Adicionar capítulo…", "+ Add chapter…")).color(p.on_accent)).fill(p.accent)).clicked() {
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
                            ui.label(RichText::new(tr("Visualize, edite e crie missões", "View, edit and create quests")).strong().size(16.0));
                            ui.label(
                                RichText::new("Escolha um modpack instalado (Launcher oficial, Prism, Modrinth ou CurseForge) para ver os capítulos, árvore de missões e editar tudo de forma organizada.")
                                    .size(13.0)
                                    .color(p.muted),
                            );
                            ui.add_space(10.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui.button(tr("Escolher pasta do modpack…", "Choose modpack folder…")).clicked() {
                                    if let Some(d) = rfd::FileDialog::new().set_title(tr("Escolha a pasta do modpack", "Choose modpack folder")).pick_folder() {
                                        self.quests.source = sources.len();
                                        self.quests.other = d.to_string_lossy().to_string();
                                    }
                                }
                                if ui.add(egui::Button::new(RichText::new(tr("Criar modpack com missões no Chat", "Create a modpack with quests in Chat")).color(p.on_accent).strong()).fill(p.accent)).clicked() {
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
                ui.label(RichText::new(tr("Nenhuma missão encontrada neste modpack ainda.", "No quests found in this modpack yet.")).strong().size(15.5));
                ui.add_space(4.0);
                ui.label(RichText::new("Crie capítulos diretamente aqui ou peça para a IA do Packpilot gerar capítulos completos usando os itens e chefes reais dos seus mods.").color(p.muted));
                if tree.heracles_installed || tree.ftb_installed {
                    let which = if tree.ftb_installed { "FTB Quests" } else { "Odyssey Quests" };
                    ui.label(RichText::new(format!("{which} já está instalado neste modpack.")).color(p.accent).size(12.5));
                }
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.add(egui::Button::new(RichText::new(tr("★ Pedir à IA para criar missões", "★ Ask AI to create quests")).color(p.on_accent).strong()).fill(p.accent)).clicked() {
                        *ask_ai = Some(format!("Crie uma linha de missões completa para o meu modpack na pasta {chosen_dir}. Veja os mods instalados primeiro."));
                    }
                    if ui.button(tr("+ Adicionar capítulo…", "+ Add chapter…")).clicked() {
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
                        if ui.add_enabled(self.quests.drag_offsets.is_empty(),b).clicked() {
                            self.quests.chapter_idx = i;
                            self.quests.selected_id = None;
                            self.quests.pan = Vec2::ZERO;
                            self.quests.fit_needed = true;
                            self.quests.drag_offsets.clear();
                        }
                    }
                    ui.add_space(4.0);
                    if ui
                        .add(egui::Button::new(RichText::new(tr("Adicionar capítulo…", "Add chapter…")).size(12.5).underline().color(p.muted)).frame(false))
                        .on_hover_text(tr("Criar um novo capítulo vazio ou pedir para a IA montar um", "Create a blank chapter or ask AI to build one"))
                        .clicked()
                    {
                        self.quests.add_chapter_open = true;
                    }
                });
            });
        if tabs_out.content_size.y > collapsed_h + 1.0 {
            let lbl = if expanded { tr("Mostrar menos capítulos", "Show fewer chapters").to_string() } else { format!("Ver todos os {} capítulos", tree.chapters.len()) };
            if ui.add(egui::Button::new(RichText::new(lbl).size(12.0).color(p.accent)).frame(false)).clicked() {
                self.quests.chapters_expanded = !expanded;
            }
        }
        ui.add_space(6.0);

        let ch = &tree.chapters[self.quests.chapter_idx];
        self.book_actions(ui,chosen_dir,&tree.chapters);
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
        let tree_bg = p.soft;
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
            let fill = if sel { p.accent_bg } else { p.subtle };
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
            if ui.small_button(tr("Centralizar", "Center")).clicked() {
                self.quests.fit_needed = true;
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
                            ui.label(RichText::new(crate::i18n::fmt!("{} missões", "{} quests", ch.quests.len())).strong().size(13.5));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if !quests.search.is_empty() && ui.add(egui::Button::new(RichText::new("×").color(p.muted)).frame(false)).clicked() {
                                    quests.search.clear();
                                }
                                ui.add(egui::TextEdit::singleline(&mut quests.search).hint_text(RichText::new(tr("Buscar missão…", "Search quests…")).color(p.muted)).desired_width(165.0));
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
                                    let b = egui::Button::new(RichText::new(tr("Mudar…", "Change…")).size(12.0).color(p.text))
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
                                ui.label(RichText::new(tr("Nenhuma missão encontrada com esse filtro.", "No quests match this filter.")).color(p.muted));
                            }
                        });
                        if let Some(qidx) = open_edit_q {
                            let q = &ch.quests[qidx];
                            quests.inspect(chosen_dir, ch, q);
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
                                    ui.label(RichText::new(crate::i18n::fmt!("Missão #{} · {}", "Quest #{} · {}", q_idx + 1, ch.name)).size(11.5).color(p.muted));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.add(egui::Button::new(RichText::new(tr("← Capítulo", "← Chapter")).size(11.5).color(p.accent)).frame(false)).clicked() {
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
                                    ui.label(RichText::new(tr("O que pede", "Requirements")).strong().size(13.5));
                                    for t in &q.tasks {
                                        ui.add(egui::Label::new(RichText::new(format!("•  {t}")).size(12.5)).wrap());
                                    }
                                }
                                if !q.rewards.is_empty() {
                                    ui.add_space(8.0);
                                    ui.label(RichText::new(tr("O que dá", "Rewards")).strong().size(13.5));
                                    for r in &q.rewards {
                                        ui.add(egui::Label::new(RichText::new(format!("★  {r}")).size(12.5).color(p.accent)).wrap());
                                    }
                                }
                                let unlocks: Vec<&crate::quests::QuestNodeView> = ch.quests.iter().filter(|other| other.depends_on.iter().any(|d| d == &q.id)).collect();
                                if !q.depends_on.is_empty() || !unlocks.is_empty() {
                                    ui.add_space(8.0);
                                    if !q.depends_on.is_empty() {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new(tr("Depende de:", "Requires:")).size(11.5).color(p.muted));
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
                                            ui.label(RichText::new(tr("Libera:", "Unlocks:")).size(11.5).color(p.muted));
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
                                    if ui.add(egui::Button::new(RichText::new(tr("Mudar missão…", "Edit quest…")).color(p.text)).fill(p.subtle).stroke(Stroke::new(1.0_f32, p.border))).clicked() {
                                        quests.inspect(chosen_dir, ch, q);
                                    }
                                    if ui.add(egui::Button::new(RichText::new(tr("★ Melhorar com IA", "★ Improve with AI")).color(p.on_accent)).fill(p.accent)).clicked() {
                                        *ask_ai = Some(format!(
                                            "No capítulo \"{}\" do modpack em {chosen_dir}, quero melhorar/ajustar a missão \"{}\" (id {}). O que você sugere mudar nas tarefas ou recompensas?",
                                            ch.name, q.title, q.id
                                        ));
                                    }
                                });
                            });
                        } else {
                            // Chapter overview card (exact Modbot style!)
                            ui.label(RichText::new(crate::i18n::fmt!("Capítulo {ch_idx_display} de {total_chapters}", "Chapter {ch_idx_display} of {total_chapters}")).size(12.0).color(p.muted));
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
                                    ui.label(RichText::new(tr("Começa em", "Starts at")).size(12.5).color(p.muted));
                                    if ui.add(egui::Button::new(RichText::new(&first.title).size(12.5).color(p.accent)).frame(false)).clicked() {
                                        quests.selected_id = Some(first.id.clone());
                                    }
                                    if last.id != first.id {
                                        ui.label(RichText::new(tr(", termina em", ", ends at")).size(12.5).color(p.muted));
                                        if ui.add(egui::Button::new(RichText::new(&last.title).size(12.5).color(p.accent)).frame(false)).clicked() {
                                            quests.selected_id = Some(last.id.clone());
                                        }
                                    }
                                });
                            }
                            ui.add_space(8.0);
                            ui.label(RichText::new(tr("Escolha uma missão na árvore ou na lista ao lado para ver o que ela pede e dá.", "Choose a quest in the tree or list to see its requirements and rewards.")).size(12.5).color(p.muted));
                            ui.add_space(14.0);
                            let edit_ch_btn = egui::Button::new(RichText::new(tr("Editar este capítulo…", "Edit this chapter…")).color(p.accent))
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
            egui::Window::new(tr("Adicionar capítulo de missões", "Add quest chapter"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_min_width(390.0);
                    ui.label(RichText::new(tr("Nome do novo capítulo", "New chapter name")).size(12.5).color(p.muted));
                    ui.add(egui::TextEdit::singleline(&mut self.quests.add_chapter_name).hint_text(tr("ex.: Explorando o Nether", "e.g. Exploring the Nether")).desired_width(370.0));
                    ui.add_space(8.0);
                    ui.label(RichText::new(tr("O que você quer nesse capítulo? (opcional, para a IA montar)", "What should this chapter include? (optional, for AI)")).size(12.5).color(p.muted));
                    ui.add(egui::TextEdit::multiline(&mut self.quests.add_chapter_prompt).hint_text(tr("ex.: missões com itens do Create, chefes ou recompensas em XP", "e.g. quests with Create items, bosses or XP rewards")).desired_rows(3).desired_width(370.0));
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        let name_clean = self.quests.add_chapter_name.trim().to_string();
                        if ui.add_enabled(!name_clean.is_empty(), egui::Button::new(RichText::new(tr("★ Criar com a IA", "★ Create with AI")).color(p.on_accent)).fill(p.accent)).clicked() {
                            let extra = self.quests.add_chapter_prompt.trim();
                            let detail = if extra.is_empty() { String::new() } else { format!(" Detalhes: {extra}.") };
                            *ask_ai = Some(format!("Crie um novo capítulo de missões chamado \"{name_clean}\" para o modpack na pasta {game_dir}.{detail} Use itens e mods reais já instalados."));
                            self.quests.add_chapter_name.clear();
                            self.quests.add_chapter_prompt.clear();
                            close = true;
                        }
                        if ui.add_enabled(!name_clean.is_empty(), egui::Button::new(tr("Criar capítulo inicial", "Create first chapter"))).clicked() {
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
                        if ui.button(tr("Cancelar", "Cancel")).clicked() {
                            close = true;
                        }
                    });
                });
            if close {
                self.quests.add_chapter_open = false;
            }
        }

        if let Some(mut eq) = self.quests.edit_quest.take() {
            if eq.root != game_dir { return; }
            let mut keep = true;
            egui::Window::new(format!("{} · {}", tr("Editar missão", "Edit quest"), eq.chapter.name))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_min_width(420.0);
                    ui.label(RichText::new(tr("Título", "Title")).size(12.0).color(p.muted));
                    ui.add(egui::TextEdit::singleline(&mut eq.fields.title).desired_width(400.0));
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr("Subtítulo", "Subtitle")).size(12.0).color(p.muted));
                    ui.add(egui::TextEdit::singleline(&mut eq.fields.subtitle).desired_width(400.0));
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr("Descrição", "Description")).size(12.0).color(p.muted));
                    ui.add(egui::TextEdit::multiline(&mut eq.fields.desc).desired_rows(3).desired_width(400.0));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(tr("Ícone", "Icon"));
                        ui.add(egui::TextEdit::singleline(&mut eq.fields.icon).hint_text("minecraft:diamond").desired_width(200.0));
                        if eq.chapter.system=="FTB Quests" {
                            ui.label(tr("Tamanho", "Size"));
                            ui.add(egui::DragValue::new(&mut eq.fields.size).speed(0.05).range(0.25..=8.0));
                        }
                    });
                    ui.label(RichText::new(tr("Ou peça para a IA mudar tarefas/recompensas:", "Or ask AI to change tasks and rewards:")).size(12.0).color(p.muted));
                    ui.add(egui::TextEdit::singleline(&mut eq.ai_note).hint_text(tr("ex.: trocar recompensa para diamante, traduzir…", "e.g. change the reward to diamonds, translate…")).desired_width(400.0));
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(egui::Button::new(RichText::new(tr(tr("Salvar alterações", "Save changes"), "Save changes")).color(p.on_accent)).fill(p.accent)).clicked() {
                            match eq.fields.save(std::path::Path::new(game_dir), &eq.chapter, &eq.quest) {
                                Ok(()) => {
                                    self.quests.notice = Some((true, format!("Missão \"{}\" atualizada!", eq.fields.title.trim())));
                                    self.quests.reload_book(std::path::Path::new(game_dir));
                                    keep = false;
                                }
                                Err(e) => self.quests.notice = Some((false, e)),
                            }
                        }
                        if ui.button(tr("★ Pedir à IA", "★ Ask AI")).clicked() {
                            let instr = if eq.ai_note.trim().is_empty() {
                                "melhorar os objetivos e recompensas".to_string()
                            } else {
                                eq.ai_note.trim().to_string()
                            };
                            *ask_ai = Some(format!(
                                "No capítulo \"{}\" do modpack em {game_dir}, altere a missão \"{}\" (id {}): {instr}.",
                                eq.chapter.name, eq.fields.title, eq.quest.id
                            ));
                            keep = false;
                        }
                        if ui.button(tr("Cancelar", "Cancel")).clicked() {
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
            egui::Window::new(format!("{} · {}", tr("Editar capítulo", "Edit chapter"), ec.chapter_name))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_min_width(400.0);
                    ui.label(RichText::new(tr("Nome do capítulo", "Chapter name")).size(12.0).color(p.muted));
                    ui.add(egui::TextEdit::singleline(&mut ec.new_name).desired_width(380.0));
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr("O que você quer mudar ou adicionar com a IA?", "What should AI change or add?")).size(12.0).color(p.muted));
                    ui.add(egui::TextEdit::singleline(&mut ec.ai_note).hint_text(tr("ex.: adicionar mais 5 missões de chefes…", "e.g. add 5 more boss quests…")).desired_width(380.0));
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        if ec.system == "FTB Quests" && ui.add(egui::Button::new(RichText::new(tr("Salvar nome", "Save name")).color(p.on_accent)).fill(p.accent)).clicked() {
                            match crate::quests::rename_chapter(std::path::Path::new(game_dir), &ec.system, &ec.source_file, &ec.new_name) {
                                Ok(()) => {
                                    self.quests.notice = Some((true, format!("Capítulo renomeado para \"{}\"!", ec.new_name.trim())));
                                    self.quests.scanned.clear();
                                    keep = false;
                                }
                                Err(e) => self.quests.notice = Some((false, e)),
                            }
                        }
                        if ui.button(tr("★ Expandir com IA", "★ Expand with AI")).clicked() {
                            let instr = if ec.ai_note.trim().is_empty() {
                                "adicionar novas missões e melhorar a progressão".to_string()
                            } else {
                                ec.ai_note.trim().to_string()
                            };
                            *ask_ai = Some(format!("No capítulo \"{}\" do modpack em {game_dir}, faça isto: {instr}.", ec.chapter_name));
                            keep = false;
                        }
                        if ui.button(tr("🌐 Traduzir capítulo", "🌐 Translate chapter")).clicked() {
                            *ask_ai = Some(format!("Traduza o capítulo \"{}\" das missões do modpack na pasta {game_dir} para português brasileiro.", ec.chapter_name));
                            keep = false;
                        }
                        if ui.button(tr("Fechar", "Close")).clicked() {
                            keep = false;
                        }
                    });
                });
            if keep {
                self.quests.edit_chapter = Some(ec);
            }
        }
    }
}
