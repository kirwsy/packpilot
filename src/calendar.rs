//! Live sync with the Bearman Minecraft release calendar (`https://romanbearman.com/`):
//! fetches daily new mods, updates, upcoming releases, project details, versions, and global search.

use crate::http;
use crate::storage;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Read;

pub const BASE_URL: &str = "https://romanbearman.com";

/// Project kinds accepted by `romanbearman.com/api/calendar-feed` (`kinds` query param).
pub const FEED_KINDS: &[(&str, &str)] = &[
    ("Mod", "Mods"),
    ("Modpack", "Modpacks"),
    ("Shader", "Shaders"),
    ("Resource pack", "Texturas"),
    ("Data pack", "Data packs"),
    ("World", "Mundos"),
    ("Plugin", "Plugins"),
];

/// Event types accepted by `romanbearman.com/api/calendar-feed` (`types` query param).
#[allow(dead_code)]
pub const EVENT_TYPES: &[(&str, &str)] = &[
    ("release", "Novos"),
    ("update", "Atualizações"),
    ("upcoming", "Em breve"),
];

/// Sort orders accepted by `romanbearman.com/api/calendar-feed` (`sort` query param).
pub const SORTS: &[(&str, &str)] = &[
    ("default", "Padrão Bearman"),
    ("downloads-desc", "Mais baixados"),
    ("downloads-asc", "Menos baixados"),
    ("title-asc", "A–Z"),
    ("title-desc", "Z–A"),
];

