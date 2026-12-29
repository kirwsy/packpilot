//! "Mapa dos mods": a graph of how the installed mods connect.
//!
//! Each `.jar` in a mods folder is read with `health::read_jar_meta` (fabric.mod.json,
//! mods.toml / neoforge.mods.toml and jar-in-jar ids). Required dependencies become arrows,
//! declared incompatibilities become red links, and dependencies that no installed jar
//! provides become "faltando" nodes. Positions come from a small force-directed layout so the
//! window can draw the map right away.

use crate::health::{self, BUILTIN_IDS};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Mod,
    Library,
    Missing,
}

#[derive(Clone, Debug)]
pub struct MapNode {
    pub id: String,
    pub label: String,
    pub file: String,
    pub kind: NodeKind,
    pub client_only: bool,
    pub disabled: bool,
    pub pos: [f32; 2],
    pub vel: [f32; 2],
}

#[derive(Clone, Debug)]
pub struct MapEdge {
    pub from: usize,
    pub to: usize,
    pub conflict: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ModGraph {
    pub nodes: Vec<MapNode>,
    pub edges: Vec<MapEdge>,
    pub missing_count: usize,
    pub conflict_count: usize,
    pub library_count: usize,
    pub mod_count: usize,
}

/// Libraries that other mods lean on (shown green in the centre of the map).
const KNOWN_LIBRARIES: &[&str] = &[
    "fabric-api", "fabric-language-kotlin", "architectury", "cloth-config", "cloth_config", "cloth-config2",
    "geckolib", "geckolib3", "balm", "kotlinforforge", "owo", "owo-lib", "forgeconfigapiport", "puzzleslib",
    "curios", "trinkets", "ftblibrary", "ftbteams", "bookshelf", "moonlight", "collective", "resourcefullib",
    "yet_another_config_lib_v3", "yacl", "creativecore", "citadel", "terrablender", "lithostitched",
    "playeranimator", "player-animator", "zeta", "autoreglib", "cupboard", "framework", "supermartijn642corelib",
    "supermartijn642configlib", "cardinal-components", "cardinal-components-base", "midnightlib", "libipn",
    "placebo", "patchouli", "kotlin", "prism", "fzzy_config", "athena", "searchables", "jamlib", "konkrete",
    "fancymenu", "iceberg", "ponder", "flywheel", "mru", "silk", "sinytra", "connector", "forgified-fabric-api",
];

pub fn is_known_library(id: &str) -> bool {
    let l = id.to_ascii_lowercase();
    KNOWN_LIBRARIES.contains(&l.as_str()) || l.ends_with("lib") || l.ends_with("-lib") || l.ends_with("_lib") || l.ends_with("api") && l != "api"
}

/// Turn a mod id like `sophisticated_backpacks` into "Sophisticated Backpacks".
pub fn pretty_id(id: &str) -> String {
    id.split(|c: char| c == '_' || c == '-' || c == '.')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Read every mod in `mods_dir` and build the map (layout included).
pub fn build(mods_dir: &Path) -> ModGraph {
    let mut paths: Vec<_> = std::fs::read_dir(mods_dir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect())
        .unwrap_or_default();
    paths.sort();
    let mut metas = vec![];
    for p in paths {
        let low = p.file_name().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let disabled = low.ends_with(".jar.disabled");
        if !(low.ends_with(".jar") || disabled) {
            continue;
        }
        if let Some(m) = health::read_jar_meta(&p) {
            metas.push((m, disabled));
        }
    }
    build_from_metas(&metas)
}

fn build_from_metas(metas: &[(health::JarMeta, bool)]) -> ModGraph {
    let mut g = ModGraph::default();
    // id (and provided / nested ids) -> node index
    let mut owner: HashMap<String, usize> = HashMap::new();
    for (m, disabled) in metas {
        let primary = m.mod_ids.first().cloned().unwrap_or_else(|| {
            m.file.trim_end_matches(".disabled").trim_end_matches(".jar").to_lowercase()
        });
        let idx = g.nodes.len();
        g.nodes.push(MapNode {
            label: pretty_id(&primary),
            id: primary.clone(),
            file: m.file.clone(),
            kind: NodeKind::Mod,
            client_only: m.client_only,
            disabled: *disabled,
            pos: [0.0, 0.0],
            vel: [0.0, 0.0],
        });
        for id in m.mod_ids.iter().chain(m.provides.iter()) {
            owner.entry(id.clone()).or_insert(idx);
        }
        owner.entry(primary).or_insert(idx);
    }
    // Copies bundled inside another jar (jar-in-jar) only answer for ids no real jar has,
    // so a mod that carries a few Fabric API modules isn't drawn as everyone's library.
    let mut nested_owner: HashMap<String, usize> = HashMap::new();
    for (idx, (m, _)) in metas.iter().enumerate() {
        for id in &m.nested_ids {
            if !owner.contains_key(id) {
                nested_owner.entry(id.clone()).or_insert(idx);
            }
        }
    }
    // Fabric API answers for all of its "fabric-*" modules.
    let fabric_api = owner.get("fabric-api").or_else(|| owner.get("fabric")).copied();
    if let Some(fa) = fabric_api {
        owner.entry("fabric".into()).or_insert(fa);
        owner.entry("fabric-api".into()).or_insert(fa);
    }

    // The pack's loader decides which dependency list of a two-loader jar counts.
    let fabric_n = metas.iter().filter(|(m, _)| m.has_fabric).count();
    let forge_n = metas.iter().filter(|(m, _)| m.has_forge || m.has_neoforge).count();
    let loader = if fabric_n >= forge_n { "fabric" } else { "forge" };

    let mut missing: BTreeMap<String, usize> = BTreeMap::new();
    let mut seen_edges: BTreeSet<(usize, usize, bool)> = BTreeSet::new();
    for (i, (m, disabled)) in metas.iter().enumerate() {
        if *disabled {
            continue; // a switched-off mod isn't loaded, so its needs don't count
        }
        for dep in m.depends_for(loader) {
            if BUILTIN_IDS.contains(&dep.as_str()) {
                continue;
            }
            let target = if let Some(&t) = owner.get(dep) {
                Some(t)
            } else if dep.starts_with("fabric-") && fabric_api.is_some() {
                fabric_api
            } else if metas[i].0.nested_ids.contains(dep) {
                // the mod carries this library inside itself
                continue;
            } else if let Some(&t) = nested_owner.get(dep) {
                Some(t)
            } else {
                None
            };
            let to = match target {
                Some(t) if t == i => continue,
                Some(t) => t,
                None => *missing.entry(dep.clone()).or_insert_with(|| {
                    let idx = g.nodes.len();
                    g.nodes.push(MapNode {
                        id: dep.clone(),
                        label: pretty_id(dep),
                        file: String::new(),
                        kind: NodeKind::Missing,
                        client_only: false,
                        disabled: false,
                        pos: [0.0, 0.0],
                        vel: [0.0, 0.0],
                    });
                    idx
                }),
            };
            if seen_edges.insert((i, to, false)) {
                g.edges.push(MapEdge { from: i, to, conflict: false });
            }
        }
        for brk in &m.breaks {
            if BUILTIN_IDS.contains(&brk.as_str()) {
                continue;
            }
            if let Some(&t) = owner.get(brk) {
                if t != i {
                    let key = (i.min(t), i.max(t), true);
                    if seen_edges.insert(key) {
                        g.edges.push(MapEdge { from: i, to: t, conflict: true });
                    }
                }
            }
        }
    }

    // Libraries: known library ids, or mods several others need while needing little themselves.
    let mut dependents = vec![0usize; g.nodes.len()];
    let mut needs = vec![0usize; g.nodes.len()];
    for e in g.edges.iter().filter(|e| !e.conflict) {
        dependents[e.to] += 1;
        needs[e.from] += 1;
    }
    for (i, n) in g.nodes.iter_mut().enumerate() {
        if n.kind == NodeKind::Mod && (is_known_library(&n.id) || (dependents[i] >= 2 && needs[i] <= 1)) {
            n.kind = NodeKind::Library;
        }
    }
    g.missing_count = g.nodes.iter().filter(|n| n.kind == NodeKind::Missing).count();
    g.library_count = g.nodes.iter().filter(|n| n.kind == NodeKind::Library).count();
    g.mod_count = g.nodes.iter().filter(|n| n.kind == NodeKind::Mod).count();
    g.conflict_count = g.edges.iter().filter(|e| e.conflict).count();
    layout(&mut g, &dependents, &needs);
    g
}

/// Obsidian / D3-style force-directed layout: degree-scaled spring lengths keep clusters
/// distinct without collapsing around Fabric API, collision pushes circular icons apart,
/// and isolated mods form a clean outer constellation.
fn layout(g: &mut ModGraph, dependents: &[usize], needs: &[usize]) {
    let n = g.nodes.len();
    if n == 0 {
        return;
    }
    let connected = |i: usize| dependents[i] + needs[i] > 0;
    let ring_r = (n as f32).sqrt().max(3.0) * 68.0;

    let mut conn_nodes: Vec<usize> = (0..n).filter(|&i| connected(i)).collect();
    let mut iso_nodes: Vec<usize> = (0..n).filter(|&i| !connected(i)).collect();
    conn_nodes.sort_by(|&a, &b| dependents[b].cmp(&dependents[a]));
    iso_nodes.sort_by(|a, b| g.nodes[*a].label.cmp(&g.nodes[*b].label));

    let cm = conn_nodes.len().max(1) as f32;
    for (j, &i) in conn_nodes.iter().enumerate() {
        let a = j as f32 * 2.3999632; // golden angle spiral
        let r = if dependents[i] >= 12 {
            ring_r * 0.22 * ((j as f32 + 1.0) / cm).sqrt()
        } else {
            ring_r * (0.28 + 0.65 * ((j as f32 + 1.0) / cm).sqrt())
        };
        g.nodes[i].pos = [r * a.cos(), r * a.sin()];
    }

    let im = iso_nodes.len().max(1) as f32;
    let outer_r = (ring_r * 1.12).max(320.0);
    for (j, &i) in iso_nodes.iter().enumerate() {
        let a = j as f32 * 2.3999632;
        let t = (j as f32 + 0.5) / im;
        let band = outer_r * (0.88 + 0.42 * t);
        g.nodes[i].pos = [band * a.cos(), band * a.sin()];
    }

    if n == 1 {
        return;
    }

    let iterations = if n > 300 { 140 } else { 200 };
    for step in 0..iterations {
        let alpha = (1.0 - step as f32 / iterations as f32).max(0.08);
        step_forces(g, dependents, needs, None, alpha, 0.72);
    }

    // Centre on (0, 0)
    let (sx, sy) = g.nodes.iter().fold((0.0, 0.0), |a, nd| (a.0 + nd.pos[0], a.1 + nd.pos[1]));
    let (cx, cy) = (sx / n as f32, sy / n as f32);
    for nd in g.nodes.iter_mut() {
        nd.pos[0] -= cx;
        nd.pos[1] -= cy;
        nd.vel = [0.0, 0.0];
    }
}

/// One live physics step (used during initial layout and while dragging nodes like Obsidian).
pub fn step_forces(
    g: &mut ModGraph,
    dependents: &[usize],
    needs: &[usize],
    pinned: Option<usize>,
    alpha: f32,
    damping: f32,
) {
    let n = g.nodes.len();
    if n <= 1 || alpha <= 0.001 {
        return;
    }
    let mut disp = vec![[0.0f32; 2]; n];
    let outer_r = ((n as f32).sqrt().max(3.0) * 68.0 * 1.12).max(320.0);

    // Pairwise repulsion + collision avoidance so circular icons + labels don't stack.
    for i in 0..n {
        let r_i = 18.0 + (dependents[i].min(36) as f32).sqrt() * 2.2;
        for j in (i + 1)..n {
            let dx = g.nodes[i].pos[0] - g.nodes[j].pos[0];
            let dy = g.nodes[i].pos[1] - g.nodes[j].pos[1];
            let d2 = dx * dx + dy * dy;
            if d2 > 1_200_000.0 {
                continue;
            }
            let dist = d2.sqrt().max(1.0);
            let (ux, uy) = (dx / dist, dy / dist);

            // Charge repulsion keeps clusters separated like Obsidian
            let charge = (4600.0 / (d2 + 240.0)) * alpha;
            let r_j = 18.0 + (dependents[j].min(36) as f32).sqrt() * 2.2;
            let min_sep = r_i + r_j + 46.0;
            let collide = if dist < min_sep { (min_sep - dist) * 0.48 } else { 0.0 };
            let push = charge + collide;

            disp[i][0] += ux * push;
            disp[i][1] += uy * push;
            disp[j][0] -= ux * push;
            disp[j][1] -= uy * push;
        }
    }

    // Spring links: high-degree libraries (e.g. Fabric API) get longer rest distance and softer pull
    // so small mod families (Create, YUNG's, etc.) stay in distinct clusters.
    for e in &g.edges {
        let (a, b) = (e.from, e.to);
        let dx = g.nodes[b].pos[0] - g.nodes[a].pos[0];
        let dy = g.nodes[b].pos[1] - g.nodes[a].pos[1];
        let dist = (dx * dx + dy * dy).sqrt().max(1.0);
        let deg = (dependents[a] + dependents[b]).max(1) as f32;
        let ideal = if e.conflict {
            85.0
        } else {
            105.0 + deg.sqrt() * 34.0
        };
        let strength = (0.30 / deg.powf(0.38)) * alpha;
        let f = (dist - ideal) * strength;
        let (ux, uy) = (dx / dist, dy / dist);
        disp[a][0] += ux * f;
        disp[a][1] += uy * f;
        disp[b][0] -= ux * f;
        disp[b][1] -= uy * f;
    }

    // Gentle centering for connected nodes; soft outer scatter for isolated mods.
    for i in 0..n {
        let p = g.nodes[i].pos;
        if dependents[i] + needs[i] > 0 {
            let grav = 0.012 * alpha;
            disp[i][0] -= p[0] * grav;
            disp[i][1] -= p[1] * grav;
        } else {
            let dist = (p[0] * p[0] + p[1] * p[1]).sqrt().max(1.0);
            if dist < outer_r * 0.85 {
                let push_out = (outer_r * 0.85 - dist) * 0.02 * alpha;
                disp[i][0] += (p[0] / dist) * push_out;
                disp[i][1] += (p[1] / dist) * push_out;
            } else if dist > outer_r * 1.45 {
                let pull_in = (dist - outer_r * 1.45) * 0.02 * alpha;
                disp[i][0] -= (p[0] / dist) * pull_in;
                disp[i][1] -= (p[1] / dist) * pull_in;
            }
        }
    }

    for (i, nd) in g.nodes.iter_mut().enumerate() {
        if Some(i) == pinned {
            nd.vel = [0.0, 0.0];
            continue;
        }
        nd.vel[0] = (nd.vel[0] + disp[i][0]) * damping;
        nd.vel[1] = (nd.vel[1] + disp[i][1]) * damping;
        let spd = (nd.vel[0] * nd.vel[0] + nd.vel[1] * nd.vel[1]).sqrt();
        if spd > 28.0 {
            nd.vel[0] = nd.vel[0] / spd * 28.0;
            nd.vel[1] = nd.vel[1] / spd * 28.0;
        }
        nd.pos[0] += nd.vel[0];
        nd.pos[1] += nd.vel[1];
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MapFilter { All, Libraries, Client, Problems }

impl MapFilter {
    pub fn includes(self, node: &MapNode, problem: bool) -> bool {
        match self {
            Self::All => true,
            Self::Libraries => node.kind == NodeKind::Library,
            Self::Client => node.client_only,
            Self::Problems => problem,
        }
    }
}

impl ModGraph {
    /// Walk each direction separately so a shared library never pulls in unrelated siblings.
    pub fn chain(&self, start: usize) -> BTreeSet<usize> {
        let mut result = BTreeSet::new();
        for reverse in [false, true] {
            let mut adj = vec![Vec::new(); self.nodes.len()];
            for edge in self.edges.iter().filter(|e| !e.conflict) {
                if reverse { adj[edge.to].push(edge.from); }
                else { adj[edge.from].push(edge.to); }
            }
            let mut stack = vec![start];
            let mut seen = BTreeSet::new();
            while let Some(i) = stack.pop() {
                if seen.insert(i) { stack.extend(&adj[i]); }
            }
            result.extend(seen);
        }
        result.extend(self.relations(start).2);
        result
    }

    /// Step live physics for interactive dragging without blocking the UI.
    pub fn step_live(&mut self, pinned: Option<usize>, alpha: f32) {
        let n = self.nodes.len();
        let mut dependents = vec![0usize; n];
        let mut needs = vec![0usize; n];
        for e in self.edges.iter().filter(|e| !e.conflict) {
            dependents[e.to] += 1;
            needs[e.from] += 1;
        }
        step_forces(self, &dependents, &needs, pinned, alpha, 0.78);
    }
    /// Names of the nodes `i` needs, is needed by, and conflicts with.
    pub fn relations(&self, i: usize) -> (Vec<usize>, Vec<usize>, Vec<usize>) {
        let mut needs = vec![];
        let mut used_by = vec![];
        let mut conflicts = vec![];
        for e in &self.edges {
            if e.conflict {
                if e.from == i {
                    conflicts.push(e.to);
                } else if e.to == i {
                    conflicts.push(e.from);
                }
            } else if e.from == i {
                needs.push(e.to);
            } else if e.to == i {
                used_by.push(e.from);
            }
        }
        (needs, used_by, conflicts)
    }

    /// Nodes that are part of a problem (missing piece, its owners, or a conflict).
    pub fn problem_nodes(&self) -> BTreeSet<usize> {
        let mut s = BTreeSet::new();
        for e in &self.edges {
            if e.conflict || self.nodes[e.to].kind == NodeKind::Missing {
                s.insert(e.from);
                s.insert(e.to);
            }
        }
        s
    }

    /// Plain-words summary (also what the AI tool returns).
    pub fn summary(&self) -> String {
        let mut parts = vec![format!("{} mod(s) e {} biblioteca(s)", self.mod_count, self.library_count)];
        if self.missing_count > 0 {
            parts.push(format!("{} dependência(s) faltando", self.missing_count));
        }
        if self.conflict_count > 0 {
            parts.push(format!("{} conflito(s)", self.conflict_count));
        }
        if self.missing_count == 0 && self.conflict_count == 0 {
            parts.push("nenhuma dependência faltando ou conflito".into());
        }
        parts.join(" · ")
    }

    pub fn to_json(&self) -> Value {
        let name = |i: usize| self.nodes[i].id.clone();
        let missing: Vec<Value> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.kind == NodeKind::Missing)
            .map(|(i, n)| {
                let needed_by: Vec<String> = self.edges.iter().filter(|e| e.to == i && !e.conflict).map(|e| name(e.from)).collect();
                json!({"id": n.id, "neededBy": needed_by})
            })
            .collect();
        let conflicts: Vec<Value> = self.edges.iter().filter(|e| e.conflict).map(|e| json!([name(e.from), name(e.to)])).collect();
        let libraries: Vec<Value> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.kind == NodeKind::Library)
            .map(|(i, n)| json!({"id": n.id, "file": n.file, "usedBy": self.edges.iter().filter(|e| e.to == i && !e.conflict).count()}))
            .collect();
        json!({
            "summary": self.summary(),
            "modCount": self.mod_count,
            "libraryCount": self.library_count,
            "missing": missing,
            "conflicts": conflicts,
            "libraries": libraries,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(file: &str, id: &str, deps: &[&str], breaks: &[&str]) -> (health::JarMeta, bool) {
        (
            health::JarMeta {
                file: file.into(),
                mod_ids: vec![id.into()],
                depends: deps.iter().map(|s| s.to_string()).collect(),
                fabric_depends: deps.iter().map(|s| s.to_string()).collect(),
                breaks: breaks.iter().map(|s| s.to_string()).collect(),
                has_fabric: true,
                ..Default::default()
            },
            false,
        )
    }

    #[test]
    fn filters_and_directed_chains() {
        let mut g = build_from_metas(&[
            meta("a.jar", "alpha", &["bravo"], &[]),
            meta("b.jar", "bravo", &["charlie"], &[]),
            meta("c.jar", "charlie", &[], &[]),
            meta("d.jar", "delta", &["charlie"], &[]),
        ]);
        assert_eq!(g.chain(0), BTreeSet::from([0, 1, 2]));
        assert_eq!(g.chain(2), BTreeSet::from([0, 1, 2, 3]));
        g.edges.push(MapEdge { from: 2, to: 1, conflict: false });
        assert_eq!(g.chain(0).len(), 3);
        g.nodes[0].client_only = true;
        assert!(MapFilter::All.includes(&g.nodes[0], false));
        assert!(MapFilter::Client.includes(&g.nodes[0], false));
        assert!(MapFilter::Libraries.includes(&g.nodes[2], false));
        assert!(!MapFilter::Problems.includes(&g.nodes[0], false));
        assert!(MapFilter::Problems.includes(&g.nodes[0], true));
    }

    #[test]
    fn builds_edges_libraries_missing_and_conflicts() {
        let metas = vec![
            meta("fabric-api.jar", "fabric-api", &[], &[]),
            meta("create.jar", "create", &["fabric-api", "fabric-networking-api-v1", "flywheel_missing"], &[]),
            meta("waystones.jar", "waystones", &["balm", "fabric-api"], &[]),
            meta("balm.jar", "balm", &["fabric-api"], &[]),
            meta("optimizer.jar", "lithium", &["fabric-api"], &["canary"]),
            meta("canary.jar", "canary", &[], &[]),
        ];
        let g = build_from_metas(&metas);
        assert_eq!(g.missing_count, 1);
        assert_eq!(g.conflict_count, 1);
        let fa = g.nodes.iter().position(|n| n.id == "fabric-api").unwrap();
        assert_eq!(g.nodes[fa].kind, NodeKind::Library);
        let balm = g.nodes.iter().position(|n| n.id == "balm").unwrap();
        assert_eq!(g.nodes[balm].kind, NodeKind::Library);
        // fabric-networking-api-v1 resolves to Fabric API, not a missing node
        assert!(!g.nodes.iter().any(|n| n.id == "fabric-networking-api-v1"));
        let create = g.nodes.iter().position(|n| n.id == "create").unwrap();
        let (needs, _, _) = g.relations(create);
        assert_eq!(needs.len(), 2);
        assert!(g.problem_nodes().contains(&create));
        // layout gives distinct positions
        assert!(g.nodes.iter().all(|n| n.pos[0].is_finite() && n.pos[1].is_finite()));
        assert_ne!(g.nodes[0].pos, g.nodes[1].pos);
        assert!(g.summary().contains("faltando"));
    }
}
