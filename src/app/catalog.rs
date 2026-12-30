//! Unified catalog. Each request owns a channel so stale pages never replace new results.
use super::*;
use crate::{http, modrinth, packs};
use egui::{pos2, Align2, Rect, Sense, StrokeKind, Ui};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

const PAGE: usize = 20;
fn order() -> [(&'static str,&'static str); 5] { [
    ("downloads", tr("Mais baixados", "Most downloaded")), ("relevance", tr("Relevância", "Relevance")),
    ("updated", tr("Atualizados recentemente", "Recently updated")), ("newest", tr("Mais recentes", "Newest")),
    ("follows", tr("Mais seguidos", "Most followed")),
] }
const LOADERS: &[(&str, &str)] = &[
    ("fabric", "Fabric"), ("forge", "Forge"), ("neoforge", "NeoForge"), ("quilt", "Quilt"),
];
// Names are shared between the filter list and the project tags.
const MOD: u8 = 1;
const PACK: u8 = 2;
const SHADER: u8 = 4;
const TEXTURE: u8 = 8;
fn kinds() -> [(u8,&'static str,&'static str); 4] { [(MOD,"mod","Mods"),(PACK,"modpack","Modpacks"),(SHADER,"shader","Shaders"),(TEXTURE,"resourcepack",tr("Texturas", "Textures"))] }
const BOTH: u8 = MOD | PACK;
fn categories() -> [(&'static str,&'static str,u8); 38] { [
    ("realistic",tr("Realistas", "Realistic"),SHADER|TEXTURE), ("vanilla-like",tr("Estilo vanilla", "Vanilla-like"),SHADER|TEXTURE),
    ("low",tr("Leves", "Lightweight"),SHADER), ("medium",tr("Intermediários", "Medium"),SHADER), ("high",tr("Avançados", "Advanced"),SHADER),
    ("shadows",tr("Sombras", "Shadows"),SHADER), ("bloom",tr("Brilho", "Bloom"),SHADER),
    ("16x","16×",TEXTURE), ("32x","32×",TEXTURE), ("64x","64×",TEXTURE),
    ("gui","Interface",TEXTURE), ("audio",tr("Sons", "Sounds"),TEXTURE), ("models",tr("Modelos", "Models"),TEXTURE),
    ("adventure", tr("Aventura", "Adventure"), BOTH), ("optimization", tr("Otimização", "Optimization"), BOTH),
    ("technology", tr("Tecnologia", "Technology"), BOTH), ("magic", tr("Magia", "Magic"), BOTH),
    ("worldgen", tr("Geração de mundo", "World generation"), MOD), ("decoration", tr("Decoração", "Decoration"), MOD),
    ("equipment", tr("Equipamentos", "Equipment"), MOD), ("mobs", tr("Criaturas", "Mobs"), MOD),
    ("utility", tr("Utilidades", "Utilities"), MOD), ("library", tr("Bibliotecas", "Libraries"), MOD),
    ("storage", tr("Armazenamento", "Storage"), MOD), ("transportation", tr("Transporte", "Transportation"), MOD),
    ("game-mechanics", tr("Mecânicas", "Mechanics"), MOD), ("economy", tr("Economia", "Economy"), MOD),
    ("food", tr("Comida", "Food"), MOD), ("management", tr("Gerenciamento", "Management"), MOD),
    ("minigame", tr("Minijogos", "Minigames"), MOD), ("social", "Social", MOD), ("cursed", tr("Bizarros", "Unusual"), MOD),
    ("challenging", tr("Desafiadores", "Challenging"), PACK), ("combat", tr("Combate", "Combat"), PACK),
    ("kitchen-sink", tr("Variedades", "Variety"), PACK), ("lightweight", tr("Leves", "Lightweight"), PACK),
    ("multiplayer", tr("Multijogador", "Multiplayer"), PACK), ("quests", tr("Missões", "Quests"), PACK),
] }

#[derive(Clone, Default, PartialEq)]
struct Query {
    kind_index: usize,
    cf: bool,
    text: String,
    mc: String,
    loader: &'static str,
    categories: BTreeSet<&'static str>,
    order: usize,
    page: usize,
}
impl Query {
    fn kind(&self) -> &'static str { kinds()[self.kind_index].1 }
    fn scope(&self) -> u8 { kinds()[self.kind_index].0 }
    fn loader_filter(&self) -> &'static str { if self.scope() & BOTH != 0 {self.loader} else {""} }
    fn switch(&mut self, index: usize) {
        self.kind_index = index;
        let scope = self.scope();
        self.categories.retain(|id| categories().iter().any(|(k, _, mask)| k == id && *mask & scope != 0));
        self.page = 0;
    }
    fn bind(&mut self, target: Option<&desk::Target>) {
        self.mc = target.map(|t|t.mc.clone()).unwrap_or_default();
        self.loader = LOADERS.iter().find(|(id,_)|target.is_some_and(|t|t.loader.eq_ignore_ascii_case(id)))
            .map_or("", |x|x.0);
        self.page = 0;
    }
    fn cf_args(&self) -> (&str, Option<&str>, Option<&str>, &str) {
        let loader = self.loader_filter();
        (self.text.trim(), (!self.mc.is_empty()).then_some(&self.mc), (!loader.is_empty()).then_some(loader), self.kind())
    }

    fn clear_filters(&mut self) {
        self.mc.clear();
        self.loader = "";
        self.categories.clear();
        self.page = 0;
    }

