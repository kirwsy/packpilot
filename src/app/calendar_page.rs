//! The "Calendário" page: live-synced with `https://romanbearman.com/`, showing daily new mods,
//! updates, upcoming releases, search across Bearman's catalogue, saved projects, and a detail view
//! with one-click install via the user's own AI.

use crate::i18n::tr;
use super::shell::{bold, draw_icon, fmt_int, loader_color, Icon};
use super::{clipped, format_downloads, App, Palette, View};
use crate::calendar::{
    self, CalendarDay, CalendarEvent, CalendarFeed, CalendarProject, CalendarQuery, ProjectDetail,
    BASE_URL, CATEGORIES, FEED_KINDS, SORTS,
};
use egui::{pos2, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum CalPreset {
    #[default]
    All,
    NewMods,
    Releases,
    Updates,
    Upcoming,
    Saved,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum CalLayout {
    #[default]
    Agenda,
    Week,
}

pub(super) struct CalendarPage {
    pub preset: CalPreset,
    pub layout: CalLayout,
    pub from: String,
    pub selected_day: Option<String>,
    pub kind_filter: String,
    pub category_filter: String,
    pub sort: String,
    pub search_input: String,
    pub active_query: String,
    pub newest_first: bool,
    pub modrinth_only: bool,
    relevant_only: bool,
    pack_dirs: Vec<(String, String)>,
    packs: calendar::PackIndex,
    packs_rx: Option<Receiver<calendar::PackIndex>>,

    pub feed: Option<CalendarFeed>,
    pub loading: bool,
    pub error: Option<String>,
    pub saved_ids: Vec<String>,

    // Active global search (across all Bearman projects, not only current week)
    global_results: Option<Vec<CalendarProject>>,
    global_loading: bool,
    global_error: Option<String>,
    global_rx: Option<Receiver<Result<Vec<CalendarProject>, String>>>,

    // Pagination per day (persistent channel tagged with req_seq so parallel day loads never drop)
    paging_days: HashSet<String>,
    page_tx: Sender<(u64, String, Result<(Vec<CalendarProject>, CalendarDay), String>)>,
    page_rx: Receiver<(u64, String, Result<(Vec<CalendarProject>, CalendarDay), String>)>,

    // Main feed request
    feed_rx: Option<Receiver<(u64, Result<CalendarFeed, String>)>>,
    req_seq: u64,
    initialized: bool,

    // Project detail modal
    detail_open_id: Option<String>,
    detail_seed: Option<CalendarProject>,
    detail_loaded: Option<ProjectDetail>,
    detail_loading: bool,
    detail_error: Option<String>,
    detail_rx: Option<Receiver<(String, Result<ProjectDetail, String>)>>,

    // Async icon texture cache
    icon_tx: Sender<(String, Option<(usize, usize, Vec<u8>)>)>,
    icon_rx: Receiver<(String, Option<(usize, usize, Vec<u8>)>)>,
    icons: HashMap<String, Option<egui::TextureHandle>>,
    icons_requested: HashSet<String>,
    icons_in_flight: usize,
}

impl CalendarPage {
    pub fn new(start_new_mods: bool) -> Self {
        let today = calendar::today_ymd();
        let from = calendar::add_days(&today, -6);
        let saved_ids = calendar::load_saved_ids();
        let cached = if start_new_mods { None } else { calendar::load_cached_feed() };
        let (icon_tx, icon_rx) = channel();
        let (page_tx, page_rx) = channel();
        let mut page = Self {
            preset: if start_new_mods { CalPreset::NewMods } else { CalPreset::All },
            layout: CalLayout::Agenda,
            from,
            selected_day: None,
            kind_filter: if start_new_mods { "Mod".into() } else { String::new() },
            category_filter: String::new(),
            sort: if start_new_mods { "downloads-desc".into() } else { "default".into() },
            search_input: String::new(),
            active_query: String::new(),
            newest_first: true,
            modrinth_only: false,
            relevant_only: false,
            pack_dirs: Vec::new(),
            packs: Default::default(),
            packs_rx: None,
            feed: cached,
            loading: false,
            error: None,
            saved_ids,
            global_results: None,
            global_loading: false,
            global_error: None,
            global_rx: None,
            paging_days: HashSet::new(),
            page_tx,
            page_rx,
            feed_rx: None,
            req_seq: 0,
            initialized: false,
            detail_open_id: None,
            detail_seed: None,
            detail_loaded: None,
            detail_loading: false,
            detail_error: None,
            detail_rx: None,
            icon_tx,
            icon_rx,
            icons: HashMap::new(),
            icons_requested: HashSet::new(),
            icons_in_flight: 0,
        };
        if let Some(feed) = page.feed.clone() {
            let urls = page.ordered_icon_urls(&feed);
            page.request_icons(urls);
        }
        if start_new_mods {
            page.trigger_fetch(false);
        }
        page
    }

    #[cfg(test)]
    pub fn for_test() -> Self {
        let (icon_tx, icon_rx) = channel();
        let (page_tx, page_rx) = channel();
        Self {
            preset: CalPreset::All,
            layout: CalLayout::Agenda,
            from: "2026-12-02".into(),
            selected_day: None,
            kind_filter: String::new(),
            category_filter: String::new(),
            sort: "default".into(),
            search_input: String::new(),
            active_query: String::new(),
            newest_first: true,
            modrinth_only: false,
            relevant_only: false,
            pack_dirs: Vec::new(),
            packs: Default::default(),
            packs_rx: None,
            feed: None,
            loading: false,
            error: None,
            saved_ids: vec![],
            global_results: None,
            global_loading: false,
            global_error: None,
            global_rx: None,
            paging_days: HashSet::new(),
            page_tx,
            page_rx,
            feed_rx: None,
            req_seq: 0,
            initialized: true,
            detail_open_id: None,
            detail_seed: None,
            detail_loaded: None,
            detail_loading: false,
            detail_error: None,
            detail_rx: None,
            icon_tx,
            icon_rx,
            icons: HashMap::new(),
            icons_requested: HashSet::new(),
            icons_in_flight: 0,
        }
    }

    pub fn screenshot_busy(&self) -> bool {
        self.loading || (self.feed.is_none() && self.error.is_none()) || self.icons_in_flight > 0
    }

    pub fn open_with_preset(&mut self, preset: CalPreset) {
        self.apply_preset(preset);
        self.initialized = true;
    }

    pub fn open_project_from_outside(&mut self, proj: CalendarProject) {
        self.open_detail(proj);
    }

    fn current_query(&self, force_refresh: bool) -> CalendarQuery {
        let types: Vec<String> = match self.preset {
            CalPreset::NewMods | CalPreset::Releases => vec!["release".into()],
            CalPreset::Updates => vec!["update".into()],
            CalPreset::Upcoming => vec!["upcoming".into()],
            CalPreset::All | CalPreset::Saved => vec!["release".into(), "update".into(), "upcoming".into()],
        };
        let kinds = if self.kind_filter.is_empty() {
            vec![]
        } else {
            vec![self.kind_filter.clone()]
        };
        let categories = if self.category_filter.is_empty() {
            vec![]
        } else {
            vec![self.category_filter.clone()]
        };
        CalendarQuery {
            from: self.from.clone(),
            query: self.active_query.clone(),
            sort: self.sort.clone(),
            kinds,
            types,
            categories,
            featured: true,
            saved_only: self.preset == CalPreset::Saved,
            saved_ids: self.saved_ids.clone(),
            refresh: force_refresh,
        }
    }

    fn apply_preset(&mut self, preset: CalPreset) {
        self.preset = preset;
        match preset {
            CalPreset::NewMods => {
                self.kind_filter = "Mod".into();
                self.sort = "downloads-desc".into();
            }
            CalPreset::All => {
                self.kind_filter.clear();
                self.sort = "default".into();
            }
            CalPreset::Releases | CalPreset::Updates | CalPreset::Upcoming | CalPreset::Saved => {
                if self.kind_filter == "Mod" && self.sort == "downloads-desc" {
                    self.kind_filter.clear();
                    self.sort = "default".into();
                }
            }
        }
        self.selected_day = None;
        self.trigger_fetch(false);
    }

    pub(super) fn invalidate_packs(&mut self) {
        self.pack_dirs.clear();
        self.packs_rx = None;
        self.packs = Default::default();
    }

    pub fn trigger_fetch(&mut self, force_refresh: bool) {
        if force_refresh { self.invalidate_packs(); }
        self.initialized = true;
        self.req_seq = self.req_seq.wrapping_add(1);
        let seq = self.req_seq;
        let q = self.current_query(force_refresh);
        let cacheable = self.preset == CalPreset::All
            && q.query.is_empty()
            && q.kinds.is_empty()
            && q.categories.is_empty()
            && !q.saved_only;
        let (tx, rx) = channel();
        self.feed_rx = Some(rx);
        self.loading = true;
        self.error = None;
        self.paging_days.clear();
        std::thread::spawn(move || {
            let res = calendar::fetch_feed(&q);
            if cacheable {
                if let Ok(ref feed) = res {
                    calendar::save_cached_feed(feed);
                }
            }
            let _ = tx.send((seq, res));
        });
    }

    fn trigger_day_more(&mut self, day: String, cursor: String) {
        if self.paging_days.contains(&day) {
            return;
        }
        self.paging_days.insert(day.clone());
        let seq = self.req_seq;
        let q = self.current_query(false);
        let tx = self.page_tx.clone();
        std::thread::spawn(move || {
            let res = calendar::fetch_day_page(&q, &day, &cursor);
            let _ = tx.send((seq, day, res));
        });
    }

    fn trigger_global_search(&mut self) {
        let q = self.search_input.trim().to_string();
        self.active_query = q.clone();
        self.trigger_fetch(false);
        if q.chars().count() < 2 {
            self.global_results = None;
            self.global_loading = false;
            self.global_error = None;
            return;
        }
        let (tx, rx) = channel();
        self.global_rx = Some(rx);
        self.global_loading = true;
        self.global_error = None;
        std::thread::spawn(move || {
            let _ = tx.send(calendar::search_projects(&q, 12));
        });
    }

    fn open_detail(&mut self, project: CalendarProject) {
        let id = project.id.clone();
        self.detail_open_id = Some(id.clone());
        self.detail_seed = Some(project);
        self.detail_loaded = None;
        self.detail_loading = true;
        self.detail_error = None;
        let (tx, rx) = channel();
        self.detail_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send((id.clone(), calendar::fetch_project_detail(&id)));
        });
    }

    fn is_saved(&self, id: &str) -> bool {
        self.saved_ids.iter().any(|x| x == id)
    }

    fn toggle_saved(&mut self, id: &str) {
        if let Some(pos) = self.saved_ids.iter().position(|x| x == id) {
            self.saved_ids.remove(pos);
        } else {
            self.saved_ids.push(id.to_string());
        }
        calendar::save_saved_ids(&self.saved_ids);
        if self.preset == CalPreset::Saved {
            self.trigger_fetch(false);
        }
    }

    /// Collect icon URLs in exact on-screen display order (selected day or newest days first)
    /// so top visible cards always load their icons immediately instead of random HashMap order.
    fn ordered_icon_urls(&self, feed: &CalendarFeed) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut days: Vec<&CalendarDay> = feed.days.iter().collect();
        if self.newest_first {
            days.reverse();
        }
        if let Some(sel) = &self.selected_day {
            days.sort_by_key(|d| if &d.date == sel { 0 } else { 1 });
        }
        for day in days {
            for ev in &day.events {
                if let Some(p) = feed.projects.get(&ev.project_id) {
                    if self.modrinth_only && p.is_curseforge_only() {
                        continue;
                    }
                    if let Some(u) = p.resolved_icon_url() {
                        if seen.insert(u.clone()) {
                            out.push(u);
                            if out.len() >= 36 {
                                return out;
                            }
                        }
                    }
                }
            }
        }
        out
    }

    fn request_icons(&mut self, urls: Vec<String>) {
        let room = 24usize.saturating_sub(self.icons_in_flight);
        if room == 0 {
            return;
        }
        let mut to_fetch = Vec::new();
        for u in urls {
            if u.is_empty() || self.icons_requested.contains(&u) {
                continue;
            }
            self.icons_requested.insert(u.clone());
            to_fetch.push(u);
            if to_fetch.len() >= room {
                break;
            }
        }
        if to_fetch.is_empty() {
            return;
        }
        let tx = self.icon_tx.clone();
        self.icons_in_flight += to_fetch.len();
        std::thread::spawn(move || {
            // Small parallel batch (up to 4 threads) so icons pop in rapidly without flooding sockets.
            let chunk_size = (to_fetch.len() + 3) / 4;
            let mut handles = Vec::new();
            for chunk in to_fetch.chunks(chunk_size.max(1)) {
                let batch = chunk.to_vec();
                let tx_c = tx.clone();
                handles.push(std::thread::spawn(move || {
                    for url in batch {
                        let img = calendar::fetch_thumbnail(&url, 96);
                        let _ = tx_c.send((url, img));
                    }
                }));
            }
            for h in handles {
                let _ = h.join();
            }
        });
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.feed_rx {
            if let Ok((seq, res)) = rx.try_recv() {
                self.feed_rx = None;
                if seq == self.req_seq {
                    self.loading = false;
                    match res {
                        Ok(feed) => {
                            let icon_urls = self.ordered_icon_urls(&feed);
                            self.feed = Some(feed);
                            self.error = None;
                            self.request_icons(icon_urls);
                        }
                        Err(e) => {
                            self.error = Some(e);
                        }
                    }
                    ctx.request_repaint();
                }
            }
        }
        while let Ok((seq, day_key, res)) = self.page_rx.try_recv() {
            if seq != self.req_seq {
                continue;
            }
            self.paging_days.remove(&day_key);
            if let (Ok((new_projects, next_day)), Some(feed)) = (res, self.feed.as_mut()) {
                let mut new_urls = Vec::new();
                for p in new_projects {
                    if let Some(u) = p.resolved_icon_url() {
                        new_urls.push(u);
                    }
                    feed.projects.insert(p.id.clone(), p);
                }
                if let Some(existing) = feed.days.iter_mut().find(|d| d.date == day_key) {
                    let seen: HashSet<String> = existing.events.iter().map(|e| e.id.clone()).collect();
                    for ev in next_day.events {
                        if !seen.contains(&ev.id) {
                            existing.events.push(ev);
                        }
                    }
                    existing.offset = next_day.offset;
                    existing.total = next_day.total;
                    existing.next_cursor = next_day.next_cursor;
                }
                self.request_icons(new_urls);
            }
            ctx.request_repaint();
        }
        if let Some(rx) = &self.global_rx {
            if let Ok(res) = rx.try_recv() {
                self.global_rx = None;
                self.global_loading = false;
                match res {
                    Ok(list) => {
                        let urls: Vec<String> = list.iter().filter_map(|p| p.resolved_icon_url()).collect();
                        self.global_results = Some(list);
                        self.global_error = None;
                        self.request_icons(urls);
                    }
                    Err(e) => {
                        self.global_error = Some(e);
                    }
                }
                ctx.request_repaint();
            }
        }
        if let Some(rx) = &self.detail_rx {
            if let Ok((id, res)) = rx.try_recv() {
                self.detail_rx = None;
                if self.detail_open_id.as_deref() == Some(id.as_str()) {
                    self.detail_loading = false;
                    match res {
                        Ok(detail) => {
                            if let Some(u) = detail.project.resolved_icon_url() {
                                self.request_icons(vec![u]);
                            }
                            self.detail_loaded = Some(detail);
                            self.detail_error = None;
                        }
                        Err(e) => {
                            self.detail_error = Some(e);
                        }
                    }
                    ctx.request_repaint();
                }
            }
        }
        let mut got_icon = false;
        while let Ok((url, maybe_img)) = self.icon_rx.try_recv() {
            self.icons_in_flight = self.icons_in_flight.saturating_sub(1);
            let tex = maybe_img.map(|(w, h, rgba)| {
                ctx.load_texture(
                    format!("cal_ico_{url}"),
                    egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba),
                    egui::TextureOptions::LINEAR,
                )
            });
            self.icons.insert(url, tex);
            got_icon = true;
        }
        if got_icon || self.icons_in_flight > 0 || self.loading || self.global_loading || self.detail_loading || !self.paging_days.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
    }
}

