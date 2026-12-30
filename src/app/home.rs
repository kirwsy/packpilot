//! Empty conversation: the landscape, prompt, quick actions and Modrinth feed.

use crate::i18n::tr;
use super::{clipped, fallback_mod_color, format_downloads, hex, medium_font, shell, App, Palette, PopularMod, PORT_CHIP, SHARE_CHIP};
use egui::{pos2, Align2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

struct Shortcut {
    label: &'static str,
    prompt: &'static str,
    colors: [u32; 5],
    pixels: [&'static str; 12],
}

// Original 12×12 sprites. A dot is transparent; the other cells index the palette.
#[rustfmt::skip]
fn actions() -> [Shortcut; 8] { [
    Shortcut {
        label: "Waystones",
        prompt: tr("Adicione waystones para viajar rápido", "Add waystones for fast travel"),
        colors: [0x613593, 0x9757db, 0xc884ff, 0xe6baff, 0xfff4ff],
        pixels: [
            ".....22.....", "....3432....", "...343210...", "..34432110..",
            "..34332110..", "..24432111..", "...232111...", "....2110....",
            ".00..10..00.", ".1233333221.", "..01111110..", ".1222222221.",
        ],
    },
    Shortcut {
        label: tr("Tecnologia", "Technology"),
        prompt: tr("Me ache um bom modpack de tecnologia", "Find me a good tech modpack"),
        colors: [0x8f452b, 0xb26034, 0xe68842, 0xffb56c, 0xffe2ac],
        pixels: [
            ".....33.....", "..4..32..4..", ".4333333321.", "..33444421..",
            "..342..121..", "4334....3221", "3223....2210", "..232..121..",
            "..12222210..", ".3211111110.", "..1..21..0..", ".....10.....",
        ],
    },
    Shortcut {
        label: "Shaders",
        prompt: tr("Adicione shaders realistas", "Add realistic shaders"),
        colors: [0xce7315, 0xfc982d, 0xffbe3b, 0xffdf65, 0xfff5ae],
        pixels: [
            ".....22.....", ".3...22...3.", "..3......3..", "....3333....",
            "...344432...", "22.344432.22", "22.343332.22", "...233321...",
            "....2221....", "..2......2..", ".2...22...2.", ".....22.....",
        ],
    },
    Shortcut {
        label: tr("Texturas", "Textures"),
        prompt: tr("Texturas mais limpas e nítidas", "Give me cleaner, sharper textures"),
        colors: [0x73402e, 0xa85f3a, 0xd6935d, 0x40ab54, 0x91e86b],
        pixels: [
            "............", ".4444444444.", ".4344434434.", ".3334333333.",
            ".3133313231.", ".1213123110.", ".1102120111.", ".2111011120.",
            ".1101210201.", ".0120101101.", ".1000010000.", "............",
        ],
    },
    Shortcut {
        label: tr("Corrigir crash", "Fix a crash"),
        prompt: tr("Por que meu Minecraft fica crashando?", "Why does Minecraft keep crashing?"),
        colors: [0x962940, 0xd6384c, 0xf75762, 0xff8c86, 0xffede0],
        pixels: [
            "............", "..333..333..", ".3443323322.", "334332222221",
            "332222222211", "222222222110", ".2222222110.", "..22222110..",
            "...222110...", "....2110....", ".....10.....", "............",
        ],
    },
    Shortcut {
        label: tr("Mudar versão", "Change version"),
        prompt: PORT_CHIP,
        colors: [0x087469, 0x11b08d, 0x36cd9e, 0x60efb5, 0xb0f9d8],
        pixels: [
            ".......4....", ".......34...", "..43333334..", ".3322222222.",
            ".22....21...", ".1.....1..0.", ".2..3.....1.", "...33....11.",
            ".4333333221.", "..32222211..", "...21.......", "....1.......",
        ],
    },
    Shortcut {
        label: tr("Enviar mundo", "Share world"),
        prompt: SHARE_CHIP,
        colors: [0x3259a4, 0x488de7, 0x5fc6f1, 0x9ddeff, 0xe9f6ff],
        pixels: [
            "..........34", "........3432", ".....3344322", "...334443221",
            ".33444332221", "344433203221", "..332203321.", "....2103321.",
            "....10.3321.", "....1...32..", "....0....2..", "............",
        ],
    },
    Shortcut {
        label: tr("Criar missões", "Create quests"),
        prompt: tr("Crie missões para o meu modpack", "Create quests for my modpack"),
        colors: [0x9c542e, 0xd68146, 0xffbd6d, 0xffdc96, 0xfff3c8],
        pixels: [
            "..222222222.", ".24444444442", ".23333333312", "..344444430.",
            "..33111113..", "..34444443..", "..33111443..", "..34444443..",
            ".222222223..", "2333333323..", "1222222212..", ".00000000...",
        ],
    },
] }

fn shortcut(ui: &mut Ui, p: &Palette, action: &Shortcut, size: Vec2) -> bool {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    let hot = resp.hovered() || resp.has_focus();
    let stroke = if hot { p.border_focus } else { p.border };
    painter.rect(r, 10, if hot { p.subtle } else { p.soft }, Stroke::new(1.0_f32, stroke), StrokeKind::Inside);

    // Snap to physical pixels so the sprites stay sharp on scaled displays too.
    let scale = ui.ctx().pixels_per_point();
    let unit = (2.0 * scale).round() / scale;
    let start = pos2(r.left() + 12.0, r.center().y - 6.0 * unit);
    let start = (start * scale).round() / scale;
    let mut mesh = egui::Mesh::default();
    for (row, line) in action.pixels.iter().enumerate() {
        for (col, px) in line.bytes().enumerate() {
            if let b'0'..=b'4' = px {
                let corner = start + Vec2::new(col as f32, row as f32) * unit;
                mesh.add_colored_rect(Rect::from_min_size(corner, Vec2::splat(unit)), hex(action.colors[(px - b'0') as usize]));
            }
        }
    }
    painter.add(mesh);
    let font = if size.x < 160.0 { 13.0 } else { 14.0 };
    painter.text(pos2(start.x + unit * 12.0 + 10.0, r.center().y), Align2::LEFT_CENTER,
        action.label, medium_font(ui.ctx(), font), if hot { p.text } else { p.secondary });
    resp.on_hover_text(action.prompt).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn section(ui: &mut Ui, title: &str, p: &Palette) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
    ui.painter().text(r.left_center(), Align2::LEFT_CENTER, title, medium_font(ui.ctx(), 18.0), p.text);
    ui.add_space(8.0);
}

fn popular_card(ui: &mut Ui, p: &Palette, m: &PopularMod, tex: Option<&egui::TextureHandle>, width: f32) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(width, 72.0), Sense::click());
    let hot = resp.hovered() || resp.has_focus();
    let painter = ui.painter();
    painter.rect(r, 12, if hot { p.subtle } else { p.soft },
        Stroke::new(1.0_f32, if hot { p.border_focus } else { p.border }), StrokeKind::Inside);
    let icon = Rect::from_min_size(r.min + Vec2::new(14.0, 15.0), Vec2::splat(42.0));
    if let Some(tex) = tex {
        egui::Image::new(egui::load::SizedTexture::new(tex.id(), icon.size())).corner_radius(8).paint_at(ui, icon);
    } else {
        let color = fallback_mod_color(&m.title);
        painter.rect_filled(icon, 8, color.gamma_multiply(0.2));
        painter.text(icon.center(), Align2::CENTER_CENTER, shell::initials(&m.title), medium_font(ui.ctx(), 17.0), color);
    }

    let x = icon.right() + 12.0;
    let max_w = r.right() - x - 48.0;
    let title = clipped(ui, &m.title, 15.0, p.text, max_w, 1, false);
    shell::bold(painter, pos2(x, r.top() + 15.0), title, p.text);
    let mut details = Vec::new();
    if m.downloads > 0 {
        details.push(format_downloads(m.downloads));
    }
    details.extend(m.loaders.iter().cloned());
    let meta = clipped(ui, &details.join("  ·  "), 12.5, p.muted, max_w, 1, false);
    painter.galley(pos2(x, r.top() + 39.0), meta, p.muted);

    let c = pos2(r.right() - 27.0, r.center().y);
    painter.rect_filled(Rect::from_center_size(c, Vec2::splat(29.0)), 8, if hot { p.accent } else { p.accent_bg });
    shell::draw_icon(painter, c, shell::Icon::Plus, if hot { p.on_accent } else { p.accent });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(crate::i18n::fmt!("Pedir para instalar {}\n{}\n{}", "Ask to install {}\n{}\n{}", m.title, m.description, details.join(" · ")))
        .clicked()
}

