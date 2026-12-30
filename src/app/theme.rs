use super::*;

use egui::{pos2, Align2, Pos2, Rect, StrokeKind};

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub(super) bg: Color32,
    pub(super) bar: Color32,
    pub(super) soft: Color32,
    pub(super) subtle: Color32,
    pub(super) border: Color32,
    pub(super) border_soft: Color32,
    pub(super) border_focus: Color32,
    pub(super) accent: Color32,
    pub(super) accent_bg: Color32,
    pub(super) on_accent: Color32,
    pub(super) text: Color32,
    pub(super) secondary: Color32,
    pub(super) muted: Color32,
    pub(super) warning: Color32,
    pub(super) info: Color32,
    pub(super) on_danger: Color32,
    pub(super) danger: Color32,
}

pub(super) fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

impl Palette {
    pub(super) fn for_settings(dark: bool, high_contrast: bool) -> Self {
        match (dark, high_contrast) {
            (true, false) => Palette {
                bg: hex(0x0e1118), bar: hex(0x12161e), soft: hex(0x191e29), subtle: hex(0x222a38),
                border: hex(0x2b3444), border_soft: hex(0x242c3a), border_focus: hex(0x485970),
                accent: hex(0x64e6b0), accent_bg: hex(0x18372f), on_accent: hex(0x092e25),
                text: hex(0xf2f5fb), secondary: hex(0xc1cad8), muted: hex(0x94a1b7), danger: hex(0xff807c),
                warning: hex(0xffbf57), info: hex(0x74c9ff), on_danger: hex(0x350b0b),
            },
            (true, true) => Palette {
                bg: hex(0x06080c), bar: hex(0x0a0d14), soft: hex(0x111620), subtle: hex(0x1a2232),
                border: hex(0x5b6e8c), border_soft: hex(0x40506a), border_focus: hex(0x94b4e0),
                accent: hex(0x7ef5c2), accent_bg: hex(0x113d30), on_accent: hex(0x041d16),
                text: Color32::WHITE, secondary: hex(0xe3eaf5), muted: hex(0xb8c6dd), danger: hex(0xff9c99),
                warning: hex(0xffd275), info: hex(0x99dbff), on_danger: hex(0x260404),
            },
            (false, false) => Palette {
                bg: hex(0xf4f6fa), bar: hex(0xfafbfd), soft: Color32::WHITE, subtle: hex(0xeef2f8),
                border: hex(0xbac7da), border_soft: hex(0xced8e6), border_focus: hex(0x657992),
                accent: hex(0x007856), accent_bg: hex(0xdaf4e9), on_accent: Color32::WHITE,
                text: hex(0x172031), secondary: hex(0x3c4c63), muted: hex(0x506078), danger: hex(0xb62b3e),
                warning: hex(0x884500), info: hex(0x15588a), on_danger: Color32::WHITE,
            },
            (false, true) => Palette {
                bg: Color32::WHITE, bar: hex(0xf4f7fc), soft: hex(0xf8fafe), subtle: hex(0xe3eaf4),
                border: hex(0x52657f), border_soft: hex(0x72849d), border_focus: hex(0x1b2b44),
                accent: hex(0x005b40), accent_bg: hex(0xc7eedf), on_accent: Color32::WHITE,
                text: hex(0x0a101b), secondary: hex(0x1f2d42), muted: hex(0x334155), danger: hex(0x941628),
                warning: hex(0x6e3500), info: hex(0x0c4470), on_danger: Color32::WHITE,
            },
        }
    }
}