/// Categories supported by `romanbearman.com` (official slugs + Portuguese labels).
pub const CATEGORIES: &[(&str, &str)] = &[
    ("", "Todas as categorias"),
    ("adventure-rpg", "Aventura e RPG"),
    ("technology", "Tecnologia"),
    ("magic", "Magia"),
    ("performance", "Desempenho"),
    ("world-gen", "Geração de mundo"),
    ("utility-qol", "Utilidades e QoL"),
    ("armor-tools-weapons", "Combate e Equipamentos"),
    ("cosmetic", "Decoração e Visual"),
    ("food", "Comida"),
    ("horror", "Terror"),
    ("mobs", "Criaturas e Mobs"),
    ("biomes", "Biomas"),
    ("dimensions", "Dimensões"),
    ("structures", "Estruturas"),
    ("storage", "Armazenamento"),
    ("map-information", "Mapa e Info"),
    ("redstone", "Redstone"),
    ("bug-fixes", "Correções"),
    ("api-library", "API e Bibliotecas"),
    ("addons", "Addons"),
    ("server-utility", "Servidor"),
    ("miscellaneous", "Outros"),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarQuery {
    /// Start date (`YYYY-MM-DD`) of the 7-day calendar window.
    pub from: String,
    pub query: String,
    pub sort: String,
    /// Empty = all kinds (`Mod`, `Modpack`, `Resource pack`, `Shader`, `Data pack`, `World`, `Plugin`).
    pub kinds: Vec<String>,
    /// Event kinds: `release`, `update`, `upcoming`.
    pub types: Vec<String>,
    /// Category slugs (empty = all).
    pub categories: Vec<String>,
    pub featured: bool,
    pub saved_only: bool,
    pub saved_ids: Vec<String>,
    pub refresh: bool,
}

impl CalendarQuery {
    /// Default 7-day rolling window ending today, showing new releases, updates, and upcoming.
    #[allow(dead_code)]
    pub fn default_recent() -> Self {
        let today = today_ymd();
        Self {
            from: add_days(&today, -6),
            query: String::new(),
            sort: "default".into(),
            kinds: vec![],
            types: vec!["release".into(), "update".into(), "upcoming".into()],
            categories: vec![],
            featured: true,
            saved_only: false,
            saved_ids: vec![],
            refresh: false,
        }
    }

    /// 7-day window focused specifically on newly released mods (most downloaded first).
    pub fn new_mods_recent() -> Self {
        let today = today_ymd();
        Self {
            from: add_days(&today, -6),
            query: String::new(),
            sort: "downloads-desc".into(),
            kinds: vec!["Mod".into()],
            types: vec!["release".into()],
            categories: vec![],
            featured: true,
            saved_only: false,
            saved_ids: vec![],
            refresh: false,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CalendarProject {
    pub id: String,
    #[serde(default)]
    pub alternate_project_ids: Vec<String>,
    #[serde(default)]
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub kind_id: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub cover: String,
    #[serde(default)]
    pub loaders: Vec<String>,
    #[serde(default)]
    pub versions: Vec<String>,
    #[serde(default)]
    pub downloads: Option<u64>,
    #[serde(default)]
    pub featured: bool,
    #[serde(default)]
    pub published: String,
    #[serde(default)]
    pub updated: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub wiki: String,
    #[serde(default)]
    pub issues: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub discord: String,
}

#[derive(Default)]
pub struct PackIndex {
    projects: HashMap<String, Vec<String>>,
    names: HashMap<String, Vec<String>>,
}

fn normalized(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

impl PackIndex {
    pub fn scan(profiles: Vec<(String, String)>) -> Self {
        let mut index = Self::default();
        let mut visited = HashSet::new();
        for (dir, pack) in profiles {
            if dir.is_empty() || !visited.insert(dir.clone()) { continue; }
            let mods = std::path::Path::new(&dir);
            let Ok(files) = std::fs::read_dir(mods) else { continue };
            // Some launchers retain the Modrinth index. Only trust entries still present.
            let mut projects = HashMap::new();
            if let Some(manifest) = mods.parent().and_then(|root| std::fs::File::open(root.join("modrinth.index.json")).ok())
                .and_then(|f| serde_json::from_reader::<_, Value>(f.take(16 * 1024 * 1024)).ok()) {
                for entry in manifest["files"].as_array().into_iter().flatten() {
                    let Some(file) = entry["path"].as_str().and_then(|s| s.strip_prefix("mods/")) else { continue };
                    if let Some(id) = entry["downloads"].as_array().into_iter().flatten().filter_map(Value::as_str)
                        .find_map(crate::modrinth::extract_modrinth_project_id_from_url) {
                        projects.insert(file.to_owned(), id);
                    }
                }
            }
            for entry in files.flatten() {
                let file = entry.file_name().to_string_lossy().into_owned();
                if !file.to_ascii_lowercase().ends_with(".jar") || !entry.path().is_file() { continue; }
                if let Some(id) = projects.remove(&file) {
                    index.projects.entry(id).or_default().push(pack.clone());
                }
                if let Some(meta) = crate::health::read_jar_meta(&entry.path()) {
                    for id in meta.mod_ids {
                        let key = normalized(&id);
                        if !key.is_empty() { index.names.entry(key).or_default().push(pack.clone()); }
                    }
                }
            }
        }
        index
    }

    pub fn badges(&self, project: &CalendarProject, active: &(String, String)) -> Vec<String> {
        let mut labels = Vec::new();
        let matches = project.modrinth_id().and_then(|id| self.projects.get(id))
            .or_else(|| self.names.get(&normalized(&project.slug)))
            .or_else(|| self.names.get(&normalized(&project.title)));
        if let Some(packs) = matches {
            let mut names = packs.clone();
            names.sort();
            names.dedup();
            labels.push(format!("No seu pack ({})", names.join(", ")));
        }
        let (mc, loader) = active;
        if !mc.is_empty() && !loader.is_empty() && project.versions.contains(mc)
            && project.loaders.iter().any(|s| s.eq_ignore_ascii_case(loader)) {
            labels.push(format!("Compatível ({mc} · {})", normalize_loader_label(loader)));
        }
        labels
    }
}

#[cfg(test)]
mod matching_tests {
    use super::*;

    #[test]
    fn identifies_installed_projects_and_requires_both_compatibility_fields() {
        let mut index = PackIndex::default();
        index.projects.insert("Ab12".into(), vec!["A".into()]);
        index.names.insert("clothconfig".into(), vec!["B".into(), "C".into()]);
        let mut project = CalendarProject {
            id: "cf:123".into(), alternate_project_ids: vec!["mr:Ab12".into()],
            loaders: vec!["NeoForge".into()], versions: vec!["1.21.1".into()], ..Default::default()
        };
        let active = ("1.21.1".into(), "neoforge".into());
        assert_eq!(index.badges(&project, &active), ["No seu pack (A)", "Compatível (1.21.1 · NeoForge)"]);
        project.alternate_project_ids.clear();
        project.slug = "cloth-config".into();
        assert_eq!(index.badges(&project, &("1.21".into(), "neoforge".into())), ["No seu pack (B, C)"]);
        project.slug.clear();
        project.title = "Cloth Config".into();
        assert_eq!(index.badges(&project, &("1.21.1".into(), "forge".into())), ["No seu pack (B, C)"]);
        project.title.clear();
        project.loaders.clear();
        assert!(index.badges(&project, &active).is_empty());
    }
}

impl CalendarProject {
    pub fn source_label(&self) -> &'static str {
        if self.id.starts_with("mr:") || self.modrinth_id().is_some() {
            "Modrinth"
        } else if self.id.starts_with("cf:") {
            "CurseForge"
        } else {
            "Bearman"
        }
    }

    pub fn is_curseforge_only(&self) -> bool {
        self.id.starts_with("cf:") && self.modrinth_id().is_none()
    }

    /// Returns a Modrinth slug or project ID if this project is hosted on or mirrored to Modrinth.
    pub fn modrinth_id(&self) -> Option<&str> {
        if let Some(rest) = self.id.strip_prefix("mr:") {
            if !rest.is_empty() {
                return Some(rest);
            }
        }
        for alt in &self.alternate_project_ids {
            if let Some(rest) = alt.strip_prefix("mr:") {
                if !rest.is_empty() {
                    return Some(rest);
                }
            }
        }
        None
    }

    pub fn bearman_url(&self) -> String {
        format!("{BASE_URL}/#/project/{}", http::url_encode(&self.id))
    }

    pub fn resolved_icon_url(&self) -> Option<String> {
        resolve_media_url(&self.icon)
    }

    #[allow(dead_code)]
    pub fn resolved_cover_url(&self) -> Option<String> {
        resolve_media_url(&self.cover).or_else(|| self.resolved_icon_url())
    }

    pub fn kind_pt(&self) -> &'static str {
        match self.kind_id.as_str() {
            "modpack" => "Modpack",
            "shader" => "Shader",
            "resourcepack" => "Textura",
            "datapack" => "Data pack",
            "world" => "Mundo",
            "plugin" => "Plugin",
            _ => match self.kind.as_str() {
                "Modpack" => "Modpack",
                "Shader" => "Shader",
                "Resource pack" => "Textura",
                "Data pack" => "Data pack",
                "World" => "Mundo",
                "Plugin" => "Plugin",
                _ => "Mod",
            },
        }
    }

    /// Build a rich prompt so the user's own AI can find & install this project on the active instance.
    pub fn install_prompt(&self, mc_version: &str, loader: &str) -> String {
        let what = match self.kind_id.as_str() {
            "modpack" => "o modpack",
            "shader" => "o shader",
            "resourcepack" => "o pacote de textura",
            "datapack" => "o data pack",
            _ => "o mod",
        };
        let mut parts = vec![format!("Instale {} \"{}\"", what, self.title.trim())];
        if let Some(mr) = self.modrinth_id() {
            parts.push(format!("(Modrinth: {mr})"));
        } else if let Some(cf) = crate::curseforge::parse_cf_id(&self.id) {
            parts.push(format!("(CurseForge ID: {cf}, sem chave de API)"));
        } else if !self.slug.is_empty() {
            parts.push(format!("(slug: {}, origem: {})", self.slug, self.source_label()));
        }
        if !self.loaders.is_empty() {
            parts.push(format!("— loaders: {}", self.loaders.join(", ")));
        }
        if !mc_version.trim().is_empty() || !loader.trim().is_empty() {
            let mut ctx = vec![];
            if !mc_version.trim().is_empty() {
                ctx.push(format!("MC {}", mc_version.trim()));
            }
            if !loader.trim().is_empty() {
                ctx.push(loader.trim().to_string());
            }
            parts.push(format!("para minha instância ({})", ctx.join(" / ")));
        }
        if !self.url.is_empty() {
            parts.push(format!("\nLink: {}", self.url));
        }
        if self.is_curseforge_only() {
            parts.push("\nInstale diretamente pelo CurseForge (sem pedir chave de API) ou use o equivalente no Modrinth se houver.".into());
        }
        parts.join(" ")
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub id: String,
    pub project_id: String,
    pub date: String,
    /// `"release"`, `"update"`, `"upcoming"`, `"placement"`
    pub event_type: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub featured: bool,
    #[serde(default)]
    pub sponsored: bool,
    #[serde(default)]
    pub source_title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub channel: String,
}

impl CalendarEvent {
    pub fn type_label_pt(&self) -> &'static str {
        match self.event_type.as_str() {
            "release" => "Novo",
            "update" => "Atualização",
            "upcoming" => "Em breve",
            "placement" => "Destaque",
            _ => "Evento",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CalendarDay {
    pub date: String,
    pub total: usize,
    pub offset: usize,
    pub next_cursor: Option<String>,
    pub events: Vec<CalendarEvent>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CalendarFeed {
    pub from: String,
    pub through: String,
    pub total: usize,
    pub projects: HashMap<String, CalendarProject>,
    pub days: Vec<CalendarDay>,
    pub synced_at_epoch: u64,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct ProjectVersion {
    pub id: String,
    pub title: String,
    pub number: String,
    pub date: String,
    pub channel: String,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub url: String,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct ProjectDetail {
    pub project: CalendarProject,
    pub body_text: String,
    pub gallery: Vec<(String, String)>,
    pub versions: Vec<ProjectVersion>,
}

/// Compact new-mod spotlight shown on the Packpilot Home screen.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct NewModSpotlight {
    pub project: CalendarProject,
    pub date: String,
    pub version: String,
    pub icon_rgba: Option<(usize, usize, Vec<u8>)>,
}

// ---------- Civil calendar date utilities (UTC, zero external deps) ----------

/// Howard Hinnant's civil-to-days algorithm: days since 1970-01-01.
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let d = d as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// Howard Hinnant's days-to-civil algorithm: `(year, month 1..=12, day 1..=31)`.
pub fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year as i32, m as u32, d as u32)
}

/// Day of week from days since 1970-01-01: 0 = Sunday, 1 = Monday, ..., 6 = Saturday.
pub fn weekday_from_days(z: i64) -> u32 {
    ((z + 4).rem_euclid(7)) as u32
}

pub fn format_ymd(y: i32, m: u32, d: u32) -> String {
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn parse_ymd(s: &str) -> Option<(i32, u32, u32)> {
    let prefix = s.get(..10)?;
    let mut parts = prefix.split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let days = days_from_civil(y, m, d);
    if civil_from_days(days) != (y, m, d) {
        return None;
    }
    Some((y, m, d))
}

pub fn today_ymd() -> String {
    let secs = storage::now_secs() as i64;
    let days = secs.div_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format_ymd(y, m, d)
}

pub fn add_days(ymd: &str, delta: i64) -> String {
    let Some((y, m, d)) = parse_ymd(ymd) else {
        return today_ymd();
    };
    let (ny, nm, nd) = civil_from_days(days_from_civil(y, m, d) + delta);
    format_ymd(ny, nm, nd)
}

pub fn month_short_pt(m: u32) -> &'static str {
    match m {
        1 => crate::i18n::tr("jan", "Jan"),
        2 => crate::i18n::tr("fev", "Feb"),
        3 => crate::i18n::tr("mar", "Mar"),
        4 => crate::i18n::tr("abr", "Apr"),
        5 => crate::i18n::tr("mai", "May"),
        6 => crate::i18n::tr("jun", "Jun"),
        7 => crate::i18n::tr("jul", "Jul"),
        8 => crate::i18n::tr("ago", "Aug"),
        9 => crate::i18n::tr("set", "Sep"),
        10 => crate::i18n::tr("out", "Oct"),
        11 => crate::i18n::tr("nov", "Nov"),
        12 => crate::i18n::tr("dez", "Dec"),
        _ => "—",
    }
}

pub fn weekday_short_pt(ymd: &str) -> &'static str {
    let Some((y, m, d)) = parse_ymd(ymd) else { return "" };
    match weekday_from_days(days_from_civil(y, m, d)) {
        0 => crate::i18n::tr("Dom", "Sun"),
        1 => crate::i18n::tr("Seg", "Mon"),
        2 => crate::i18n::tr("Ter", "Tue"),
        3 => crate::i18n::tr("Qua", "Wed"),
        4 => crate::i18n::tr("Qui", "Thu"),
        5 => crate::i18n::tr("Sex", "Fri"),
        _ => crate::i18n::tr("Sáb", "Sat"),
    }
}

pub fn weekday_long_pt(ymd: &str) -> &'static str {
    let Some((y, m, d)) = parse_ymd(ymd) else { return "" };
    match weekday_from_days(days_from_civil(y, m, d)) {
        0 => crate::i18n::tr("Domingo", "Sunday"),
        1 => crate::i18n::tr("Segunda", "Monday"),
        2 => crate::i18n::tr("Terça", "Tuesday"),
        3 => crate::i18n::tr("Quarta", "Wednesday"),
        4 => crate::i18n::tr("Quinta", "Thursday"),
        5 => crate::i18n::tr("Sexta", "Friday"),
        _ => crate::i18n::tr("Sábado", "Saturday"),
    }
}

pub fn format_day_short_pt(ymd: &str) -> String {
    let Some((_, m, d)) = parse_ymd(ymd) else { return ymd.to_string() };
    format!("{d:02} {}", month_short_pt(m))
}

pub fn format_day_full_pt(ymd: &str) -> String {
    let Some((y, m, d)) = parse_ymd(ymd) else { return ymd.to_string() };
    crate::i18n::fmt!("{}, {} de {} de {}", "{}, {} {} {}", weekday_long_pt(ymd), d, month_short_pt(m), y)
}

pub fn format_range_pt(from: &str, through: &str) -> String {
    let (Some((y1, m1, d1)), Some((y2, m2, d2))) = (parse_ymd(from), parse_ymd(through)) else {
        return format!("{from} – {through}");
    };
    if y1 == y2 && m1 == m2 {
        format!("{d1:02} – {d2:02} {} {y2}", month_short_pt(m2))
    } else if y1 == y2 {
        format!("{d1:02} {} – {d2:02} {} {y2}", month_short_pt(m1), month_short_pt(m2))
    } else {
        format!("{d1:02} {} {y1} – {d2:02} {} {y2}", month_short_pt(m1), month_short_pt(m2))
    }
}

pub fn format_sync_age_pt(epoch: u64) -> String {
    if epoch == 0 {
        return crate::i18n::tr("ainda não sincronizado", "not synced yet").into();
    }
    let now = storage::now_secs();
    let diff = now.saturating_sub(epoch);
    if diff < 60 {
        crate::i18n::tr("agora mesmo", "just now").into()
    } else if diff < 3600 {
        let mins = diff / 60;
        if mins == 1 { crate::i18n::tr("há 1 min", "1 min ago").into() } else { crate::i18n::fmt!("há {mins} min", "{mins} min ago") }
    } else if diff < 86_400 {
        let hrs = diff / 3600;
        if hrs == 1 { crate::i18n::tr("há 1 h", "1 h ago").into() } else { crate::i18n::fmt!("há {hrs} h", "{hrs} h ago") }
    } else {
        let days = diff / 86_400;
        if days == 1 { crate::i18n::tr("há 1 dia", "1 day ago").into() } else { crate::i18n::fmt!("há {days} dias", "{days} days ago") }
    }
}

// ---------- URL & parsing helpers ----------

pub fn resolve_media_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        return Some(trimmed.to_string());
    }
    if let Some(rest) = trimmed.strip_prefix("./") {
        return Some(format!("{BASE_URL}/{rest}"));
    }
    if trimmed.starts_with('/') {
        return Some(format!("{BASE_URL}{trimmed}"));
    }
    if trimmed.starts_with("media/") {
        return Some(format!("{BASE_URL}/{trimmed}"));
    }
    None
}

fn str_field(v: &Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").trim().to_string()
}

fn id_field(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn str_list(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn normalize_loader_label(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "neoforge" => "NeoForge".into(),
        "forge" => "Forge".into(),
        "fabric" => "Fabric".into(),
        "quilt" => "Quilt".into(),
        "iris" => "Iris".into(),
        "optifine" => "OptiFine".into(),
        "datapack" => "Data pack".into(),
        "minecraft" => "Vanilla".into(),
        other if !other.is_empty() => {
            let mut ch = other.chars();
            ch.next().map(|f| f.to_uppercase().collect::<String>() + ch.as_str()).unwrap_or_default()
        }
        _ => String::new(),
    }
}

fn kind_label_from_id(id: &str) -> &'static str {
    match id.trim().to_ascii_lowercase().as_str() {
        "modpack" => "Modpack",
        "resourcepack" => "Resource pack",
        "shader" => "Shader",
        "datapack" => "Data pack",
        "world" => "World",
        "plugin" => "Plugin",
        _ => "Mod",
    }
}

fn parse_project(v: &Value) -> Option<CalendarProject> {
    let id = str_field(v, "id");
    let title = str_field(v, "title");
    if id.is_empty() || title.is_empty() {
        return None;
    }
    let meta = v.get("metadata").unwrap_or(&Value::Null);
    let kind_id = {
        let a = str_field(v, "kindId");
        if !a.is_empty() { a } else { str_field(v, "type") }
    };
    let kind = {
        let a = str_field(v, "kind");
        if !a.is_empty() { a } else { kind_label_from_id(&kind_id).to_string() }
    };
    let description = {
        let a = str_field(v, "description");
        if !a.is_empty() {
            a
        } else {
            let b = str_field(v, "summary");
            if !b.is_empty() { b } else { str_field(meta, "summary") }
        }
    };
    let icon = {
        let a = str_field(v, "localIcon");
        if !a.is_empty() { a } else { str_field(v, "icon") }
    };
    let cover = {
        let a = str_field(v, "cover");
        if !a.is_empty() {
            a
        } else {
            v.get("gallery")
                .and_then(|g| g.as_array())
                .and_then(|arr| arr.first())
                .map(|item| {
                    let loc = str_field(item, "localURL");
                    if !loc.is_empty() { loc } else { str_field(item, "url") }
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| icon.clone())
        }
    };
    let raw_loaders = {
        let a = str_list(v, "loaders");
        if !a.is_empty() { a } else { str_list(meta, "loaders") }
    };
    let mut loaders = Vec::new();
    for l in raw_loaders {
        let norm = normalize_loader_label(&l);
        if !norm.is_empty() && !loaders.iter().any(|x: &String| x.eq_ignore_ascii_case(&norm)) {
            loaders.push(norm);
        }
    }
    let versions = {
        let a = str_list(v, "versions");
        if !a.is_empty() {
            a
        } else {
            let b = str_list(v, "gameVersions");
            if !b.is_empty() { b } else { str_list(meta, "gameVersions") }
        }
    };
    let categories = {
        let a = str_list(meta, "categories");
        if !a.is_empty() { a } else { str_list(v, "categories") }
    };
    let links = meta.get("links").or_else(|| v.get("links")).unwrap_or(&Value::Null);
    let published = {
        let a = str_field(v, "published");
        if !a.is_empty() { a } else { str_field(meta, "published") }
    };
    let updated = {
        let a = str_field(v, "updated");
        if !a.is_empty() { a } else { str_field(meta, "updated") }
    };
    let license = {
        let a = str_field(meta, "license");
        if !a.is_empty() { a } else { str_field(v, "license") }
    };

    let mut alternate_project_ids = str_list(v, "alternateProjectIds");
    if let Some(mirror) = v.get("mirror") {
        let verified = mirror.get("verified").and_then(|x| x.as_bool()).unwrap_or(false);
        let mslug = str_field(mirror, "slug");
        if verified && !mslug.is_empty() && !alternate_project_ids.iter().any(|a| a.starts_with("mr:")) {
            alternate_project_ids.push(format!("mr:{mslug}"));
        }
    }

    Some(CalendarProject {
        id,
        alternate_project_ids,
        slug: str_field(v, "slug"),
        title,
        author: str_field(v, "author"),
        kind,
        kind_id,
        description,
        url: str_field(v, "url"),
        icon,
        cover,
        loaders,
        versions,
        downloads: v.get("downloads").and_then(|x| x.as_u64()),
        featured: v.get("featured").and_then(|x| x.as_bool()).unwrap_or(false),
        published,
        updated,
        categories,
        license,
        wiki: str_field(links, "wiki"),
        issues: str_field(links, "issues"),
        source: str_field(links, "source"),
        discord: str_field(links, "discord"),
    })
}

fn parse_event(v: &Value) -> Option<CalendarEvent> {
    let project_id = str_field(v, "projectId");
    let date = str_field(v, "date");
    if project_id.is_empty() || date.is_empty() {
        return None;
    }
    let id = {
        let raw = id_field(v, "id");
        if raw.is_empty() { format!("{project_id}:{date}") } else { raw }
    };
    let url = {
        let a = str_field(v, "url");
        if !a.is_empty() { a } else { str_field(v, "sourceUrl") }
    };
    Some(CalendarEvent {
        id,
        project_id,
        date,
        event_type: str_field(v, "type"),
        version: str_field(v, "version"),
        featured: v.get("featured").and_then(|x| x.as_bool()).unwrap_or(false),
        sponsored: v.get("sponsored").and_then(|x| x.as_bool()).unwrap_or(false),
        source_title: str_field(v, "sourceTitle"),
        url,
        channel: str_field(v, "channel"),
    })
}

fn parse_day(v: &Value) -> Option<CalendarDay> {
    let date = str_field(v, "date");
    if date.is_empty() {
        return None;
    }
    let total = v.get("total").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
    let offset = v.get("offset").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
    let next_cursor = v.get("nextCursor").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string());
    let events = v
        .get("events")
        .and_then(|x| x.as_array())
        .map(|arr| arr.iter().filter_map(parse_event).collect())
        .unwrap_or_default();
    Some(CalendarDay { date, total, offset, next_cursor, events })
}

fn request_feed_json(q: &CalendarQuery, day_cursor: Option<(&str, &str)>) -> Result<Value, String> {
    let kinds_csv = q.kinds.join(",");
    let types_csv = q.types.join(",");
    let cats_csv = q.categories.join(",");
    let saved_csv = if q.saved_only { q.saved_ids.join(",") } else { String::new() };

    let mut params = vec![
        ("from", q.from.clone()),
        ("q", q.query.trim().to_string()),
        ("sort", q.sort.clone()),
        ("kinds", kinds_csv),
        ("types", types_csv),
        ("categories", cats_csv),
        ("featured", if q.featured { "1".into() } else { "0".into() }),
        ("savedOnly", if q.saved_only { "1".into() } else { "0".into() }),
        ("fillEmpty", "1".into()),
    ];
    if q.saved_only {
        params.push(("savedIds", saved_csv));
    }
    if q.refresh {
        params.push(("refresh", "1".into()));
    }
    if let Some((day, cursor)) = day_cursor {
        params.push(("day", day.to_string()));
        params.push(("cursor", cursor.to_string()));
    }
    let query_str: String = params
        .iter()
        .map(|(k, v)| format!("{k}={}", http::url_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let url = format!("{BASE_URL}/api/calendar-feed?{query_str}");

    let resp = if url.len() > 5500 {
        let mut body = json!({
            "from": q.from,
            "query": q.query.trim(),
            "sort": q.sort,
            "filters": {
                "kinds": q.kinds,
                "types": q.types,
                "categories": q.categories,
                "featured": q.featured,
                "saved": q.saved_only,
                "fillEmpty": true
            },
            "savedIds": if q.saved_only { q.saved_ids.clone() } else { vec![] },
            "force": q.refresh
        });
        if let Some((day, cursor)) = day_cursor {
            body["day"] = json!(day);
            body["cursor"] = json!(cursor);
        }
        http::agent(25)
            .post(&format!("{BASE_URL}/api/calendar-feed"))
            .set("Accept", "application/json")
            .send_json(body)
            .map_err(|e| http::from_ureq(e).to_string())?
    } else {
        http::agent(25)
            .get(&url)
            .set("Accept", "application/json")
            .call()
            .map_err(|e| http::from_ureq(e).to_string())?
    };

    resp.into_json::<Value>().map_err(|e| format!("Resposta inválida do calendário Bearman: {e}"))
}

// ---------- Public sync API ----------

/// Fetch a 7-day calendar window live from `https://romanbearman.com/api/calendar-feed`.
pub fn fetch_feed(q: &CalendarQuery) -> Result<CalendarFeed, String> {
    if q.saved_only && q.saved_ids.is_empty() {
        let days = (0..7)
            .map(|i| CalendarDay { date: add_days(&q.from, i), total: 0, offset: 0, next_cursor: None, events: vec![] })
            .collect();
        return Ok(CalendarFeed {
            from: q.from.clone(),
            through: add_days(&q.from, 6),
            total: 0,
            projects: HashMap::new(),
            days,
            synced_at_epoch: storage::now_secs(),
        });
    }

    let raw = request_feed_json(q, None)?;
    let from = str_field(&raw["range"], "from");
    let through = str_field(&raw["range"], "through");
    let total = raw.get("total").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
    let mut projects = HashMap::new();
    if let Some(arr) = raw.get("projects").and_then(|x| x.as_array()) {
        for item in arr {
            if let Some(p) = parse_project(item) {
                projects.insert(p.id.clone(), p);
            }
        }
    }
    let days = raw
        .get("days")
        .and_then(|x| x.as_array())
        .map(|arr| arr.iter().filter_map(parse_day).collect())
        .unwrap_or_default();

    Ok(CalendarFeed {
        from: if from.is_empty() { q.from.clone() } else { from },
        through: if through.is_empty() { add_days(&q.from, 6) } else { through },
        total,
        projects,
        days,
        synced_at_epoch: storage::now_secs(),
    })
}

/// Fetch the next page (20 events) for a specific day in the current calendar query.
pub fn fetch_day_page(q: &CalendarQuery, day: &str, cursor: &str) -> Result<(Vec<CalendarProject>, CalendarDay), String> {
    let raw = request_feed_json(q, Some((day, cursor)))?;
    let projects = raw
        .get("projects")
        .and_then(|x| x.as_array())
        .map(|arr| arr.iter().filter_map(parse_project).collect())
        .unwrap_or_default();
    let parsed_day = raw
        .get("days")
        .and_then(|x| x.as_array())
        .and_then(|arr| arr.first())
        .and_then(parse_day)
        .ok_or_else(|| "Não foi possível carregar mais eventos para este dia.".to_string())?;
    Ok((projects, parsed_day))
}

/// Global project search across Bearman's Modrinth + CurseForge catalogue.
pub fn search_projects(query: &str, limit: usize) -> Result<Vec<CalendarProject>, String> {
    let trimmed = query.trim();
    if trimmed.chars().count() < 2 {
        return Ok(vec![]);
    }
    let capped: String = trimmed.chars().take(100).collect();
    let lim = limit.clamp(1, 24);
    let url = format!("{BASE_URL}/api/search?q={}&stage=live&limit={lim}&offset=0", http::url_encode(&capped));
    let raw = http::get_json(&url).map_err(|e| e.to_string())?;
    let projects = raw
        .get("projects")
        .and_then(|x| x.as_array())
        .map(|arr| arr.iter().filter_map(parse_project).collect())
        .unwrap_or_default();
    Ok(projects)
}

/// Load a project's full details (description, gallery, versions) from `romanbearman.com`.
pub fn fetch_project_detail(id: &str) -> Result<ProjectDetail, String> {
    let enc = http::url_encode(id);
    let proj_raw = http::get_json(&format!("{BASE_URL}/api/project?id={enc}")).map_err(|e| e.to_string())?;
    let p_val = proj_raw.get("project").unwrap_or(&proj_raw);
    let project = parse_project(p_val).ok_or_else(|| "Projeto não encontrado no calendário Bearman.".to_string())?;

    let raw_body = str_field(p_val, "body");
    let body_text = if raw_body.is_empty() {
        project.description.clone()
    } else {
        strip_html_to_text(&raw_body)
    };

    let gallery: Vec<(String, String)> = p_val
        .get("gallery")
        .and_then(|g| g.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let loc = str_field(item, "localURL");
                    let raw_u = if !loc.is_empty() { loc } else { str_field(item, "url") };
                    let url = resolve_media_url(&raw_u)?;
                    Some((url, str_field(item, "title")))
                })
                .take(8)
                .collect()
        })
        .unwrap_or_default();

    let versions = match http::get_json(&format!("{BASE_URL}/api/versions?id={enc}")) {
        Ok(ver_raw) => ver_raw
            .get("versions")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .take(15)
                    .map(|item| ProjectVersion {
                        id: id_field(item, "id"),
                        title: str_field(item, "title"),
                        number: str_field(item, "number"),
                        date: str_field(item, "date"),
                        channel: str_field(item, "channel"),
                        game_versions: str_list(item, "gameVersions"),
                        loaders: str_list(item, "loaders").into_iter().map(|l| normalize_loader_label(&l)).filter(|l| !l.is_empty()).collect(),
                        url: str_field(item, "url"),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Err(_) => vec![],
    };

    Ok(ProjectDetail { project, body_text, gallery, versions })
}

/// Download & resize a thumbnail icon from a project's icon/cover URL (96x96 RGBA).
pub fn fetch_thumbnail(url: &str, max_dim: u32) -> Option<(usize, usize, Vec<u8>)> {
    let resolved = resolve_media_url(url)?;
    let resp = http::agent(18).get(&resolved).call().ok()?;
    let mut buf = Vec::new();
    resp.into_reader().take(4_000_000).read_to_end(&mut buf).ok()?;
    let img = image::load_from_memory(&buf).ok()?.thumbnail(max_dim, max_dim).to_rgba8();
    Some((img.width() as usize, img.height() as usize, img.into_raw()))
}

/// Fetch top newly launched mods from the last 7 days for the Home screen spotlight.
pub fn fetch_home_new_mods(limit: usize) -> Vec<NewModSpotlight> {
    let q = CalendarQuery::new_mods_recent();
    let Ok(feed) = fetch_feed(&q) else { return vec![] };
    let mut seen = HashSet::new();
    let mut picks: Vec<(CalendarProject, String, String)> = Vec::new();
    // Prefer newest days first, taking the top-downloaded newly released mods across the week.
    let mut all_events: Vec<&CalendarEvent> = feed.days.iter().flat_map(|d| d.events.iter()).collect();
    all_events.sort_by(|a, b| {
        let da = feed.projects.get(&a.project_id).and_then(|p| p.downloads).unwrap_or(0);
        let db = feed.projects.get(&b.project_id).and_then(|p| p.downloads).unwrap_or(0);
        db.cmp(&da).then_with(|| b.date.cmp(&a.date))
    });
    for ev in all_events {
        if !seen.insert(ev.project_id.clone()) {
            continue;
        }
        if let Some(proj) = feed.projects.get(&ev.project_id) {
            picks.push((proj.clone(), ev.date.clone(), ev.version.clone()));
            if picks.len() >= limit {
                break;
            }
        }
    }
    picks
        .into_iter()
        .map(|(project, date, version)| {
            let icon_rgba = project.resolved_icon_url().and_then(|u| fetch_thumbnail(&u, 96));
            NewModSpotlight { project, date, version, icon_rgba }
        })
        .collect()
}

// ---------- HTML/Markdown cleanup for project description ----------

pub fn strip_html_to_text(raw: &str) -> String {
    let mut s = raw.replace("\r\n", "\n");
    // Drop script/style blocks completely.
    for tag in ["script", "style"] {
        while let Some(start) = find_ascii_ci(&s, &format!("<{tag}")) {
            let close = format!("</{tag}>");
            if let Some(rel_end) = find_ascii_ci(&s[start..], &close) {
                s.replace_range(start..start + rel_end + close.len(), "");
            } else {
                s.truncate(start);
                break;
            }
        }
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            let mut tag = String::new();
            for tc in chars.by_ref() {
                if tc == '>' {
                    break;
                }
                if tag.len() < 48 {
                    tag.push(tc);
                }
            }
            let name = tag.trim().trim_start_matches('/').split(|ch: char| ch.is_whitespace() || ch == '/').next().unwrap_or("").to_ascii_lowercase();
            let closing = tag.trim_start().starts_with('/');
            match name.as_str() {
                "br" => out.push('\n'),
                "li" if !closing => {
                    if !out.ends_with('\n') && !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str("• ");
                }
                "p" | "div" | "h1" | "h2" | "h3" | "h4" | "ul" | "ol" | "blockquote" | "tr" | "hr" => {
                    if !out.ends_with("\n\n") && !out.is_empty() {
                        out.push('\n');
                    }
                }
                _ => {}
            }
        } else {
            out.push(c);
        }
    }
    let decoded = decode_html_entities(&out);
    let mut lines = Vec::new();
    let mut prev_blank = true;
    for raw_line in decoded.lines() {
        let line = raw_line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            if !prev_blank {
                lines.push(String::new());
                prev_blank = true;
            }
        } else {
            lines.push(line);
            prev_blank = false;
        }
    }
    lines.join("\n").trim().to_string()
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.to_ascii_lowercase();
    let n = needle.to_ascii_lowercase();
    h.find(&n)
}

fn decode_html_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            let mut ent = String::new();
            let mut found = false;
            while let Some(&nc) = chars.peek() {
                if nc == ';' {
                    chars.next();
                    found = true;
                    break;
                }
                if ent.len() > 10 || nc.is_whitespace() || nc == '&' {
                    break;
                }
                ent.push(nc);
                chars.next();
            }
            if found {
                match ent.as_str() {
                    "amp" => out.push('&'),
                    "lt" => out.push('<'),
                    "gt" => out.push('>'),
                    "quot" => out.push('"'),
                    "apos" | "#39" | "#x27" => out.push('\''),
                    "nbsp" => out.push(' '),
                    "mdash" => out.push('—'),
                    "ndash" => out.push('–'),
                    "hellip" => out.push('…'),
                    "bull" => out.push('•'),
                    other if other.starts_with("#x") || other.starts_with("#X") => {
                        if let Some(ch) = u32::from_str_radix(&other[2..], 16).ok().and_then(char::from_u32) {
                            out.push(ch);
                        }
                    }
                    other if other.starts_with('#') => {
                        if let Some(ch) = other[1..].parse::<u32>().ok().and_then(char::from_u32) {
                            out.push(ch);
                        }
                    }
                    _ => {
                        out.push('&');
                        out.push_str(&ent);
                        out.push(';');
                    }
                }
            } else {
                out.push('&');
                out.push_str(&ent);
            }
        } else {
            out.push(c);
        }
    }
    out
}