enum CalAction {
    OpenDetail(CalendarProject),
    Install(CalendarProject),
    Direct(CalendarProject),
    ToggleSave(String),
    LoadMore(String, String),
    OpenUrl(String),
}

impl App {
    pub(super) fn cal_poll(&mut self, ctx: &egui::Context) {
        self.cal.poll(ctx);
    }

    fn active_mc_and_loader(&self) -> (String, String) {
        if let Some(det) = &self.detection {
            if let Some(pr) = det.profiles.get(self.profile_idx) {
                return (pr.mc_version.clone().unwrap_or_default(), pr.loader.clone());
            }
        }
        (self.settings.mc_version.clone(), self.settings.loader.clone())
    }

    pub(super) fn calendar_view(&mut self, ui: &mut egui::Ui) {
        let active = self.active_mc_and_loader();
        let profiles: Vec<_> = self.detection.iter().flat_map(|d| &d.profiles)
            .map(|p| (p.mods_dir.clone(), p.display_name.clone().unwrap_or_else(|| p.profile_name.clone()))).collect();
        if self.cal.pack_dirs != profiles {
            self.cal.pack_dirs.clone_from(&profiles);
            self.cal.packs = Default::default();
            let (tx, rx) = channel();
            self.cal.packs_rx = Some(rx);
            std::thread::spawn(move || { let _ = tx.send(calendar::PackIndex::scan(profiles)); });
        }
        if let Some(rx) = &self.cal.packs_rx {
            match rx.try_recv() {
                Ok(index) => { self.cal.packs = index; self.cal.packs_rx = None; }
                Err(std::sync::mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(150)),
                Err(_) => self.cal.packs_rx = None,
            }
        }
        ui.horizontal_wrapped(|ui|{
            ui.heading(tr("Descobrir", "Discover"));
            ui.toggle_value(&mut self.cal.relevant_only, tr("Meus packs ou compatíveis", "My packs or compatible"))
                .on_hover_text("Mostra mods instalados em algum pack ou projetos que listam a versão do Minecraft e o loader do perfil ativo.");
            if self.cal.packs_rx.is_some() { ui.spinner(); ui.small(tr("Lendo os packs…", "Reading packs…")); }
            else if ui.small_button(tr("Reler packs", "Reload packs")).clicked() { self.cal.pack_dirs.clear(); }
            if ui.button(tr("Pesquisar e instalar mods", "Find and install mods")).clicked(){let t=self.active_target();self.open_catalog(t,String::new(),false);}
        });
        if !self.cal.initialized {
            self.cal.trigger_fetch(false);
        }
        let p = self.pal();
        let today = calendar::today_ymd();
        let mut actions: Vec<CalAction> = Vec::new();
        let mut missing_icons: Vec<String> = Vec::new();
        let mut need_refetch = false;
        let mut force_refresh = false;
        let mut run_search = false;
        let mut clear_search = false;
        let mut switch_preset: Option<CalPreset> = None;

        egui::ScrollArea::vertical()
            .id_salt("calendar_page_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Leave clean breathing room for the vertical scrollbar so right-aligned controls never clip.
                let avail = (ui.available_width() - 14.0).max(320.0);
                let w = avail.min(1220.0);
                let pad = ((avail - w) / 2.0).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.set_max_width(w);
                        ui.add_space(10.0);

                        // ---- Header card ----
                        let sync_age = self
                            .cal
                            .feed
                            .as_ref()
                            .map(|f| calendar::format_sync_age_pt(f.synced_at_epoch))
                            .unwrap_or_else(|| tr("sincronizando…", "syncing…").into());
                        let total_week = self.cal.feed.as_ref().map(|f| f.total).unwrap_or(0);
                        let card_inner_w = (w - 36.0).max(280.0);

                        egui::Frame::new()
                            .fill(p.soft)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(16)
                            .inner_margin(egui::Margin::symmetric(18, 14))
                            .show(ui, |ui| {
                                ui.set_width(card_inner_w);
                                ui.set_max_width(card_inner_w);

                                // Row 1: Title + sync pill on the left, Sincronizar + Abrir site on the right (zero overlap)
                                ui.horizontal(|ui| {
                                    ui.set_width(card_inner_w);
                                    let g = ui.fonts(|f| f.layout_no_wrap(tr("Calendário de Mods", "Mod calendar").into(), FontId::proportional(21.0), p.text));
                                    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                                    bold(ui.painter(), r.min, g, p.text);
                                    ui.add_space(6.0);
                                    let dot_col = if self.cal.loading {
                                        p.warning
                                    } else if self.cal.error.is_some() {
                                        p.danger
                                    } else {
                                        p.accent
                                    };
                                    let pill_txt = if self.cal.loading {
                                        tr("Sincronizando…", "Syncing…").to_string()
                                    } else if self.cal.error.is_some() {
                                        tr("Offline / erro", "Offline / error").to_string()
                                    } else {
                                        format!("romanbearman.com · {sync_age}")
                                    };
                                    egui::Frame::new()
                                        .fill(p.bg)
                                        .stroke(Stroke::new(1.0_f32, p.border))
                                        .corner_radius(12)
                                        .inner_margin(egui::Margin::symmetric(9, 4))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                let (dr, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                                                ui.painter().circle_filled(dr.center(), 3.5, dot_col);
                                                ui.label(RichText::new(pill_txt).size(11.5).color(p.secondary));
                                            });
                                        });

                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let open_btn = egui::Button::new(RichText::new(tr("Abrir site ↗", "Open site ↗")).size(12.0).color(p.secondary))
                                            .fill(p.bg)
                                            .stroke(Stroke::new(1.0_f32, p.border))
                                            .corner_radius(10)
                                            .min_size(Vec2::new(0.0, 29.0));
                                        if ui.add(open_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                            actions.push(CalAction::OpenUrl(format!("{BASE_URL}/#/calendar")));
                                        }
                                        let sync_btn = egui::Button::new(
                                            RichText::new(if self.cal.loading { tr("Sincronizando…", "Syncing…") } else { tr("Sincronizar", "Sync") })
                                                .size(12.0)
                                                .color(if self.cal.loading { p.muted } else { p.text }),
                                        )
                                        .fill(p.subtle)
                                        .stroke(Stroke::new(1.0_f32, p.border))
                                        .corner_radius(10)
                                        .min_size(Vec2::new(0.0, 29.0));
                                        if ui.add_enabled(!self.cal.loading, sync_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                            force_refresh = true;
                                            need_refetch = true;
                                        }
                                    });
                                });

                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new("Lançamentos de mods novos, atualizações e próximos lançamentos sincronizados ao vivo com o Bearman.")
                                        .size(12.5)
                                        .color(p.muted),
                                );

                                ui.add_space(10.0);

                                // ---- Preset pills (full width, zero overlap with layout toggle) ----
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                                    let saved_label = if self.cal.saved_ids.is_empty() {
                                        tr("★ Salvos", "★ Saved").to_string()
                                    } else {
                                        format!("★ Salvos ({})", self.cal.saved_ids.len())
                                    };
                                    let presets = [
                                        (CalPreset::All, tr("Todos os eventos", "All events").to_string(), false),
                                        (CalPreset::NewMods, tr("• Novos mods", "• New mods").to_string(), true),
                                        (CalPreset::Releases, tr("Lançamentos", "Releases").to_string(), false),
                                        (CalPreset::Updates, tr("Atualizações", "Updates").to_string(), false),
                                        (CalPreset::Upcoming, tr("Em breve", "Upcoming").to_string(), false),
                                        (CalPreset::Saved, saved_label, false),
                                    ];
                                    for (pr, lbl, accent_hint) in presets {
                                        let sel = self.cal.preset == pr;
                                        let (bg, border_c, txt_c) = if sel {
                                            (p.accent_bg, p.accent, p.accent)
                                        } else if accent_hint {
                                            (p.bg, p.accent.gamma_multiply(0.55), p.text)
                                        } else {
                                            (p.bg, p.border, p.secondary)
                                        };
                                        let btn = egui::Button::new(RichText::new(lbl).size(12.5).color(txt_c))
                                            .fill(bg)
                                            .stroke(Stroke::new(1.0_f32, border_c))
                                            .corner_radius(15)
                                            .min_size(Vec2::new(0.0, 29.0));
                                        if ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !sel {
                                            switch_preset = Some(pr);
                                        }
                                    }
                                });
                            });

                        ui.add_space(10.0);

                        // ---- Toolbar Row 1: Date range navigation + Search (never overflows w) ----
                        let through = calendar::add_days(&self.cal.from, 6);
                        let range_txt = calendar::format_range_pt(&self.cal.from, &through);

                        ui.horizontal(|ui| {
                            ui.set_width(w);
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let nav_btn = |ui: &mut egui::Ui, lbl: &str, tip: &str| {
                                let b = egui::Button::new(RichText::new(lbl).size(13.0).color(p.text))
                                    .fill(p.soft)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(9)
                                    .min_size(Vec2::new(30.0, 30.0));
                                ui.add(b).on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                            };
                            if nav_btn(ui, "◀", "Semana anterior (-7 dias)") {
                                self.cal.from = calendar::add_days(&self.cal.from, -7);
                                self.cal.selected_day = None;
                                need_refetch = true;
                            }
                            egui::Frame::new()
                                .fill(p.soft)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(9)
                                .inner_margin(egui::Margin::symmetric(11, 6))
                                .show(ui, |ui| {
                                    ui.label(RichText::new(&range_txt).size(12.5).strong().color(p.text));
                                });
                            if nav_btn(ui, "▶", "Próxima semana (+7 dias)") {
                                self.cal.from = calendar::add_days(&self.cal.from, 7);
                                self.cal.selected_day = None;
                                need_refetch = true;
                            }
                            let today_btn = egui::Button::new(RichText::new(tr("Últimos 7 dias", "Last 7 days")).size(12.0).color(p.secondary))
                                .fill(p.soft)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(9)
                                .min_size(Vec2::new(0.0, 30.0));
                            if ui.add(today_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                self.cal.from = calendar::add_days(&today, -6);
                                self.cal.selected_day = None;
                                need_refetch = true;
                            }

                            ui.add_space(4.0);

                            let has_clear = !self.cal.search_input.is_empty()
                                || !self.cal.active_query.is_empty()
                                || self.cal.global_results.is_some();
                            let right_reserve = if has_clear { 136.0 } else { 70.0 };
                            let search_w = (ui.available_width() - right_reserve).clamp(120.0, 360.0);
                            let te = ui.add_sized(
                                [search_w, 30.0],
                                egui::TextEdit::singleline(&mut self.cal.search_input)
                                    .hint_text(RichText::new(tr("Buscar mod no Bearman…", "Search Bearman for mods…")).color(p.muted))
                                    .margin(egui::Margin::symmetric(10, 6)),
                            );
                            if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                run_search = true;
                            }
                            let go_btn = egui::Button::new(RichText::new(tr("Buscar", "Search")).size(12.0).color(p.text))
                                .fill(p.subtle)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(9)
                                .min_size(Vec2::new(58.0, 30.0));
                            if ui.add(go_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                run_search = true;
                            }
                            if has_clear {
                                let clr = egui::Button::new(RichText::new(tr("Limpar", "Clear")).size(12.0).color(p.muted))
                                    .fill(p.bg)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(9)
                                    .min_size(Vec2::new(56.0, 30.0));
                                if ui.add(clr).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    clear_search = true;
                                }
                            }
                        });

                        ui.add_space(6.0);

                        // ---- Toolbar Row 2: Filters + Só Modrinth toggle + Lista/Semana switcher ----
                        ui.horizontal(|ui| {
                            ui.set_width(w);
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.spacing_mut().interact_size.y = 27.0;
                            ui.spacing_mut().button_padding.x = if w < 650.0 { 6.0 } else { 9.0 };

                            // Kind filter combo
                            let kind_label = FEED_KINDS
                                .iter()
                                .find(|(k, _)| *k == self.cal.kind_filter)
                                .map(|(_, l)| calendar_label(l))
                                .unwrap_or(tr("Todos os tipos", "All types"));
                            let prev_kind = self.cal.kind_filter.clone();
                            egui::ComboBox::from_id_salt("cal_kind_combo")
                                .width(114.0)
                                .selected_text(RichText::new(kind_label).size(12.0))
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut self.cal.kind_filter, String::new(), tr("Todos os tipos", "All types"));
                                    for (id, lbl) in FEED_KINDS {
                                        ui.selectable_value(&mut self.cal.kind_filter, (*id).to_string(), calendar_label(lbl));
                                    }
                                });
                            if self.cal.kind_filter != prev_kind {
                                if self.cal.preset == CalPreset::NewMods && self.cal.kind_filter != "Mod" {
                                    self.cal.preset = CalPreset::Releases;
                                }
                                need_refetch = true;
                            }

                            // Category filter combo
                            let cat_label = CATEGORIES
                                .iter()
                                .find(|(k, _)| *k == self.cal.category_filter)
                                .map(|(_, l)| calendar_label(l))
                                .unwrap_or(tr("Todas as categorias", "All categories"));
                            let prev_cat = self.cal.category_filter.clone();
                            egui::ComboBox::from_id_salt("cal_cat_combo")
                                .width(146.0)
                                .selected_text(RichText::new(cat_label).size(12.0))
                                .show_ui(ui, |ui| {
                                    for (id, lbl) in CATEGORIES {
                                        ui.selectable_value(&mut self.cal.category_filter, (*id).to_string(), calendar_label(lbl));
                                    }
                                });
                            if self.cal.category_filter != prev_cat {
                                need_refetch = true;
                            }

                            // Sort combo
                            let sort_label = SORTS
                                .iter()
                                .find(|(k, _)| *k == self.cal.sort)
                                .map(|(_, l)| calendar_label(l))
                                .unwrap_or(tr("Padrão Bearman", "Bearman default"));
                            let prev_sort = self.cal.sort.clone();
                            egui::ComboBox::from_id_salt("cal_sort_combo")
                                .width(126.0)
                                .selected_text(RichText::new(sort_label).size(12.0))
                                .show_ui(ui, |ui| {
                                    for (id, lbl) in SORTS {
                                        ui.selectable_value(&mut self.cal.sort, (*id).to_string(), calendar_label(lbl));
                                    }
                                });
                            if self.cal.sort != prev_sort {
                                need_refetch = true;
                            }

                            // 1-click "Só Modrinth" source filter
                            let mr_on = self.cal.modrinth_only;
                            let mr_btn = egui::Button::new(
                                RichText::new(tr("Só Modrinth", "Modrinth only")).size(12.0).color(if mr_on { p.accent } else { p.secondary }),
                            )
                            .fill(if mr_on { p.accent_bg } else { p.soft })
                            .stroke(Stroke::new(1.0_f32, if mr_on { p.accent } else { p.border }))
                            .corner_radius(9)
                            .min_size(Vec2::new(0.0, 27.0));
                            if ui
                                .add(mr_btn)
                                .on_hover_text("Mostrar apenas projetos disponíveis diretamente no Modrinth")
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                self.cal.modrinth_only = !self.cal.modrinth_only;
                            }

                            // Right-aligned Lista / Semana layout toggle (always visible, zero overlap)
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                for (lay, lbl) in [(CalLayout::Week, tr("Semana", "Week")), (CalLayout::Agenda, tr("Lista", "List"))] {
                                    let sel = self.cal.layout == lay;
                                    let btn = egui::Button::new(
                                        RichText::new(lbl).size(12.0).color(if sel { p.accent } else { p.secondary }),
                                    )
                                    .fill(if sel { p.accent_bg } else { p.soft })
                                    .stroke(Stroke::new(1.0_f32, if sel { p.accent_bg } else { p.border }))
                                    .corner_radius(8)
                                    .min_size(Vec2::new(58.0, 27.0));
                                    if ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                        self.cal.layout = lay;
                                    }
                                }
                            });
                        });

                        ui.add_space(10.0);

                        // ---- Global catalogue search results strip (when user searched) ----
                        if self.cal.global_loading {
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new().color(p.accent));
                                ui.label(RichText::new("Buscando em todo o catálogo do Bearman…").size(12.5).color(p.muted));
                            });
                            ui.add_space(8.0);
                        } else if let Some(results_all) = self.cal.global_results.clone() {
                            let results: Vec<CalendarProject> = results_all
                                .into_iter()
                                .filter(|pr| (!self.cal.modrinth_only || !pr.is_curseforge_only()) && (!self.cal.relevant_only || !self.cal.packs.badges(pr, &active).is_empty()))
                                .collect();
                            if !results.is_empty() {
                                egui::Frame::new()
                                    .fill(p.soft)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(14)
                                    .inner_margin(egui::Margin::symmetric(14, 12))
                                    .show(ui, |ui| {
                                        ui.set_width(w - 28.0);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "Catálogo Bearman para \"{}\" ({} encontrados)",
                                                    self.cal.active_query,
                                                    results.len()
                                                ))
                                                .size(13.5)
                                                .strong()
                                                .color(p.text),
                                            );
                                            ui.label(RichText::new("· clique para detalhes ou instalar").size(12.0).color(p.muted));
                                        });
                                        ui.add_space(8.0);
                                        let cols = if w >= 920.0 { 3 } else if w >= 580.0 { 2 } else { 1 };
                                        let card_w = (w - 28.0 - (cols - 1) as f32 * 10.0) / cols as f32;
                                        for row in results.chunks(cols) {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 10.0;
                                                for proj in row {
                                                    let icon_u = proj.resolved_icon_url();
                                                    if let Some(ref u) = icon_u {
                                                        if !self.cal.icons_requested.contains(u) {
                                                            missing_icons.push(u.clone());
                                                        }
                                                    }
                                                    let tex = icon_u.as_deref().and_then(|u| self.cal.icons.get(u)).and_then(|o| o.as_ref());
                                                    let saved = self.cal.is_saved(&proj.id);
                                                    let ev_stub = CalendarEvent {
                                                        id: proj.id.clone(),
                                                        project_id: proj.id.clone(),
                                                        date: proj.published.get(..10).unwrap_or("").to_string(),
                                                        event_type: "release".into(),
                                                        ..Default::default()
                                                    };
                                                    if let Some(act) = draw_project_card(ui, proj, &self.cal.packs.badges(proj, &active), &ev_stub, tex, card_w, saved, &p, false) {
                                                        actions.push(act);
                                                    }
                                                }
                                            });
                                            ui.add_space(6.0);
                                        }
                                    });
                                ui.add_space(10.0);
                            }
                        }

                        // ---- Error notice ----
                        if let Some(err) = self.cal.error.clone() {
                            egui::Frame::new()
                                .fill(p.danger.gamma_multiply(0.14))
                                .stroke(Stroke::new(1.0_f32, p.danger.gamma_multiply(0.55)))
                                .corner_radius(12)
                                .inner_margin(egui::Margin::symmetric(14, 10))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(format!("Não consegui sincronizar com romanbearman.com: {err}")).size(12.5).color(p.text));
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if ui.button(tr("Tentar de novo", "Retry")).clicked() {
                                                need_refetch = true;
                                            }
                                        });
                                    });
                                });
                            ui.add_space(8.0);
                        }

                        // ---- 7-day selector strip (overview of every day in the week!) ----
                        let days_meta: Vec<(String, usize)> = if let Some(feed) = &self.cal.feed {
                            feed.days.iter().map(|d| (d.date.clone(), d.total)).collect()
                        } else {
                            (0..7).map(|i| (calendar::add_days(&self.cal.from, i), 0)).collect()
                        };
                        let strip_gap = 6.0;
                        let cell_w = ((w - strip_gap * 6.0) / 7.0).max(66.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = strip_gap;
                            for (date, count) in &days_meta {
                                let is_today = date == &today;
                                let is_sel = self.cal.selected_day.as_deref() == Some(date.as_str());
                                let (rect, resp) = ui.allocate_exact_size(Vec2::new(cell_w, 58.0), Sense::click());
                                let painter = ui.painter();
                                let (fill, stroke_c) = if is_sel {
                                    (p.accent_bg, p.accent)
                                } else if is_today {
                                    (p.subtle, p.accent.gamma_multiply(0.65))
                                } else if resp.hovered() {
                                    (p.subtle, p.border_focus)
                                } else {
                                    (p.soft, p.border)
                                };
                                painter.rect(rect, CornerRadius::same(11), fill, Stroke::new(1.0_f32, stroke_c), StrokeKind::Inside);
                                let wd = calendar::weekday_short_pt(date);
                                let day_num = date.get(8..10).unwrap_or(date);
                                let top_lbl = if is_today { format!("{wd} · Hoje") } else { wd.to_string() };
                                painter.text(
                                    pos2(rect.center().x, rect.min.y + 13.0),
                                    Align2::CENTER_CENTER,
                                    top_lbl,
                                    FontId::proportional(10.5),
                                    if is_sel || is_today { p.accent } else { p.muted },
                                );
                                let num_g = ui.fonts(|f| f.layout_no_wrap(day_num.to_string(), FontId::proportional(16.0), p.text));
                                bold(painter, pos2(rect.center().x - num_g.size().x / 2.0, rect.min.y + 21.0), num_g, p.text);
                                let count_txt = if *count == 0 {
                                    "—".to_string()
                                } else if *count >= 1000 {
                                    format!("{:.1}K", *count as f64 / 1000.0)
                                } else {
                                    fmt_int(*count)
                                };
                                painter.text(
                                    pos2(rect.center().x, rect.max.y - 10.0),
                                    Align2::CENTER_CENTER,
                                    count_txt,
                                    FontId::proportional(10.5),
                                    if *count > 0 { p.secondary } else { p.muted },
                                );
                                let tip = format!(
                                    "{}\n{} evento(s) — clique para {}",
                                    calendar::format_day_full_pt(date),
                                    fmt_int(*count),
                                    if is_sel { tr("mostrar toda a semana", "show full week") } else { tr("focar só neste dia", "focus on this day") }
                                );
                                if resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    if is_sel {
                                        self.cal.selected_day = None;
                                    } else {
                                        self.cal.selected_day = Some(date.clone());
                                    }
                                }
                            }
                        });

                        ui.add_space(10.0);

                        // ---- Summary line ----
                        ui.horizontal(|ui| {
                            ui.set_width(w);
                            let mode_desc = match self.cal.preset {
                                CalPreset::NewMods => tr("novos mods", "new mods"),
                                CalPreset::Releases => tr("lançamentos", "releases"),
                                CalPreset::Updates => tr("atualizações", "updates"),
                                CalPreset::Upcoming => tr("em breve", "upcoming"),
                                CalPreset::Saved => tr("projetos salvos", "saved projects"),
                                CalPreset::All => tr("eventos no calendário", "calendar events"),
                            };
                            let mr_suffix = if self.cal.modrinth_only { " (filtro: só Modrinth)" } else { "" };
                            if let Some(sel) = self.cal.selected_day.clone() {
                                let day_total = self
                                    .cal
                                    .feed
                                    .as_ref()
                                    .and_then(|f| f.days.iter().find(|d| d.date == sel))
                                    .map(|d| d.total)
                                    .unwrap_or(0);
                                ui.label(
                                    RichText::new(format!(
                                        "{} — {} {}{}",
                                        calendar::format_day_full_pt(&sel),
                                        fmt_int(day_total),
                                        mode_desc,
                                        mr_suffix
                                    ))
                                    .size(13.0)
                                    .strong()
                                    .color(p.text),
                                );
                                let all_btn = egui::Button::new(RichText::new(tr("Mostrar semana toda", "Show full week")).size(11.5).color(p.accent))
                                    .fill(p.accent_bg)
                                    .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.5)))
                                    .corner_radius(10);
                                if ui.add(all_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    self.cal.selected_day = None;
                                }
                            } else {
                                ui.label(
                                    RichText::new(format!("{} {} nesta semana{}", fmt_int(total_week), mode_desc, mr_suffix))
                                        .size(13.0)
                                        .color(p.secondary),
                                );
                            }
                            if self.cal.loading {
                                ui.add_space(8.0);
                                ui.add(egui::Spinner::new().size(14.0).color(p.accent));
                            }
                            if self.cal.selected_day.is_none() {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let lbl = if self.cal.newest_first {
                                        tr("Ordem: Mais recentes", "Order: Newest")
                                    } else {
                                        tr("Ordem: Mais antigos", "Order: Oldest")
                                    };
                                    let b = egui::Button::new(RichText::new(lbl).size(11.5).color(p.muted))
                                        .fill(p.bg)
                                        .stroke(Stroke::NONE);
                                    if ui.add(b).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                        self.cal.newest_first = !self.cal.newest_first;
                                    }
                                });
                            }
                        });

                        ui.add_space(8.0);

                        // ---- Feed content ----
                        if let Some(feed) = self.cal.feed.clone() {
                            let mut visible_days: Vec<CalendarDay> = feed
                                .days
                                .iter()
                                .filter(|d| {
                                    if let Some(sel) = &self.cal.selected_day {
                                        &d.date == sel
                                    } else {
                                        self.cal.layout == CalLayout::Week || d.total > 0 || !d.events.is_empty()
                                    }
                                })
                                .cloned()
                                .collect();

                            if self.cal.layout == CalLayout::Agenda && self.cal.newest_first {
                                visible_days.reverse();
                            }

                            if visible_days.is_empty() {
                                egui::Frame::new()
                                    .fill(p.soft)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(14)
                                    .inner_margin(egui::Margin::symmetric(20, 28))
                                    .show(ui, |ui| {
                                        ui.set_width(w - 40.0);
                                        ui.vertical_centered(|ui| {
                                            let msg = if self.cal.preset == CalPreset::Saved && self.cal.saved_ids.is_empty() {
                                                "Você ainda não salvou nenhum mod no calendário. Toque na estrela ★ em qualquer mod para salvar."
                                            } else if self.cal.preset == CalPreset::Upcoming {
                                                "Nenhum lançamento futuro anunciado nesta semana. Tente avançar a semana com ▶ ou ver Novos mods."
                                            } else {
                                                "Nenhum projeto encontrado com estes filtros nesta semana."
                                            };
                                            ui.label(RichText::new(msg).size(13.5).color(p.secondary));
                                            ui.add_space(8.0);
                                            if self.cal.preset != CalPreset::NewMods {
                                                let b = egui::Button::new(RichText::new(tr("Ver Novos mods da semana", "View this week's new mods")).size(12.5).color(p.accent))
                                                    .fill(p.accent_bg)
                                                    .stroke(Stroke::new(1.0_f32, p.accent))
                                                    .corner_radius(10);
                                                if ui.add(b).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                                    switch_preset = Some(CalPreset::NewMods);
                                                }
                                            }
                                        });
                                    });
                            } else if self.cal.layout == CalLayout::Week && self.cal.selected_day.is_none() {
                                // Side-by-side Bearman week columns (real vertical column per day + horizontal scroll).
                                let col_w = 268.0_f32;
                                egui::ScrollArea::horizontal()
                                    .id_salt("cal_week_horiz")
                                    .max_width(w)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        ui.horizontal_top(|ui| {
                                            ui.spacing_mut().item_spacing.x = 10.0;
                                            let ordered: Vec<&CalendarDay> = if self.cal.newest_first {
                                                visible_days.iter().rev().collect()
                                            } else {
                                                visible_days.iter().collect()
                                            };
                                            for day in ordered {
                                                let is_today = day.date == today;
                                                let day_items: Vec<(&CalendarEvent, &CalendarProject)> = day
                                                    .events
                                                    .iter()
                                                    .filter_map(|ev| feed.projects.get(&ev.project_id).map(|pr| (ev, pr)))
                                                    .filter(|(_, pr)| (!self.cal.modrinth_only || !pr.is_curseforge_only()) && (!self.cal.relevant_only || !self.cal.packs.badges(pr, &active).is_empty()))
                                                    .collect();
                                                egui::Frame::new()
                                                    .fill(p.soft)
                                                    .stroke(Stroke::new(1.0_f32, if is_today { p.accent.gamma_multiply(0.6) } else { p.border }))
                                                    .corner_radius(14)
                                                    .inner_margin(egui::Margin::symmetric(10, 10))
                                                    .show(ui, |ui| {
                                                        // Explicit vertical column inside horizontal_top so cards stack vertically!
                                                        ui.vertical(|ui| {
                                                            ui.set_width(col_w);
                                                            ui.set_max_width(col_w);
                                                            ui.horizontal(|ui| {
                                                                ui.set_width(col_w);
                                                                let head = format!(
                                                                    "{} {}",
                                                                    calendar::weekday_short_pt(&day.date),
                                                                    calendar::format_day_short_pt(&day.date)
                                                                );
                                                                ui.label(RichText::new(head).size(13.5).strong().color(if is_today { p.accent } else { p.text }));
                                                                if is_today {
                                                                    ui.label(RichText::new(tr("HOJE", "TODAY")).size(10.0).strong().color(p.accent));
                                                                }
                                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                                    ui.label(RichText::new(fmt_int(day.total)).size(11.5).color(p.muted));
                                                                });
                                                            });
                                                            ui.add_space(6.0);
                                                            if day_items.is_empty() {
                                                                let empty_lbl = if self.cal.relevant_only {
                                                                    "Nenhum resultado com estes filtros"
                                                                } else if self.cal.modrinth_only && !day.events.is_empty() {
                                                                    "Sem mods do Modrinth nesta página"
                                                                } else {
                                                                    tr("Sem lançamentos", "No releases")
                                                                };
                                                                ui.label(RichText::new(empty_lbl).size(12.0).color(p.muted));
                                                            } else {
                                                                for (ev, proj) in &day_items {
                                                                    let icon_u = proj.resolved_icon_url();
                                                                    if let Some(ref u) = icon_u {
                                                                        if !self.cal.icons_requested.contains(u) {
                                                                            missing_icons.push(u.clone());
                                                                        }
                                                                    }
                                                                    let tex = icon_u
                                                                        .as_deref()
                                                                        .and_then(|u| self.cal.icons.get(u))
                                                                        .and_then(|o| o.as_ref());
                                                                    let saved = self.cal.is_saved(&proj.id);
                                                                    if let Some(act) = draw_project_card(ui, proj, &self.cal.packs.badges(proj, &active), ev, tex, col_w, saved, &p, true) {
                                                                        actions.push(act);
                                                                    }
                                                                    ui.add_space(6.0);
                                                                }
                                                            }
                                                            if let Some(cursor) = &day.next_cursor {
                                                                let loading_more = self.cal.paging_days.contains(&day.date);
                                                                let rem = day.total.saturating_sub(day.events.len());
                                                                let lbl = if loading_more {
                                                                    tr("Carregando…", "Loading…").into()
                                                                } else {
                                                                    format!("Carregar mais ({} restantes)", fmt_int(rem))
                                                                };
                                                                let b = egui::Button::new(RichText::new(lbl).size(11.5).color(p.secondary))
                                                                    .fill(p.bg)
                                                                    .stroke(Stroke::new(1.0_f32, p.border))
                                                                    .corner_radius(9)
                                                                    .min_size(Vec2::new(col_w, 28.0));
                                                                if ui.add_enabled(!loading_more, b).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                                                    actions.push(CalAction::LoadMore(day.date.clone(), cursor.clone()));
                                                                }
                                                            }
                                                        });
                                                    });
                                            }
                                        });
                                    });
                            } else {
                                // Clean Agenda / Day grid (2 or 3 rich cards per row under each day header).
                                let cols = if w >= 1020.0 { 3 } else if w >= 600.0 { 2 } else { 1 };
                                let card_w = (w - (cols - 1) as f32 * 10.0) / cols as f32;

                                for day in &visible_days {
                                    let items: Vec<(&CalendarEvent, &CalendarProject)> = day
                                        .events
                                        .iter()
                                        .filter_map(|ev| feed.projects.get(&ev.project_id).map(|pr| (ev, pr)))
                                        .filter(|(_, pr)| (!self.cal.modrinth_only || !pr.is_curseforge_only()) && (!self.cal.relevant_only || !self.cal.packs.badges(pr, &active).is_empty()))
                                        .collect();

                                    let is_today = day.date == today;
                                    ui.horizontal(|ui| {
                                        let day_title = calendar::format_day_full_pt(&day.date);
                                        let g = ui.fonts(|f| f.layout_no_wrap(day_title, FontId::proportional(15.5), p.text));
                                        let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                                        bold(ui.painter(), r.min, g, p.text);
                                        if is_today {
                                            ui.add_space(4.0);
                                            egui::Frame::new()
                                                .fill(p.accent_bg)
                                                .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.6)))
                                                .corner_radius(8)
                                                .inner_margin(egui::Margin::symmetric(7, 2))
                                                .show(ui, |ui| {
                                                    ui.label(RichText::new(tr("Hoje", "Today")).size(11.0).strong().color(p.accent));
                                                });
                                        }
                                        ui.add_space(6.0);
                                        let count_str = if self.cal.relevant_only {
                                            format!("{} com os filtros atuais", items.len())
                                        } else if self.cal.modrinth_only {
                                            format!("{} no Modrinth (de {} carregados)", fmt_int(items.len()), fmt_int(day.events.len()))
                                        } else {
                                            format!("mostrando {} de {}", fmt_int(day.events.len()), fmt_int(day.total))
                                        };
                                        ui.label(RichText::new(count_str).size(12.0).color(p.muted));
                                    });
                                    ui.add_space(6.0);

                                    if items.is_empty() && self.cal.relevant_only {
                                        ui.small(crate::i18n::tr("Nenhum projeto nesta página corresponde aos filtros.", "No projects on this page match your filters."));
                                    } else if items.is_empty() && self.cal.modrinth_only {
                                        ui.label(RichText::new("Nenhum projeto do Modrinth nesta página — use \"Carregar mais\" ou desative \"Só Modrinth\".").size(12.0).color(p.muted));
                                        ui.add_space(6.0);
                                    } else {
                                        for chunk in items.chunks(cols) {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 10.0;
                                                for (ev, proj) in chunk {
                                                    let icon_u = proj.resolved_icon_url();
                                                    if let Some(ref u) = icon_u {
                                                        if !self.cal.icons_requested.contains(u) {
                                                            missing_icons.push(u.clone());
                                                        }
                                                    }
                                                    let tex = icon_u
                                                        .as_deref()
                                                        .and_then(|u| self.cal.icons.get(u))
                                                        .and_then(|o| o.as_ref());
                                                    let saved = self.cal.is_saved(&proj.id);
                                                    if let Some(act) = draw_project_card(ui, proj, &self.cal.packs.badges(proj, &active), ev, tex, card_w, saved, &p, false) {
                                                        actions.push(act);
                                                    }
                                                }
                                            });
                                            ui.add_space(8.0);
                                        }
                                    }

                                    if let Some(cursor) = &day.next_cursor {
                                        let loading_more = self.cal.paging_days.contains(&day.date);
                                        let rem = day.total.saturating_sub(day.events.len());
                                        let lbl = if loading_more {
                                            tr("Carregando mais projetos…", "Loading more projects…").into()
                                        } else {
                                            format!("Carregar mais de {} (+20 · {} restantes)", calendar::format_day_short_pt(&day.date), fmt_int(rem))
                                        };
                                        let b = egui::Button::new(RichText::new(lbl).size(12.0).color(p.secondary))
                                            .fill(p.soft)
                                            .stroke(Stroke::new(1.0_f32, p.border))
                                            .corner_radius(10)
                                            .min_size(Vec2::new(0.0, 30.0));
                                        if ui.add_enabled(!loading_more, b).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                            actions.push(CalAction::LoadMore(day.date.clone(), cursor.clone()));
                                        }
                                    }
                                    ui.add_space(16.0);
                                }
                            }
                        } else if self.cal.loading {
                            ui.add_space(40.0);
                            ui.vertical_centered(|ui| {
                                ui.add(egui::Spinner::new().size(28.0).color(p.accent));
                                ui.add_space(10.0);
                                ui.label(RichText::new("Sincronizando calendário de mods com romanbearman.com…").size(14.0).color(p.secondary));
                            });
                        }

                        ui.add_space(20.0);
                    });
                });
            });

        // Enqueue any visible card icons not fetched yet (respecting in-flight limit).
        if !missing_icons.is_empty() {
            self.cal.request_icons(missing_icons);
        }

        // ---- Project detail modal ----
        self.calendar_detail_modal(ui.ctx(), &p, &mut actions);

        // ---- Apply deferred state updates & actions ----
        if let Some(pr) = switch_preset {
            self.cal.apply_preset(pr);
        } else if clear_search {
            self.cal.search_input.clear();
            self.cal.active_query.clear();
            self.cal.global_results = None;
            self.cal.global_error = None;
            self.cal.trigger_fetch(false);
        } else if run_search {
            self.cal.trigger_global_search();
        } else if need_refetch {
            self.cal.trigger_fetch(force_refresh);
        }

        for act in actions {
            match act {
                CalAction::OpenDetail(proj) => self.cal.open_detail(proj),
                CalAction::Direct(proj) => {
                    self.cal.detail_open_id=None;
                    self.open_catalog_project(&proj);
                }
                CalAction::Install(proj) => {
                    let (mc, loader) = self.active_mc_and_loader();
                    let prompt = proj.install_prompt(&mc, &loader);
                    self.cal.detail_open_id = None;
                    self.go_home();
                    self.main_draft();
                    if !self.input.is_empty(){self.input.push('\n');}
                    self.input.push_str(&prompt);
                }
                CalAction::ToggleSave(id) => self.cal.toggle_saved(&id),
                CalAction::LoadMore(day, cursor) => self.cal.trigger_day_more(day, cursor),
                CalAction::OpenUrl(url) => {
                    if !url.is_empty() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    }
                }
            }
        }
    }

    fn calendar_detail_modal(&mut self, ctx: &egui::Context, p: &Palette, actions: &mut Vec<CalAction>) {
        let Some(open_id) = self.cal.detail_open_id.clone() else { return };
        let Some(seed) = self.cal.detail_seed.clone() else { return };
        let proj = self
            .cal
            .detail_loaded
            .as_ref()
            .map(|d| d.project.clone())
            .unwrap_or(seed);
        let saved = self.cal.is_saved(&proj.id);
        let badges = self.cal.packs.badges(&proj, &self.active_mc_and_loader());

        // Interactive dim backdrop: blocks click-through and closes modal on outside click.
        let screen = ctx.screen_rect();
        let mut keep_open = true;
        egui::Area::new(egui::Id::new("cal_modal_dim"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha(135));
                if resp.clicked() {
                    keep_open = false;
                }
            });

        let max_w = (screen.width() - 60.0).clamp(420.0, 680.0);
        let max_h = (screen.height() - 64.0).clamp(360.0, 620.0);

        egui::Window::new(&proj.title)
            .id(egui::Id::new(("cal_detail_win", &open_id)))
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(max_w, max_h))
            .frame(
                egui::Frame::new()
                    .fill(p.bg)
                    .stroke(Stroke::new(1.0_f32, p.border_focus))
                    .corner_radius(16)
                    .inner_margin(egui::Margin::same(18)),
            )
            .show(ctx, |ui| {
                // Header row: icon + title + author + close button
                ui.horizontal(|ui| {
                    let (icon_r, _) = ui.allocate_exact_size(Vec2::splat(52.0), Sense::hover());
                    let tex = proj
                        .resolved_icon_url()
                        .and_then(|u| self.cal.icons.get(&u))
                        .and_then(|o| o.as_ref());
                    draw_project_icon(ui.painter(), icon_r, &proj.title, tex, p, 11);

                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        let g = clipped(ui, &proj.title, 18.0, p.text, max_w - 130.0, 1, false);
                        let (tr, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                        bold(ui.painter(), tr.min, g, p.text);
                        let mut meta = vec![calendar_label(proj.kind_pt()).to_string()];
                        if !proj.author.is_empty() {
                            meta.push(format!("por {}", proj.author));
                        }
                        meta.push(proj.source_label().to_string());
                        if let Some(dl) = proj.downloads {
                            meta.push(format!("{} downloads", format_downloads(dl)));
                        }
                        ui.label(RichText::new(meta.join(" · ")).size(12.5).color(p.muted));
                        for label in &badges {
                            ui.label(RichText::new(label).color(p.accent).background_color(p.accent_bg));
                        }
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        let (cr, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(cr, CornerRadius::same(7), p.subtle);
                        }
                        draw_icon(ui.painter(), cr.center(), Icon::Close, if resp.hovered() { p.text } else { p.muted });
                        if resp.on_hover_text(tr("Fechar", "Close")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            keep_open = false;
                        }
                    });
                });

                ui.add_space(12.0);

                // Action buttons
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                    if matches!(proj.kind_pt(),"Mod"|"Modpack"|"Shader"|"Textura") && ui.button(tr("Ver versões compatíveis", "View compatible versions")).clicked(){
                        actions.push(CalAction::Direct(proj.clone()));
                    }
                    let install_btn = egui::Button::new(RichText::new(tr("Pedir à IA", "Ask AI")).size(13.0).strong().color(p.on_accent))
                        .fill(p.accent)
                        .stroke(Stroke::NONE)
                        .corner_radius(10)
                        .min_size(Vec2::new(0.0, 32.0));
                    if ui.add(install_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        actions.push(CalAction::Install(proj.clone()));
                    }

                    let save_lbl = if saved { tr("★ Salvo", "★ Saved") } else { tr("☆ Salvar", "☆ Save") };
                    let save_btn = egui::Button::new(RichText::new(save_lbl).size(12.5).color(if saved { p.warning } else { p.secondary }))
                        .fill(p.soft)
                        .stroke(Stroke::new(1.0_f32, if saved { p.warning.gamma_multiply(0.6) } else { p.border }))
                        .corner_radius(10)
                        .min_size(Vec2::new(0.0, 32.0));
                    if ui.add(save_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        actions.push(CalAction::ToggleSave(proj.id.clone()));
                    }

                    if !proj.url.is_empty() {
                        let site_lbl = format!("Abrir no {} ↗", proj.source_label());
                        let site_btn = egui::Button::new(RichText::new(site_lbl).size(12.5).color(p.secondary))
                            .fill(p.soft)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(10)
                            .min_size(Vec2::new(0.0, 32.0));
                        if ui.add(site_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            actions.push(CalAction::OpenUrl(proj.url.clone()));
                        }
                    }

                    let bm_btn = egui::Button::new(RichText::new(tr("Ver no Bearman ↗", "View on Bearman ↗")).size(12.5).color(p.secondary))
                        .fill(p.soft)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(10)
                        .min_size(Vec2::new(0.0, 32.0));
                    if ui.add(bm_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        actions.push(CalAction::OpenUrl(proj.bearman_url()));
                    }
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);

                // Scrollable body + versions + metadata
                egui::ScrollArea::vertical()
                    .id_salt("cal_detail_body_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // Loaders & MC versions chips
                        if !proj.loaders.is_empty() || !proj.versions.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                                for loader in &proj.loaders {
                                    let lc = loader_color(&loader.to_ascii_lowercase());
                                    egui::Frame::new()
                                        .fill(lc.gamma_multiply(0.16))
                                        .stroke(Stroke::new(1.0_f32, lc.gamma_multiply(0.45)))
                                        .corner_radius(7)
                                        .inner_margin(egui::Margin::symmetric(8, 3))
                                        .show(ui, |ui| {
                                            ui.label(RichText::new(loader).size(11.5).color(lc));
                                        });
                                }
                                for ver in proj.versions.iter().take(8) {
                                    egui::Frame::new()
                                        .fill(p.soft)
                                        .stroke(Stroke::new(1.0_f32, p.border))
                                        .corner_radius(7)
                                        .inner_margin(egui::Margin::symmetric(7, 3))
                                        .show(ui, |ui| {
                                            ui.label(RichText::new(ver).size(11.0).color(p.secondary));
                                        });
                                }
                            });
                            ui.add_space(10.0);
                        }

                        if !proj.published.is_empty() || !proj.updated.is_empty() || !proj.license.is_empty() {
                            let mut dates = Vec::new();
                            if proj.published.len() >= 10 {
                                dates.push(format!("Publicado em {}", calendar::format_day_full_pt(&proj.published[..10])));
                            }
                            if proj.updated.len() >= 10 {
                                dates.push(format!("Atualizado em {}", calendar::format_day_short_pt(&proj.updated[..10])));
                            }
                            if !proj.license.is_empty() {
                                dates.push(format!("Licença: {}", proj.license));
                            }
                            ui.label(RichText::new(dates.join(" · ")).size(12.0).color(p.muted));
                            ui.add_space(6.0);
                        }
                        if !proj.categories.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                                for cat in proj.categories.iter().take(6) {
                                    let lbl = CATEGORIES.iter().find(|(k, _)| k.eq_ignore_ascii_case(cat)).map(|(_, l)| calendar_label(l)).unwrap_or(cat.as_str());
                                    egui::Frame::new()
                                        .fill(p.soft)
                                        .stroke(Stroke::new(1.0_f32, p.border_soft))
                                        .corner_radius(6)
                                        .inner_margin(egui::Margin::symmetric(7, 2))
                                        .show(ui, |ui| {
                                            ui.label(RichText::new(lbl).size(10.5).color(p.muted));
                                        });
                                }
                            });
                            ui.add_space(8.0);
                        }

                        if self.cal.detail_loading {
                            ui.label(RichText::new(&proj.description).size(13.0).color(p.secondary));
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new().size(15.0).color(p.accent));
                                ui.label(RichText::new("Carregando descrição completa e versões do Bearman…").size(12.0).color(p.muted));
                            });
                        } else if let Some(detail) = &self.cal.detail_loaded {
                            if !detail.body_text.is_empty() {
                                ui.label(RichText::new(tr("Sobre este projeto", "About this project")).size(13.5).strong().color(p.text));
                                ui.add_space(4.0);
                                let shown: String = detail.body_text.chars().take(3500).collect();
                                ui.label(RichText::new(shown).size(12.5).color(p.secondary));
                                ui.add_space(12.0);
                            }

                            if !detail.versions.is_empty() {
                                ui.label(RichText::new(tr("Versões recentes", "Recent versions")).size(13.5).strong().color(p.text));
                                ui.add_space(6.0);
                                for ver in detail.versions.iter().take(8) {
                                    egui::Frame::new()
                                        .fill(p.soft)
                                        .stroke(Stroke::new(1.0_f32, p.border_soft))
                                        .corner_radius(10)
                                        .inner_margin(egui::Margin::symmetric(10, 7))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                let name = if !ver.title.is_empty() { &ver.title } else { &ver.number };
                                                ui.label(RichText::new(name).size(12.5).strong().color(p.text));
                                                if !ver.channel.is_empty() && !ver.channel.eq_ignore_ascii_case("release") {
                                                    let ch_col = if ver.channel.eq_ignore_ascii_case("beta") { p.warning } else { p.danger };
                                                    egui::Frame::new()
                                                        .fill(ch_col.gamma_multiply(0.16))
                                                        .corner_radius(5)
                                                        .inner_margin(egui::Margin::symmetric(5, 1))
                                                        .show(ui, |ui| {
                                                            ui.label(RichText::new(ver.channel.to_uppercase()).size(9.5).color(ch_col));
                                                        });
                                                }
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if !ver.url.is_empty() {
                                                        if ui
                                                            .add(egui::Button::new(RichText::new(tr("Arquivo ↗", "File ↗")).size(11.0).color(p.accent)).frame(false))
                                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                            .clicked()
                                                        {
                                                            actions.push(CalAction::OpenUrl(ver.url.clone()));
                                                        }
                                                    }
                                                    if ver.date.len() >= 10 {
                                                        ui.label(RichText::new(calendar::format_day_short_pt(&ver.date[..10])).size(11.0).color(p.muted));
                                                    }
                                                });
                                            });
                                            let mut sub = Vec::new();
                                            if !ver.loaders.is_empty() {
                                                sub.push(ver.loaders.join(", "));
                                            }
                                            if !ver.game_versions.is_empty() {
                                                sub.push(format!("MC {}", ver.game_versions.iter().take(4).cloned().collect::<Vec<_>>().join(", ")));
                                            }
                                            if !sub.is_empty() {
                                                ui.label(RichText::new(sub.join(" · ")).size(11.5).color(p.muted));
                                            }
                                        });
                                    ui.add_space(4.0);
                                }
                            }
                        } else {
                            ui.label(RichText::new(&proj.description).size(13.0).color(p.secondary));
                            if let Some(err) = &self.cal.detail_error {
                                ui.add_space(6.0);
                                ui.label(RichText::new(format!("Detalhes completos indisponíveis agora: {err}")).size(11.5).color(p.muted));
                            }
                        }

                        // Extra links (source / wiki / issues / discord)
                        let links: Vec<(&str, &str)> = [
                            (tr("Código-fonte", "Source code"), proj.source.as_str()),
                            ("Wiki", proj.wiki.as_str()),
                            ("Issues", proj.issues.as_str()),
                            ("Discord", proj.discord.as_str()),
                        ]
                        .into_iter()
                        .filter(|(_, u)| !u.is_empty())
                        .collect();
                        if !links.is_empty() {
                            ui.add_space(10.0);
                            ui.horizontal_wrapped(|ui| {
                                for (lbl, url) in links {
                                    let b = egui::Button::new(RichText::new(format!("{lbl} ↗")).size(11.5).color(p.secondary))
                                        .fill(p.soft)
                                        .stroke(Stroke::new(1.0_f32, p.border))
                                        .corner_radius(8);
                                    if ui.add(b).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                        actions.push(CalAction::OpenUrl(url.to_string()));
                                    }
                                }
                            });
                        }
                    });
            });

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            keep_open = false;
        }
        if !keep_open {
            self.cal.detail_open_id = None;
            self.cal.detail_seed = None;
            self.cal.detail_loaded = None;
        }
    }

    /// Compact "Novos mods da semana" section shown on the Home screen (below Populares no Modrinth).
    pub(super) fn home_new_mods_section(&mut self, ui: &mut egui::Ui, width: f32, compact: bool, p: &Palette) -> Option<String> {
        let mut picked = None;
        let mut open_calendar = false;
        let mut open_project: Option<CalendarProject> = None;

        // Section header with "Abrir calendário" link (text + painter arrow) on the right
        let (hrect, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::hover());
        let title_g = ui.fonts(|f| f.layout_no_wrap(tr("Novos mods da semana", "New mods this week").into(), FontId::proportional(17.0), p.text));
        let tw = title_g.size().x;
        bold(ui.painter(), pos2(hrect.min.x, hrect.center().y - title_g.size().y / 2.0), title_g, p.text);
        let note_max = (width - tw - 172.0).max(40.0);
        let note_g = clipped(ui, "sincronizado com romanbearman.com", 12.5, p.muted, note_max, 1, false);
        ui.painter().galley(pos2(hrect.min.x + tw + 12.0, hrect.center().y - note_g.size().y / 2.0 + 1.5), note_g, p.muted);

        let link_g = ui.fonts(|f| f.layout_no_wrap(tr("Abrir calendário", "Open calendar").into(), FontId::proportional(12.5), p.accent));
        let arrow_w = 9.0_f32;
        let content_w = link_g.size().x + 4.0 + arrow_w;
        let link_r = Rect::from_min_size(
            pos2(hrect.max.x - content_w - 16.0, hrect.center().y - 12.0),
            Vec2::new(content_w + 16.0, 24.0),
        );
        let link_resp = ui.interact(link_r, ui.id().with("home_open_calendar"), Sense::click());
        if link_resp.hovered() {
            ui.painter().rect_filled(link_r, CornerRadius::same(8), p.accent_bg);
        }
        let text_x = link_r.min.x + 8.0;
        let text_h = link_g.size().y;
        let text_w = link_g.size().x;
        ui.painter().galley(pos2(text_x, link_r.center().y - text_h / 2.0), link_g, p.accent);
        // Arrow drawn with the painter (the font has no arrow glyph)
        let arrow_stroke = Stroke::new(1.5_f32, p.accent);
        let ax0 = text_x + text_w + 4.0;
        let ax1 = ax0 + arrow_w;
        let ay = link_r.center().y;
        ui.painter().line_segment([pos2(ax0, ay), pos2(ax1, ay)], arrow_stroke);
        ui.painter().line_segment([pos2(ax1, ay), pos2(ax1 - 3.5, ay - 3.5)], arrow_stroke);
        ui.painter().line_segment([pos2(ax1, ay), pos2(ax1 - 3.5, ay + 3.5)], arrow_stroke);
        if link_resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            open_calendar = true;
        }

        ui.add_space(8.0);

        if self.new_mods.is_empty() {
            let (r, resp) = ui.allocate_exact_size(Vec2::new(width, 52.0), Sense::click());
            ui.painter().rect(r, CornerRadius::same(12), p.soft, Stroke::new(1.0_f32, p.border), StrokeKind::Inside);
            let msg = if self.new_mods_rx.is_some() {
                "Carregando mods novos do calendário Bearman…"
            } else {
                "Clique para abrir o calendário sincronizado com romanbearman.com"
            };
            ui.painter().text(r.center(), Align2::CENTER_CENTER, msg, FontId::proportional(13.0), p.muted);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                open_calendar = true;
            }
        } else {
            let cols = if width >= 860.0 { 4 } else { 2 };
            let cw = (width - (cols - 1) as f32 * 12.0) / cols as f32;
            let list = &self.new_mods;
            let card_h = if compact { 152.0 } else { 160.0 };
            for (r_idx, chunk) in list.chunks(cols).enumerate() {
                if r_idx > 0 {
                    ui.add_space(12.0);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    for (c_idx, item) in chunk.iter().enumerate() {
                        let tex = self.new_mods_tex.get(r_idx * cols + c_idx).and_then(|t| t.as_ref());
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(cw, card_h), Sense::click());
                        let hovered = resp.hovered();
                        let painter = ui.painter();
                        painter.rect(
                            rect,
                            CornerRadius::same(12),
                            if hovered { p.subtle } else { p.soft },
                            Stroke::new(1.0_f32, if hovered { p.border_focus } else { p.border }),
                            StrokeKind::Inside,
                        );
                        let icon_r = Rect::from_min_size(rect.min + Vec2::splat(16.0), Vec2::splat(40.0));
                        draw_project_icon(painter, icon_r, &item.project.title, tex, p, 6);

                        let text_x = rect.min.x + 68.0;
                        let title_g = clipped(ui, &item.project.title, 14.0, p.text, (cw - 84.0).max(50.0), 1, false);
                        bold(painter, pos2(text_x, rect.min.y + 16.0), title_g, p.text);

                        // Quiet meta line: short date + downloads, no badge and no green
                        let mut meta = calendar::format_day_short_pt(&item.date);
                        if let Some(dl) = item.project.downloads {
                            if dl > 0 {
                                meta = format!("{} · {}", meta, format_downloads(dl));
                            }
                        }
                        let meta_g = clipped(ui, &meta, 11.5, p.muted, (cw - 84.0).max(50.0), 1, false);
                        painter.galley(pos2(text_x, rect.min.y + 36.0), meta_g, p.muted);

                        let desc_g = clipped(ui, &item.project.description, 12.0, p.secondary, cw - 32.0, 2, false);
                        painter.galley(pos2(rect.min.x + 16.0, icon_r.max.y + 12.0), desc_g, p.secondary);

                        let mut lx = rect.min.x + 16.0;
                        let ly = rect.max.y - 16.0 - 18.0;
                        for loader in item.project.loaders.iter().take(3) {
                            let lg = clipped(ui, loader, 11.0, p.muted, cw, 1, false);
                            let chip_w = lg.size().x + 16.0;
                            if lx + chip_w > rect.max.x - 16.0 {
                                break;
                            }
                            let chip = Rect::from_min_size(pos2(lx, ly), Vec2::new(chip_w, 18.0));
                            painter.rect(chip, CornerRadius::same(6), p.bg, Stroke::new(1.0_f32, p.border_soft), StrokeKind::Inside);
                            painter.galley(pos2(chip.min.x + 8.0, chip.center().y - lg.size().y / 2.0), lg, p.muted);
                            lx += chip_w + 8.0;
                        }

                        let tip = format!("{}\nClique para ver detalhes ou instalar", item.project.title);
                        if resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            if ui.input(|i| i.modifiers.shift) {
                                let (mc, loader) = self.active_mc_and_loader();
                                picked = Some(item.project.install_prompt(&mc, &loader));
                            } else {
                                open_project = Some(item.project.clone());
                            }
                        }
                    }
                });
            }
        }

        if let Some(proj) = open_project {
            self.cal.open_with_preset(CalPreset::NewMods);
            self.cal.open_project_from_outside(proj);
            self.view = View::Calendar;
        } else if open_calendar {
            self.cal.open_with_preset(CalPreset::NewMods);
            self.view = View::Calendar;
        }
        picked
    }
}