    fn facets(&self) -> Vec<Vec<String>> {
        let mut all = vec![vec![format!("project_type:{}", self.kind())]];
        if !self.mc.is_empty() { all.push(vec![format!("versions:{}", self.mc)]); }
        if !self.loader_filter().is_empty() { all.push(vec![format!("categories:{}", self.loader)]); }
        for category in &self.categories {
            all.push(vec![format!("categories:{category}")]);
        }
        all
    }

    fn url(&self) -> String {
        let facets = serde_json::json!(self.facets()).to_string();
        format!("{}/search?query={}&facets={}&index={}&offset={}&limit={PAGE}",
            modrinth::API, http::url_encode(self.text.trim()), http::url_encode(&facets),
            order()[self.order].0, self.page * PAGE)
    }
}

#[derive(Deserialize, Default, Clone)]
struct Project {
    project_id: String, title: String, author: String, description: String,
    downloads: u64, follows: u64, icon_url: Option<String>,
    categories: Vec<String>, versions: Vec<String>,
    #[serde(skip)]
    warnings: Vec<String>,
    #[serde(skip)]
    texture: Option<egui::TextureHandle>,
}
#[derive(Deserialize, Default)]
struct Page { total_hits: usize, hits: Vec<Project> }

// Load a Windows fallback only if a project actually contains CJK text.
#[cfg(windows)]
fn ensure_catalog_font(ctx: &egui::Context, page: &Page) {
    use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
    let key = egui::Id::new("catalog_cjk");
    if ctx.data(|d| d.get_temp::<bool>(key).is_some()) { return; }
    if !page.hits.iter().any(|p| p.title.chars().chain(p.description.chars()).chain(p.author.chars())
        .any(|c| matches!(c as u32, 0x3000..=0x30ff | 0x3400..=0x9fff))) { return; }
    ctx.data_mut(|d| d.insert_temp(key, true));
    let Some(windows) = std::env::var_os("WINDIR") else { return; };
    let dir = PathBuf::from(windows).join("Fonts");
    let Some(data) = ["msyh.ttc", "msgothic.ttc"].iter()
        .find_map(|f| std::fs::read(dir.join(f)).ok()) else { return; };
    ctx.add_font(FontInsert::new("windows-cjk", egui::FontData::from_owned(data), vec![
        InsertFontFamily { family: egui::FontFamily::Proportional, priority: FontPriority::Lowest },
    ]));
}

fn search(q: &Query) -> Result<Page, String> {
    if q.cf {
        let (text,mc,loader,kind) = q.cf_args();
        if text.is_empty() { return Ok(Page::default()); }
        let data = crate::curseforge::search(text,mc,loader,kind,PAGE as u32)?;
        let mut hits: Vec<_> = data["hits"].as_array().ok_or("Resposta inválida do CurseForge.")?.iter().filter_map(|v|{
            let strings = |key:&str| v[key].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect::<Vec<_>>();
            let mut categories = strings("loaders");
            categories.push(kind.into());
            Some(Project {
                project_id:v["modId"].as_u64()?.to_string(), title:v["name"].as_str()?.into(),
                author:strings("authors").join(", "), description:v["summary"].as_str().unwrap_or_default().into(),
                downloads:v["downloads"].as_u64().unwrap_or_default(), icon_url:v["iconUrl"].as_str().map(String::from),
                categories, warnings:strings("warnings"), ..Default::default()
            })
        }).collect();
        if q.order == 0 { hits.sort_by_key(|p|std::cmp::Reverse(p.downloads)); }
        return Ok(Page {total_hits:hits.len(),hits});
    }
    let json = http::get_json(&q.url()).map_err(|e| match e.status {
        429 => "Muitas buscas no Modrinth. Aguarde um pouco e tente novamente.".to_string(),
        _ => format!("Não foi possível consultar o Modrinth. {e}"),
    })?;
    serde_json::from_value(json).map_err(|_| "O Modrinth retornou uma lista inválida.".into())
}

type IconPixels = (usize, usize, Vec<u8>);

#[derive(Default)]
pub(super) struct Catalog {
    query: Query,
    target: Option<desk::Target>,
    version_filter: String,
    due: Option<Instant>,
    pending: Option<Receiver<Result<Page, String>>>,
    icons: Option<Receiver<(usize, IconPixels)>>,
    results: Option<Page>,
    error: Option<String>,
    reset_scroll: bool,
    detail: Option<Details>,
}

impl Catalog {
    pub(super) fn offline() -> Self {
        Self { results: Some(Page::default()), ..Default::default() }
    }

    pub(super) fn new(pack: bool) -> Self {
        Self { query: Query { kind_index: usize::from(pack), ..Default::default() }, ..Default::default() }
    }

    pub(super) fn targeted(target: Option<desk::Target>, text: String, cf: bool) -> Self {
        let mut query = Query { text, cf, ..Default::default() };
        query.bind(target.as_ref());
        Self { query, target, ..Default::default() }
    }

    pub(super) fn calendar_kind(&mut self,kind:&str) {
        self.query.switch(match kind {"Modpack"=>1,"Shader"=>2,"Textura"=>3,_=>0});
    }

    pub(super) fn loading(&self) -> bool {
        self.detail.as_ref().is_some_and(|d| d.versions.is_some()) || self.icons.is_some() || self.pending.is_some() || self.due.is_some()
            || (self.results.is_none() && self.error.is_none())
    }

