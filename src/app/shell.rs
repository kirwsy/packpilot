//! The window's frame, laid out like a dashboard: a sidebar on the left (the mark, the pages,
//! recent conversations, the person's Minecraft instances, Settings and the AI in use), a
//! hero with quick numbers on the home screen, and a "Monitor" column (processor and memory)
//! on wide windows.

use super::{brand_width, clipped, draw_brand, draw_cli_icon, format_size, hex, App, Chat, Palette, View};
use crate::minecraft::{self, Profile};
use crate::storage;
use egui::{pos2, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SIDEBAR_W: f32 = 236.0;
const SIDEBAR_COMPACT_W: f32 = 66.0;
const RAIL_W: f32 = 312.0;
/// Below this window width the sidebar shows icons only.
const NARROW: f32 = 900.0;
/// From this window width the home screen gets the Monitor column.
pub(super) const RAIL_FROM: f32 = 1340.0;


#[derive(Clone, Copy, PartialEq)]
pub(super) enum Icon {
    Home,
    Search,
    Grid,
    Calendar,
    Port,
    Server,
    Quests,
    Settings,
    Plus,
    Clock,
    Panel,
    Chat,
    Cube,
    Image,
    Expand,
    Close,
    Trash,
}

#[derive(Clone, Default)]
pub(super) struct HomeStats {
    pub instances: usize,
    /// Mods in every instance folder, each folder counted once.
    pub mods_total: usize,
    /// Mods in each detected instance, in the order of `Detection::profiles`.
    pub mods_per: Vec<usize>,
}

pub(super) struct Shell {
    pub collapsed: bool,
    pub pack: super::pack_chat::PackChatState,
    stats: Option<(Instant, usize, HomeStats)>,
    landscape: Option<egui::TextureHandle>,
    total_ram_gb: u64,
    mon_last: Option<Instant>,
    cpu_prev: Option<(u64, u64)>,
    cpu: Option<f32>,
    ram: Option<(u64, u64)>,
}

enum NavAct {
    Home,
    View(View),
    Downloads,
    Chat(usize),
    History,
    Instance(usize),
    Toggle,
}

impl Shell {
    pub fn new() -> Self {
        Shell {
            collapsed: false,
            pack: super::pack_chat::PackChatState::default(),
            stats: None,
            landscape: None,
            total_ram_gb: crate::hosting::total_ram_gb(),
            mon_last: None,
            cpu_prev: None,
            cpu: None,
            ram: None,
        }
    }

    /// Read the processor and memory use, at most every 2 seconds.
    fn sample(&mut self) {
        if self.mon_last.map(|t| t.elapsed() < Duration::from_millis(1900)).unwrap_or(false) {
            return;
        }
        self.mon_last = Some(Instant::now());
        if let Some((idle, total)) = cpu_times() {
            let pct = match self.cpu_prev {
                Some((pi, pt)) if total > pt => {
                    let dt = (total - pt) as f64;
                    let di = idle.saturating_sub(pi) as f64;
                    (1.0 - di / dt).clamp(0.0, 1.0) as f32
                }
                _ if total > 0 => (1.0 - idle as f64 / total as f64).clamp(0.0, 1.0) as f32,
                _ => 0.0,
            };
            self.cpu_prev = Some((idle, total));
            self.cpu = Some(pct);
        }
        if let Some((used, total)) = mem_bytes() {
            self.ram = Some((used, total));
        }
    }
}

/// (idle, total) processor time since the computer started, in any unit.
#[cfg(windows)]
fn cpu_times() -> Option<(u64, u64)> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetSystemTimes;
    let mut idle: FILETIME = unsafe { std::mem::zeroed() };
    let mut kernel: FILETIME = unsafe { std::mem::zeroed() };
    let mut user: FILETIME = unsafe { std::mem::zeroed() };
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let f = |t: &FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
    // Kernel time already includes the idle time.
    Some((f(&idle), f(&kernel) + f(&user)))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn cpu_times() -> Option<(u64, u64)> {
    let text = std::fs::read_to_string("/proc/stat").ok()?;
    let line = text.lines().find(|l| l.starts_with("cpu "))?;
    let v: Vec<u64> = line.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
    if v.len() < 4 {
        return None;
    }
    let idle = v[3] + v.get(4).copied().unwrap_or(0);
    Some((idle, v.iter().sum()))
}

#[cfg(target_os = "macos")]
fn cpu_times() -> Option<(u64, u64)> {
    None
}

/// (used, total) memory of this computer in bytes.
#[cfg(windows)]
fn mem_bytes() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 || m.ullTotalPhys == 0 {
        return None;
    }
    Some((m.ullTotalPhys.saturating_sub(m.ullAvailPhys), m.ullTotalPhys))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn mem_bytes() -> Option<(u64, u64)> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let read = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key))
            .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
            .map(|kb| kb * 1024)
    };
    let total = read("MemTotal:")?;
    let avail = read("MemAvailable:")?;
    Some((total.saturating_sub(avail), total))
}

#[cfg(target_os = "macos")]
fn mem_bytes() -> Option<(u64, u64)> {
    None
}

fn count_jars(dir: &str) -> usize {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().to_ascii_lowercase().ends_with(".jar"))
                .count()
        })
        .unwrap_or(0)
}

