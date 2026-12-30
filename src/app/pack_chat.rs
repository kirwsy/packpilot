//! Dedicated AI chat panel docked inside the Instalados tab so the person can
//! talk about the selected modpack without switching tabs or explaining which pack it is.

use crate::i18n::tr;
use super::shell::{self, Icon};
use super::{clipped, draw_cli_icon, draw_cover_image, is_windows_ctrl_v_down, App, ChatAttachment, Palette, View};
use crate::storage::{self, Chat};
use egui::{pos2, Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use std::sync::atomic::Ordering;

/// Snapshot of the modpack currently shown on the Instalados tab.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct PackInfo {
    pub name: String,
    pub game_dir: String,
    pub mods_dir: String,
    pub mc: Option<String>,
    pub loader: Option<String>,
    pub mods: usize,
}

impl PackInfo {
    /// Short display name for chat titles (~24 chars).
    pub(super) fn short_name(&self) -> String {
        let trimmed = self.name.trim();
        if trimmed.is_empty() {
            return "Modpack".into();
        }
        if trimmed.chars().count() <= 24 {
            trimmed.to_string()
        } else {
            let mut s: String = trimmed.chars().take(23).collect();
            s.push('…');
            s
        }
    }

    /// Compact subtitle such as `"1.20.1 · Fabric · 465 mods"`.
    pub(super) fn subtitle(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(mc) = self.mc.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(mc.to_string());
        }
        if let Some(ld) = self.loader.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(shell::loader_name(ld));
        }
        parts.push(if self.mods == 1 {
            "1 mod".into()
        } else {
            format!("{} mods", shell::fmt_int(self.mods))
        });
        parts.join(" · ")
    }

    /// Hidden context appended to the model's user message so the AI works directly on this pack.
    pub(super) fn context_block(&self) -> String {
        let mc = self
            .mc
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("não detectada");
        let ld = self
            .loader
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(shell::loader_name)
            .unwrap_or_else(|| "não detectado".into());
        format!(
            "\n\n<selected_modpack>\n\
The person wrote this from the Instalados tab while looking at the modpack below. \
Everything they ask (add, remove or update mods, fix crashes, configs, quests, RAM, performance) \
is about THIS modpack unless they clearly name another one. \
Use these folders directly with your tools and don't ask which pack.\n\
Name: {}\n\
Game folder: {}\n\
Mods folder: {}\n\
Minecraft: {mc}\n\
Loader: {ld}\n\
Mods installed now: {}\n\
</selected_modpack>",
            self.name, self.game_dir, self.mods_dir, self.mods
        )
    }
}

/// UI state for the per-modpack chat docked on the Instalados tab.
#[derive(Default)]
pub(super) struct PackChatState {
    /// `None` = automatic (open when Instalados has enough width); `Some(b)` = person's choice.
    pub open: Option<bool>,
    /// When `true`, shows an empty conversation and starts a new thread on the next send.
    pub fresh: bool,
    /// The modpack currently visible on Instalados (used by embedded actions and file drop).
    pub current: Option<PackInfo>,
    pub scroll_to_bottom: bool,
}

fn suggestions() -> [&'static str; 6] { [
    tr("O que tem nesse modpack? Me explica do que ele se trata", "What is this modpack about? Show me what it includes."),
    tr("Por que ele está crashando? Leia o último log e conserte", "Why is it crashing? Read the latest log and fix it."),
    tr("Deixe ele mais leve e com mais FPS", "Optimize it for higher FPS"),
    tr("Adicione um minimapa compatível", "Add a compatible minimap"),
    tr("Atualize os mods com segurança", "Update the mods safely"),
    tr("Crie missões para esse pack", "Create quests for this pack"),
] }

pub(super) fn norm(path: &str) -> String {
    path.trim().replace('\\', "/").trim_end_matches('/').to_lowercase()
}