    fn request(&mut self, ctx: &egui::Context, typing: bool) {
        self.pending = None;
        self.icons = None;
        self.results = None;
        self.error = None;
        self.reset_scroll = true;
        let delay = Duration::from_millis(if typing { 350 } else { 0 });
        self.due = Some(Instant::now() + delay);
        ctx.request_repaint_after(delay);
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if self.pending.is_none() && self.results.is_none() && self.error.is_none() {
            if let Some(remaining) = self.due.and_then(|at| at.checked_duration_since(Instant::now())) {
                ctx.request_repaint_after(remaining);
                return;
            }
            self.due = None;
            let q = self.query.clone();
            let (tx, rx) = channel();
            self.pending = Some(rx);
            let wake = ctx.clone();
            std::thread::spawn(move || {
                let reply = search(&q);
                #[cfg(windows)]
                if let Ok(page) = &reply { ensure_catalog_font(&wake, page); }
                let _ = tx.send(reply);
                wake.request_repaint();
            });
        }
        if let Some(rx) = &self.pending {
            let answer = match rx.try_recv() {
                Ok(a) => a,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => Err(tr("Busca interrompida.", "Search interrupted.").into()),
            };
            self.pending = None;
            match answer {
                Err(e) => self.error = Some(e),
                Ok(page) => {
                    self.load_icons(ctx, &page);
                    self.results = Some(page);
                }
            }
        }
        if let (Some(rx), Some(page)) = (&self.icons, &mut self.results) {
            loop {
                match rx.try_recv() {
                    Ok((i, (w, h, px))) => {
                        let item = &mut page.hits[i];
                        item.texture = Some(ctx.load_texture(&item.project_id,
                            egui::ColorImage::from_rgba_unmultiplied([w, h], &px), egui::TextureOptions::LINEAR));
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(_) => { self.icons = None; break; }
                }
            }
            if self.icons.is_some() { ctx.request_repaint_after(Duration::from_millis(120)); }
        }
    }

    // Only keep this page in GPU memory. Limit concurrency and stop when its receiver is dropped.
    fn load_icons(&mut self, ctx: &egui::Context, page: &Page) {
        let (tx, rx) = channel();
        self.icons = Some(rx);
        for lane in 0..4 {
            let urls: Vec<_> = page.hits.iter().enumerate().skip(lane).step_by(4)
                .filter_map(|(i, p)| Some((i, p.icon_url.clone()?.trim().to_string())))
                .filter(|(_, url)| url.starts_with("https://") && http::host_of(url).is_some_and(|h|matches!(h.as_str(),"cdn.modrinth.com"|"romanbearman.com") || h.ends_with(".forgecdn.net"))).collect();
            if urls.is_empty() { continue; }
            let tx = tx.clone();
            let wake = ctx.clone();
            std::thread::spawn(move || {
                for (i, url) in urls {
                    if let Some(px) = fetch_icon(&url) {
                        if tx.send((i, px)).is_err() { break; }
                        wake.request_repaint();
                    }
                }
            });
        }
    }
}

fn tab(ui: &mut Ui, p: &Palette, name: &str, active: bool, width: f32) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(width, 33.0), Sense::click());
    let bg = if active { p.accent_bg } else if resp.hovered() { p.subtle } else { p.soft };
    ui.painter().rect_filled(r, 8, bg);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, name, medium_font(ui.ctx(), 14.5),
        if active { p.accent } else { p.secondary });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn filters(ui: &mut Ui, q: &mut Query, p: &Palette, versions: &[String], version_filter: &mut String) {
    ui.spacing_mut().item_spacing.y = 6.0;
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr("Filtros", "Filters")).font(medium_font(ui.ctx(), 17.0)));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.link(RichText::new(tr("Limpar", "Clear")).color(p.accent).size(13.0)).clicked() {
                q.clear_filters();
            }
        });
    });
    ui.add_space(4.0);
    ui.label(RichText::new("Minecraft").color(p.secondary));
    let menu = egui::ComboBox::from_id_salt("catalog_mc").width(ui.available_width())
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .selected_text(if q.mc.is_empty() { tr("Todas as versões", "All versions") } else { &q.mc })
        .show_ui(ui, |ui| {
            ui.add(egui::TextEdit::singleline(version_filter).hint_text("Ex. 1.20.1").desired_width(112.0));
            let mut chosen = ui.selectable_value(&mut q.mc, String::new(), tr("Todas as versões", "All versions")).clicked();
            for v in versions.iter().filter(|s| s.contains(version_filter.trim())) {
                chosen |= ui.selectable_value(&mut q.mc, v.clone(), v).clicked();
            }
            if chosen { ui.memory_mut(|m| m.close_popup()); }
        });
    if menu.inner.is_none() { version_filter.clear(); }
    ui.add_space(5.0);
    if q.scope() & BOTH != 0 {
    ui.label(RichText::new("Loader").color(p.secondary));
    let name = LOADERS.iter().find(|(k, _)| *k == q.loader).map_or(tr("Todos", "All"), |(_, name)| *name);
    egui::ComboBox::from_id_salt("catalog_loader").width(ui.available_width())
        .selected_text(name).show_ui(ui, |ui| {
            ui.selectable_value(&mut q.loader, "", "Todos");
            for &(key, label) in LOADERS { ui.selectable_value(&mut q.loader, key, label); }
        });
    }
    if q.cf { ui.label(RichText::new("Busque por nome, slug ou ID. O CurseForge retorna até 20 projetos.").small().color(p.muted)); return; }
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(4.0);
    ui.label(RichText::new(tr("Categorias", "Categories")).font(medium_font(ui.ctx(), 15.0)))
        .on_hover_text(tr("O projeto precisa ter todas as categorias selecionadas.", "Projects must match all selected categories."));
    for &(key, label, scope) in &categories() {
        if scope & q.scope() == 0 { continue; }
        let mut checked = q.categories.contains(key);
        let color = if checked { p.accent } else { p.secondary };
        if ui.checkbox(&mut checked, RichText::new(label).size(14.0).color(color)).changed() {
            if checked { q.categories.insert(key); } else { q.categories.remove(key); }
        }
    }
}