fn draw_project_icon(
    painter: &egui::Painter,
    rect: Rect,
    title: &str,
    tex: Option<&egui::TextureHandle>,
    p: &Palette,
    radius: u8,
) {
    painter.rect_filled(rect, CornerRadius::same(radius), p.subtle);
    if let Some(t) = tex {
        painter.image(t.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    } else {
        let ch: String = title.trim().chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "M".into());
        painter.text(rect.center(), Align2::CENTER_CENTER, ch, FontId::proportional(rect.height() * 0.44), p.secondary);
    }
}

fn event_badge_colors(event_type: &str, p: &Palette) -> (Color32, Color32) {
    match event_type {
        "release" => (p.accent_bg, p.accent),
        "update" => (Color32::from_rgba_unmultiplied(59, 130, 246, 36), p.info),
        "upcoming" => (Color32::from_rgba_unmultiplied(245, 158, 11, 36), p.warning),
        "placement" => (Color32::from_rgba_unmultiplied(234, 179, 8, 40), p.warning),
        _ => (p.subtle, p.secondary),
    }
}

/// Renders one project card in either compact (Week column) or rich (Agenda grid) style.
fn draw_project_card(
    ui: &mut egui::Ui,
    proj: &CalendarProject,
    badges: &[String],
    ev: &CalendarEvent,
    tex: Option<&egui::TextureHandle>,
    width: f32,
    saved: bool,
    p: &Palette,
    compact_col: bool,
) -> Option<CalAction> {
    let mut act = None;
    let card_h = if compact_col { 108.0 } else { 134.0 } + 20.0 * badges.len() as f32;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, card_h), Sense::click());
    let hovered = resp.hovered();

    // Reserve bottom-right quick buttons before painting so hover highlights stay crisp
    let install_w = if compact_col { 64.0 } else { 72.0 };
    let install_r = Rect::from_min_size(pos2(rect.max.x - 10.0 - install_w, rect.max.y - 30.0), Vec2::new(install_w, 22.0));
    let star_r = Rect::from_min_size(pos2(install_r.min.x - 28.0, rect.max.y - 30.0), Vec2::new(22.0, 22.0));

    let install_resp = ui.interact(install_r, ui.id().with(("cal_inst", &ev.id, &proj.id)), Sense::click());
    let star_resp = ui.interact(star_r, ui.id().with(("cal_star", &ev.id, &proj.id)), Sense::click());

    let painter = ui.painter();
    let card_bg = if compact_col {
        if hovered { p.subtle } else { p.bg }
    } else if hovered {
        p.subtle
    } else {
        p.soft
    };
    painter.rect(
        rect,
        CornerRadius::same(12),
        card_bg,
        Stroke::new(1.0_f32, if hovered { p.border_focus } else { p.border }),
        StrokeKind::Inside,
    );

    let icon_sz = if compact_col { 34.0 } else { 42.0 };
    let icon_r = Rect::from_min_size(pos2(rect.min.x + 11.0, rect.min.y + 11.0), Vec2::splat(icon_sz));
    draw_project_icon(painter, icon_r, &proj.title, tex, p, 8);

    // Event badge in top-right corner
    let badge_lbl = if ev.featured { tr("★ Destaque", "★ Featured") } else { calendar_label(ev.type_label_pt()) };
    let (badge_bg, badge_fg) = if ev.featured {
        event_badge_colors("placement", p)
    } else {
        event_badge_colors(&ev.event_type, p)
    };
    let bg_g = ui.fonts(|f| f.layout_no_wrap(badge_lbl.into(), FontId::proportional(10.5), badge_fg));
    let bw = bg_g.size().x + 12.0;
    let badge_r = Rect::from_min_size(pos2(rect.max.x - 10.0 - bw, rect.min.y + 10.0), Vec2::new(bw, 18.0));
    painter.rect_filled(badge_r, CornerRadius::same(6), badge_bg);
    painter.galley(pos2(badge_r.min.x + 6.0, badge_r.center().y - bg_g.size().y / 2.0), bg_g, badge_fg);

    // Title + subtitle (author, kind, downloads)
    let tx = icon_r.max.x + 9.0;
    let title_max_w = (badge_r.min.x - tx - 6.0).max(40.0);
    let title_g = clipped(ui, &proj.title, if compact_col { 13.0 } else { 14.0 }, p.text, title_max_w, 1, false);
    bold(painter, pos2(tx, rect.min.y + 11.0), title_g, p.text);

    let mut sub_parts = vec![calendar_label(proj.kind_pt()).to_string()];
    if !proj.author.is_empty() {
        sub_parts.push(proj.author.clone());
    }
    if let Some(dl) = proj.downloads {
        if dl > 0 {
            sub_parts.push(format_downloads(dl));
        }
    }
    let sub_g = clipped(ui, &sub_parts.join(" · "), 11.0, p.muted, (rect.max.x - tx - 10.0).max(40.0), 1, false);
    painter.galley(pos2(tx, rect.min.y + if compact_col { 29.0 } else { 32.0 }), sub_g, p.muted);

    // Description (2 lines in Agenda, 1 line in Week column)
    let desc_y = icon_r.max.y + 8.0;
    let desc_rows = if compact_col { 1 } else { 2 };
    let desc_text = if !proj.description.is_empty() {
        proj.description.as_str()
    } else if !ev.version.is_empty() {
        ev.version.as_str()
    } else {
        "Clique para abrir detalhes e versões."
    };
    let desc_g = clipped(ui, desc_text, if compact_col { 11.5 } else { 12.0 }, p.secondary, (width - 22.0).max(60.0), desc_rows, false);
    painter.galley(pos2(rect.min.x + 11.0, desc_y), desc_g, p.secondary);

    for (i, label) in badges.iter().rev().enumerate() {
        let y = rect.max.y - 53.0 - i as f32 * 20.0;
        let g = clipped(ui, label, 11.0, p.accent, (width - 34.0).max(40.0), 1, false);
        let r = Rect::from_min_size(pos2(rect.min.x + 11.0, y), Vec2::new(g.size().x + 12.0, 18.0));
        painter.rect_filled(r, CornerRadius::same(5), p.accent_bg);
        painter.galley(pos2(r.min.x + 6.0, y + 2.0), g, p.accent);
    }

    // Bottom left: source tag + loader chips (stopping cleanly before the star button)
    let mut cx = rect.min.x + 11.0;
    let cy = rect.max.y - 28.0;
    let limit_x = star_r.min.x - 6.0;

    let src_lbl = proj.source_label();
    let src_col = if src_lbl == "Modrinth" { p.accent } else { p.warning };
    let sg = clipped(ui, src_lbl, 10.0, src_col, 80.0, 1, false);
    let sw = sg.size().x + 10.0;
    if cx + sw <= limit_x {
        let sr = Rect::from_min_size(pos2(cx, cy), Vec2::new(sw, 18.0));
        painter.rect_filled(sr, CornerRadius::same(5), src_col.gamma_multiply(0.15));
        painter.galley(pos2(sr.min.x + 5.0, sr.center().y - sg.size().y / 2.0), sg, src_col);
        cx += sw + 5.0;
    }
    for loader in proj.loaders.iter().take(2) {
        let lg = clipped(ui, loader, 10.0, p.muted, 80.0, 1, false);
        let lw = lg.size().x + 10.0;
        if cx + lw > limit_x {
            break;
        }
        let lr = Rect::from_min_size(pos2(cx, cy), Vec2::new(lw, 18.0));
        painter.rect(lr, CornerRadius::same(5), p.bg, Stroke::new(1.0_f32, p.border_soft), StrokeKind::Inside);
        painter.galley(pos2(lr.min.x + 5.0, lr.center().y - lg.size().y / 2.0), lg, p.muted);
        cx += lw + 4.0;
    }

    // Star bookmark button
    let star_col = if saved { p.warning } else if star_resp.hovered() { p.text } else { p.muted };
    if star_resp.hovered() || saved {
        painter.rect_filled(
            star_r,
            CornerRadius::same(6),
            if saved { p.warning.gamma_multiply(0.16) } else { p.subtle },
        );
    }
    painter.text(star_r.center(), Align2::CENTER_CENTER, if saved { "★" } else { "☆" }, FontId::proportional(13.0), star_col);

    // Quick "Instalar" button
    let inst_bg = if install_resp.hovered() { p.accent } else { p.accent_bg };
    let inst_fg = if install_resp.hovered() { p.on_accent } else { p.accent };
    painter.rect(install_r, CornerRadius::same(7), inst_bg, Stroke::new(1.0_f32, p.accent.gamma_multiply(0.55)), StrokeKind::Inside);
    painter.text(install_r.center(), Align2::CENTER_CENTER, tr("Instalar", "Install"), FontId::proportional(11.0), inst_fg);

    if star_resp.on_hover_text(if saved { tr("Remover dos salvos", "Remove from saved") } else { tr("Salvar nos favoritos", "Save to favorites") }).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        act = Some(CalAction::ToggleSave(proj.id.clone()));
    } else if install_resp.on_hover_text(if matches!(proj.kind_pt(),"Mod"|"Modpack"|"Shader"|"Textura") {tr("Revisar versões e escolher o pack", "Review versions and choose a pack")}else{tr("Preparar um pedido à IA", "Prepare an AI request")}).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        act = Some(if matches!(proj.kind_pt(),"Mod"|"Modpack"|"Shader"|"Textura") {CalAction::Direct(proj.clone())} else {CalAction::Install(proj.clone())});
    } else if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        act = Some(CalAction::OpenDetail(proj.clone()));
    }
    act
}