/// Toggle pill rendered in the Instalados toolbar to open or close the modpack chat.
pub(super) fn toggle_button(ui: &mut egui::Ui, p: &Palette, open: bool, has_messages: bool) -> bool {
    let label = tr("Chat do pack", "Pack chat");
    let font = FontId::proportional(13.0);
    let text_w = ui.fonts(|f| f.layout_no_wrap(label.to_string(), font.clone(), p.text).size().x);
    let dot_extra = if has_messages && !open { 10.0 } else { 0.0 };
    let w = 28.0 + text_w + 14.0 + dot_extra;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
    let fill = if open {
        p.accent_bg
    } else if resp.hovered() {
        p.subtle
    } else {
        p.soft
    };
    let border = if open {
        p.accent.gamma_multiply(0.65)
    } else if resp.hovered() {
        p.accent.gamma_multiply(0.55)
    } else {
        p.accent.gamma_multiply(0.4)
    };
    let fg = if open { p.accent } else { p.text };
    ui.painter().rect(rect, CornerRadius::same(7), fill, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    shell::draw_icon(ui.painter(), pos2(rect.min.x + 15.0, rect.center().y), Icon::Chat, p.accent);
    let g = clipped(ui, label, 13.0, fg, text_w + 4.0, 1, false);
    let tx = pos2(rect.min.x + 28.0, rect.center().y - g.size().y / 2.0);
    if open {
        shell::bold(ui.painter(), tx, g, fg);
    } else {
        ui.painter().galley(tx, g, fg);
    }
    if has_messages && !open {
        ui.painter().circle_filled(pos2(rect.max.x - 10.0, rect.center().y), 3.0, p.accent);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if open {
            tr("Fechar o painel de chat deste modpack", "Close the modpack chat panel")
        } else {
            tr("Abrir o chat da IA focado neste modpack", "Chat with AI about this modpack")
        })
        .clicked()
}

impl App {
    pub(super) fn pack_chat_is_open(&self, avail_w: f32) -> bool {
        self.shell.pack.open.unwrap_or(avail_w >= 1000.0)
    }

    /// Most recent conversation bound to `game_dir`, if any.
    pub(super) fn pack_chat_index(&self, game_dir: &str) -> Option<usize> {
        let key = norm(game_dir);
        if key.is_empty() {
            return None;
        }
        self.chats
            .iter()
            .position(|c| c.pack_dir.as_deref().map(norm).as_deref() == Some(key.as_str()))
    }

    /// Send `text` in the conversation bound to `pack` without disturbing the main Chat tab's selection.
    pub(super) fn send_about_pack(&mut self, text: String, pack: &PackInfo) {
        self.send_pack_message(text, pack, false);
    }

    pub(super) fn send_pack_message(&mut self, text: String, pack: &PackInfo, from_draft: bool) {
        if self.running.is_some() {
            return;
        }
        if text.trim().is_empty() && (!from_draft || self.attachments.is_empty()) {
            return;
        }
        let prev_chat_id = self.chats.get(self.current).map(|c| c.id.clone());
        let key = norm(&pack.game_dir);
        let existing = if self.shell.pack.fresh {
            None
        } else {
            self.pack_chat_index(&pack.game_dir)
        };
        let (target_idx, created_id) = match existing {
            Some(i) => (i, None),
            None => {
                let mut c = Chat::new();
                c.pack_dir = Some(key);
                let cid = c.id.clone();
                self.chats.insert(0, c);
                (0, Some(cid))
            }
        };
        self.current = target_idx;
        self.send_with(text, Some(pack), from_draft);
        let sent = self
            .chats
            .get(self.current)
            .map(|c| !c.items.is_empty())
            .unwrap_or(false);
        if !sent {
            if let Some(cid) = created_id {
                if let Some(pos) = self.chats.iter().position(|c| c.id == cid && c.items.is_empty()) {
                    self.chats.remove(pos);
                }
            }
        } else {
            self.shell.pack.fresh = false;
            self.shell.pack.scroll_to_bottom = true;
        }
        if let Some(prev_id) = prev_chat_id {
            if let Some(pos) = self.chats.iter().position(|c| c.id == prev_id) {
                self.current = pos;
            } else if self.current >= self.chats.len() {
                self.current = 0;
            }
        }
    }

    /// Right-hand conversation panel bound to `pack`, shown inside the Instalados tab.
    pub(super) fn pack_chat_panel(&mut self, ui: &mut egui::Ui, p: &Palette, pack: &PackInfo) {
        self.pack_draft(pack);
        let existing_idx = self.pack_chat_index(&pack.game_dir);
        let active_idx = if self.shell.pack.fresh { None } else { existing_idx };
        let active_chat_id = active_idx.map(|i| self.chats[i].id.clone());
        let running_here = active_chat_id
            .as_deref()
            .zip(self.running.as_ref().map(|r| r.chat_id.as_str()))
            .map(|(a, b)| a == b)
            .unwrap_or(false);
        let running_other = self.running.is_some() && !running_here;
        let has_messages = active_idx
            .map(|i| !self.chats[i].items.is_empty())
            .unwrap_or(false);

        let mut send_prompt: Option<String> = None;
        let mut submit_draft = false;
        let mut stop_now = false;
        let mut start_fresh = false;
        let mut resume_prev = false;
        let mut open_in_chat: Option<usize> = None;
        let mut close_panel = false;
        let mut toggle_switcher = false;
        let mut pill_rect = Rect::NOTHING;

        // ---------- Header ----------
        egui::TopBottomPanel::top("pack_chat_head")
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 10, top: 12, bottom: 10 }))
            .show_inside(ui, |ui| {
                let w = ui.available_width();
                let (row, _) = ui.allocate_exact_size(Vec2::new(w, 38.0), Sense::hover());
                let av_rect = Rect::from_center_size(pos2(row.min.x + 16.0, row.center().y), Vec2::splat(30.0));
                let ico_key = pack.game_dir.replace('\\', "/").trim_end_matches('/').to_ascii_lowercase();
                let tex = self.pack_icons.get(&ico_key).and_then(|o| o.as_ref());
                shell::draw_pack_icon(
                    ui,
                    av_rect,
                    &pack.name,
                    pack.loader.as_deref().unwrap_or(""),
                    tex,
                    7,
                    p,
                );

                // Action buttons on the right
                let mut right_x = row.max.x;
                let close_r = Rect::from_center_size(pos2(right_x - 13.0, row.center().y), Vec2::splat(26.0));
                if shell::icon_button(ui, close_r, egui::Id::new("pack_chat_close"), Icon::Close, p, tr("Fechar chat do pack", "Close pack chat")) {
                    close_panel = true;
                }
                right_x -= 28.0;

                if let Some(ci) = active_idx.filter(|&i| !self.chats[i].items.is_empty()) {
                    let exp_r = Rect::from_center_size(pos2(right_x - 13.0, row.center().y), Vec2::splat(26.0));
                    if shell::icon_button(ui, exp_r, egui::Id::new("pack_chat_expand"), Icon::Expand, p, tr("Abrir esta conversa em tela cheia no Chat", "Open this conversation in Chat")) {
                        open_in_chat = Some(ci);
                    }
                    right_x -= 28.0;

                    if !running_here {
                        let new_r = Rect::from_center_size(pos2(right_x - 13.0, row.center().y), Vec2::splat(26.0));
                        if shell::icon_button(ui, new_r, egui::Id::new("pack_chat_new"), Icon::Plus, p, tr("Nova conversa sobre este modpack", "New chat about this modpack")) {
                            start_fresh = true;
                        }
                        right_x -= 28.0;
                    }
                }

                let text_x = row.min.x + 40.0;
                let text_w = (right_x - text_x - 6.0).max(60.0);
                let title_g = clipped(ui, &pack.name, 14.0, p.text, text_w, 1, false);
                shell::bold(ui.painter(), pos2(text_x, row.min.y + 1.0), title_g, p.text);
                let sub = pack.subtitle();
                let sub_g = clipped(ui, &sub, 11.5, p.muted, text_w, 1, false);
                ui.painter().galley(pos2(text_x, row.min.y + 21.0), sub_g, p.muted);
            });
        let sep_y = ui.cursor().top();
        ui.painter().line_segment(
            [pos2(ui.max_rect().min.x + 1.0, sep_y), pos2(ui.max_rect().max.x - 1.0, sep_y)],
            Stroke::new(1.0_f32, p.border_soft),
        );

        // ---------- Bottom composer ----------
        egui::TopBottomPanel::bottom("pack_chat_composer")
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 8, bottom: 12 }))
            .show_inside(ui, |ui| {
                let ready = self.ai_ready_live();
                let is_cli = self.settings.format() == storage::ApiFormat::Cli;
                let id = egui::Id::new("pack_chat_input");
                let focused = self.commands.is_none() && ui.memory(|m| m.has_focus(id));
                let edge = if focused { p.border_focus } else { p.border };

                if running_other {
                    ui.label(RichText::new(tr("A IA está respondendo outra conversa no momento…", "The AI is replying to another chat…")).size(11.5).color(p.muted));
                    ui.add_space(4.0);
                }

                let mut te_rect = Rect::NOTHING;
                let mut divider_y = 0.0_f32;
                let frame_resp = egui::Frame::new()
                    .fill(p.soft)
                    .stroke(Stroke::new(1.0_f32, edge))
                    .corner_radius(16)
                    .inner_margin(egui::Margin { left: 12, right: 10, top: 10, bottom: 8 })
                    .show(ui, |ui| {
                        ui.set_width((ui.available_width()).max(220.0));
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            if focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
                                if !running_here && !running_other {
                                    submit_draft = true;
                                }
                            }
                            // Ctrl+V clipboard image paste while typing inside the pack chat
                            let (win_focused, has_text_paste, egui_paste_key) = ui.input(|i| {
                                let focused_win = i.focused && self.commands.is_none();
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
                                ui.label(RichText::new(notice).size(11.0).color(p.muted));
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
                                            let (rect, resp) = ui.allocate_exact_size(Vec2::new(56.0, 48.0), Sense::hover());
                                            ui.painter().rect_filled(rect, CornerRadius::same(7), p.subtle);
                                            if let Some((tid, sz)) = img_texs.get(i).and_then(|x| *x) {
                                                draw_cover_image(ui, rect.shrink(1.0), tid, sz, CornerRadius::same(6));
                                            }
                                            ui.painter().rect_stroke(rect, CornerRadius::same(7), Stroke::new(1.0_f32, p.border), StrokeKind::Inside);
                                            let x_rect = Rect::from_min_size(pos2(rect.max.x - 16.0, rect.min.y + 2.0), Vec2::splat(14.0));
                                            ui.painter().circle_filled(x_rect.center(), 7.0, Color32::from_black_alpha(180));
                                            if ui
                                                .put(x_rect, egui::Button::new(RichText::new("×").size(10.5).color(Color32::WHITE)).frame(false))
                                                .on_hover_text(tr("Remover imagem", "Remove image"))
                                                .clicked()
                                            {
                                                remove_att = Some(i);
                                            }
                                            resp.on_hover_text(&att.name);
                                        } else {
                                            egui::Frame::new()
                                                .fill(p.subtle)
                                                .stroke(Stroke::new(1.0_f32, p.border))
                                                .corner_radius(CornerRadius::same(7))
                                                .inner_margin(egui::Margin::symmetric(7, 2))
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 4.0;
                                                        ui.label(RichText::new(&att.name).size(11.5).color(p.secondary));
                                                        if ui.add(egui::Button::new(RichText::new("×").size(12.0).color(p.muted)).frame(false)).clicked() {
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
                                    .hint_text(RichText::new(tr("Pergunte ou peça mudanças neste modpack…", "Ask a question or request changes to this modpack…")).color(p.muted))
                                    .desired_rows(2)
                                    .min_size(Vec2::new(0.0, 42.0))
                                    .frame(false)
                                    .desired_width(f32::INFINITY)
                                    .font(FontId::proportional(14.0)),
                            );
                            te_rect = te.rect;
                            ui.add_space(6.0);
                            divider_y = ui.cursor().top();
                            ui.painter().line_segment(
                                [ui.cursor().left_top(), pos2(ui.cursor().right(), ui.cursor().top())],
                                Stroke::new(1.0_f32, p.border_soft),
                            );
                            ui.add_space(6.0);

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                {
                                    let (att_rect, att_resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
                                    if att_resp.hovered() {
                                        ui.painter().rect_filled(att_rect, CornerRadius::same(7), p.subtle);
                                    }
                                    let c = att_rect.center();
                                    let col = if att_resp.hovered() { p.text } else { p.muted };
                                    ui.painter().line_segment([c - Vec2::new(4.5, 0.0), c + Vec2::new(4.5, 0.0)], Stroke::new(1.6_f32, col));
                                    ui.painter().line_segment([c - Vec2::new(0.0, 4.5), c + Vec2::new(0.0, 4.5)], Stroke::new(1.6_f32, col));
                                    if att_resp
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(tr("Anexar print de erro, log ou config", "Attach a screenshot, log or config"))
                                        .clicked()
                                    {
                                        if let Some(path) = rfd::FileDialog::new()
                                            .set_title(tr("Anexar imagem ou arquivo ao chat do modpack", "Attach an image or file to pack chat"))
                                            .add_filter(
                                                tr("Imagens, logs, configs e modpacks", "Images, logs, configs and modpacks"),
                                                &["png", "jpg", "jpeg", "webp", "txt", "log", "mrpack", "toml", "json", "cfg", "properties", "snbt"],
                                            )
                                            .add_filter(tr("Imagens (prints de erro)", "Images (error screenshots)"), &["png", "jpg", "jpeg", "webp"])
                                            .pick_file()
                                        {
                                            self.paste_notice = None;
                                            self.attach_path(&path);
                                        }
                                    }
                                }
                                let paste_btn = egui::Button::new(RichText::new(tr("Colar print", "Paste screenshot")).size(11.0).color(p.secondary))
                                    .fill(p.subtle)
                                    .stroke(Stroke::new(1.0_f32, p.border_soft))
                                    .corner_radius(7)
                                    .min_size(Vec2::new(0.0, 24.0));
                                if ui
                                    .add_enabled(self.paste_img_rx.is_none(), paste_btn)
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(tr("Colar print de erro da área de transferência (Ctrl+V)", "Paste error screenshot (Ctrl+V)"))
                                    .clicked()
                                {
                                    self.try_paste_clipboard_image(ui.ctx(), true);
                                }

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let can_send = (!self.input.trim().is_empty() || !self.attachments.is_empty()) && self.running.is_none();
                                    let (send_rect, send_resp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
                                    let send_fill = if running_here {
                                        p.danger.gamma_multiply(0.85)
                                    } else if can_send {
                                        p.accent
                                    } else {
                                        p.subtle
                                    };
                                    ui.painter().circle_filled(send_rect.center(), 15.0, send_fill);
                                    if running_here {
                                        ui.painter().rect_filled(Rect::from_center_size(send_rect.center(), Vec2::splat(9.0)), CornerRadius::same(2), p.on_danger);
                                    } else {
                                        let c = send_rect.center();
                                        let stroke = Stroke::new(1.9_f32, if can_send { p.on_accent } else { p.muted });
                                        ui.painter().line_segment([c + Vec2::new(0.0, 5.0), c + Vec2::new(0.0, -5.0)], stroke);
                                        ui.painter().line_segment([c + Vec2::new(-4.5, -0.5), c + Vec2::new(0.0, -5.0)], stroke);
                                        ui.painter().line_segment([c + Vec2::new(4.5, -0.5), c + Vec2::new(0.0, -5.0)], stroke);
                                    }
                                    if send_resp
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(if running_here { tr("Parar resposta", "Stop response") } else { tr("Enviar (Enter)", "Send (Enter)") })
                                        .clicked()
                                    {
                                        if running_here {
                                            stop_now = true;
                                        } else if can_send {
                                            submit_draft = true;
                                        }
                                    }

                                    // Compact AI switcher pill
                                    let show_cli_icon = is_cli && (ready || self.ai_probing_current() || self.ai_needs_login());
                                    let max_ai_w = (ui.available_width() - 6.0).clamp(72.0, 165.0);
                                    let label = self.ai_label();
                                    let text = clipped(ui, &label, 11.5, p.secondary, (max_ai_w - 36.0).max(36.0), 1, false);
                                    let ai_w = (text.size().x + if show_cli_icon { 40.0 } else { 28.0 }).min(max_ai_w);
                                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ai_w, 26.0), Sense::click());
                                    pill_rect = rect;
                                    if resp.hovered() || self.show_ai_switcher {
                                        ui.painter().rect_filled(rect, CornerRadius::same(7), p.subtle);
                                    }
                                    let mut x = rect.min.x + 6.0;
                                    if show_cli_icon {
                                        draw_cli_icon(ui.painter(), pos2(x + 7.0, rect.center().y), &self.settings.provider, p);
                                        x += 19.0;
                                    } else {
                                        ui.painter().circle_filled(pos2(x + 3.5, rect.center().y), 3.0, if ready { p.accent } else { p.muted });
                                        x += 10.0;
                                    }
                                    ui.painter().galley(pos2(x, rect.center().y - text.size().y / 2.0), text, p.secondary);
                                    ui.painter().text(pos2(rect.right() - 8.0, rect.center().y), Align2::CENTER_CENTER, "›", FontId::proportional(14.0), p.muted);
                                    if resp
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(format!("{label}\nEscolher provedor, modelo e esforço"))
                                        .clicked()
                                    {
                                        toggle_switcher = true;
                                    }
                                });
                            });
                        });
                    });

                let upper = Rect::from_min_max(frame_resp.response.rect.min, pos2(frame_resp.response.rect.max.x, divider_y));
                if ui.input(|i| i.pointer.primary_clicked()) {
                    if let Some(pos) = ui.ctx().pointer_interact_pos() {
                        if upper.contains(pos) && !te_rect.contains(pos) && !self.show_ai_switcher {
                            ui.memory_mut(|m| m.request_focus(id));
                        }
                    }
                }
            });

        // ---------- Messages or empty state ----------
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 10, bottom: 4 }))
            .show_inside(ui, |ui| {
                let body_w = ui.available_width().max(220.0);
                if has_messages {
                    let ci = active_idx.unwrap();
                    egui::ScrollArea::vertical()
                        .id_salt(("pack_chat_scroll", &pack.game_dir))
                        .auto_shrink([false, false])
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            ui.set_width(body_w);
                            let mut action=None;
                            let items = std::mem::take(&mut self.chats[ci].items);
                            for (k, item) in items.iter().enumerate() {
                                if let Some(prompt) = self.draw_item(ui, ci, k, item, p, body_w,&mut action) {
                                    send_prompt = Some(prompt);
                                }
                                ui.add_space(6.0);
                            }
                            self.chats[ci].items = items;
                            if let Some(action) = action { self.replay(ci, action); }
                            if running_here {
                                ui.horizontal(|ui| {
                                    ui.add(egui::Spinner::new().size(15.0).color(p.accent));
                                    let t = self.progress.clone().unwrap_or_else(|| tr("Pensando…", "Thinking…").into());
                                    ui.label(RichText::new(t).size(12.5).color(p.muted));
                                });
                            }
                            ui.add_space(8.0);
                            if self.shell.pack.scroll_to_bottom {
                                ui.scroll_to_cursor(Some(Align::BOTTOM));
                                self.shell.pack.scroll_to_bottom = false;
                            }
                        });
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt(("pack_chat_empty", &pack.game_dir))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_width(body_w);
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                let (badge, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                                ui.painter().rect_filled(badge, CornerRadius::same(9), p.accent_bg);
                                ui.painter().rect_stroke(badge, CornerRadius::same(9), Stroke::new(1.0_f32, p.accent.gamma_multiply(0.45)), StrokeKind::Inside);
                                shell::draw_icon(ui.painter(), badge.center(), Icon::Chat, p.accent);
                                ui.add_space(4.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    ui.label(RichText::new(tr("Converse sobre este modpack", "Chat about this modpack")).strong().size(14.5).color(p.text));
                                    ui.label(RichText::new(tr("A sua IA já conhece a pasta, versão e mods.", "Your AI already knows the folder, version and mods.")).size(11.5).color(p.muted));
                                });
                            });
                            ui.add_space(8.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "Peça qualquer mudança em \"{}\" — adicionar ou remover mods, explicar o pack, resolver crashes, criar missões ou otimizar o FPS.",
                                        pack.short_name()
                                    ))
                                    .size(12.5)
                                    .color(p.secondary),
                                )
                                .wrap(),
                            );
                            if self.shell.pack.fresh && existing_idx.is_some() {
                                ui.add_space(6.0);
                                if ui
                                    .add(egui::Button::new(RichText::new(tr("↩ Voltar à conversa anterior", "↩ Back to previous chat")).size(12.0).color(p.accent)).frame(false))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    resume_prev = true;
                                }
                            }
                            ui.add_space(12.0);
                            ui.label(RichText::new(tr("IDEIAS RÁPIDAS", "QUICK IDEAS")).size(10.5).strong().color(p.muted));
                            ui.add_space(4.0);
                            ui.spacing_mut().item_spacing.y = 6.0;
                            for &s in &suggestions() {
                                let btn = egui::Button::new(RichText::new(s).size(12.5).color(p.secondary))
                                    .fill(p.soft)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(10)
                                    .wrap()
                                    .min_size(Vec2::new(body_w, 34.0));
                                if ui
                                    .add_enabled(self.running.is_none(), btn)
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    send_prompt = Some(s.to_string());
                                }
                            }
                            ui.add_space(8.0);
                        });
                }
            });

        // ---------- Deferred actions ----------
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
            if let Some(r) = &self.running {
                r.abort.store(true, Ordering::SeqCst);
            }
        }
        if start_fresh {
            self.shell.pack.fresh = true;
        }
        if resume_prev {
            self.shell.pack.fresh = false;
        }
        if let Some(ci) = open_in_chat {
            if ci < self.chats.len() {
                self.current = ci;
                self.view = View::Chat;
                self.scroll_to_bottom = true;
            }
        }
        if close_panel {
            self.shell.pack.open = Some(false);
        }
        if submit_draft {
            self.send_pack_message(self.input.clone(), pack, true);
        } else if let Some(prompt) = send_prompt {
            self.send_about_pack(prompt, pack);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_info_formats_subtitle_and_context_block() {
        let pk = PackInfo {
            name: "Prominence™ II: Hasturian Era".into(),
            game_dir: r"C:\Games\Prism\instances\Prominence\.minecraft\".into(),
            mods_dir: r"C:\Games\Prism\instances\Prominence\.minecraft\mods".into(),
            mc: Some("1.20.1".into()),
            loader: Some("fabric".into()),
            mods: 465,
        };
        assert_eq!(pk.subtitle(), "1.20.1 · Fabric · 465 mods");
        assert!(pk.short_name().chars().count() <= 24);
        assert!(pk.short_name().ends_with('…'));
        let ctx = pk.context_block();
        assert!(ctx.contains("<selected_modpack>"));
        assert!(ctx.contains("Game folder: C:\\Games\\Prism\\instances\\Prominence\\.minecraft\\"));
        assert!(ctx.contains("Minecraft: 1.20.1"));
        assert!(ctx.contains("Loader: Fabric"));
        assert!(ctx.contains("Mods installed now: 465"));
        assert_eq!(
            norm(r"C:\Games\Prism\instances\Prominence\.minecraft\"),
            norm("c:/games/prism/instances/prominence/.minecraft")
        );
    }
}