fn project_card(ui: &mut Ui, p: &Palette, item: &Project, width: f32, follows: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(width, 140.0), Sense::click());
    if !ui.is_rect_visible(r) { return false; }
    let hot = resp.hovered() || resp.has_focus();
    let painter = ui.painter();
    painter.rect(r, 12, if hot { p.subtle } else { p.soft },
        Stroke::new(1.0_f32, if hot { p.border_focus } else { p.border }), StrokeKind::Inside);
    let icon = Rect::from_min_size(r.min + Vec2::splat(15.0), Vec2::splat(58.0));
    if let Some(t) = &item.texture {
        egui::Image::new(egui::load::SizedTexture::new(t.id(), icon.size())).corner_radius(11).paint_at(ui, icon);
    } else {
        let color = fallback_mod_color(&item.title);
        painter.rect_filled(icon, 10, color.gamma_multiply(0.18));
        painter.text(icon.center(), Align2::CENTER_CENTER, shell::initials(&item.title), medium_font(ui.ctx(), 19.0), color);
    }
    let x = icon.right() + 14.0;
    let available = r.right() - x - 15.0;
    let y = r.top();
    let metric = if follows { format!("{} seguidores", format_downloads(item.follows)) }
        else { format!("{} downloads", format_downloads(item.downloads)) };
    let stat = painter.text(pos2(r.right() - 15.0, y + 23.0), Align2::RIGHT_CENTER,
        metric, medium_font(ui.ctx(), 13.0), p.accent);
    let title = clipped(ui, &item.title, 17.5, p.text, (stat.left() - x - 8.0).max(24.0), 1, false);
    shell::bold(painter, pos2(x, y + 11.0), title, p.text);
    let by = clipped(ui, &format!("por {}", item.author), 13.0, p.muted, available, 1, false);
    painter.galley(pos2(x, y + 35.0), by, p.muted);
    let desc = clipped(ui, &item.description, 14.0, p.secondary, available, 2, false);
    painter.galley(pos2(x, y + 58.0), desc, p.secondary);
    let action = Rect::from_min_size(pos2(r.right() - 118.0, r.bottom() - 39.0), Vec2::new(103.0, 27.0));
    painter.rect_filled(action, 7, if hot { p.accent } else { p.accent_bg });
    painter.text(action.center(), Align2::CENTER_CENTER, tr("Ver versões", "View versions"), medium_font(ui.ctx(), 13.0),
        if hot { p.on_accent } else { p.accent });
    let mut left = x;
    let tags = LOADERS.iter().copied().chain(categories().into_iter().map(|(k, title, _)| (k, title))).chain(kinds().map(|(_,id,label)|(id,label)));
    for (_, name) in tags.filter(|(key, _)| item.categories.iter().any(|c| c == key)) {
        let g = painter.layout_no_wrap(name.into(), FontId::proportional(12.0), p.secondary);
        let tag = Rect::from_min_size(pos2(left, y + 103.0), Vec2::new(g.size().x + 16.0, 23.0));
        if tag.right() > action.left() - 8.0 { break; }
        painter.rect_filled(tag, 5, if hot { p.bar } else { p.subtle });
        painter.galley(tag.center() - g.size() / 2.0, g, p.secondary);
        left = tag.right() + 6.0;
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

impl Catalog {
    fn draw(&mut self, ui: &mut Ui, p: &Palette, versions: &[String], profiles:&[minecraft::Profile]) -> Option<Project> {
        self.poll(ui.ctx());
        let before = self.query.clone();
        let q = &mut self.query;
        let mut enter = false;
        let mut picked = None;
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Buscar", "Search")).font(medium_font(ui.ctx(), 26.0)));
            ui.add_space(10.0);
            for (i,(_,_,label)) in kinds().iter().enumerate() {
                if tab(ui,p,label,q.kind_index==i,94.0) { q.switch(i); }
            }
        });
        let target_width=(ui.available_width()-330.0).clamp(155.0,380.0);
        ui.horizontal_wrapped(|ui| {
            for (cf,label) in [(false,"Modrinth"),(true,"CurseForge")] {
                if tab(ui,p,label,q.cf==cf,105.0) && q.cf!=cf {
                    q.cf=cf; q.categories.clear(); q.order=0; q.page=0;
                }
            }
            ui.add_space(8.0);
            ui.label(tr("Pack alvo", "Target pack"));
            egui::ComboBox::from_id_salt("catalog_target").width(target_width).truncate()
                .selected_text(self.target.as_ref().map_or(tr("Nenhum (livre)", "None (unrestricted)"),|t|t.name.as_str())).show_ui(ui,|ui|{
                    if ui.selectable_label(self.target.is_none(),tr("Nenhum (livre)", "None (unrestricted)")).clicked(){
                        self.target=None; q.bind(None);
                    }
                    for t in profiles.iter().map(desk::Target::from) {
                        let active=self.target.as_ref().is_some_and(|a|a.root==t.root && a.mc==t.mc && a.loader==t.loader);
                        if ui.selectable_label(active,format!("{} · {} · {}",t.name,t.mc,t.loader)).on_hover_text(t.root.display().to_string()).clicked(){
                            q.bind(Some(&t)); self.target=Some(t);
                        }
                    }
                });
            if q.scope()==PACK {ui.small(tr("O pack alvo serve apenas como filtro.", "The target pack is only used as a filter."));}
        });
        ui.add_space(5.0);
        ui.horizontal(|ui| {
            let width = ui.available_width() - 230.0;
            egui::Frame::new().fill(p.soft).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(9)
                .inner_margin(egui::Margin::symmetric(11, 7)).show(ui, |ui| {
                    ui.set_width(width - 24.0);
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(19.0), Sense::hover());
                        shell::draw_icon(ui.painter(), r.center(), shell::Icon::Search, p.muted);
                        let hint = format!("{} {}…",tr("Buscar","Search"),kinds()[q.kind_index].2.to_lowercase());
                        let edit = ui.add(egui::TextEdit::singleline(&mut q.text).frame(false)
                            .desired_width(ui.available_width() - 34.0).hint_text(hint).char_limit(150));
                        enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if !q.text.is_empty() && ui.small_button("×").on_hover_text(tr("Apagar busca", "Clear search")).clicked() {
                            q.text.clear();
                            edit.request_focus();
                            enter = true;
                        }
                    });
                });
            ui.spacing_mut().interact_size.y = 36.0;
            egui::ComboBox::from_id_salt("catalog_order").width(ui.available_width() - 2.0)
                .selected_text(order()[q.order].1).show_ui(ui, |ui| {
                    for (i, (_, title)) in order().iter().take(if q.cf {2} else {order().len()}).enumerate() {
                        ui.selectable_value(&mut q.order, i, *title);
                    }
                }).response.on_hover_text(tr("Ordenar por", "Sort by"));
        });
        ui.add_space(6.0);
        let fw = if ui.available_width() >= 850.0 { 207.0 } else { 179.0 };
        let h = ui.available_height();
        let mut retry = false;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(Vec2::new(fw, h), Layout::top_down(Align::Min), |ui| {
                egui::ScrollArea::vertical().id_salt(("catalog_filters", q.kind_index))
                    .max_height(h).auto_shrink([false, false]).show(ui, |ui| {
                        egui::Frame::new().fill(p.bar).corner_radius(12).inner_margin(12)
                            .stroke(Stroke::new(1.0_f32, p.border_soft)).show(ui, |ui| {
                                ui.set_width(fw - 29.0);
                                filters(ui, q, p, versions, &mut self.version_filter);
                            });
                    });
            });
            ui.add_space(6.0);
            ui.vertical(|ui| {
                let Some(page) = &self.results else {
                    if let Some(e) = &self.error {
                        ui.colored_label(p.danger, e);
                        retry = ui.button(tr("Tentar novamente", "Try again")).clicked();
                    } else {
                        ui.horizontal(|ui| { ui.spinner(); ui.label(tr("Buscando projetos…", "Searching projects…")); });
                    }
                    return;
                };
                if q.cf && q.text.trim().is_empty() {ui.label(tr("Digite o nome ou o ID de um projeto do CurseForge.", "Enter a CurseForge project name or ID.")); return;}
                let pages = page.total_hits.div_ceil(PAGE).max(1);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} {}", shell::fmt_int(page.total_hits),
                        if page.total_hits == 1 { "resultado" } else { "resultados" })).color(p.secondary));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add_enabled(q.page + 1 < pages, egui::Button::new("→")).on_hover_text("Próxima página").clicked() {
                            q.page += 1;
                        }
                        ui.label(RichText::new(format!("{} de {}", q.page + 1, shell::fmt_int(pages))).color(p.muted));
                        if ui.add_enabled(q.page > 0, egui::Button::new("←")).on_hover_text("Página anterior").clicked() {
                            q.page -= 1;
                        }
                    });
                });
                if page.hits.is_empty() {
                    ui.add_space(12.0);
                    ui.strong(tr("Nenhum projeto encontrado", "No projects found"));
                    ui.label(tr("Tente outro nome ou remova alguns filtros.", "Try another name or remove some filters."));
                    if ui.button(tr("Limpar busca e filtros", "Clear search and filters")).clicked() {
                        q.text.clear();
                        q.clear_filters();
                    }
                    return;
                }
                let mut scroll = egui::ScrollArea::vertical().id_salt("catalog_results").auto_shrink([false, false]);
                if std::mem::take(&mut self.reset_scroll) { scroll = scroll.vertical_scroll_offset(0.0); }
                scroll.show(ui, |ui| {
                    let w = ui.available_width() - 5.0;
                    let cols = if w >= 1520.0 { 3 } else if w >= 980.0 { 2 } else { 1 };
                    let cw = (w + 10.0) / cols as f32 - 10.0;
                    ui.spacing_mut().item_spacing = Vec2::splat(10.0);
                    for row in page.hits.chunks(cols) {
                        ui.horizontal(|ui| {
                            for item in row {
                                if project_card(ui, p, item, cw, q.order == 4) { picked = Some(item.clone()); }
                            }
                        });
                    }
                    if q.page + 1 < pages && ui.button(tr("Próxima página →", "Next page →")).clicked() { q.page += 1; }
                });
            });
        });
        if before != *q || retry || enter {
            let typing = before.text != q.text && !enter;
            if before.page == q.page || enter { q.page = 0; }
            self.request(ui.ctx(), typing);
            return None;
        }
        picked
    }
}