impl App {
    pub(super) fn apply_style(&mut self, ctx: &egui::Context) {
        let scale_pct = self.settings.clamped_ui_scale_pct();
        let key = (self.settings.dark, self.settings.high_contrast, scale_pct);
        if self.style_key == Some(key) {
            return;
        }
        self.style_key = Some(key);
        ctx.set_zoom_factor(f32::from(scale_pct) / 100.0);
        let p = self.pal();
        let stroke_w = if self.settings.high_contrast { 1.35_f32 } else { 1.0_f32 };
        let mut v = if self.settings.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = p.bg;
        v.window_fill = p.soft;
        v.extreme_bg_color = p.bg;
        v.faint_bg_color = p.subtle;
        v.override_text_color = Some(p.text);
        v.hyperlink_color = p.accent;
        v.selection.bg_fill = p.accent.gamma_multiply(0.27);
        v.selection.stroke = Stroke::new(stroke_w, p.accent);
        v.window_corner_radius = CornerRadius::same(12);
        v.window_stroke = Stroke::new(stroke_w, p.border_soft);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(8);
        }
        v.widgets.noninteractive.fg_stroke.color = p.secondary;
        v.widgets.inactive.fg_stroke.color = p.secondary;
        v.widgets.hovered.fg_stroke.color = p.text;
        v.widgets.active.fg_stroke.color = p.text;
        v.widgets.open.fg_stroke.color = p.accent;
        v.widgets.noninteractive.bg_stroke = Stroke::new(stroke_w, p.border_soft);
        v.widgets.inactive.weak_bg_fill = p.subtle;
        v.widgets.inactive.bg_fill = p.subtle;
        v.widgets.inactive.bg_stroke = Stroke::new(stroke_w, p.border);
        v.widgets.hovered.weak_bg_fill = p.border;
        v.widgets.hovered.bg_fill = p.subtle;
        v.widgets.hovered.bg_stroke = Stroke::new(stroke_w, p.border_focus);
        v.widgets.active.weak_bg_fill = p.border;
        v.widgets.active.bg_fill = p.border;
        v.widgets.active.bg_stroke = Stroke::new(stroke_w, p.accent);
        v.widgets.open.weak_bg_fill = p.subtle;
        v.widgets.open.bg_fill = p.subtle;
        v.widgets.open.bg_stroke = Stroke::new(stroke_w, p.accent);
        ctx.set_visuals(v);
        let heading_family = medium_font(ctx, 23.0).family;
        ctx.style_mut(|s| {
            s.spacing.item_spacing = Vec2::new(8.0, 7.0);
            s.spacing.button_padding = Vec2::new(10.0, 5.0);
            s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.5));
            s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
            s.text_styles.insert(egui::TextStyle::Heading, FontId::new(23.0, heading_family));
        });
    }
}

/// A left-to-right row whose height is fixed up front, so short labels and taller combo boxes
/// share one centre line (`ui.horizontal` starts at 18 px and steps each later item down).
pub(super) fn hrow<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    // As tall as the tallest thing such a row holds: a combo box (button text + padding + frame).
    let combo_h = ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y + 4.0;
    let h = combo_h.max(ui.spacing().interact_size.y).max(30.0);
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), h), Layout::left_to_right(Align::Center), |ui| {
        // A combo box lays itself out in its own inner row that starts at `interact_size.y`;
        // starting it at the full row height keeps the next items on the same centre line.
        ui.spacing_mut().interact_size.y = h;
        add(ui)
    })
}

pub(super) fn card(ui: &mut egui::Ui, p: &Palette, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(p.soft).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(14).inner_margin(18).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

pub(super) fn format_size(b: u64) -> String {
    if b >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", b as f64 / 1073741824.0)
    } else if b >= 1024 * 1024 {
        format!("{:.1} MB", b as f64 / 1048576.0)
    } else if b >= 1024 {
        format!("{} KB", b / 1024)
    } else {
        format!("{b} B")
    }
}