// ---------- Local persistence (saved projects + offline cache) ----------

pub fn load_saved_ids() -> Vec<String> {
    let path = storage::data_dir().join("calendar_saved.json");
    std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save_saved_ids(ids: &[String]) {
    let dir = storage::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(text) = serde_json::to_string_pretty(ids) {
        let tmp = dir.join("calendar_saved.json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join("calendar_saved.json"));
        }
    }
}

pub fn load_cached_feed() -> Option<CalendarFeed> {
    let path = storage::data_dir().join("calendar_cache.json");
    std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok())
}

pub fn save_cached_feed(feed: &CalendarFeed) {
    let dir = storage::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(text) = serde_json::to_string(feed) {
        let tmp = dir.join("calendar_cache.json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join("calendar_cache.json"));
        }
    }
}

// ---------- AI Agent tool helper ----------

/// Tool implementation for `browse_mod_calendar`: lets the user's AI browse newly launched mods
/// and daily updates synced from `romanbearman.com`.
pub fn agent_tool_browse_calendar(args: &Value) -> Result<Value, String> {
    let today = today_ymd();
    let from = args
        .get("from_date")
        .and_then(|v| v.as_str())
        .filter(|s| parse_ymd(s).is_some())
        .map(|s| s.to_string())
        .unwrap_or_else(|| add_days(&today, -6));
    let query_text = args.get("query").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let event_filter = args.get("event_type").and_then(|v| v.as_str()).unwrap_or("release");
    let types: Vec<String> = match event_filter {
        "all" => vec!["release".into(), "update".into(), "upcoming".into()],
        "update" | "updates" => vec!["update".into()],
        "upcoming" => vec!["upcoming".into()],
        _ => vec!["release".into()],
    };
    let kind_arg = args.get("project_type").and_then(|v| v.as_str()).unwrap_or("Mod");
    let kinds: Vec<String> = match kind_arg.to_ascii_lowercase().as_str() {
        "" | "all" => vec![],
        "mod" | "mods" => vec!["Mod".into()],
        "modpack" | "modpacks" => vec!["Modpack".into()],
        "shader" | "shaders" => vec!["Shader".into()],
        "resourcepack" | "resource pack" | "textura" => vec!["Resource pack".into()],
        "datapack" | "data pack" => vec!["Data pack".into()],
        "world" => vec!["World".into()],
        "plugin" => vec!["Plugin".into()],
        _ => vec!["Mod".into()],
    };
    let category = args.get("category").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let categories = if category.is_empty() || category == "all" { vec![] } else { vec![category] };
    let sort = match args.get("sort").and_then(|v| v.as_str()).unwrap_or("downloads-desc") {
        s @ ("default" | "downloads-desc" | "downloads-asc" | "title-asc" | "title-desc") => s.to_string(),
        _ => "downloads-desc".into(),
    };
    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20).clamp(1, 50) as usize;

    let q = CalendarQuery {
        from,
        query: query_text,
        sort,
        kinds,
        types,
        categories,
        featured: true,
        saved_only: false,
        saved_ids: vec![],
        refresh: false,
    };
    let feed = fetch_feed(&q)?;
    let mut entries = Vec::new();
    for day in feed.days.iter().rev() {
        for ev in &day.events {
            if let Some(p) = feed.projects.get(&ev.project_id) {
                entries.push(json!({
                    "date": ev.date,
                    "eventType": ev.event_type,
                    "id": p.id,
                    "modrinthId": p.modrinth_id(),
                    "slug": p.slug,
                    "title": p.title,
                    "author": p.author,
                    "kind": p.kind,
                    "description": p.description,
                    "loaders": p.loaders,
                    "downloads": p.downloads,
                    "version": ev.version,
                    "source": p.source_label(),
                    "url": p.url,
                    "bearmanUrl": p.bearman_url(),
                }));
                if entries.len() >= limit {
                    break;
                }
            }
        }
        if entries.len() >= limit {
            break;
        }
    }
    Ok(json!({
        "source": BASE_URL,
        "range": { "from": feed.from, "through": feed.through },
        "totalMatchingInWeek": feed.total,
        "shown": entries.len(),
        "entries": entries,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_date_roundtrip_and_weekdays() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(weekday_from_days(0), 4); // Thursday
        assert_eq!(add_days("2026-12-08", -6), "2026-12-02");
        assert_eq!(add_days("2024-02-28", 1), "2024-02-29"); // leap year
        assert_eq!(add_days("2025-02-28", 1), "2025-03-01"); // non-leap year
        assert_eq!(weekday_short_pt("2026-12-08"), "Ter");
        assert_eq!(weekday_long_pt("2026-12-06"), "Domingo");
        assert_eq!(format_range_pt("2026-12-02", "2026-12-08"), "02 – 08 dez 2026");
        assert_eq!(format_range_pt("2026-11-28", "2026-12-04"), "28 nov – 04 dez 2026");
        assert!(parse_ymd("2026-02-30").is_none());
    }

    #[test]
    fn strips_html_and_decodes_entities() {
        let html = "<h2>Cut it &amp; Fry it</h2><p>A <strong>tasty</strong> mod &mdash; 30+ foods.</p><ul><li>Knife</li><li>Toaster</li></ul>";
        let txt = strip_html_to_text(html);
        assert!(txt.contains("Cut it & Fry it"));
        assert!(txt.contains("A tasty mod — 30+ foods."));
        assert!(txt.contains("• Knife"));
        assert!(txt.contains("• Toaster"));
    }

    #[test]
    fn resolves_media_urls_and_modrinth_ids() {
        assert_eq!(resolve_media_url("./media/test.webp").as_deref(), Some("https://romanbearman.com/media/test.webp"));
        assert_eq!(resolve_media_url("/media/x.png").as_deref(), Some("https://romanbearman.com/media/x.png"));
        assert_eq!(resolve_media_url("https://cdn.modrinth.com/a.png").as_deref(), Some("https://cdn.modrinth.com/a.png"));
        let p = CalendarProject {
            id: "cf:394468".into(),
            alternate_project_ids: vec!["mr:AANobbMI".into()],
            title: "Sodium".into(),
            ..Default::default()
        };
        assert_eq!(p.modrinth_id(), Some("AANobbMI"));
        assert_eq!(p.source_label(), "Modrinth");
        assert!(!p.is_curseforge_only());
    }

    #[test]
    fn parses_project_mirror_and_events_cleanly() {
        let raw = json!({
            "id": "cf:394468",
            "slug": "sodium",
            "title": "Sodium",
            "author": "jellysquid3",
            "type": "mod",
            "summary": "Fast renderer for Minecraft.",
            "icon": "https://cdn.modrinth.com/data/AANobbMI/icon.png",
            "loaders": ["fabric", "neoforge", "fabric"],
            "gameVersions": ["1.21.1", "1.20.1"],
            "downloads": 1200000,
            "categories": ["performance"],
            "mirror": {"verified": true, "slug": "sodium"},
            "links": {"source": "https://github.com/CaffeineMC/sodium"}
        });
        let p = parse_project(&raw).expect("project parses");
        assert_eq!(p.modrinth_id(), Some("sodium"));
        assert_eq!(p.source_label(), "Modrinth");
        assert_eq!(p.loaders, vec!["Fabric", "NeoForge"]);
        assert_eq!(p.source, "https://github.com/CaffeineMC/sodium");
        let prompt = p.install_prompt("1.21.1", "fabric");
        assert!(prompt.contains("Modrinth: sodium"));
        assert!(prompt.contains("1.21.1"));

        let cf_only = CalendarProject {
            id: "cf:1859552".into(),
            slug: "demo-mod".into(),
            title: "Demo Mod".into(),
            kind_id: "mod".into(),
            ..Default::default()
        };
        assert!(cf_only.is_curseforge_only());
        assert!(cf_only.install_prompt("", "").contains("Modrinth"));

        let day_raw = json!({
            "date": "2026-12-08",
            "total": 93,
            "offset": 0,
            "nextCursor": "20",
            "events": [{
                "id": 123,
                "projectId": "mr:fdlt0IBB",
                "date": "2026-12-08",
                "type": "release",
                "version": "1.0.0"
            }]
        });
        let day = parse_day(&day_raw).expect("day parses");
        assert_eq!(day.total, 93);
        assert_eq!(day.next_cursor.as_deref(), Some("20"));
        assert_eq!(day.events.len(), 1);
        assert_eq!(day.events[0].id, "123");
        assert_eq!(day.events[0].type_label_pt(), "Novo");
    }
}