fn calendar_label(label: &str) -> &str {
    let en = match label {
        "Texturas" => "Textures",
        "Mundos" => "Worlds",
        "Novos" => "New",
        "Atualizações" => "Updates",
        "Em breve" => "Upcoming",
        "Padrão Bearman" => "Bearman default",
        "Mais baixados" => "Most downloaded",
        "Menos baixados" => "Least downloaded",
        "Todas as categorias" => "All categories",
        "Aventura e RPG" => "Adventure & RPG",
        "Tecnologia" => "Technology",
        "Magia" => "Magic",
        "Desempenho" => "Performance",
        "Geração de mundo" => "World generation",
        "Utilidades e QoL" => "Utilities & QoL",
        "Combate e Equipamentos" => "Combat & equipment",
        "Decoração e Visual" => "Decorations & visuals",
        "Comida" => "Food",
        "Terror" => "Horror",
        "Criaturas e Mobs" => "Creatures & mobs",
        "Biomas" => "Biomes",
        "Dimensões" => "Dimensions",
        "Estruturas" => "Structures",
        "Armazenamento" => "Storage",
        "Mapa e Info" => "Map & info",
        "Correções" => "Fixes",
        "API e Bibliotecas" => "APIs & libraries",
        "Servidor" => "Server",
        "Outros" => "Other",
        "Textura" => "Texture",
        "Mundo" => "World",
        "Novo" => "New",
        "Atualização" => "Update",
        "Destaque" => "Featured",
        "Evento" => "Event",
        _ => return label,
    };
    tr(label, en)
}