enum Choice {
    File(packs::Build),
    Pack { id: String, label: String },
}
enum Action {
    Collect(crate::storage::CollectionMod,Option<desk::Target>),
    InstallFile(desk::Target, packs::Build),
    InstallPack(installed_page::PackSource),
    Close,
}

fn pack_versions(project: &str, q: &Query) -> Result<Vec<Choice>, String> {
    let data = modrinth::versions(&serde_json::json!({
        "projectType":"modpack", "slug":project, "loader":q.loader, "mcVersion":q.mc
    }))?;
    Ok(data["versions"].as_array().ok_or(tr("Resposta inválida.", "Invalid response."))?.iter().filter_map(|v| {
        if !v["filename"].as_str()?.ends_with(".mrpack") { return None; }
        let loader = v["loaders"].as_array()?.iter().filter_map(|a| a.as_str())
            .find(|l| matches!(*l, "forge" | "neoforge" | "fabric"))?;
        let mc = v["gameVersions"].as_array()?.iter().filter_map(|a| a.as_str()).collect::<Vec<_>>().join(", ");
        let name = v["versionNumber"].as_str()?;
        let kind = v["versionType"].as_str().unwrap_or("");
        Some(Choice::Pack { id: v["id"].as_str()?.to_owned(), label: format!("{name}  ·  {kind}  ·  {loader}  ·  {mc}") })
    }).collect())
}