/// Draws a simple neutral geometric badge icon for each CLI provider (no trademark logos).
pub(super) fn draw_cli_icon(painter: &egui::Painter, c: egui::Pos2, id: &str, p: &Palette) {
    match id {
        "cli_chatgpt" => {
            // Simple neutral hexagon ring + center dot
            let col = Color32::from_rgb(76, 178, 134);
            let r = 8.5_f32;
            let mut pts = Vec::with_capacity(6);
            for i in 0..6 {
                let a = (i as f32) * std::f32::consts::TAU / 6.0 - std::f32::consts::FRAC_PI_6;
                pts.push(egui::pos2(c.x + r * a.cos(), c.y + r * a.sin()));
            }
            painter.add(egui::Shape::closed_line(pts, Stroke::new(1.8_f32, col)));
            painter.circle_filled(c, 2.3, col);
        }
        "cli_claude" => {
            // Simple neutral 8-ray compass/starburst
            let col = Color32::from_rgb(218, 132, 86);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::TAU / 8.0;
                let inner = 2.0_f32;
                let outer = if i % 2 == 0 { 8.8_f32 } else { 6.2_f32 };
                painter.line_segment(
                    [
                        egui::pos2(c.x + inner * a.cos(), c.y + inner * a.sin()),
                        egui::pos2(c.x + outer * a.cos(), c.y + outer * a.sin()),
                    ],
                    Stroke::new(1.8_f32, col),
                );
            }
        }
        "cli_opencode" => {
            // Simple neutral framed terminal square
            let col = p.text;
            let outer = egui::Rect::from_center_size(c, Vec2::splat(16.0));
            let inner = egui::Rect::from_center_size(c, Vec2::splat(8.0));
            painter.rect_stroke(outer, CornerRadius::same(3), Stroke::new(1.8_f32, col), egui::StrokeKind::Inside);
            painter.rect_filled(inner, CornerRadius::same(1), col.gamma_multiply(0.45));
        }
        "cli_gemini" => {
            // Simple neutral 4-point diamond (convex polygon + inner highlight)
            let col = Color32::from_rgb(92, 152, 232);
            let pts = vec![
                egui::pos2(c.x, c.y - 9.0),
                egui::pos2(c.x + 8.5, c.y),
                egui::pos2(c.x, c.y + 9.0),
                egui::pos2(c.x - 8.5, c.y),
            ];
            painter.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
            painter.circle_filled(c, 2.5, p.subtle);
        }
        _ => {
            painter.circle_stroke(c, 7.5, Stroke::new(1.8_f32, p.accent));
        }
    }
}

pub(super) fn fallback_mod_color(name: &str) -> Color32 {
    const PALETTE: &[u32] = &[0x4f9cf9, 0x34d399, 0xf59e0b, 0xa78bfa, 0xf472b6, 0x38bdf8, 0xfb923c];
    let h = name.bytes().fold(5381u32, |acc, b| acc.wrapping_mul(33).wrapping_add(b as u32));
    hex(PALETTE[(h as usize) % PALETTE.len()])
}

/// Text cut to `rows` lines with an ellipsis.
pub(super) fn clipped(ui: &egui::Ui, text: &str, size: f32, color: Color32, max_w: f32, rows: usize, mono: bool) -> Arc<egui::Galley> {
    let font = if mono { FontId::monospace(size) } else { FontId::proportional(size) };
    let mut job = egui::text::LayoutJob::simple(text.to_string(), font, color, max_w);
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = rows == 1;
    job.wrap.overflow_character = Some('…');
    ui.fonts(|f| f.layout_job(job))
}

pub(super) fn medium_font(ctx: &egui::Context, size: f32) -> FontId {
    let family = if has_medium(ctx) { egui::FontFamily::Name(MEDIUM.into()) } else { egui::FontFamily::Proportional };
    FontId::new(size, family)
}

fn brand_galley(ui: &egui::Ui, color: Color32) -> std::sync::Arc<egui::Galley> {
    ui.painter().layout_no_wrap("Packpilot".to_owned(), medium_font(ui.ctx(), 19.0), color)
}

/// Width of the icon and wordmark drawn by `draw_brand`.
pub(super) fn brand_width(ui: &egui::Ui) -> f32 {
    30.0 + 10.0 + brand_galley(ui, Color32::WHITE).size().x
}

