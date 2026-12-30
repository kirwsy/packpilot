use super::*;
use crate::{
    security,
    storage::{CollectionMod, ModCollection},
};
use serde_json::{json, Value};

#[derive(Default, Clone)]
pub struct PackDiff {
    pub only_here: Vec<Entry>,
    pub missing_here: Vec<Entry>,
    pub divergent: Vec<(Entry, Entry)>,
    pub local: Option<PathBuf>,
}
impl PackDiff {
    pub fn between(a: &[Entry], b: &[Entry]) -> Self {
        let mut d = Self::default();
        let mut used = BTreeSet::new();
        for f in a {
            let other = b
                .iter()
                .enumerate()
                .filter(|(i, g)| {
                    !used.contains(i)
                        && (f.ids.iter().any(|id| g.ids.contains(id))
                            || f.name.eq_ignore_ascii_case(&g.name)
                            || (!f.hash.is_empty() && f.hash == g.hash))
                })
                .max_by_key(|(_, g)| (!f.hash.is_empty() && f.hash == g.hash, f.name == g.name));
            if let Some((i, g)) = other {
                used.insert(i);
                if f.hash != g.hash {
                    d.divergent.push((f.clone(), g.clone()))
                }
            } else {
                d.only_here.push(f.clone())
            }
        }
        d.missing_here = b
            .iter()
            .enumerate()
            .filter(|(i, _)| !used.contains(i))
            .map(|(_, g)| g.clone())
            .collect();
        d
    }
    pub fn lines(&self) -> Vec<String> {
        let label = |e: &Entry| {
            format!(
                "{} {}{}",
                e.name,
                e.version,
                if e.client { " · só cliente" } else { "" }
            )
        };
        self.divergent
            .iter()
            .map(|(a, b)| format!("Divergente · {} → {}", label(a), label(b)))
            .chain(
                self.only_here
                    .iter()
                    .map(|e| format!("Só aqui · {}", label(e))),
            )
            .chain(
                self.missing_here
                    .iter()
                    .map(|e| format!("Falta aqui · {}", label(e))),
            )
            .collect()
    }
}
pub fn compare(root: &Path, other: &Path, loader: &str) -> Result<PackDiff> {
    let local = other.is_dir();
    let b: Vec<Entry> = if local {
        if !other.join("mods").is_dir() {
            return Err("Selecione a pasta que contém mods.".into());
        }
        inventory(other, loader)?
    } else {
        serde_json::from_slice(&fs::read(other).map_err(err)?).map_err(err)?
    };
    let mut d = PackDiff::between(&inventory(root, loader)?, &b);
    d.local = local.then(|| other.to_owned());
    Ok(d)
}
fn lookup(entries: &[Entry]) -> Result<serde_json::Map<String, Value>> {
    let hashes = entries
        .iter()
        .map(|e| &e.sha1)
        .filter(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .collect::<Vec<_>>();
    let mut out = serde_json::Map::new();
    for chunk in hashes.chunks(100) {
        let v = crate::http::agent(35)
            .post("https://api.modrinth.com/v2/version_files")
            .send_json(json!({"hashes":chunk,"algorithm":"sha1"}))
            .map_err(err)?
            .into_json::<Value>()
            .map_err(err)?;
        out.extend(
            v.as_object()
                .ok_or("Resposta inválida do Modrinth.")?
                .clone(),
        );
    }
    Ok(out)
}
#[derive(Clone)]
enum Source {
    Local(PathBuf),
    Remote(String),
    Catalog(Build),
}
#[derive(Clone)]
pub struct Candidate {
    pub entry: Entry,
    pub selected: bool,
    source: Source,
}
#[derive(Default, Clone)]
pub struct Plan {
    pub items: Vec<Candidate>,
    pub skipped: Vec<String>,
    pub clients: bool,
    pub title: String,
}
fn pinned(pins: &BTreeSet<String>, name: &str) -> bool {
    pins.iter().any(|p| p.eq_ignore_ascii_case(name))
}
fn valid(name: &str) -> bool {
    minecraft::safe_basename(name)
        && !name.contains(':')
        && name.to_ascii_lowercase().ends_with(".jar")
}
impl Plan {
    pub fn selected(&self) -> impl Iterator<Item = &Candidate> {
        self.items
            .iter()
            .filter(|i| i.selected && (self.clients || !i.entry.client))
    }
    pub fn sync(root: &Path, d: PackDiff) -> Result<Self> {
        let pins = load(root)?.pins;
        let mut plan = Self {
            title: "Sincronização de mods".into(),
            clients: true,
            ..Default::default()
        };
        let versions = if d.local.is_none() {
            lookup(&d.missing_here)?
        } else {
            Default::default()
        };
        for e in d.missing_here {
            if !valid(&e.name)
                || pinned(&pins, &e.name)
                || root
                    .join("mods")
                    .join(format!("{}.disabled", e.name))
                    .exists()
            {
                plan.skipped
                    .push(format!("Fixado, desativado ou inválido · {}", e.name));
                continue;
            }
            let source = if let Some(path) = &d.local {
                Source::Local(path.join("mods"))
            } else {
                let file = versions
                    .get(&e.sha1)
                    .and_then(|v| v["files"].as_array())
                    .and_then(|a| a.iter().find(|f| f["hashes"]["sha1"] == e.sha1));
                let Some(url) = file
                    .and_then(|f| f["url"].as_str())
                    .filter(|s| s.starts_with("https://cdn.modrinth.com/"))
                else {
                    plan.skipped
                        .push(format!("Não encontrado no Modrinth · {}", e.name));
                    continue;
                };
                Source::Remote(url.into())
            };
            plan.items.push(Candidate {
                entry: e,
                selected: true,
                source,
            });
        }
        Ok(plan)
    }
    pub fn apply(&self, root: &Path, loader: &str) -> Result<String> {
        let stage = backup::Stage::new(root)?;
        let pins = load(root)?.pins;
        let existing = installed(root, loader)?;
        let mut ids: BTreeSet<_> = existing.into_iter().flat_map(|e| e.ids).collect();
        let mut paths = vec![];
        let mut names = BTreeSet::new();
        for item in self.selected() {
            let e = &item.entry;
            let name = &e.name;
            if !valid(name) || !names.insert(name.to_lowercase()) || pinned(&pins, name) {
                return Err(format!("Nome inválido, repetido ou fixado: {name}"));
            }
            let rel = format!("mods/{name}");
            if root.join(&rel).exists() || root.join(format!("{rel}.disabled")).exists() {
                return Err(format!("Já existe: {name}"));
            }
            let dst = stage.prepare(&rel)?;
            match &item.source {
                Source::Local(dir) => {
                    plain(dir)?;
                    let src = dir.join(name);
                    plain(&src)?;
                    fs::copy(src, &dst).map_err(err)?;
                }
                Source::Remote(url) => {
                    crate::http::download_to(url, &dst)?;
                }
                Source::Catalog(b) => {
                    if b.fetch(dst.parent().unwrap())?["success"] == false {
                        return Err(format!("Falha ao baixar {name}"));
                    }
                }
            }
            let report = security::scan_jar(&dst);
            if report.level == security::RiskLevel::Critical || report.sha256.is_empty() {
                return Err(format!(
                    "Arquivo bloqueado pela verificação de segurança: {name}"
                ));
            }
            if !matches!(item.source, Source::Catalog(_))
                && (report.sha256 != e.hash || (!e.sha1.is_empty() && report.sha1 != e.sha1))
            {
                return Err(format!(
                    "O conteúdo mudou ou não confere com o inventário: {name}"
                ));
            }
            let m = health::read_jar_meta(&dst).ok_or_else(|| format!("Mod inválido: {name}"))?;
            if m.mod_ids.is_empty()
                || m.mod_ids.iter().any(|id| !ids.insert(id.clone()))
                || (loader == "fabric" && !m.has_fabric)
                || (matches!(loader, "forge" | "neoforge") && !(m.has_forge || m.has_neoforge))
            {
                return Err(format!("Mod duplicado ou incompatível: {name}"));
            }
            paths.push(rel);
        }
        if paths.is_empty() {
            return Err("Selecione pelo menos um mod.".into());
        }
        let current = load(root)?.pins;
        if self.selected().any(|i| pinned(&current, &i.entry.name)) {
            return Err("Os mods fixados mudaram. Revise a seleção.".into());
        }
        let snapshot = stage.snapshot(&self.title)?.id;
        stage.commit(&[], &paths, false)?;
        let title = format!("{} · {} mod(s) instalado(s)", self.title, paths.len());
        record(
            root,
            vec![Change {
                title: format!("{title} · {}", paths.join(", ")),
                snapshot,
                ..Default::default()
            }],
        )?;
        Ok(format!(
            "{title}. Backup criado. Confira as dependências em Diagnóstico."
        ))
    }
}
fn installed(root: &Path, loader: &str) -> Result<Vec<Entry>> {
    let mut v = read_inventory(root, loader, None, false)?;
    for path in children(&root.join("mods"))? {
        let name = path.file_name().unwrap().to_string_lossy();
        if name.to_ascii_lowercase().ends_with(".jar.disabled") {
            plain(&path)?;
            v.push(Entry {
                name: name[..name.len() - 9].into(),
                ids: health::read_jar_meta(&path).unwrap_or_default().mod_ids,
                ..Default::default()
            });
        }
    }
    Ok(v)
}
pub fn capture(root: &Path, loader: &str) -> Result<(Vec<CollectionMod>, Vec<String>)> {
    let entries = inventory(root, loader)?;
    let versions = lookup(&entries)?;
    let mut items = vec![];
    let mut missing = vec![];
    for e in entries {
        if let Some(id) = versions.get(&e.sha1).and_then(|v| v["project_id"].as_str()) {
            items.push(CollectionMod {
                project: id.into(),
                title: e.ids.first().cloned().unwrap_or(e.name),
                source: "modrinth".into(),
                note: None,
            })
        } else {
            missing.push(e.name)
        }
    }
    Ok((items, missing))
}
fn normalized(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}
fn matches_project(name: &str, project: &str) -> bool {
    let name = name.trim_end_matches(".jar");
    normalized(name) == normalized(project)
        || name.match_indices(['-', '_', '+']).any(|(i, _)| {
            name[i + 1..].starts_with(|c: char| c.is_ascii_digit())
                && normalized(&name[..i]) == normalized(project)
        })
}
pub fn collection_plan(root: &Path, mc: &str, loader: &str, kit: ModCollection) -> Result<Plan> {
    if mc.is_empty() || loader.is_empty() {
        return Err("Selecione um perfil com versão e loader definidos.".into());
    }
    let entries = installed(root, loader)?;
    let pins = load(root)?.pins;
    // Catalog IDs often differ from loader IDs. Resolve installed hashes once per kit.
    let projects = if kit.items.iter().any(|m| m.source == "modrinth") {
        let active = inventory(root, loader)?;
        lookup(&active)?
            .values()
            .filter_map(|v| v["project_id"].as_str().map(String::from))
            .collect::<BTreeSet<_>>()
    } else {
        BTreeSet::new()
    };
    let mut p = Plan {
        title: format!("Coleção {}", kit.name),
        ..Default::default()
    };
    for item in kit.items {
        let id = &item.project;
        if item.source == "modrinth" && projects.contains(id) {
            p.skipped.push(format!("Já instalado · {}", item.title));
            continue;
        }
        if let Some(reason) = skip_reason(&entries, &pins, id, None) {
            p.skipped.push(format!("{reason} · {}", item.title));
            continue;
        }
        let b = match builds(id, item.source == "curseforge", "mod", mc, loader) {
            Ok(list) => list.into_iter().next(),
            Err(e) => {
                p.skipped
                    .push(format!("Falha na consulta · {} · {e}", item.title));
                continue;
            }
        };
        let Some(b) = b else {
            p.skipped.push(format!(
                "Indisponível para {mc} / {loader} · {}",
                item.title
            ));
            continue;
        };
        if let Some(reason) = skip_reason(&entries, &pins, id, Some(&b.file)) {
            p.skipped.push(format!("{reason} · {}", item.title));
            continue;
        }
        if p.items
            .iter()
            .any(|i| i.entry.name.eq_ignore_ascii_case(&b.file))
        {
            continue;
        }
        p.items.push(Candidate {
            entry: Entry {
                name: b.file.clone(),
                ..Default::default()
            },
            source: Source::Catalog(b),
            selected: true,
        });
    }
    Ok(p)
}
#[test]
fn kits_filter_installed_and_pinned() {
    let pins = BTreeSet::from(["sodium-1.2.jar".to_string()]);
    let files = [Entry {
        name: "test.jar".into(),
        ids: vec!["jade".into()],
        ..Default::default()
    }];
    assert_eq!(skip_reason(&files, &pins, "sodium", None), Some("Fixado"));
    assert_eq!(
        skip_reason(&files, &pins, "jade", None),
        Some("Já instalado")
    );
    assert_eq!(
        skip_reason(&files, &pins, "opaque", Some("test.jar")),
        Some("Já instalado")
    );
    assert_eq!(skip_reason(&files, &pins, "other", None), None);
}
fn skip_reason(
    entries: &[Entry],
    pins: &BTreeSet<String>,
    id: &str,
    file: Option<&str>,
) -> Option<&'static str> {
    let same = |name: &str| {
        matches_project(name, id)
            || file.is_some_and(|f| {
                if f.eq_ignore_ascii_case(name) {
                    return true;
                }
                let prefix = |s: &str| {
                    s.match_indices(['-', '_', '+'])
                        .find(|(i, _)| s[i + 1..].starts_with(|c: char| c.is_ascii_digit()))
                        .map(|(i, _)| normalized(&s[..i]))
                };
                prefix(f).is_some_and(|k| !k.is_empty() && Some(k) == prefix(name))
            })
    };
    if pins.iter().any(|s| same(s)) {
        Some("Fixado")
    } else if entries
        .iter()
        .any(|e| same(&e.name) || e.ids.iter().any(|s| normalized(s) == normalized(id)))
    {
        Some("Já instalado")
    } else {
        None
    }
}
