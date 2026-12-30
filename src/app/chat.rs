//! Main chat, message drafts, attachments and the provider selector.
use super::*;

impl App {
    pub(super) fn attach_path(&mut self, path: &std::path::Path) {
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

    pub(super) fn try_paste_clipboard_image(&mut self, ctx: &egui::Context, explicit: bool) {
        if self.paste_img_rx.is_some() {
            return;
        }
        self.paste_notice = None;
        let (tx, rx) = channel();
        self.paste_img_rx = Some(rx);
        let origin = self.draft_key.clone();
        let repaint_ctx = ctx.clone();
        ctx.request_repaint();
        std::thread::spawn(move || {
            let imgs = grab_clipboard_images();
            let _ = tx.send((origin, explicit, imgs));
            repaint_ctx.request_repaint();
        });
    }

    pub(super) fn activate_draft(&mut self, key: String) {
        if self.draft_key == key { return; }
        let old = std::mem::replace(&mut self.draft_key, key);
        if !self.input.is_empty() || !self.attachments.is_empty() {
            self.drafts.insert(old, (std::mem::take(&mut self.input), std::mem::take(&mut self.attachments)));
        }
        (self.input, self.attachments) = self.drafts.remove(&self.draft_key).unwrap_or_default();
        self.paste_notice = None;
    }

    pub(super) fn main_draft(&mut self) {
        self.activate_draft(format!("chat:{}", self.chats[self.current].id));
    }

    pub(super) fn pack_draft(&mut self, pack: &pack_chat::PackInfo) {
        let id = if self.shell.pack.fresh { None } else { self.pack_chat_index(&pack.game_dir) };
        let key = match id {
            Some(i) => format!("chat:{}", self.chats[i].id),
            None => format!("pack-new:{}", pack_chat::norm(&pack.game_dir)),
        };
        self.activate_draft(key);
    }

    pub(super) fn send(&mut self, text: String) {
        self.send_with(text, None, false);
    }

    /// Send a message in the current conversation. With `pack`, the AI is told which
    /// modpack the person is talking about (from the Instalados tab), and works on it.
    pub(super) fn send_with(&mut self, text: String, pack: Option<&pack_chat::PackInfo>, from_draft: bool) {
        let mut text = text.trim().to_string();
        if self.running.is_some() || (text.is_empty() && (!from_draft || self.attachments.is_empty())) {
            return;
        }
        if !self.ai_ready_live() {
            self.view = View::Settings;
            self.status = Some((false, "Conecte um provedor (ChatGPT, Claude, Gemini…) ou configure sua IA antes de conversar.".into()));
            return;
        }
        let attached = if from_draft {
            self.input.clear();
            std::mem::take(&mut self.attachments)
        } else {
            Vec::new()
        };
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
        if let Some(pk) = pack {
            model_msg.push_str(&pk.context_block());
            model_msg.push_str(&crate::packs::context(std::path::Path::new(&pk.game_dir)));
        } else if let Some(dir) = &self.chats[self.current].pack_dir {
            model_msg.push_str(&crate::packs::context(std::path::Path::new(dir)));
            model_msg.push_str(&format!("\n\n<selected_modpack>Game folder: {dir}\nMods folder: {dir}/mods</selected_modpack>"));
        }
        let cfg = self.ai_config();
        let prefs = self.prefs();
        let (mc_version, loader, mode) = match pack {
            Some(pk) => (pk.mc.clone().unwrap_or_default(), pk.loader.clone().unwrap_or_default(), String::new()),
            None => (self.settings.mc_version.clone(), self.settings.loader.clone(), self.mode.clone()),
        };
        let chat = &mut self.chats[self.current];
        if chat.items.is_empty() {
            let full = match pack {
                Some(pk) => format!("{}: {text}", pk.short_name()),
                None => text.clone(),
            };
            chat.title = full.chars().take(42).collect::<String>();
            if full.chars().count() > 42 {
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
            mc_version,
            loader,
            mode,
            ctx: ToolCtx { prefs },
        };
        self.running = Some(Running { rx, abort: abort.clone(), chat_id: chat.id.clone() });
        storage::save_chat(chat);
        agent::spawn(input, tx, abort);
        self.scroll_to_bottom = true;
    }

    /// Context selectors integrated into the message composer.
    pub(super) fn version_bar(&mut self, ui: &mut egui::Ui, p: &Palette) {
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
        // Bound the three selectors so long versions and modes cannot push Send offscreen.
        let version = if self.settings.mc_version.is_empty() { "Versão auto" } else { &self.settings.mc_version };
        let loader = if self.settings.loader.is_empty() { "Loader auto" } else { loader_label(&self.settings.loader) };
        let mode = if self.mode.is_empty() { "Modo auto" } else { mode_label(&self.mode) };
        let mode_width = if self.mode.is_empty() { 96.0 } else { (ui.available_width() - 455.0).clamp(100.0, 184.0) };
        let selection = |s: &str, width: f32| clipped(ui, s, 12.5, p.secondary, width - 32.0, 1, false);
        let version = selection(version, 100.0);
        let loader = selection(loader, 100.0);
        let mode = selection(mode, mode_width);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().button_padding = Vec2::new(7.0, 6.0);
            ui.spacing_mut().icon_width = 12.0;
            ui.spacing_mut().interact_size.y = 28.0;
            egui::ComboBox::from_id_salt("mcver").width(100.0).height(380.0).selected_text(version).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.settings.mc_version, String::new(), "Auto");
                if !setups.is_empty() {
                    ui.label(RichText::new("Suas instalações").size(10.5).color(p.muted));
                    for (v, l) in &setups {
                        let sel = self.settings.mc_version == *v && self.settings.loader == *l;
                        if ui.selectable_label(sel, format!("{v} · {}", loader_label(l))).clicked() {
                            self.settings.mc_version = v.clone();
                            self.settings.loader = l.clone();
                        }
                    }
                }
                ui.label(RichText::new("Todas as versões").size(10.5).color(p.muted));
                for v in &self.versions {
                    ui.selectable_value(&mut self.settings.mc_version, v.clone(), v);
                }
            })
            .response
            .on_hover_text("Versão do Minecraft");
            egui::ComboBox::from_id_salt("loader").width(100.0).selected_text(loader).show_ui(ui, |ui| {
                for id in ["", "fabric", "forge", "neoforge", "quilt"] {
                    ui.selectable_value(&mut self.settings.loader, id.to_string(), loader_label(id));
                }
            })
            .response
            .on_hover_text("Loader (Fabric, Forge, NeoForge, Quilt)");
            egui::ComboBox::from_id_salt("mode").width(mode_width).selected_text(mode).show_ui(ui, |ui| {
                for (id, label, _) in MODES {
                    ui.selectable_value(&mut self.mode, id.to_string(), *label);
                }
            })
            .response
            .on_hover_text(format!("Modo · {}", mode_label(&self.mode)));
        });
    }
    pub(super) fn history_window(&mut self, ctx: &egui::Context) {
        if !self.show_history {
            self.desk.rename=None;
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
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width()-60.0).clamp(260.0,500.0));
                ui.add(egui::TextEdit::singleline(&mut self.desk.history_query).hint_text("Buscar conversa ou pasta").desired_width(f32::INFINITY));
                ui.checkbox(&mut self.desk.history_pack,"Somente conversas de modpacks");
                if let Some((i,mut title))=self.desk.rename.take(){
                    if let Some(c)=self.chats.get_mut(i) {
                        let mut keep=true;
                        ui.horizontal_wrapped(|ui|{
                            ui.add(egui::TextEdit::singleline(&mut title).char_limit(90));
                            if ui.add_enabled(!title.trim().is_empty(),egui::Button::new("Salvar")).clicked(){
                                c.title=title.trim().into();
                                storage::save_chat(c);
                                keep=false;
                            }
                            if ui.button("Cancelar").clicked(){keep=false;}
                        });
                        if keep {self.desk.rename=Some((i,title));}
                    }
                }
                let q=self.desk.history_query.to_lowercase();
                let mut list:Vec<_>=self.chats.iter().enumerate().filter(|(_,c)|!c.items.is_empty()
                    && (!self.desk.history_pack||c.pack_dir.is_some())
                    && (c.title.to_lowercase().contains(&q)||c.pack_dir.as_deref().unwrap_or_default().to_lowercase().contains(&q))).collect();
                list.sort_by_key(|(_,c)|!self.settings.pinned_chats.contains(&c.id));
                if list.is_empty(){ui.label("Nenhuma conversa encontrada.");}
                egui::ScrollArea::vertical().max_height(390.0).show(ui, |ui| {
                    for (i,c) in list{
                        ui.push_id(&c.id,|ui|{
                            ui.horizontal(|ui|{
                                let pinned=self.settings.pinned_chats.contains(&c.id);
                                if ui.small_button(if pinned{"Soltar"}else{"Fixar"}).clicked(){
                                    if pinned{self.settings.pinned_chats.retain(|id|id!=&c.id);}else{self.settings.pinned_chats.push(c.id.clone());}
                                }
                                let w=(ui.available_width()-115.0).max(60.0);
                                if ui.add_sized([w,28.0],egui::Button::new(&c.title).selected(i==self.current).truncate()).clicked(){select=Some(i);}
                                if ui.small_button("Renomear").clicked(){self.desk.rename=Some((i,c.title.clone()));}
                                if ui.small_button("×").on_hover_text("Excluir conversa").clicked(){delete=Some(i);}
                            });
                            if let Some(dir)=&c.pack_dir{ui.label(RichText::new(dir).small().color(p.muted));}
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
                self.desk.rename=None;
                self.settings.pinned_chats.retain(|id|id!=&self.chats[i].id);
                storage::delete_chat(&self.chats[i].id);
                self.chats.remove(i);
                if !self.chats.iter().any(|c| c.items.is_empty() && c.pack_dir.is_none()) {
                    self.chats.insert(0, Chat::new());
                }
                self.current = self.chats.iter().position(|c| c.id == current_id).unwrap_or(0);
            }
        }
        self.show_history = open;
    }

    // ---------- chat ----------

    pub(super) fn chat_view(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        let empty = self.chats[self.current].items.is_empty();
        let viewport_h = ui.available_height();
        let mut picked = None;
        let running_here = self.running.as_ref().map(|r| r.chat_id == self.chats[self.current].id).unwrap_or(false);
        egui::ScrollArea::vertical().id_salt("chat_scroll").auto_shrink([false, false]).stick_to_bottom(!empty).show(ui, |ui| {
            let width = ui.available_width().min(1100.0);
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
                    let ci = self.current;
                    let mut action=None;
                    let items = std::mem::take(&mut self.chats[ci].items);
                    for (idx, item) in items.iter().enumerate() {
                        if let Some(prompt) = self.draw_item(ui, ci, idx, item, &p, width,&mut action) {
                            picked = Some(prompt);
                        }
                        ui.add_space(6.0);
                    }
                    self.chats[ci].items = items;
                    if let Some(action)=action{self.replay(ci,action);}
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
                self.main_draft();
                if !self.input.is_empty(){self.input.push('\n');}
                self.input.push_str(&s);
            }
        }
    }

    /// Shared clean composer for the home screen and an active conversation.
    pub(super) fn composer(&mut self, ui: &mut egui::Ui, p: &Palette, compact: bool) {
        self.main_draft();
        if let Some(dir) = &self.chats[self.current].pack_dir {
            ui.label(RichText::new(format!("IA vinculada a {dir}")).size(12.0).color(p.accent));
        }
        let ready = self.ai_ready_live();
        let is_cli = self.settings.format() == storage::ApiFormat::Cli;
        let current_chat_id = &self.chats[self.current].id;
        let running_here = self.running.as_ref().map(|r| &r.chat_id == current_chat_id).unwrap_or(false);
        let width = ui.available_width().min(1100.0);
        let mut send_now = false;
        let mut stop_now = false;
        let mut toggle_switcher = false;
        let mut pill_rect = egui::Rect::NOTHING;

        ui.vertical_centered(|ui| {
            let id = egui::Id::new("composer_input");
            let focused = ui.memory(|m| m.has_focus(id));
            let edge = if focused { p.accent } else { p.border_focus.gamma_multiply(0.8) };
            let mut te_rect = egui::Rect::NOTHING;
            let mut divider_y = 0.0_f32;
            let frame_resp = egui::Frame::new()
                .fill(p.soft)
                .stroke(Stroke::new(1.0_f32, edge))
                .corner_radius(15)
                .inner_margin(egui::Margin { left: 14, right: 14, top: 12, bottom: 12 })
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
                            let att_snapshot: Vec<ChatAttachment> = std::mem::take(&mut self.attachments);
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
                            self.attachments = att_snapshot;
                            if let Some(i) = remove_att {
                                self.attachments.remove(i);
                            }
                            ui.add_space(4.0);
                        }
                        let te = ui.add(
                            egui::TextEdit::multiline(&mut self.input)
                                .id(id)
                                .hint_text(RichText::new("Descreva o que você quer mudar no Minecraft…").color(p.muted))
                                .desired_rows(if compact { 1 } else { 2 })
                                .min_size(Vec2::new(0.0, if compact { 34.0 } else { 54.0 }))
                                .frame(false)
                                .desired_width(f32::INFINITY)
                                .font(FontId::proportional(15.0)),
                        );
                        te_rect = te.rect;
                        ui.add_space(2.0);
                        divider_y = ui.cursor().top();
                        ui.painter().line_segment(
                            [ui.cursor().left_top(), egui::pos2(ui.cursor().right(), ui.cursor().top())],
                            Stroke::new(1.0_f32, p.border_soft),
                        );
                        ui.add_space(9.0);
                        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 34.0), Layout::left_to_right(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            #[cfg(any(windows, target_os = "macos"))]
                            {
                                let (att_rect, att_resp) = ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::click());
                                let hot = att_resp.hovered() || att_resp.has_focus();
                                ui.painter().rect_filled(att_rect, 8, if hot { p.border } else { p.subtle });
                                shell::draw_icon(ui.painter(), att_rect.center(), shell::Icon::Plus, if hot { p.accent } else { p.secondary });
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
                            }
                            let (paste_rect, paste) = ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::click());
                            let hot = paste.hovered() || paste.has_focus();
                            ui.painter().rect_filled(paste_rect, 8, if hot { p.border } else { p.subtle });
                            if self.paste_img_rx.is_none() {
                                shell::draw_icon(ui.painter(), paste_rect.center(), shell::Icon::Image, if hot { p.accent } else { p.secondary });
                                if paste.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Colar imagem (Ctrl+V)").clicked() {
                                    self.try_paste_clipboard_image(ui.ctx(), true);
                                }
                            } else {
                                ui.put(paste_rect.shrink(6.0), egui::Spinner::new().color(p.accent));
                            }
                            ui.add_space(2.0);
                            self.version_bar(ui, p);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let can_send = (!self.input.trim().is_empty() || !self.attachments.is_empty()) && self.running.is_none();
                                let (send_rect, send_resp) = ui.allocate_exact_size(Vec2::splat(34.0), egui::Sense::click());
                                let send_fill = if running_here { p.danger } else if can_send { p.accent } else { p.accent_bg };
                                ui.painter().rect_filled(send_rect, 10, send_fill);
                                let send_resp = if can_send || running_here {
                                    send_resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(if running_here { "Parar resposta" } else { "Enviar (Enter)" })
                                } else { send_resp };
                                if running_here {
                                    ui.painter().rect_filled(egui::Rect::from_center_size(send_rect.center(), Vec2::splat(10.0)), CornerRadius::same(2), p.text);
                                } else {
                                    let c = send_rect.center();
                                    let stroke = Stroke::new(2.0_f32, if can_send { p.on_accent } else { p.accent });
                                    ui.painter().line_segment([c + Vec2::new(0.0, 6.0), c + Vec2::new(0.0, -6.0)], stroke);
                                    ui.painter().line_segment([c + Vec2::new(-5.0, -1.0), c + Vec2::new(0.0, -6.0)], stroke);
                                    ui.painter().line_segment([c + Vec2::new(5.0, -1.0), c + Vec2::new(0.0, -6.0)], stroke);
                                }
                                if send_resp.clicked() {
                                    if running_here { stop_now = true; } else if can_send { send_now = true; }
                                }
                                ui.add_space(4.0);

                                let show_cli_icon = is_cli && (ready || self.ai_probing_current() || self.ai_needs_login());
                                let label = self.ai_label();
                                let padding = if show_cli_icon { 48.0 } else { 38.0 };
                                let max_text = (ui.available_width() - padding).clamp(12.0, 240.0);
                                let text = clipped(ui, &label, 13.0, p.secondary, max_text, 1, false);
                                let ai_width = text.size().x + padding;
                                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ai_width, 30.0), egui::Sense::click());
                                pill_rect = rect;
                                if resp.hovered() || self.show_ai_switcher {
                                    ui.painter().rect_filled(rect, CornerRadius::same(8), p.subtle);
                                }
                                let mut x = rect.min.x + 8.0;
                                if show_cli_icon {
                                    draw_cli_icon(ui.painter(), egui::pos2(x + 8.0, rect.center().y), &self.settings.provider, p);
                                    x += 22.0;
                                } else {
                                    ui.painter().circle_filled(egui::pos2(x + 4.0, rect.center().y), 3.0, if ready { p.secondary } else { p.muted });
                                    x += 12.0;
                                }
                                ui.painter().galley(egui::pos2(x, rect.center().y - text.size().y / 2.0), text, p.secondary);
                                ui.painter().text(egui::pos2(rect.right() - 10.0, rect.center().y), egui::Align2::CENTER_CENTER, "›", FontId::proportional(15.0), p.muted);
                                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("{label}\nEscolher provedor, modelo e esforço")).clicked() {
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
                } else {
                    self.picker_provider = "__other".into();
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
            self.send_with(self.input.clone(), None, true);
        }
    }
    /// OpenBots-style floating model & provider picker popup:
    /// left icon rail (provider icons + `+`), right model search + radio list + bottom `Esforço` selector.
    /// Returns `true` when the user clicks `+` to open Settings.
    pub(super) fn draw_ai_picker_popup(&mut self, ctx: &egui::Context, p: &Palette, pill_rect: egui::Rect) -> bool {
        let mut go_settings = false;
        let mut close_now = ctx.input(|i| i.key_pressed(egui::Key::Escape));

        let rail_order: &[&str] = &["cli_claude", "cli_chatgpt", "cli_opencode", "cli_gemini"];
        if self.picker_provider.is_empty() {
            self.picker_provider = if crate::cli::cli_spec(&self.settings.provider).is_some() {
                self.settings.provider.clone()
            } else {
                "cli_gemini".into()
            };
        }

        let screen = ctx.screen_rect();
        // Keep the picker off the composer whenever one side has room for it.
        let below = screen.bottom() - pill_rect.bottom() - 18.0;
        let above = pill_rect.top() - screen.top() - 18.0;
        let (anchor, popup_offset, height) = if below.max(above) < 300.0 {
            (egui::Align2::CENTER_CENTER, Vec2::ZERO, screen.height() - 32.0)
        } else if below >= above {
            (
                egui::Align2::RIGHT_TOP,
                Vec2::new(pill_rect.right() - screen.right(), pill_rect.bottom() - screen.top() + 8.0),
                below,
            )
        } else {
            (
                egui::Align2::RIGHT_BOTTOM,
                Vec2::new(pill_rect.right() - screen.right(), pill_rect.top() - screen.bottom() - 8.0),
                above,
            )
        };
        let height = height.clamp(280.0, 400.0);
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

                                    {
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
                        let div_h = height - 2.0;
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
                                        egui::ScrollArea::vertical().max_height(height - 90.0).show(ui, |ui| {
                                            if !favs.is_empty() {
                                                ui.label(RichText::new("FAVORITOS").size(10.5).color(p.muted));
                                                ui.add_space(4.0);
                                                for fav in &favs {
                                                    let active = fav.provider == cur_prov && fav.model == cur_model;
                                                    if draw_model_radio_row(ui, p, &fav.name, active) {
                                                        picked_fav = Some(fav.clone());
                                                    }
                                                }
                                                ui.add_space(8.0);
                                            }
                                            for id in ["ollama","lmstudio"]{
                                                close_now |= self.local_chips(ui,id);
                                                ui.add_space(6.0);
                                            }
                                            if !ready_api.is_empty() {
                                                ui.label(RichText::new("API / IA LOCAL").size(10.5).color(p.muted));
                                                ui.add_space(4.0);
                                                for (apid, albl, amodel) in &ready_api {
                                                    let active = *apid == cur_prov;
                                                    let txt = format!("{albl} · {amodel}");
                                                    if draw_model_radio_row(ui, p, &txt, active) {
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
                                                        .hint_text(RichText::new("Buscar modelos…").color(p.muted))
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
                                            .max_height(height - 164.0)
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
                                                    if draw_model_radio_row(ui, p, &m.label, is_model_selected(m)) {
                                                        chosen_model = Some(m.id.clone());
                                                    }
                                                }
                                                if !legacy.is_empty() {
                                                    if !q.is_empty() {
                                                        for m in &legacy {
                                                            if draw_model_radio_row(ui, p, &m.label, is_model_selected(m)) {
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
                                                                if draw_model_radio_row(ui, p, &m.label, is_model_selected(m)) {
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
}