/// The app's own icon and wordmark, centred on `center`.
pub(super) fn draw_brand(ui: &egui::Ui, center: egui::Pos2, p: &Palette, icon_tex: Option<&egui::TextureHandle>) {
    let galley = brand_galley(ui, p.text);
    let mark = 30.0;
    let gap = 10.0;
    let total = mark + gap + galley.size().x;
    let left = center.x - total / 2.0;
    let painter = ui.painter();
    let block = egui::Rect::from_min_size(egui::pos2(left, center.y - mark / 2.0), Vec2::splat(mark));
    if let Some(tex) = icon_tex {
        painter.image(
            tex.id(),
            block,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        painter.rect_filled(block, CornerRadius::same(5), hex(0x7a5230));
        let top = egui::Rect::from_min_size(block.min, Vec2::new(mark, 9.0));
        painter.rect_filled(top, CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 }, p.accent);
    }
    let pos = egui::pos2(left + mark + gap, center.y - galley.size().y / 2.0);
    painter.galley(pos, galley, p.text);
}

/// Font family name of IBM Plex Sans Medium, the one heavier weight the interface uses.
pub(crate) const MEDIUM: &str = "medium";

/// True once `install_fonts` has run on this context (tests build bare contexts).
pub(crate) fn has_medium(ctx: &egui::Context) -> bool {
    ctx.fonts(|f| f.families().contains(&egui::FontFamily::Name(MEDIUM.into())))
}

/// IBM Plex Sans for the whole interface: Regular as the proportional family and Medium
/// as the `MEDIUM` family for titles and figures. egui's own fonts stay as fallbacks for
/// any glyph Plex lacks (emoji, symbols). License: assets/fonts/OFL-IBM-Plex.txt.
pub(super) fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let fallbacks = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    fonts.font_data.insert(
        "plex".into(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../../assets/fonts/IBMPlexSans-Regular.ttf"))),
    );
    fonts.font_data.insert(
        "plex-medium".into(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../../assets/fonts/IBMPlexSans-Medium.ttf"))),
    );
    fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "plex".into());
    let mut medium = vec!["plex-medium".to_string()];
    medium.extend(fallbacks);
    fonts.families.insert(egui::FontFamily::Name(MEDIUM.into()), medium);
    ctx.set_fonts(fonts);
}

/// Brazilian short number: "301,1 mi", "45,3 mil", "12 mil". Zero becomes a dash.
pub(super) fn format_downloads(n: u64) -> String {
    let f = n as f64;
    let short = |v: f64, unit: &str| {
        let t = format!("{v:.1}");
        let t = t.strip_suffix(".0").unwrap_or(&t).replace('.', ",");
        format!("{t} {unit}")
    };
    // Thresholds sit just below each unit so 999.950 reads "1 mi", not "1000 mil".
    if f >= 999_950_000.0 {
        short(f / 1e9, "bi")
    } else if f >= 999_950.0 {
        short(f / 1e6, "mi")
    } else if f >= 999.5 {
        short(f / 1e3, "mil")
    } else if n == 0 {
        "—".to_string()
    } else {
        n.to_string()
    }
}

pub(super) fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let s: String = match words.as_slice() {
        [] => "?".into(),
        [one] => one.chars().take(2).collect(),
        [a, b, ..] => a.chars().take(1).chain(b.chars().take(1)).collect(),
    };
    s.to_uppercase()
}