pub(super) fn loader_name(id: &str) -> String {
    match id {
        "fabric" => "Fabric".into(),
        "forge" => "Forge".into(),
        "neoforge" => "NeoForge".into(),
        "quilt" => "Quilt".into(),
        "" | "vanilla" => "Vanilla".into(),
        other => {
            let mut c = other.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

pub(super) fn loader_color(id: &str) -> Color32 {
    match id {
        "fabric" => hex(0xd2b48c),
        "forge" => hex(0x7d8fe0),
        "neoforge" => hex(0xe8924a),
        "quilt" => hex(0xb38be6),
        _ => hex(0x5bc452),
    }
}

pub(super) fn instance_name(pr: &Profile) -> String {
    match &pr.display_name {
        Some(d) if !d.trim().is_empty() && !d.starts_with("fabric-loader-") => d.trim().to_string(),
        _ => format!("{} {}", loader_name(&pr.loader), pr.mc_version.clone().unwrap_or_default()).trim().to_string(),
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

pub(super) fn fmt_int(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(ch);
    }
    out
}

fn fmt_gb(bytes: u64) -> String {
    let gb = bytes as f64 / 1_073_741_824.0;
    if gb >= 100.0 {
        format!("{gb:.0} GB")
    } else {
        format!("{gb:.1} GB").replace('.', ",")
    }
}

/// Draws `galley` again in IBM Plex Sans Medium, the interface's one heavier weight.
/// Callers lay text out in the regular family; it is set again here with the same job.
/// Bare contexts without the app's fonts (tests) fall back to a doubled regular draw.
pub(super) fn bold(painter: &egui::Painter, pos: Pos2, galley: Arc<egui::Galley>, color: Color32) {
    if super::has_medium(painter.ctx()) {
        let medium = egui::FontFamily::Name(super::MEDIUM.into());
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

/// Small line icons drawn with the painter (no icon font needed), about 16 px wide.
pub(super) fn draw_icon(painter: &egui::Painter, c: Pos2, icon: Icon, col: Color32) {
    let s = Stroke::new(1.6_f32, col);
    let v = |x: f32, y: f32| c + Vec2::new(x, y);
    match icon {
        Icon::Home => {
            painter.add(egui::Shape::line(vec![v(-7.5, -0.5), v(0.0, -7.0), v(7.5, -0.5)], s));
            painter.add(egui::Shape::line(vec![v(-5.5, -2.5), v(-5.5, 6.5), v(5.5, 6.5), v(5.5, -2.5)], s));
            painter.rect_filled(Rect::from_min_max(v(-1.6, 2.0), v(1.6, 6.5)), CornerRadius::same(1), col);
        }
        Icon::Search => {
            painter.circle_stroke(v(-1.5, -1.5), 5.9, s);
            painter.line_segment([v(2.8, 2.8), v(7.6, 7.6)], s);
        }
        Icon::Grid => {
            for (dx, dy) in [(-3.8, -3.8), (3.8, -3.8), (-3.8, 3.8), (3.8, 3.8)] {
                painter.rect_stroke(Rect::from_center_size(v(dx, dy), Vec2::splat(5.6)), CornerRadius::same(2), s, StrokeKind::Middle);
            }
        }
        Icon::Calendar => {
            painter.rect_stroke(Rect::from_center_size(v(0.0, 1.0), Vec2::new(14.5, 12.5)), CornerRadius::same(2), s, StrokeKind::Middle);
            painter.line_segment([v(-7.2, -1.8), v(7.2, -1.8)], s);
            painter.line_segment([v(-3.8, -7.2), v(-3.8, -4.4)], s);
            painter.line_segment([v(3.8, -7.2), v(3.8, -4.4)], s);
            for (dx, dy) in [(-3.5, 1.4), (0.0, 1.4), (3.5, 1.4), (-3.5, 4.4), (0.0, 4.4)] {
                painter.circle_filled(v(dx, dy), 1.1, col);
            }
        }
        Icon::Port => {
            painter.line_segment([v(-7.0, -3.5), v(6.5, -3.5)], s);
            painter.add(egui::Shape::line(vec![v(3.0, -7.0), v(6.5, -3.5), v(3.0, 0.0)], s));
            painter.line_segment([v(7.0, 3.5), v(-6.5, 3.5)], s);
            painter.add(egui::Shape::line(vec![v(-3.0, 0.0), v(-6.5, 3.5), v(-3.0, 7.0)], s));
        }
        Icon::Server => {
            for dy in [-3.8, 3.8] {
                painter.rect_stroke(Rect::from_center_size(v(0.0, dy), Vec2::new(15.0, 6.2)), CornerRadius::same(2), s, StrokeKind::Middle);
                painter.circle_filled(v(-4.2, dy), 1.2, col);
            }
        }
        Icon::Quests => {
            painter.line_segment([v(-5.5, -7.5), v(-5.5, 7.5)], s);
            painter.add(egui::Shape::closed_line(vec![v(-5.5, -7.0), v(6.5, -4.0), v(-5.5, -0.5)], s));
        }
        Icon::Settings => {
            painter.circle_stroke(c, 2.4, s);
            painter.circle_stroke(c, 5.4, s);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let d = Vec2::new(a.cos(), a.sin());
                painter.line_segment([c + d * 5.6, c + d * 7.6], Stroke::new(2.2_f32, col));
            }
        }
        Icon::Plus => {
            painter.line_segment([v(-5.0, 0.0), v(5.0, 0.0)], s);
            painter.line_segment([v(0.0, -5.0), v(0.0, 5.0)], s);
        }
        Icon::Clock => {
            painter.circle_stroke(c, 6.5, s);
            painter.line_segment([c, v(0.0, -4.0)], s);
            painter.line_segment([c, v(3.0, 0.0)], s);
        }
        Icon::Panel => {
            painter.rect_stroke(Rect::from_center_size(c, Vec2::new(16.0, 13.0)), CornerRadius::same(3), s, StrokeKind::Middle);
            painter.line_segment([v(-2.5, -6.5), v(-2.5, 6.5)], s);
        }
        Icon::Chat => {
            painter.rect_stroke(Rect::from_center_size(v(0.0, -1.0), Vec2::new(15.0, 11.0)), CornerRadius::same(4), s, StrokeKind::Middle);
            painter.add(egui::Shape::line(vec![v(-3.5, 4.5), v(-5.0, 7.5), v(0.0, 4.5)], s));
        }
        Icon::Cube => {
            let top = vec![v(0.0, -7.5), v(6.5, -4.0), v(0.0, -0.5), v(-6.5, -4.0)];
            painter.add(egui::Shape::closed_line(top, s));
            painter.add(egui::Shape::line(vec![v(-6.5, -4.0), v(-6.5, 3.5), v(0.0, 7.5), v(6.5, 3.5), v(6.5, -4.0)], s));
            painter.line_segment([v(0.0, -0.5), v(0.0, 7.5)], s);
        }
        Icon::Image => {
            painter.rect_stroke(Rect::from_center_size(c, Vec2::new(16.0, 13.0)), CornerRadius::same(3), s, StrokeKind::Middle);
            painter.circle_filled(v(3.2, -2.5), 1.6, col);
            painter.add(egui::Shape::line(vec![v(-7.0, 5.0), v(-2.0, -0.5), v(2.5, 4.0), v(4.5, 2.0), v(7.0, 4.5)], s));
        }
        Icon::Expand => {
            painter.add(egui::Shape::line(vec![v(-1.0, -6.0), v(-6.0, -6.0), v(-6.0, 6.0), v(6.0, 6.0), v(6.0, 1.0)], s));
            painter.line_segment([v(-0.5, 0.5), v(6.0, -6.0)], s);
            painter.add(egui::Shape::line(vec![v(1.5, -6.0), v(6.0, -6.0), v(6.0, -1.5)], s));
        }
        Icon::Trash => {
            painter.line_segment([v(-7.0, -4.5), v(7.0, -4.5)], s);
            painter.line_segment([v(-2.0, -7.0), v(2.0, -7.0)], s);
            painter.add(egui::Shape::line(vec![v(-5.0, -4.5), v(-4.0, 6.5), v(4.0, 6.5), v(5.0, -4.5)], s));
            for x in [-1.5, 1.5] {
                painter.line_segment([v(x, -1.5), v(x, 3.5)], s);
            }
        }
        Icon::Close => {
            painter.line_segment([v(-4.5, -4.5), v(4.5, 4.5)], s);
            painter.line_segment([v(4.5, -4.5), v(-4.5, 4.5)], s);
        }
    }
}

/// A small hover button with an icon inside `rect`.
pub(super) fn icon_button(ui: &mut egui::Ui, rect: Rect, id: egui::Id, icon: Icon, p: &Palette, tip: &str) -> bool {
    let resp = ui.interact(rect, id, Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(7), p.subtle);
    }
    draw_icon(ui.painter(), rect.center(), icon, if resp.hovered() { p.text } else { p.muted });
    resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// One page in the sidebar: icon, name and an optional count, with a green mark when selected.
fn nav_row(ui: &mut egui::Ui, p: &Palette, icon: Icon, label: &str, badge: Option<String>, selected: bool, compact: bool) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 36.0), Sense::click());
    let painter = ui.painter();
    let hot = resp.hovered() || resp.has_focus();
    if selected || hot {
        painter.rect_filled(rect, 9, if selected { p.accent_bg } else { p.subtle });
    }
    let col = if selected { p.accent } else if hot { p.text } else { p.muted };
    if compact {
        draw_icon(painter, rect.center(), icon, col);
    } else {
        draw_icon(painter, pos2(rect.min.x + 20.0, rect.center().y), icon, col);
        let text_col = if selected { p.accent } else if hot { p.text } else { p.secondary };
        let g = clipped(ui, label, 14.5, text_col, w - if badge.is_some() {76.0} else {46.0}, 1, false);
        let pos = pos2(rect.min.x + 40.0, rect.center().y - g.size().y / 2.0);
        if selected {
            bold(ui.painter(), pos, g, text_col);
        } else {
            ui.painter().galley(pos, g, text_col);
        }
        if let Some(b) = badge {
            let g = clipped(ui, &b, 11.0, p.secondary, 60.0, 1, false);
            let bw = (g.size().x + 12.0).max(20.0);
            let br = Rect::from_center_size(pos2(rect.max.x - 10.0 - bw / 2.0, rect.center().y), Vec2::new(bw, 18.0));
            ui.painter().rect_filled(br, CornerRadius::same(9), p.border);
            ui.painter().galley(br.center() - g.size() / 2.0, g, p.secondary);
        }
    }
    let resp = if compact { resp.on_hover_text(label) } else { resp };
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// A small section title in the sidebar ("Conversas", "Minhas instâncias"); returns the row.
fn section_label(ui: &mut egui::Ui, p: &Palette, label: &str, count: Option<usize>) -> Rect {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::hover());
    let text = egui::RichText::new(label.to_uppercase())
        .font(super::medium_font(ui.ctx(), 11.0)).extra_letter_spacing(1.15).color(p.muted);
    let g = egui::WidgetText::from(text).into_galley(ui, Some(egui::TextWrapMode::Truncate), w - 78.0, egui::TextStyle::Body);
    let gw = g.size().x;
    ui.painter().galley(pos2(rect.min.x + 8.0, rect.center().y - g.size().y / 2.0), g, p.muted);
    if let Some(n) = count {
        let g = clipped(ui, &fmt_int(n), 11.0, p.secondary, 32.0, 1, false);
        let tag = Rect::from_center_size(pos2(rect.min.x + 24.0 + gw, rect.center().y), Vec2::new(g.size().x + 11.0, 17.0));
        ui.painter().rect_filled(tag, 6, p.subtle);
        ui.painter().galley(tag.center() - g.size() * 0.5, g, p.secondary);
    }
    rect
}

impl App {
    pub(super) fn pack_icon_key(pr: &Profile) -> String {
        if let Some(gd) = pr.game_dir.as_deref().filter(|s| !s.trim().is_empty()) {
            gd.replace('\\', "/").trim_end_matches('/').to_ascii_lowercase()
        } else {
            format!(
                "shared:{}:{}",
                pr.loader.to_ascii_lowercase(),
                pr.launcher_entry_key.as_deref().unwrap_or(&pr.profile_name).to_ascii_lowercase()
            )
        }
    }

    pub(super) fn ensure_pack_icons(&mut self, ctx: &egui::Context) {
        let Some(det) = self.detection.as_ref() else { return };
        let prism_dir = (!self.settings.prism_dir.trim().is_empty())
            .then(|| std::path::PathBuf::from(self.settings.prism_dir.trim()));
        let mut reqs = Vec::new();
        for pr in &det.profiles {
            let key = Self::pack_icon_key(pr);
            if self.pack_icons_requested.insert(key.clone()) {
                reqs.push(crate::mod_icons::PackIconRequest {
                    key,
                    display_name: instance_name(pr),
                    game_dir: pr.game_dir.as_deref().filter(|s| !s.trim().is_empty()).map(std::path::PathBuf::from),
                    prism_dir: prism_dir.clone(),
                });
            }
        }
        if !reqs.is_empty() {
            let rx = crate::mod_icons::spawn_pack_icons_loader(reqs, ctx.clone());
            self.pack_icons_rx.push(rx);
        }
    }

    pub(super) fn ensure_detection(&mut self) {
        if self.detection.is_none() {
            self.detection = Some(minecraft::detect_profiles(&minecraft::resolve_env(&self.prefs())));
            self.installed = None;
        }
    }

    /// Instances, mods and the like for the sidebar and the home hero (re-read every 20 s).
    pub(super) fn home_stats(&mut self) -> HomeStats {
        self.ensure_detection();
        let det = self.detection.as_ref().expect("detection");
        let n = det.profiles.len();
        let fresh = self
            .shell
            .stats
            .as_ref()
            .map(|(t, count, _)| *count == n && t.elapsed() < Duration::from_secs(20))
            .unwrap_or(false);
        if !fresh {
            let mut seen = std::collections::HashSet::new();
            let mut mods_total = 0;
            let mut mods_per = Vec::with_capacity(n);
            for pr in &det.profiles {
                let c = count_jars(&pr.mods_dir);
                mods_per.push(c);
                if seen.insert(pr.mods_dir.to_ascii_lowercase()) {
                    mods_total += c;
                }
            }
            self.shell.stats = Some((Instant::now(), n, HomeStats { instances: n, mods_total, mods_per }));
        }
        self.shell.stats.as_ref().map(|s| s.2.clone()).unwrap_or_default()
    }

    /// The home screen: the empty conversation (reused when there is one).
    pub(super) fn go_home(&mut self) {
        let on_home = self.chats[self.current].items.is_empty() && self.chats[self.current].pack_dir.is_none();
        if !on_home {
            if let Some(i) = self.chats.iter().position(|c| c.items.is_empty() && c.pack_dir.is_none()) {
                self.current = i;
            } else {
                self.chats.insert(0, Chat::new());
                self.current = 0;
            }
        }
        self.view = View::Chat;
    }

    fn open_view(&mut self, v: View) {
        if v != self.view && matches!(v, View::Installed | View::Port | View::Quests | View::Server) {
            self.installed = None;
            self.detection = None;
            if v == View::Installed {
                self.installed_scroll_top = true;
            }
            if v == View::Quests {
                self.quests.scanned.clear();
            }
        }
        self.view = v;
    }

    fn apply_nav(&mut self, a: NavAct) {
        match a {
            NavAct::Home => self.go_home(),
            NavAct::View(View::Desk) => self.desk_target(super::desk::Tab::Diagnose),
            NavAct::View(v) => self.open_view(v),
            NavAct::Downloads => self.desk_target(super::desk::Tab::Downloads),
            NavAct::Chat(i) => {
                if i < self.chats.len() {
                    self.current = i;
                    self.view = View::Chat;
                    self.scroll_to_bottom = true;
                }
            }
            NavAct::History => self.show_history = !self.show_history,
            NavAct::Instance(i) => {
                if self.profile_idx != i {
                    self.profile_idx = i;
                    self.invalidate_pack_checks();
                    self.installed_notice = None;
                    self.ram_cached = None;
                    self.ram_selected_gb = 0;
                    self.shell.pack.fresh = false;
                    self.ex.profile_changed();
                }
                self.installed = None;
                self.installed_scroll_top = true;
                self.view = View::Installed;
            }
            NavAct::Toggle => self.shell.collapsed = !self.shell.collapsed,
        }
    }

    /// "Claude · Haiku 5.5", "Gemini · Verificando…", "Conectar Gemini", or "Conectar minha IA".
    pub(super) fn ai_label(&self) -> String {
        let short_cli = |id: &str| match id {
            "cli_gemini" => "Gemini",
            "cli_claude" => "Claude",
            "cli_chatgpt" => "ChatGPT",
            "cli_opencode" => "OpenCode",
            _ => storage::preset(id).label,
        };
        if !self.ai_ready_live() {
            if self.ai_probing_current() {
                return format!("{} · Verificando…", short_cli(&self.settings.provider));
            }
            if self.ai_needs_login() {
                return format!("Conectar {}", short_cli(&self.settings.provider));
            }
            return "Conectar minha IA".to_string();
        }
        let c = self.settings.current();
        if self.settings.format() == storage::ApiFormat::Cli {
            let short = short_cli(&self.settings.provider);
            let model = self.cli_model_display_label(&self.settings.provider, &c.model);
            let effort = c.effort.trim();
            if effort.is_empty() {
                format!("{short} · {model}")
            } else {
                format!("{short} · {model} · {}", crate::cli::effort_label(&self.settings.provider, effort))
            }
        } else {
            let model = c.model.trim();
            if model.is_empty() {
                storage::preset(&self.settings.provider).label.to_string()
            } else {
                format!("{} · {model}", storage::preset(&self.settings.provider).label)
            }
        }
    }

    // ---------- sidebar ----------

    pub(super) fn sidebar(&mut self, ctx: &egui::Context, p: &Palette) {
        let narrow = ctx.screen_rect().width() < NARROW;
        let compact = self.shell.collapsed || narrow;
        let width = if compact { SIDEBAR_COMPACT_W } else { SIDEBAR_W };
        let stats = self.home_stats();
        let mut act: Option<NavAct> = None;
        let resp = egui::SidePanel::left("nav")
            .exact_width(width)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(p.bar).inner_margin(egui::Margin { left: 12, right: 12, top: 12, bottom: 10 }))
            .show(ctx, |ui| {
                egui::TopBottomPanel::top("nav_top").show_separator_line(false).frame(egui::Frame::new()).show_inside(ui, |ui| {
                    self.nav_top(ui, p, compact, narrow, &mut act);
                });
                egui::TopBottomPanel::bottom("nav_bottom").show_separator_line(false).frame(egui::Frame::new()).show_inside(ui, |ui| {
                    self.nav_bottom(ui, p, compact, &mut act);
                });
                egui::CentralPanel::default().frame(egui::Frame::new()).show_inside(ui, |ui| {
                    egui::ScrollArea::vertical().id_salt("nav_scroll").auto_shrink([false, false]).show(ui, |ui| {
                        self.nav_lists(ui, p, compact, &stats, &mut act);
                    });
                });
            });
        let r = resp.response.rect;
        ctx.layer_painter(egui::LayerId::background())
            .line_segment([pos2(r.max.x - 0.5, r.min.y), pos2(r.max.x - 0.5, r.max.y)], Stroke::new(1.0_f32, p.border_soft));
        if let Some(a) = act {
            self.apply_nav(a);
        }
    }

    fn nav_top(&mut self, ui: &mut egui::Ui, p: &Palette, compact: bool, narrow: bool, act: &mut Option<NavAct>) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let w = ui.available_width();
        let (row, _) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::hover());
        if compact {
            let mark = Rect::from_center_size(row.center(), Vec2::splat(30.0));
            match self.brand_tex.as_ref() {
                Some(t) => {
                    ui.painter().image(t.id(), mark, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
                None => {
                    ui.painter().rect_filled(mark, CornerRadius::same(6), p.accent);
                }
            }
            if !narrow {
                let (b, _) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::hover());
                if icon_button(ui, Rect::from_center_size(b.center(), Vec2::splat(28.0)), egui::Id::new("nav_toggle"), Icon::Panel, p, "Abrir o menu") {
                    *act = Some(NavAct::Toggle);
                }
            }
        } else {
            let bw = brand_width(ui);
            draw_brand(ui, pos2(row.min.x + 6.0 + bw / 2.0, row.center().y), p, self.brand_tex.as_ref());
            let b = Rect::from_center_size(pos2(row.max.x - 14.0, row.center().y), Vec2::splat(28.0));
            if icon_button(ui, b, egui::Id::new("nav_toggle"), Icon::Panel, p, "Recolher o menu") {
                *act = Some(NavAct::Toggle);
            }
        }
        ui.add_space(8.0);
        let home_sel = self.view == View::Chat && self.chats[self.current].items.is_empty();
        if nav_row(ui, p, Icon::Home, "Início", None, home_sel, compact) {
            *act = Some(NavAct::Home);
        }
        let pages = [
            (Icon::Search, "Buscar", View::Catalog),
            (Icon::Grid, "Meus modpacks", View::Installed),
            (Icon::Calendar, "Calendário", View::Calendar),
            (Icon::Cube, "Diagnóstico", View::Desk),
            (Icon::Port, "Migrar e compartilhar", View::Port),
            (Icon::Server, "Servidores", View::Server),
            (Icon::Quests, "Missões", View::Quests),
        ];
        for (icon, label, v) in pages {
            if nav_row(ui, p, icon, label, None, self.view == v, compact) {
                *act = Some(NavAct::View(v));
            }
        }
        let (rule, _) = ui.allocate_exact_size(Vec2::new(w, 14.0), Sense::hover());
        ui.painter().line_segment([rule.left_center(), rule.right_center()], Stroke::new(1.0_f32, p.border_soft));
    }

    fn nav_lists(&mut self, ui: &mut egui::Ui, p: &Palette, compact: bool, stats: &HomeStats, act: &mut Option<NavAct>) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let w = ui.available_width();
        // Conversations
        let mut recent: Vec<(usize, String)> = self
            .chats
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.items.is_empty())
            .map(|(i, c)| (i, c.title.clone()))
            .collect();
        recent.sort_by_key(|(i,_)|!self.settings.pinned_chats.contains(&self.chats[*i].id));
        let running_id = self.running.as_ref().map(|r| r.chat_id.clone());
        if compact {
            ui.add_space(4.0);
            let (b, _) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::hover());
            if icon_button(ui, Rect::from_center_size(b.center(), Vec2::splat(32.0)), egui::Id::new("nav_new_chat"), Icon::Plus, p, "Nova conversa") {
                *act = Some(NavAct::Home);
            }
            let (b, _) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::hover());
            if icon_button(ui, Rect::from_center_size(b.center(), Vec2::splat(32.0)), egui::Id::new("nav_history"), Icon::Clock, p, "Histórico de conversas") {
                *act = Some(NavAct::History);
            }
        } else {
            let head = section_label(ui, p, "Conversas", (!recent.is_empty()).then_some(recent.len()));
            let plus = Rect::from_center_size(pos2(head.max.x - 12.0, head.center().y), Vec2::splat(24.0));
            if icon_button(ui, plus, egui::Id::new("nav_new_chat"), Icon::Plus, p, "Nova conversa") {
                *act = Some(NavAct::Home);
            }
            let hist = Rect::from_center_size(pos2(head.max.x - 40.0, head.center().y), Vec2::splat(24.0));
            if icon_button(ui, hist, egui::Id::new("nav_history"), Icon::Clock, p, "Histórico de conversas") {
                *act = Some(NavAct::History);
            }
            if recent.is_empty() {
                ui.add_space(2.0);
                let g = clipped(ui, "Suas conversas com a IA aparecem aqui.", 12.0, p.muted, w - 16.0, 2, false);
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, g.size().y + 6.0), Sense::hover());
                ui.painter().galley(pos2(r.min.x + 8.0, r.min.y + 2.0), g, p.muted);
            }
            for (i, title) in recent.iter().take(5) {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
                let sel = self.view == View::Chat && self.current == *i;
                if sel {
                    ui.painter().rect_filled(rect, CornerRadius::same(8), p.subtle);
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::same(8), p.soft);
                }
                let busy = running_id.as_deref() == Some(self.chats[*i].id.as_str());
                let dot = pos2(rect.min.x + 14.0, rect.center().y);
                if busy {
                    let t = ui.input(|inp| inp.time) as f32;
                    let a = 0.45 + 0.55 * (t * 4.0).sin().abs();
                    ui.painter().circle_filled(dot, 3.5, p.accent.gamma_multiply(a));
                    ui.ctx().request_repaint_after(Duration::from_millis(60));
                } else {
                    draw_icon(ui.painter(), dot, Icon::Chat, if sel { p.accent } else { p.muted });
                }
                let col = if sel { p.text } else { p.secondary };
                let g = clipped(ui, title, 13.0, col, w - 38.0, 1, false);
                ui.painter().galley(pos2(rect.min.x + 30.0, rect.center().y - g.size().y / 2.0), g, col);
                if resp.on_hover_text(title).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    *act = Some(NavAct::Chat(*i));
                }
            }
            if recent.len() > 5 {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
                let col = if resp.hovered() { p.text } else { p.muted };
                ui.painter().text(pos2(rect.min.x + 26.0, rect.center().y), Align2::LEFT_CENTER, format!("Ver todas ({})", recent.len()), FontId::proportional(12.0), col);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    *act = Some(NavAct::History);
                }
            }
        }

        // Instances
        ui.add_space(12.0);
        self.ensure_pack_icons(ui.ctx());
        let profiles: Vec<(String, String, String, String)> = self
            .detection
            .as_ref()
            .map(|d| {
                d.profiles
                    .iter()
                    .enumerate()
                    .map(|(i, pr)| {
                        let name = instance_name(pr);
                        let mods = stats.mods_per.get(i).copied().unwrap_or(0);
                        let mut sub = vec![];
                        if let Some(v) = &pr.mc_version {
                            sub.push(v.clone());
                        }
                        let dupe=d.profiles.iter().enumerate().any(|(index,other)|index!=i && instance_name(other).chars().take(16).eq(name.chars().take(16)));
                        if dupe {
                            let owner=if pr.profile_name.starts_with("modrinth-"){"Modrinth"}
                                else if pr.profile_name.starts_with("curseforge-"){"CurseForge"}
                                else if pr.mods_dir.to_lowercase().contains("prism"){"Prism"}else{"Launcher"};
                            sub.insert(0,owner.to_owned());
                        } else {sub.push(loader_name(&pr.loader));}
                        sub.push(if mods == 1 { "1 mod".into() } else { format!("{} mods", fmt_int(mods)) });
                        (name, sub.join(" · "), pr.loader.clone(), Self::pack_icon_key(pr))
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !compact {
            let head = section_label(ui, p, "Instâncias", (!profiles.is_empty()).then_some(profiles.len()));
            let more = Rect::from_center_size(pos2(head.max.x - 12.0, head.center().y), Vec2::splat(24.0));
            if icon_button(ui, more, egui::Id::new("nav_instances"), Icon::Grid, p, "Ver tudo em Meus modpacks") {
                *act = Some(NavAct::View(View::Installed));
            }
            if profiles.is_empty() {
                let g = clipped(ui, "Nenhuma instalação do Minecraft achada. Veja em Meus modpacks.", 12.0, p.muted, w - 16.0, 3, false);
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, g.size().y + 6.0), Sense::hover());
                ui.painter().galley(pos2(r.min.x + 8.0, r.min.y + 2.0), g, p.muted);
            }
        } else if !profiles.is_empty() {
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 8.0), Sense::hover());
            ui.painter().line_segment([pos2(r.min.x + 10.0, r.center().y), pos2(r.max.x - 10.0, r.center().y)], Stroke::new(1.0_f32, p.border_soft));
        }
        for (i, (name, sub, loader, ico_key)) in profiles.iter().enumerate() {
            let h = if compact { 40.0 } else { 42.0 };
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
            let sel = self.view == View::Installed && self.profile_idx == i;
            if sel {
                ui.painter().rect_filled(rect, CornerRadius::same(8), p.subtle);
            } else if resp.hovered() {
                ui.painter().rect_filled(rect, CornerRadius::same(8), p.soft);
            }
            let av_center = if compact { rect.center() } else { pos2(rect.min.x + 21.0, rect.center().y) };
            let icon_rect = Rect::from_center_size(av_center, Vec2::splat(30.0));
            let tex = self.pack_icons.get(ico_key).and_then(|o| o.as_ref());
            draw_pack_icon(ui, icon_rect, name, loader, tex, 7, p);
            if !compact {
                let g = clipped(ui, name, 13.5, p.text, w - 50.0, 1, false);
                ui.painter().galley(pos2(rect.min.x + 43.0, rect.min.y + 6.0), g, p.text);
                let g = clipped(ui, sub, 11.5, p.muted, w - 50.0, 1, false);
                ui.painter().galley(pos2(rect.min.x + 43.0, rect.min.y + 24.0), g, p.muted);
            }
            let loc=self.detection.as_ref().and_then(|d|d.profiles.get(i)).map(|pr|pr.mods_dir.as_str()).unwrap_or("");
            let resp = resp.on_hover_text(format!("{name}\n{sub}\n{loc}"));
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *act = Some(NavAct::Instance(i));
            }
        }
        ui.add_space(8.0);
    }

    fn nav_activity(&self, ui: &mut egui::Ui, p: &Palette, compact: bool, act: &mut Option<NavAct>) {
        let transfers = crate::http::transfers();
        let active_dl = transfers.iter().find(|t| t.state == "Baixando");
        let active_count = transfers.iter().filter(|t| t.state == "Baixando").count();
        let failed_latest = transfers.first().filter(|t| t.state == "Falhou");
        let busy_op: Option<(&str, NavAct)> = if self.import_pack_rx.is_some() {
            Some(("Importando modpack…", NavAct::View(View::Installed)))
        } else if self.update_apply_rx.is_some() {
            Some(("Atualizando mods…", NavAct::Downloads))
        } else if self.desk.is_busy() {
            Some(("Processando pack…", NavAct::View(View::Desk)))
        } else {
            None
        };

        if active_dl.is_none() && busy_op.is_none() && failed_latest.is_none() {
            return;
        }
        if active_dl.is_some() || busy_op.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(120));
        }

        let w = ui.available_width();
        if compact {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::click());
            let is_err = active_dl.is_none() && busy_op.is_none() && failed_latest.is_some();
            let fill = if resp.hovered() { p.subtle } else { p.soft };
            ui.painter().rect(rect, CornerRadius::same(8), fill, Stroke::new(1.0_f32, if is_err { p.danger.gamma_multiply(0.5) } else { p.border_soft }), StrokeKind::Inside);
            let col = if is_err { p.danger } else { p.accent };
            ui.painter().circle_filled(rect.center(), 4.5, col);
            let tip = if let Some(dl) = active_dl {
                format!("Baixando {} ({}/s)\nAbrir Downloads", dl.name, format_size(dl.rate))
            } else if let Some((lbl, _)) = busy_op {
                format!("{lbl}\nAbrir andamento")
            } else if let Some(f) = failed_latest {
                format!("Falha ao baixar {}\nAbrir Downloads", f.name)
            } else {
                String::new()
            };
            if resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *act = Some(if active_dl.is_some() || failed_latest.is_some() {
                    NavAct::Downloads
                } else {
                    busy_op.map(|(_, a)| a).unwrap_or(NavAct::Downloads)
                });
            }
            ui.add_space(4.0);
            return;
        }

        let (title, sub, progress, is_err, target_act) = if let Some(dl) = active_dl {
            let title = if active_count > 1 {
                format!("Baixando (+{}) · {}", active_count - 1, dl.name)
            } else {
                format!("Baixando · {}", dl.name)
            };
            let sub = if dl.total > 0 {
                let pct = ((dl.bytes as f64 / dl.total as f64).clamp(0.0, 1.0) * 100.0) as u32;
                format!("{pct}% · {}/s", format_size(dl.rate))
            } else {
                format!("{} · {}/s", format_size(dl.bytes), format_size(dl.rate))
            };
            let frac = (dl.total > 0).then(|| (dl.bytes as f32 / dl.total as f32).clamp(0.0, 1.0));
            (title, sub, frac, false, NavAct::Downloads)
        } else if let Some((lbl, nav)) = busy_op {
            (lbl.to_string(), "Em andamento".to_string(), None, false, nav)
        } else if let Some(f) = failed_latest {
            (format!("Falha · {}", f.name), "Abrir Downloads para ver".to_string(), None, true, NavAct::Downloads)
        } else {
            return;
        };

        let h = if progress.is_some() { 52.0 } else { 44.0 };
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
        let bg = if resp.hovered() { p.subtle } else { p.soft };
        let stroke_col = if is_err { p.danger.gamma_multiply(0.55) } else { p.border_soft };
        ui.painter().rect(rect, CornerRadius::same(9), bg, Stroke::new(1.0_f32, stroke_col), StrokeKind::Inside);
        let dot_col = if is_err { p.danger } else { p.accent };
        ui.painter().circle_filled(pos2(rect.min.x + 12.0, rect.min.y + 15.0), 3.5, dot_col);
        let g = clipped(ui, &title, 12.0, p.text, w - 28.0, 1, false);
        ui.painter().galley(pos2(rect.min.x + 21.0, rect.min.y + 7.0), g, p.text);
        let g = clipped(ui, &sub, 11.0, if is_err { p.danger } else { p.muted }, w - 28.0, 1, false);
        ui.painter().galley(pos2(rect.min.x + 21.0, rect.min.y + 23.0), g, p.muted);
        if let Some(frac) = progress {
            let track = Rect::from_min_max(pos2(rect.min.x + 10.0, rect.max.y - 9.0), pos2(rect.max.x - 10.0, rect.max.y - 5.0));
            ui.painter().rect_filled(track, CornerRadius::same(2), p.subtle);
            let fill = Rect::from_min_max(track.min, pos2(track.min.x + track.width() * frac, track.max.y));
            ui.painter().rect_filled(fill, CornerRadius::same(2), p.accent);
        }
        if resp
            .on_hover_text("Ver transferências e operações em andamento")
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            *act = Some(target_act);
        }
        ui.add_space(4.0);
    }

    fn nav_bottom(&mut self, ui: &mut egui::Ui, p: &Palette, compact: bool, act: &mut Option<NavAct>) {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.add_space(4.0);
        self.nav_activity(ui, p, compact, act);
        if nav_row(ui, p, Icon::Settings, "Configurações", None, self.view == View::Settings, compact) {
            *act = Some(NavAct::View(View::Settings));
        }
        let w = ui.available_width();
        let (line, _) = ui.allocate_exact_size(Vec2::new(w, 8.0), Sense::hover());
        ui.painter().line_segment(
            [pos2(line.min.x - 2.0, line.center().y), pos2(line.max.x + 2.0, line.center().y)],
            Stroke::new(1.0_f32, p.border_soft),
        );
        // The AI in use, like the account card at the bottom of a dashboard.
        let ready = self.ai_ready_live();
        let probing = self.ai_probing_current();
        let needs_login = self.ai_needs_login();
        let is_cli = self.settings.format() == storage::ApiFormat::Cli;
        let show_cli_icon = is_cli && (ready || probing || needs_login);
        let label = self.ai_label();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 44.0), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(8), p.soft);
        }
        let av = if compact { rect.center() } else { pos2(rect.min.x + 21.0, rect.center().y) };
        ui.painter().circle_filled(av, 16.0, p.subtle);
        ui.painter().circle_stroke(av, 16.0, Stroke::new(1.0_f32, p.border));
        if show_cli_icon {
            draw_cli_icon(ui.painter(), av, &self.settings.provider, p);
        } else {
            let letter: String = if ready { label.chars().take(1).collect() } else { "IA".into() };
            ui.painter().text(av, Align2::CENTER_CENTER, letter.to_uppercase(), FontId::proportional(12.5), p.secondary);
        }
        let status_col = if ready { p.accent } else if probing { p.muted } else { hex(0xd99a2b) };
        let sd = av + Vec2::new(11.0, 11.0);
        ui.painter().circle_filled(sd, 4.5, p.bar);
        ui.painter().circle_filled(sd, 3.2, status_col);
        if !compact {
            let g = clipped(ui, &label, 13.0, p.text, w - 52.0, 1, false);
            bold(ui.painter(), pos2(rect.min.x + 44.0, rect.min.y + 6.0), g, p.text);
            let sub = if ready {
                "IA em uso"
            } else if probing {
                "Verificando conta…"
            } else if needs_login {
                "Entrar na conta"
            } else {
                "Escolher provedor"
            };
            let g = clipped(ui, sub, 11.5, if ready { p.accent } else { p.muted }, w - 52.0, 1, false);
            ui.painter().galley(pos2(rect.min.x + 44.0, rect.min.y + 24.0), g, p.muted);
        }
        let tip = if ready {
            format!("{label}\nTrocar de IA ou de modelo nas Configurações")
        } else if probing {
            format!("{label}\nConferindo o login do provedor CLI…")
        } else if needs_login {
            format!("{label}\nAbra as Configurações para conectar sua conta")
        } else {
            "Escolher a sua IA nas Configurações".to_string()
        };
        if resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *act = Some(NavAct::View(View::Settings));
        }
    }

    // ---------- home hero ----------

    /// The landscape is embedded so the welcome screen also works offline. Fit its
    /// full height on the right, fading the left edge under the text.
    fn landscape(&mut self, ui: &egui::Ui, rect: Rect) {
        let bg = hex(0x14233e);
        let painter = ui.painter();
        painter.rect_filled(rect, 15, bg);
        let tex = self.shell.landscape.get_or_insert_with(|| {
            let img = image::load_from_memory(include_bytes!("../../assets/vale.png")).expect("embedded landscape");
            // Some renderers cap textures at 2048 px, below the artwork's native width.
            let limit = ui.ctx().input(|i| i.max_texture_side) as u32;
            let img = if img.width().max(img.height()) > limit {
                img.thumbnail(limit, limit)
            } else {
                img
            }.into_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            ui.ctx().load_texture("vale", egui::ColorImage::from_rgba_unmultiplied(size, &img), egui::TextureOptions::LINEAR)
        });
        let width = (rect.height() * tex.aspect_ratio()).min(rect.width() - 16.0);
        let art = Rect::from_min_max(pos2(rect.right() - width, rect.top()), rect.max);
        egui::Image::new(egui::load::SizedTexture::new(tex.id(), art.size()))
            .corner_radius(CornerRadius { nw: 0, sw: 0, ne: 15, se: 15 })
            .paint_at(ui, art);

        let mut fade = egui::Mesh::default();
        for (x, opacity) in [(0.0, 1.0), (0.32, 0.77), (0.49, 0.26), (0.62, 0.0)] {
            let x = art.left() + x * width;
            fade.colored_vertex(pos2(x, art.top()), bg.gamma_multiply(opacity));
            fade.colored_vertex(pos2(x, art.bottom()), bg.gamma_multiply(opacity));
        }
        for i in [0, 2, 4] {
            fade.add_triangle(i, i + 1, i + 2);
            fade.add_triangle(i + 1, i + 2, i + 3);
        }
        painter.add(fade);
        painter.rect_stroke(rect, 15, Stroke::new(1.0_f32, Color32::from_white_alpha(13)), StrokeKind::Inside);
    }

    pub(super) fn hero(&mut self, ui: &mut egui::Ui, w: f32, compact: bool) {
        let stats = self.home_stats();
        let h = (w * 0.22).clamp(136.0, if compact { 154.0 } else { 206.0 });
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
        self.landscape(ui, rect);
        let painter = ui.painter();
        let x = rect.left() + (w * 0.038).clamp(22.0, 36.0);
        let y = rect.center().y;
        let mint = hex(0x7ef4bf);
        let overline_y = y - h * 0.255;
        draw_icon(painter, pos2(x + 7.0, overline_y), Icon::Cube, mint);
        let label = match (self.settings.mc_version.as_str(), self.settings.loader.as_str()) {
            ("", "") => "MINECRAFT".to_owned(),
            ("", loader) => format!("MINECRAFT  /  {}", loader_name(loader).to_uppercase()),
            (v, "") => format!("MINECRAFT  {v}"),
            (v, loader) => format!("MINECRAFT  {v}  /  {}", loader_name(loader).to_uppercase()),
        };
        let label = egui::RichText::new(label).font(super::medium_font(ui.ctx(), 12.0)).extra_letter_spacing(1.5).color(mint);
        let label = egui::WidgetText::from(label).into_galley(ui, Some(egui::TextWrapMode::Truncate), w * 0.46, egui::TextStyle::Body);
        painter.galley(pos2(x + 23.0, overline_y - label.size().y / 2.0), label, mint);

        let title = super::MODES.iter().find(|m| m.0 == self.mode).unwrap_or(&super::MODES[0]).2;
        let mut size = (w * 0.04).clamp(24.0, 37.0);
        let mut g = painter.layout_no_wrap(title.into(), super::medium_font(ui.ctx(), size), Color32::WHITE);
        let max_w = w * 0.525;
        if g.size().x > max_w {
            size *= max_w / g.size().x;
            g = painter.layout_no_wrap(title.into(), super::medium_font(ui.ctx(), size), Color32::WHITE);
        }
        painter.galley(pos2(x - 1.0, y - 2.0 - g.size().y / 2.0), g, Color32::WHITE);

        // Keep the numbers clickable without a second grid of cards.
        if self.shell.ram.is_none() {
            self.shell.sample();
        }
        let total = self.shell.ram.map(|r| r.1).unwrap_or(self.shell.total_ram_gb * 1_073_741_824);
        let ram = if total == 0 { "—".into() } else { fmt_gb(total) };
        let limit = minecraft::safe_client_ram_max_gb((total as f64 / 1_073_741_824.0).round() as u64);
        let chats = self.chats.iter().filter(|c| !c.items.is_empty()).count();
        let metrics = [
            (fmt_int(stats.instances), if stats.instances == 1 { "instância" } else { "instâncias" }, "Ver instalações".into(), Some(NavAct::View(View::Installed))),
            (fmt_int(stats.mods_total), if stats.mods_total == 1 { "mod" } else { "mods" }, "Ver mods instalados".into(), Some(NavAct::View(View::Installed))),
            (fmt_int(chats), if chats == 1 { "conversa" } else { "conversas" }, "Abrir histórico".into(), Some(NavAct::History)),
            (ram, "RAM", if total == 0 { "Memória indisponível".into() } else { format!("Até {limit} GB para o jogo") }, None),
        ];
        let sy = y + h * 0.25;
        let mut sx = x;
        let gap = (w * 0.032).clamp(16.0, 32.0);
        let size = if w < 680.0 { 12.0 } else if w < 800.0 { 13.0 } else { 14.0 };
        for (i, (number, name, tip, action)) in metrics.into_iter().enumerate() {
            let value = painter.layout_no_wrap(number, super::medium_font(ui.ctx(), size), Color32::WHITE);
            let name = painter.layout_no_wrap(name.into(), FontId::proportional(size), hex(0xccdbf0));
            let width = value.size().x + 4.0 + name.size().x;
            let sr = Rect::from_min_size(pos2(sx, sy - 13.0), Vec2::new(width, 26.0)).expand2(Vec2::new(6.0, 0.0));
            let sense = if action.is_some() { Sense::click() } else { Sense::hover() };
            let resp = ui.interact(sr, ui.id().with(("hero_stat", i)), sense).on_hover_text(tip);
            if let Some(a) = action {
                if resp.hovered() || resp.has_focus() {
                    painter.rect_filled(sr, 6, Color32::from_white_alpha(25));
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.apply_nav(a);
                }
            }
            if i > 0 {
                painter.circle_filled(pos2(sx - gap * 0.5, sy), 1.4, hex(0x8498b5));
            }
            let nx = sx + value.size().x + 4.0;
            painter.galley(pos2(sx, sy - value.size().y / 2.0), value, Color32::WHITE);
            painter.galley(pos2(nx, sy - name.size().y / 2.0), name, Color32::WHITE);
            sx += width + gap;
        }
    }

    // ---------- Monitor column ----------

    pub(super) fn right_rail(&mut self, ctx: &egui::Context, p: &Palette) {
        self.shell.sample();
        if self.screenshot.is_none() {
            ctx.request_repaint_after(Duration::from_millis(2000));
        }
        egui::SidePanel::right("rail")
            .exact_width(RAIL_W)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin { left: 0, right: 24, top: if ctx.screen_rect().height() < 712.0 { 18 } else { 24 }, bottom: 12 }))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().id_salt("rail_scroll").auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    self.monitor_card(ui, p);
                    ui.add_space(12.0);
                    self.tips_card(ui, p);
                });
            });
    }

    fn monitor_card(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let w = ui.available_width();
        let pad = 16.0;
        // Two plain columns: label (16) + value (28) + note (16), with 2 px between rows.
        let col_h = 64.0;
        let has_ram = self.shell.ram.is_some();
        // after the columns: 20 gap, 16 title, 8 gap, 8 bar, 12 gap, 3 legend rows of 20
        let ram_h = if has_ram { 20.0 + 16.0 + 8.0 + 8.0 + 12.0 + 3.0 * 20.0 } else { 0.0 };
        let h = pad + 24.0 + 16.0 + col_h + ram_h + pad;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
        let painter = ui.painter_at(rect.expand(1.0));
        painter.rect(rect, CornerRadius::same(16), p.soft, Stroke::new(1.0_f32, p.border), StrokeKind::Inside);
        let x0 = rect.min.x + pad;
        let iw = w - pad * 2.0;
        let mut y = rect.min.y + pad;
        let g = painter.layout_no_wrap("Monitor".into(), FontId::proportional(16.0), p.text);
        bold(&painter, pos2(x0, y + 12.0 - g.size().y / 2.0), g, p.text);
        let lg = painter.layout_no_wrap("A cada 2 s".into(), FontId::proportional(11.0), p.muted);
        let lx = rect.max.x - pad - lg.size().x;
        painter.galley(pos2(lx, y + 12.0 - lg.size().y / 2.0), lg, p.muted);
        painter.circle_filled(pos2(lx - 8.0, y + 12.0), 3.0, p.accent);
        y += 24.0 + 16.0;

        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
        let cpu_val = match self.shell.cpu {
            Some(c) => format!("{:.1}%", c * 100.0).replace('.', ","),
            None => "—".into(),
        };
        let cpu_note = if cores > 0 { format!("dos {cores} núcleos") } else { "processador".into() };
        let (ram_val, ram_note) = match self.shell.ram {
            Some((used, total)) => {
                let frac = used as f32 / total.max(1) as f32;
                (fmt_gb(used), format!("{}% de {}", (frac * 100.0).round() as u32, fmt_gb(total)))
            }
            None => ("—".into(), "memória".into()),
        };
        // Two columns split by a hairline, no boxes.
        let half = iw / 2.0;
        let cols = [("Processador", cpu_val, cpu_note), ("Memória em uso", ram_val, ram_note)];
        for (i, (label, value, note)) in cols.into_iter().enumerate() {
            let cx = if i == 0 { x0 } else { x0 + half + 16.0 };
            let cwid = half - 16.0;
            let lg = painter.layout_no_wrap(label.into(), FontId::proportional(12.0), p.muted);
            painter.galley(pos2(cx, y + 8.0 - lg.size().y / 2.0), lg, p.muted);
            let vg = painter.layout_no_wrap(value, FontId::proportional(24.0), p.text);
            bold(&painter, pos2(cx, y + 32.0 - vg.size().y / 2.0), vg, p.text);
            let ng = clipped(ui, &note, 11.5, p.muted, cwid.max(40.0), 1, false);
            painter.galley(pos2(cx, y + 56.0 - ng.size().y / 2.0), ng, p.muted);
        }
        painter.line_segment([pos2(x0 + half, y + 2.0), pos2(x0 + half, y + col_h - 2.0)], Stroke::new(1.0_f32, p.border_soft));
        y += col_h;
        if let Some((used, total)) = self.shell.ram {
            y += 20.0;
            painter.text(pos2(x0, y + 8.0), Align2::LEFT_CENTER, "Memória do PC", FontId::proportional(12.5), p.text);
            y += 16.0 + 8.0;
            let bar = Rect::from_min_size(pos2(x0, y), Vec2::new(iw, 8.0));
            painter.rect_filled(bar, CornerRadius::same(4), p.border);
            let frac = (used as f32 / total.max(1) as f32).clamp(0.0, 1.0);
            let used_r = Rect::from_min_size(bar.min, Vec2::new(iw * frac, 8.0));
            painter.rect_filled(used_r, CornerRadius::same(4), p.accent);
            if frac < 0.99 {
                let free_r = Rect::from_min_max(pos2(used_r.max.x + 2.0, bar.min.y), bar.max);
                painter.rect_filled(free_r, CornerRadius::same(4), p.border_focus);
            }
            let total_gb = (total as f64 / 1_073_741_824.0).round() as u64;
            let game_gb = minecraft::safe_client_ram_max_gb(total_gb);
            y += 8.0 + 12.0;
            // (swatch, label, value, value color)
            let rows = [
                (Some(p.accent), "Em uso agora", fmt_gb(used), p.text),
                (Some(p.border_focus), "Livre agora", fmt_gb(total.saturating_sub(used)), p.text),
                (None, "O Minecraft pode usar", format!("até {game_gb} GB"), p.accent),
            ];
            for (swatch, label, value, vcol) in rows {
                if let Some(col) = swatch {
                    painter.rect_filled(Rect::from_center_size(pos2(x0 + 4.0, y + 10.0), Vec2::splat(8.0)), CornerRadius::same(2), col);
                }
                painter.text(pos2(x0 + 16.0, y + 10.0), Align2::LEFT_CENTER, label, FontId::proportional(12.0), p.secondary);
                painter.text(pos2(rect.max.x - pad, y + 10.0), Align2::RIGHT_CENTER, value, FontId::proportional(12.0), vcol);
                y += 20.0;
            }
        }
    }

    fn tips_card(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let w = ui.available_width();
        let pad = 16.0;
        let tips = [
            (Icon::Image, "Cole um print do erro com Ctrl+V para pedir ajuda à IA."),
            (Icon::Grid, "Em Diagnóstico ou Meus modpacks, você acha bibliotecas faltando e conflitos."),
            (Icon::Cube, "Arraste um modpack .mrpack do Modrinth para a janela para instalar."),
        ];
        let text_w = w - pad * 2.0 - 40.0;
        let galleys: Vec<_> = tips
            .iter()
            .map(|(_, t)| ui.fonts(|f| f.layout(t.to_string(), FontId::proportional(12.5), p.secondary, text_w)))
            .collect();
        let rows_h: f32 = galleys.iter().map(|g| g.size().y.max(28.0) + 12.0).sum();
        let h = pad + 24.0 + 12.0 + rows_h + pad - 12.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
        let painter = ui.painter_at(rect.expand(1.0));
        painter.rect(rect, CornerRadius::same(16), p.soft, Stroke::new(1.0_f32, p.border), StrokeKind::Inside);
        let x0 = rect.min.x + pad;
        let mut y = rect.min.y + pad;
        let g = painter.layout_no_wrap("Dicas".into(), FontId::proportional(16.0), p.text);
        bold(&painter, pos2(x0, y + 12.0 - g.size().y / 2.0), g, p.text);
        y += 24.0 + 12.0;
        for ((icon, _), g) in tips.iter().zip(galleys) {
            let rh = g.size().y.max(28.0);
            let ib = Rect::from_min_size(pos2(x0, y), Vec2::splat(28.0));
            painter.rect_filled(ib, CornerRadius::same(8), p.accent_bg);
            draw_icon(&painter, ib.center(), *icon, p.accent);
            painter.galley(pos2(x0 + 40.0, y + (rh - g.size().y) / 2.0), g, p.secondary);
            y += rh + 12.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_numbers_and_names_for_the_dashboard() {
        assert_eq!(fmt_int(7), "7");
        assert_eq!(fmt_int(1234), "1.234");
        assert_eq!(fmt_int(1234567), "1.234.567");
        assert_eq!(initials("Prominence II"), "PI");
        assert_eq!(initials("fabric"), "FA");
        assert_eq!(initials(""), "?");
        assert_eq!(fmt_gb(6_979_321_856), "6,5 GB");
        assert_eq!(loader_name("neoforge"), "NeoForge");
    }
}