impl App {
    pub(super) fn home(&mut self, ui: &mut Ui, width: f32, viewport_h: f32) -> Option<String> {
        let p = self.pal();
        let compact = viewport_h < 700.0;
        let section_gap = if compact { 16.0 } else { 24.0 };
        let gap = if compact { 9.0 } else { 12.0 };
        let top_gap = if compact { 12.0 } else { 18.0 };
        let mut picked = None;
        let spacing = ui.spacing().item_spacing;
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(top_gap);
        self.hero(ui, width, compact);
        ui.add_space(top_gap);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = spacing;
            self.continue_pack(ui, &p);
            self.composer(ui, &p, compact);
        });
        ui.add_space(section_gap);
        section(ui, tr("Ações rápidas", "Quick actions"), &p);
        let columns = if width >= 580.0 { 4 } else { 2 };
        let size = Vec2::new((width + gap) / columns as f32 - gap, if compact { 44.0 } else { 52.0 });
        for (i, row) in actions().chunks(columns).enumerate() {
            if i > 0 { ui.add_space(gap); }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for action in row {
                    if shortcut(ui, &p, action, size) {
                        picked = Some(action.prompt.to_string());
                    }
                }
            });
        }

        ui.add_space(section_gap);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(tr("Populares no Modrinth", "Popular on Modrinth")).font(medium_font(ui.ctx(), 18.0)).color(p.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.link(egui::RichText::new(tr("Ver todos →", "View all →")).color(p.accent)).clicked() {
                    self.catalog = super::catalog::Catalog::default();
                    self.view = super::View::Catalog;
                }
            });
        });
        ui.add_space(8.0);
        let columns = if width >= 1040.0 { 4 } else { 2 };
        let cw = (width + gap) / columns as f32 - gap;
        for (i, row) in self.popular.chunks(columns).enumerate() {
            if i > 0 { ui.add_space(gap); }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (j, m) in row.iter().enumerate() {
                    let tex = self.popular_tex.get(i * columns + j).and_then(Option::as_ref);
                    if popular_card(ui, &p, m, tex, cw) {
                        picked = Some(crate::i18n::fmt!("Instale o {}", "Install {}", m.title));
                    }
                }
            });
        }
        ui.add_space(section_gap);
        if let Some(prompt) = self.home_new_mods_section(ui, width, compact, &p) {
            picked = Some(prompt);
        }
        ui.add_space(16.0);
        ui.spacing_mut().item_spacing = spacing;
        picked
    }
}