/// Draw a Modrinth/CurseForge-style rounded-square modpack icon: real pack artwork when available,
/// or a crisp vector loader emblem (NeoForge fox, Fabric scroll, Forge anvil, Quilt tiles, Minecraft block).
pub(super) fn draw_pack_icon(
    ui: &egui::Ui,
    rect: Rect,
    name: &str,
    loader: &str,
    tex: Option<&egui::TextureHandle>,
    radius: u8,
    p: &Palette,
) {
    let painter = ui.painter();
    let cr = CornerRadius::same(radius);
    if let Some(t) = tex {
        painter.rect_filled(rect, cr, p.subtle);
        egui::Image::new(egui::load::SizedTexture::new(t.id(), rect.size()))
            .corner_radius(cr)
            .paint_at(ui, rect);
        painter.rect_stroke(rect, cr, Stroke::new(1.0_f32, p.border_focus.gamma_multiply(0.75)), StrokeKind::Inside);
        return;
    }

    let ld = loader.trim().to_ascii_lowercase();
    let (bg, border, fg) = match ld.as_str() {
        "neoforge" => (hex(0x2a180d), hex(0xf97316).gamma_multiply(0.62), hex(0xfb923c)),
        "fabric" => (hex(0x262118), hex(0xdfd3b9).gamma_multiply(0.55), hex(0xe7dcc6)),
        "forge" => (hex(0x162231), hex(0x60a5fa).gamma_multiply(0.55), hex(0x93c5fd)),
        "quilt" => (hex(0x221730), hex(0xc084fc).gamma_multiply(0.58), hex(0xd8b4fe)),
        _ => (hex(0x142417), p.accent.gamma_multiply(0.6), p.accent),
    };
    painter.rect(rect, cr, bg, Stroke::new(1.0_f32, border), StrokeKind::Inside);

    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.34;
    let pt = |x: f32, y: f32| pos2(c.x + x * s, c.y + y * s);

    match ld.as_str() {
        "neoforge" => {
            // Crisp geometric NeoForge fox head emblem (all strictly convex polygons)
            let ear_l = vec![pt(-0.84, -0.88), pt(-0.18, -0.34), pt(-0.84, 0.14)];
            let ear_r = vec![pt(0.84, -0.88), pt(0.84, 0.14), pt(0.18, -0.34)];
            let head = vec![
                pt(-0.84, -0.18),
                pt(-0.24, -0.44),
                pt(0.24, -0.44),
                pt(0.84, -0.18),
                pt(0.86, 0.20),
                pt(0.0, 0.90),
                pt(-0.86, 0.20),
            ];
            painter.add(egui::Shape::convex_polygon(ear_l, fg, Stroke::NONE));
            painter.add(egui::Shape::convex_polygon(ear_r, fg, Stroke::NONE));
            painter.add(egui::Shape::convex_polygon(head, fg, Stroke::NONE));
            let cheek_l = vec![pt(-0.62, 0.14), pt(-0.12, 0.28), pt(-0.04, 0.72)];
            let cheek_r = vec![pt(0.62, 0.14), pt(0.12, 0.28), pt(0.04, 0.72)];
            painter.add(egui::Shape::convex_polygon(cheek_l, hex(0xfff1e0), Stroke::NONE));
            painter.add(egui::Shape::convex_polygon(cheek_r, hex(0xfff1e0), Stroke::NONE));
            painter.circle_filled(pt(-0.34, -0.02), (s * 0.13).max(1.2), bg);
            painter.circle_filled(pt(0.34, -0.02), (s * 0.13).max(1.2), bg);
            painter.circle_filled(pt(0.0, 0.62), (s * 0.14).max(1.3), bg);
        }
        "fabric" => {
            // Crisp Fabric parchment scroll emblem
            let body = Rect::from_min_max(pt(-0.68, -0.62), pt(0.68, 0.62));
            painter.rect_filled(body, CornerRadius::same(2), fg);
            let top_roll = Rect::from_min_max(pt(-0.82, -0.78), pt(0.82, -0.42));
            let bot_roll = Rect::from_min_max(pt(-0.82, 0.42), pt(0.82, 0.78));
            painter.rect_filled(top_roll, CornerRadius::same(2), hex(0xc7b697));
            painter.rect_filled(bot_roll, CornerRadius::same(2), hex(0xc7b697));
            let st = Stroke::new((s * 0.16).max(1.2), bg.gamma_multiply(0.85));
            painter.line_segment([pt(-0.42, -0.14), pt(0.42, -0.14)], st);
            painter.line_segment([pt(-0.42, 0.16), pt(0.24, 0.16)], st);
        }
        "forge" => {
            // Crisp Forge anvil emblem
            let top = Rect::from_min_max(pt(-0.88, -0.58), pt(0.88, -0.12));
            let waist = Rect::from_min_max(pt(-0.34, -0.14), pt(0.34, 0.36));
            let base = Rect::from_min_max(pt(-0.72, 0.32), pt(0.72, 0.68));
            painter.rect_filled(top, CornerRadius::same(2), fg);
            painter.rect_filled(waist, CornerRadius::ZERO, fg.gamma_multiply(0.88));
            painter.rect_filled(base, CornerRadius::same(2), fg);
        }
        "quilt" => {
            // Crisp 2x2 Quilt patchwork emblem
            let g = 0.09;
            let tl = Rect::from_min_max(pt(-0.76, -0.76), pt(-g, -g));
            let tr = Rect::from_min_max(pt(g, -0.76), pt(0.76, -g));
            let bl = Rect::from_min_max(pt(-0.76, g), pt(-g, 0.76));
            let br = Rect::from_min_max(pt(g, g), pt(0.76, 0.76));
            painter.rect_filled(tl, CornerRadius::same(2), fg);
            painter.rect_filled(tr, CornerRadius::same(2), hex(0xf472b6));
            painter.rect_filled(bl, CornerRadius::same(2), hex(0x818cf8));
            painter.rect_filled(br, CornerRadius::same(2), fg.gamma_multiply(0.82));
        }
        _ => {
            if name.trim().is_empty() || crate::mod_icons::is_generic_loader_name(name) {
                // Crisp Minecraft grass block tile
                let dirt = Rect::from_min_max(pt(-0.74, -0.20), pt(0.74, 0.74));
                let grass = Rect::from_min_max(pt(-0.74, -0.74), pt(0.74, -0.12));
                painter.rect_filled(dirt, CornerRadius::same(2), hex(0x8b5a2b));
                painter.rect_filled(grass, CornerRadius::same(2), fg);
            } else {
                painter.text(c, Align2::CENTER_CENTER, initials(name), FontId::proportional(rect.height() * 0.38), fg);
            }
        }
    }
}

