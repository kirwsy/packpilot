use super::*;

pub(super) enum ChatImageState {
    Loading,
    Ready { tex: egui::TextureHandle, size: [usize; 2] },
    Failed,
}

#[derive(Clone)]
pub(super) struct LightboxState {
    pub(super) pack_title: String,
    pub(super) photos: Vec<storage::ModpackPhoto>,
    pub(super) index: usize,
}

pub(super) fn draw_cover_image(ui: &mut egui::Ui, rect: egui::Rect, tex_id: egui::TextureId, img_size: [usize; 2], corner: CornerRadius) {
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

pub(super) fn sample_preview_image(idx: usize) -> (usize, usize, Vec<u8>) {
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
    pub(super) fn ensure_chat_image(&mut self, url: &str) -> Option<(egui::TextureId, [usize; 2])> {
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

    pub(super) fn draw_item(&mut self, ui: &mut egui::Ui, ci:usize, idx: usize, item: &Item, p: &Palette, width: f32, replay:&mut Option<replay::Action>) -> Option<String> {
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
                    if let Some(tex) = &self.brand_tex {
                        ui.painter().image(tex.id(), r, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
                    } else {
                        shell::draw_icon(ui.painter(), r.center(), shell::Icon::Cube, p.accent);
                    }
                    ui.vertical(|ui| {
                        ui.set_max_width(body_w);
                        self.markdown_with_images(ui, t, p);
                        let copy_id = egui::Id::new(("msg_copied_at", idx));
                        let now = ui.input(|i| i.time);
                        let copied_at = ui.data(|d| d.get_temp::<f64>(copy_id));
                        let recently_copied = copied_at.map(|ts| now - ts < 2.0).unwrap_or(false);
                        let copy_lbl = if recently_copied { tr("Copiado ✔", "Copied ✔") } else { tr("Copiar", "Copy") };
                        let copy_col = if recently_copied { p.accent } else { p.muted };
                        ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(RichText::new(copy_lbl).size(11.5).color(copy_col)).frame(false))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            ui.ctx().copy_text(t.clone());
                            ui.data_mut(|d| d.insert_temp(copy_id, now));
                        }
                        if self.running.is_none() && ui.add(egui::Button::new(RichText::new(tr("Regenerar", "Regenerate")).size(11.5).color(p.muted)).frame(false)).on_hover_text(tr("Reenviar a pergunta e substituir as respostas seguintes. Alterações no modpack serão mantidas.", "Resend this question and replace subsequent replies. Modpack changes will be kept.")).clicked(){
                            *replay=Some((idx,None));
                        }
                        });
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
        if self.running.is_none(){
            if let Item::User(text)|Item::UserMedia{text,..}=item{
                replay::edit_ui(ui,&self.chats[ci].id,idx,text,p,replay);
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
                                let play_btn = egui::Button::new(RichText::new(tr("▶ Jogar", "▶ Play")).strong().size(12.0).color(p.on_accent))
                                    .fill(p.accent)
                                    .corner_radius(7);
                                if ui.add_enabled(idle, play_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    quick_prompt = Some(format!("Abra o modpack {} no meu launcher para eu jogar", preview.title));
                                }
                                let health_btn = egui::Button::new(RichText::new(tr("Verificar saúde e FPS", "Check health and FPS")).size(12.0).color(p.text))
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
                            } else if preview.source == "Modrinth" || preview.source == ".mrpack" || preview.source == "CurseForge" {
                                let install_btn = egui::Button::new(RichText::new(tr("Instalar este modpack", "Install this modpack")).size(12.0).color(p.text))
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
                                    ("resourcepack", tr("Texturas", "Textures")),
                                    ("quest", tr("Missões", "Quests")),
                                    ("library", tr("Bibliotecas", "Libraries")),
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
                            ui.horizontal_wrapped(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(filter)
                                        .hint_text(tr("Filtrar mods, shaders ou texturas…", "Filter mods, shaders or textures…"))
                                        .desired_width(280.0),
                                );
                                if !filter.is_empty() && ui.button(crate::i18n::tr("Limpar busca", "Clear search")).clicked() {
                                    filter.clear();
                                }
                            });
                            let normalize = |s: &str| s.to_lowercase().chars().map(|c| match c {
                                'á' | 'à' | 'ã' | 'â' => 'a',
                                'é' | 'ê' => 'e',
                                'í' => 'i',
                                'ó' | 'ô' | 'õ' => 'o',
                                'ú' | 'ü' => 'u',
                                'ç' => 'c',
                                _ => c,
                            }).collect::<String>();
                            let query_low = normalize(filter.trim());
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
                                                if !query_low.is_empty() {
                                                    let searchable = normalize(&format!("{} {}", entry.name, entry.summary));
                                                    if !query_low.split_whitespace().all(|word| searchable.contains(word)) {
                                                        continue;
                                                    }
                                                }
                                                shown += 1;
                                                ui.horizontal_top(|ui| {
                                                    let kind_label = match entry.kind.as_str() {
                                                        "shader" => "Shader",
                                                        "resourcepack" => tr("Textura", "Texture"),
                                                        "quest" => tr("Missões", "Quests"),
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

    pub(super) fn draw_lightbox(&mut self, ctx: &egui::Context, p: &Palette) {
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

pub(super) fn parse_standalone_md_image(trimmed: &str) -> Option<(String, String)> {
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