struct Details {
    item: Project,
    target: Option<desk::Target>,
    versions: Option<Receiver<Result<Vec<Choice>, String>>>,
    choices: Vec<Choice>,
    selected: Option<usize>,
    error: Option<String>,
}
impl Details {
    fn load(&mut self, query: &Query, ctx: &egui::Context) {
        self.error = None;
        self.selected = None;
        self.choices.clear();
        let (tx, rx) = channel();
        self.versions = Some(rx);
        let query = query.clone();
        let target = self.target.clone();
        let id = self.item.project_id.clone();
        let wake = ctx.clone();
        std::thread::spawn(move || {
            let versions = if let Some(t) = target {
                packs::builds(&id,query.cf,query.kind(),&t.mc,&t.loader).map(|v| v.into_iter().map(Choice::File).collect())
            } else if query.cf {
                packs::builds(&id,true,"modpack",&query.mc,query.loader_filter()).map(|v| v.into_iter().map(Choice::File).collect())
            } else {
                pack_versions(&id, &query)
            };
            let _ = tx.send(versions);
            wake.request_repaint();
        });
    }

    fn show(&mut self, ctx: &egui::Context, p: &Palette, q: &Query, profiles: &[minecraft::Profile], busy: bool) -> Option<Action> {
        if let Some(rx) = &self.versions {
            match rx.try_recv() {
                Ok(result) => {
                    self.versions = None;
                    match result {
                        Ok(items) => self.choices = items,
                        Err(msg) => self.error = Some(msg),
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.versions = None;
                    self.error = Some(tr("Consulta interrompida.", "Request interrupted.").into());
                }
                Err(_) => {}
            }
        }
        let mut action = None;
        let dialog = egui::Modal::new(egui::Id::new("catalog_details")).show(ctx, |ui| {
            ui.set_width(525.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal(|ui| {
                if ui.button(tr("← Voltar", "← Back")).clicked() { action = Some(Action::Close); }
                if q.cf {
                    ui.hyperlink_to(tr("Abrir no CurseForge ↗", "Open on CurseForge ↗"),format!("https://www.curseforge.com/projects/{}",self.item.project_id));
                } else {
                    ui.hyperlink_to(tr("Abrir no Modrinth ↗", "Open on Modrinth ↗"), format!("https://modrinth.com/{}/{}", q.kind(), self.item.project_id));
                }
            });
            ui.heading(&self.item.title);
            if q.kind()=="mod" && ui.button(tr("+ Coleção", "+ Collection")).clicked(){
                action=Some(Action::Collect(crate::storage::CollectionMod{
                    title:self.item.title.clone(),project:self.item.project_id.clone(),
                    source:if q.cf{"curseforge"}else{"modrinth"}.into(),note:None
                },self.target.clone()));
            }
            ui.label(RichText::new(format!("{}  ·  {} downloads", self.item.author,
                shell::fmt_int(self.item.downloads as usize))).color(p.muted));
            egui::ScrollArea::vertical().id_salt("catalog_dialog_scroll")
                .max_height((ctx.screen_rect().height() - 215.0).clamp(180.0, 470.0)).show(ui, |ui| {
                for warning in &self.item.warnings { ui.colored_label(p.danger,warning); }
                ui.label(&self.item.description);
                ui.separator();
                if q.scope()!=PACK {
                    ui.strong(tr("Adicionar a um modpack", "Add to a modpack"));
                    if let Some(t)=&self.target {
                        ui.label(format!("{} · {} · {}",t.name,t.mc,t.loader));
                        ui.small(t.root.display().to_string());
                    } else {
                        let mut count=0;
                        for pr in profiles {
                            let t = desk::Target::from(pr);
                            if !self.item.supports(&t, q) || !t.root.is_dir() { continue; }
                            count += 1;
                            let label = format!("{}  ·  {}  ·  {}", t.name, t.mc, t.loader);
                            let path = t.root.display().to_string();
                            if ui.selectable_label(false, label).on_hover_text(&path).clicked() {
                                self.target = Some(t);
                                self.load(q, ctx);
                            }
                            ui.label(RichText::new(path).small().color(p.muted));
                        }
                        if count == 0 {
                            ui.label(crate::i18n::tr("Nenhum perfil local corresponde à versão e ao loader deste projeto. Confira os filtros ou localize uma instalação em Meus modpacks.", "No local profile matches this project's game version and loader. Check the filters or locate an installation in My modpacks."));
                        }
                        return;
                    }
                }
                ui.strong(tr("Escolha uma versão", "Choose a version"));
                if self.versions.is_some() {
                    ui.horizontal(|ui| { ui.spinner(); ui.label(tr("Consultando arquivos…", "Checking files…")); });
                } else if let Some(msg) = &self.error {
                    ui.colored_label(p.danger, msg);
                    if self.target.as_ref().is_none_or(|t|self.item.supports(t,q)) && ui.button(tr("Tentar novamente", "Try again")).clicked() { self.load(q, ctx); }
                } else if self.choices.is_empty() {
                    ui.label(tr("Nenhum arquivo compatível para instalação automática com essa combinação.", "No compatible files for automatic installation with these filters."));
                }
                for (i, choice) in self.choices.iter().enumerate() {
                    let label = match choice { Choice::File(b) => &b.file, Choice::Pack { label, .. } => label };
                    ui.radio_value(&mut self.selected, Some(i), label.as_str());
                }
            });
            ui.separator();
            if busy {
                ui.label(crate::i18n::tr("Aguarde a operação em andamento antes de instalar.", "Wait for the current operation to finish before installing."));
            } else if let Some(v) = self.selected.and_then(|i| self.choices.get(i)) {
                match v {
                    Choice::File(b) if b.folder=="modpack" => {
                        ui.label(tr("Um perfil existente com o mesmo nome e versão poderá ser alterado.", "An existing profile with the same name and version may be changed."));
                        if ui.button(tr("Confirmar e instalar modpack", "Confirm and install modpack")).clicked(){
                            action=Some(Action::InstallPack(installed_page::PackSource::CurseForge(b.clone())));
                        }
                    }
                    Choice::File(b) => {
                        if !b.deps.is_empty() { ui.label(crate::i18n::fmt!("Dependências obrigatórias · {}", "Required dependencies · {}", b.deps.join(", "))); }
                        if ui.button(tr("Revisar instalação", "Review installation")).clicked() {
                            if let Some(t) = self.target.clone() { action = Some(Action::InstallFile(t, b.clone())); }
                        }
                    }
                    Choice::Pack { id, .. } => {
                        ui.label(crate::i18n::tr("O launcher receberá o pack e o loader. Se já existir um perfil com o mesmo nome e versão, os arquivos dele poderão ser alterados.", "This installs the pack and loader. An existing profile with the same name and version may be modified."));
                        if ui.button(tr("Confirmar e instalar modpack", "Confirm and install modpack")).clicked() {
                            action = Some(Action::InstallPack(installed_page::PackSource::Modrinth(id.clone())));
                        }
                    }
                }
            } else {
                ui.label(RichText::new(tr("Nenhuma versão selecionada", "No version selected")).color(p.muted));
            }
        });
        if dialog.should_close() { return Some(Action::Close); }
        action
    }
}

impl Project {
    fn supports(&self, t: &desk::Target, q: &Query) -> bool {
        !t.mc.is_empty() && (q.mc.is_empty() || t.mc == q.mc)
            && (q.cf || self.versions.contains(&t.mc))
            && (q.scope()!=MOD || (!t.loader.is_empty() && t.loader!="vanilla"
                && (q.loader.is_empty() || t.loader.eq_ignore_ascii_case(q.loader))
                && (q.cf || self.categories.iter().any(|s| s.eq_ignore_ascii_case(&t.loader)))))
    }
}

impl App {
    pub(super) fn catalog_view(&mut self, ui: &mut Ui) {
        let p = self.pal();
        self.ensure_detection();
        let profiles=&self.detection.as_ref().unwrap().profiles;
        if let Some(item) = self.catalog.draw(ui, &p, &self.versions,profiles) {
            let q=&self.catalog.query;
            let target=self.catalog.target.clone().filter(|_|q.scope()!=PACK);
            let incompatible=target.as_ref().is_some_and(|t|!item.supports(t,q));
            let mut details = Details { item, target, versions: None, error: None, choices: vec![], selected: None };
            if incompatible {
                details.error=Some("Este projeto ou filtro não corresponde ao pack alvo. Altere o pack ou os filtros.".into());
            } else if q.scope()==PACK || details.target.is_some() { details.load(q, ui.ctx()); }
            self.catalog.detail = Some(details);
        }
        if let Some(d) = &mut self.catalog.detail {
            let busy = self.import_pack_rx.is_some() || self.launch_rx.is_some() || self.delete_pack_rx.is_some() || self.desk.is_busy();
            let profiles = self.detection.as_ref().map_or(&[][..], |d| &d.profiles[..]);
            if let Some(action) = d.show(ui.ctx(), &p, &self.catalog.query, profiles, busy) {
                self.catalog.detail = None;
                match action {
                    Action::InstallPack(id) => {
                        self.start_pack_import(id);
                        self.installed_scroll_top = true;
                        self.view = View::Installed;
                    }
                    Action::InstallFile(t, build) => {
                        self.desk.review_catalog_file(t, build);
                        self.view = View::Desk;
                    }
                    Action::Collect(item,target)=>self.kits.open(target,Some(item)),
                    Action::Close => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_filters_are_combined_and_encoded() {
        let mut q = Query { text: "a + b".into(), mc: "1.20.1".into(), loader: "fabric",
            categories: BTreeSet::from(["library", "magic"]), page: 2, ..Default::default() };
        assert!(q.url().contains("query=a%20%2B%20b"));
        assert!(q.url().contains("index=downloads&offset=40"));
        assert_eq!(q.facets(), vec![vec!["project_type:mod"], vec!["versions:1.20.1"],
            vec!["categories:fabric"], vec!["categories:library"], vec!["categories:magic"]]);
        q.switch(1);
        assert_eq!(q.page, 0);
        assert_eq!(q.facets(), vec![vec!["project_type:modpack"], vec!["versions:1.20.1"],
            vec!["categories:fabric"], vec!["categories:magic"]]);
        q.clear_filters();
        assert_eq!(q.facets(), vec![vec!["project_type:modpack"]]);
        assert_eq!(q.text, "a + b");
    }

    #[test]
    fn all_sources_and_target_filters() {
        let t=desk::Target {name:"Teste".into(),mc:"1.21".into(),loader:"NeoForge".into(),..Default::default()};
        let mut c=Catalog::targeted(Some(t),"  demo ".into(),true);
        assert_eq!(c.target.as_ref().unwrap().name,"Teste");
        for (i,kind) in ["mod","modpack","shader","resourcepack"].iter().enumerate() {
            c.query.switch(i);
            assert_eq!(c.query.cf_args(),("demo",Some("1.21"),(i<2).then_some("neoforge"),*kind));
            assert_eq!(c.query.facets()[0][0],format!("project_type:{kind}"));
            assert_eq!(c.query.facets().len(),if i<2 {3} else {2});
        }
        c.calendar_kind("Textura");
        c.query.bind(None);
        assert_eq!(c.query.cf_args(),("demo",None,None,"resourcepack"));
    }

    #[test]
    fn catalog_drops_stale_pages_and_icons() {
        let (pages, rx) = channel();
        let (icons, irx) = channel();
        let mut c = Catalog { pending: Some(rx), icons: Some(irx), ..Default::default() };
        c.request(&egui::Context::default(), true);
        assert!(pages.send(Ok(Page::default())).is_err());
        assert!(icons.send((0, (1, 1, vec![0; 4]))).is_err());
        assert!(c.loading());
    }

    #[test]
    fn catalog_matches_profile_and_explicit_loader() {
        let item = Project { categories: vec!["forge".into(), "fabric".into()],
            versions: vec!["1.20.1".into()], ..Default::default() };
        let mut t = desk::Target { mc: "1.20.1".into(), loader: "fabric".into(), ..Default::default() };
        let q = Query { loader: "fabric", ..Default::default() };
        assert!(item.supports(&t, &q));
        t.loader = "forge".into();
        assert!(!item.supports(&t, &q));
        t.mc = "1.16.5".into();
        assert!(!item.supports(&t, &Query::default()));
    }

    #[test]
    fn catalog_layout_fits_small_and_wide_windows() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let mut c = Catalog { results: Some(Page { total_hits: 14500,
            hits: vec![Project { title: "Long name ".repeat(15), description: "Description ".repeat(40),
                categories: vec!["fabric".into(), "forge".into()], ..Default::default() }; PAGE] }),
            ..Default::default() };
        for width in [616.0, 695.0, 1396.0] {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO,
                Vec2::new(width, 510.0))), ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::new()).show(ctx, |ui| {
                    c.draw(ui, &Palette::for_settings(true, false), &[], &[]);
                    assert!(ui.min_rect().right() <= width + 1.0, "{width} -> {:?}", ui.min_rect());
                });
            });
        }
    }

    #[test]
    #[ignore = "read-only Modrinth network check"]
    fn catalog_online() {
        let mut q = Query::default();
        for index in 0..kinds().len() {
            q.switch(index);
            let page = search(&q).unwrap();
            assert_eq!(page.hits.len(), PAGE);
            assert!(page.hits.windows(2).all(|w| w[0].downloads >= w[1].downloads));
            println!("{} · {} · {}", q.kind(), page.total_hits, page.hits[0].title);
            if q.scope()==PACK { assert!(!pack_versions(&page.hits[0].project_id, &q).unwrap().is_empty()); }
        }
        let q = Query { text: "Sodium".into(), mc: "1.20.1".into(), loader: "fabric",
            categories: BTreeSet::from(["optimization"]), ..Default::default() };
        let page = search(&q).unwrap();
        assert!(page.hits.iter().any(|p| p.title == "Sodium"));
        assert!(page.hits.iter().all(|p| p.categories.iter().any(|s| s == "optimization")
            && p.categories.iter().any(|s| s == "fabric") && p.versions.contains(&q.mc)));
    }
}