/// Draws `galley` again in IBM Plex Sans Medium, the interface's one heavier weight.
/// Callers lay text out in the regular family; it is set again here with the same job.
/// Bare contexts without the app's fonts (tests) fall back to a doubled regular draw.
pub(super) fn bold(painter: &egui::Painter, pos: Pos2, galley: Arc<egui::Galley>, color: Color32) {
    if has_medium(painter.ctx()) {
        let medium = egui::FontFamily::Name(MEDIUM.into());
        let mut job = (*galley.job).clone();
        for section in &mut job.sections {
            section.format.font_id.family = medium.clone();
        }
        painter.galley(pos, painter.layout_job(job), color);
    } else {
        painter.galley(pos, galley.clone(), color);
        painter.galley(pos + Vec2::new(0.45, 0.0), galley, color);
    }
}

#[cfg(test)]
mod contrast_tests {
    use super::*;

    fn luminance(color: Color32) -> f64 {
        let linear = |byte: u8| {
            let s = f64::from(byte) / 255.0;
            if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
    }

    #[test]
    fn both_themes_meet_wcag_aa() {
        for dark in [true, false] {
            let p = Palette::for_settings(dark, false);
            for (fg, bg) in [
                (p.text, p.bg), (p.text, p.soft), (p.secondary, p.bg), (p.muted, p.bg),
                (p.on_accent, p.accent), (p.warning, p.soft), (p.on_danger, p.danger),
                (p.info, p.bg), (p.accent, p.bg),
            ] {
                let (a, b) = (luminance(fg), luminance(bg));
                let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(ratio >= 4.5, "{fg:?} on {bg:?}: {ratio}");
            }
        }
    }

    #[test]
    fn high_contrast_themes_meet_wcag_aaa() {
        for dark in [true, false] {
            let p = Palette::for_settings(dark, true);
            for (fg, bg) in [
                (p.text, p.bg), (p.text, p.soft), (p.secondary, p.bg), (p.secondary, p.soft),
                (p.on_accent, p.accent), (p.on_danger, p.danger), (p.accent, p.bg), (p.info, p.bg),
            ] {
                let (a, b) = (luminance(fg), luminance(bg));
                let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(ratio >= 7.0, "high contrast dark={dark} {fg:?} on {bg:?}: {ratio}");
            }
            for (fg, bg) in [(p.muted, p.bg), (p.warning, p.soft)] {
                let (a, b) = (luminance(fg), luminance(bg));
                let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(ratio >= 7.0, "high contrast muted/warn dark={dark} {fg:?} on {bg:?}: {ratio}");
            }
        }
    }
}
