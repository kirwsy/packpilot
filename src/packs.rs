//! Per-instance records and offline diagnostics. All expensive work runs on a worker.
use crate::{backup, health, minecraft, storage};
use serde::{Serialize, Deserialize};
use std::{collections::BTreeSet, fs, io::{Read, Seek, SeekFrom}, path::{Path, PathBuf}};
use sha2::{Sha256, Digest};
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String { e.to_string() }

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    #[serde(default)] pub sha1:String,
    pub name: String, pub ids: Vec<String>, pub version: String, pub hash: String,
    pub client: bool, pub needs: Vec<String>, pub provides: Vec<String>,
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Notes {
    pub goal: String, pub preferences: String, pub fixes: String,
    pub pins: BTreeSet<String>, pub good: String, pub loader: String,
    pub baseline: Vec<Entry>, pub events: Vec<Change>,
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Change {
    pub at: u64, pub title: String, pub snapshot: String, pub old: String, pub new: String, pub hash: String,
}
fn data(root: &Path) -> PathBuf { root.join(".packpilot-backups").join("memory.json") }
pub fn load(root: &Path) -> Result<Notes> {
    match fs::read(data(root)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(err),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Notes::default()),
        Err(e) => Err(err(e)),
    }
}
pub fn change(root: &Path, edit: impl FnOnce(&mut Notes)) -> Result<()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _lock = LOCK.lock().map_err(err)?;
    if !root.is_dir() { return Err("Pasta do pack indisponível.".into()); }
    let mut n = load(root)?;
    edit(&mut n);
    fs::create_dir_all(data(root).parent().unwrap()).map_err(err)?;
    storage::atomic_write(&data(root), &serde_json::to_vec_pretty(&n).map_err(err)?).map_err(err)
}
pub fn record(root: &Path, actions: Vec<Change>) -> Result<()> {
    change(root, |n| {
        for mut action in actions {
            action.at = storage::now_secs();
            n.events.insert(0, action);
        }
        n.events.truncate(500);
    }).map_err(|e| format!("Alteração aplicada, mas o histórico não foi salvo. {e}"))
}
pub fn note(root: &Path, title: String) -> Result<()> {
    record(root, vec![Change { title, ..Default::default() }])
}
pub fn context(root: &Path) -> String {
    let Ok(n) = load(root) else { return String::new() };
    let recent: Vec<_> = n.events.iter().take(6).map(|c| c.title.as_str()).collect();
    format!("\n<pack_memory>Preferências do usuário para este pack. Não remova nem troque os arquivos fixados. Objetivo: {}\nPreferências: {}\nSoluções anteriores: {}\nFixados: {:?}\nÚltima configuração confirmada: {} {}\nAlterações recentes: {:?}</pack_memory>",
        n.goal, n.preferences, n.fixes, n.pins, n.good, n.loader, recent)
}
pub(crate) fn plain(p: &Path) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(p).map_err(err)?;
    #[cfg(windows)]
    let link = std::os::windows::fs::MetadataExt::file_attributes(&m) & 0x400 != 0;
    #[cfg(not(windows))]
    let link = m.is_symlink();
    if link || !(m.is_file() || m.is_dir()) { return Err(format!("Link ou arquivo especial ignorado por segurança: {}", p.display())); }
    Ok(m)
}
fn children(p: &Path) -> Result<Vec<PathBuf>> {
    if !p.try_exists().map_err(err)? { return Ok(vec![]); }
    plain(p)?;
    let mut out = fs::read_dir(p).map_err(err)?.map(|e| e.map(|x| x.path())).collect::<std::io::Result<Vec<_>>>().map_err(err)?;
    out.sort();
    Ok(out)
}
pub fn hash(p: &Path) -> Result<String> {
    plain(p)?;
    let mut h = Sha256::new();
    std::io::copy(&mut fs::File::open(p).map_err(err)?, &mut h).map_err(err)?;
    Ok(format!("{:x}", h.finalize()))
}
pub fn inventory(root: &Path, loader: &str) -> Result<Vec<Entry>> {
    read_inventory(root,loader,None,true)
}
fn read_inventory(root:&Path, loader:&str, parsed:Option<Vec<health::JarMeta>>, hashes:bool)->Result<Vec<Entry>>{
    let mut by_name=parsed.map(|jars|jars.into_iter().map(|m|(m.file.clone(),m)).collect::<std::collections::HashMap<_,_>>());
    if !root.is_dir() { return Err("Pasta não encontrada.".into()); }
    let mut out = vec![];
    for path in children(&root.join("mods"))? {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.to_lowercase().ends_with(".jar") { continue; }
        let (sha1,hash) = if hashes { plain(&path)?; crate::security::hash_file(&path)? } else { Default::default() };
        let m = match &mut by_name {
            Some(map)=>map.remove(&name),
            None=>health::read_jar_meta(&path),
        }.unwrap_or_default();
        let needs = m.depends_for(loader).to_vec();
        let provides = m.provides.into_iter().chain(m.nested_ids).collect();
        out.push(Entry { sha1,name, ids:m.mod_ids, version:m.version, client:m.client_only, hash, needs, provides });
    }
    Ok(out)
}
mod batch;
pub use batch::*;
pub fn diff(a:&[Entry], b:&[Entry])->Vec<String>{ PackDiff::between(a,b).lines() }
pub fn mark(root: &Path, loader: &str, version: &str) -> Result<String> {
    let stage = backup::Stage::new(root)?;
    let baseline = inventory(root, loader)?;
    let s = stage.snapshot("Sessão confirmada")?;
    change(root, |n| { n.good = s.id; n.loader = format!("{loader} · {version}"); n.baseline = baseline; })?;
    note(root, "Marcou a configuração como funcional".into())?;
    Ok("Sessão funcional salva. Os mundos ficam fora deste ponto.".into())
}

pub struct CrashHint {
    pub cause: String,
    pub suggestion: &'static str,
}

pub fn analyze_crash(log: &str, health: &health::HealthReport) -> Vec<CrashHint> {
    // Only infer causes from unstructured evidence. A dependency range checked
    // against the installed JAR is already conclusive, even for a Forge-named file.
    use crate::i18n::tr;
    let other = health.issues.iter().skip(health.version_conflicts.len()).cloned().collect::<Vec<_>>();
    let text = format!("{}\n{}", log, other.join("\n")).to_lowercase();
    let has = |patterns: &[&str]| patterns.iter().any(|s| text.contains(s));
    let mut hints = Vec::new();
    let mut add = |cause: &str, suggestion| hints.push(CrashHint { cause: cause.into(), suggestion });
    if has(&["unsupportedclassversionerror", "class file version", "unsupported class version", "unsupported class file major version"]) {
        add(tr("Versão do Java incompatível", "Incompatible Java version"),
            tr("Confira o Java exigido pelo mod e pelo Minecraft e selecione essa versão no perfil do launcher.", "Check the Java version required by the mod and Minecraft, then select it in the launcher."));
    }
    if has(&["outofmemoryerror", "heap space", "gc overhead limit exceeded"]) {
        add(tr("O Java ficou sem memória", "Java ran out of memory"),
            tr("Confira o limite de RAM no launcher. Se houver memória livre, aumente o limite aos poucos ou reduza a distância de renderização.", "Check the launcher memory limit. Increase it gradually if memory is available or reduce render distance."));
    }
    let loader = |line: &str| {
        line.contains("fabric loader") || line.split(|c: char| !c.is_alphanumeric())
            .any(|word| matches!(word, "fabricloader" | "neoforge" | "forge"))
    };
    let mut dependency = !health.missing.is_empty() || has(&["missing or unsupported mandatory dependencies", "incompatible mod set", "missing dependency", "dependência ausente", "biblioteca faltando", "incompatible mods found", "mas este perfil usa fabric", "é de fabric, mas este perfil usa"]);
    let mut outdated = false;
    let mut graphics = false;
    for line in text.lines() {
        let target = ["requires ", "requer ", "precisa de ", "depends on ", "exige "].iter()
            .find_map(|verb| line.split_once(verb).map(|(_, tail)| tail));
        let requires = target.is_some();
        let subject = target.unwrap_or(line).rsplit(".jar").next().unwrap_or("");
        if loader(subject) && (line.contains("too old") || line.contains("desatualizado") ||
            line.contains("or later") || line.contains("or above") || line.contains("or newer") ||
            line.contains("ou mais novo") || line.contains("or higher") || line.contains("outdated") ||
            (requires && (line.contains(">=") || line.contains("at least") || line.contains("version") || line.contains(" or greater")))) {
            outdated = true;
        } else if requires || line.contains("versão incompatível") {
            dependency = true;
        }
        let renderers = ["optifine", "sodium", "iris", "embeddium"];
        if renderers.iter().any(|s| line.contains(s)) && ["incompat", "conflict", "conflit", "cannot be used", "not compatible"].iter().any(|s| line.contains(s)) {
            graphics = true;
        }
    }
    if dependency {
        add(tr("Dependência ausente ou versão incompatível", "Missing or incompatible dependency"),
            tr("Confira qual biblioteca o mod exige e instale a versão indicada para o Minecraft e o loader do pack.", "Check which library the mod requires and install a version compatible with this game version and loader."));
    }
    if outdated {
        add(tr("O loader pode estar desatualizado", "The loader may be outdated"),
            tr("Compare a versão instalada com a mínima exigida no log. Atualize o loader no launcher mantendo a versão do Minecraft.", "Compare the installed loader with the minimum version in the log. Update the loader without changing the game version."));
    }
    if graphics || (has(&["optifine"]) && has(&["sodium", "iris", "embeddium"])) || (has(&["sodium"]) && has(&["embeddium"])) {
        add(tr("Possível conflito entre mods gráficos", "Possible graphics mod conflict"),
            tr("Teste sem OptiFine se usar Iris, Sodium ou Embeddium. Evite usar Sodium e Embeddium juntos.", "Try disabling OptiFine with Iris, Sodium or Embeddium. Avoid using both Sodium and Embeddium."));
    }
    if let Some(line) = log.lines().find(|line| {
        let l = line.to_ascii_lowercase();
        ["mixinapplyerror", "invalidinjectionexception", "mixin apply failed", "mixin transformation of"].iter().any(|s| l.contains(s))
    }) {
        let source = line.split_once("from mod ").and_then(|(_, rest)| rest.split_whitespace().next())
            .or_else(|| line.split_whitespace().find(|s| s.contains(".json")))
            .or_else(|| line.split_whitespace().find(|s| s.contains("Mixin") && !s.contains("Error") && !s.contains("Exception")))
            .or_else(|| line.split_once("transformation of ").and_then(|(_, rest)| rest.split_whitespace().next()));
        let mut cause = String::from(tr("Falha ao aplicar um mixin", "Mixin application failed"));
        if let Some(s) = source {
            cause.push_str(&format!(" · {}", s.chars().take(100).collect::<String>()));
        }
        add(&cause,
            tr("Confira o mod citado no erro e atualize-o para a versão do pack. Teste com ele desativado para confirmar.", "Check the mod mentioned in the error. Try updating it or testing a copy with the mod disabled."));
    }
    if has(&["zipexception", "invalid cen header", "error in opening zip file", "zip end header not found"]) {
        add(tr("Arquivo JAR ou ZIP possivelmente corrompido", "Possibly corrupted JAR or ZIP"),
            tr("Procure o nome do arquivo perto do erro e baixe outra cópia da mesma versão na página oficial do projeto.", "Look for the filename near the error. Download the same version again from the official project page."));
    }
    hints
}

pub struct Diagnosis {
    pub hints: Vec<CrashHint>,
    pub health: health::HealthReport, pub files: Vec<Entry>, pub changes: Vec<String>,
    pub suspects: Vec<String>, pub errors: Vec<String>, pub unknown: Vec<String>,
}
fn tail(file: &Path) -> Result<String> {
    let mut f = fs::File::open(file).map_err(err)?;
    let size = f.metadata().map_err(err)?.len();
    f.seek(SeekFrom::Start(size.saturating_sub(2_000_000))).map_err(err)?;
    let mut buf = vec![];
    f.take(2_000_000).read_to_end(&mut buf).map_err(err)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}
pub fn diagnose(root: &Path, loader: &str, log: Option<&Path>) -> Result<Diagnosis> {
    let n = load(root)?;
    let mut parsed=Vec::new();
    let health = health::inspect_pack(root,Some(loader),&mut parsed);
    let files=read_inventory(root,&health.loader,Some(parsed),!n.good.is_empty())?;
    let changes = if n.good.is_empty() { vec![] } else { diff(&files, &n.baseline) };
    let text = match log {
        Some(p) => tail(p)?,
        None => {
            let v = minecraft::read_crash_report(&root.to_string_lossy());
            [&v["crashReport"]["content"], &v["lastErrorExcerpt"], &v["latestLogTail"]].iter()
                .filter_map(|x| x.as_str()).collect::<Vec<_>>().join("\n")
        }
    };
    let errors: Vec<String> = text.lines().filter(|l| {
        let l = l.to_lowercase();
        ["caused by:", "exception", "fatal", "error", "failed", "suspected", "requires", "incompatible"].iter().any(|s| l.contains(s))
    }).rev().take(24).map(|l| l.chars().take(380).collect()).collect();
    let evidence = errors.join(" ").to_lowercase();
    let words: BTreeSet<_> = evidence.split(|c:char| !c.is_alphanumeric() && c!='_' && c!='-').collect();
    let suspects = files.iter().filter(|f| evidence.contains(&f.name.to_lowercase()) ||
        f.ids.iter().any(|id| words.contains(id.as_str()))).map(|f| f.name.clone()).collect();
    let unknown = files.iter().filter(|f| f.ids.is_empty()).map(|f| f.name.clone()).collect();
    Ok(Diagnosis { hints: analyze_crash(&text, &health), health, files, changes, suspects, errors, unknown })
}

// Disable dependents together with their providers, never leave a group half enabled.
pub fn group(files: &[Entry], seeds: &[String]) -> BTreeSet<String> {
    let mut disabled: BTreeSet<_> = seeds.iter().cloned().collect();
    loop {
        let mut missing = BTreeSet::new();
        for f in files.iter().filter(|f| disabled.contains(&f.name)) {
            missing.extend(f.ids.iter().chain(&f.provides));
        }
        for f in files.iter().filter(|f| !disabled.contains(&f.name)) {
            for id in f.ids.iter().chain(&f.provides) { missing.remove(id); }
        }
        let before = disabled.len();
        for f in files {
            if f.needs.iter().any(|id| missing.contains(id)) { disabled.insert(f.name.clone()); }
        }
        if before == disabled.len() { return disabled; }
    }
}

fn tree(src: &Path, dst: Option<&Path>) -> Result<u64> {
    let mut total = 0;
    for p in children(src)? {
        let m = plain(&p)?;
        let target = dst.map(|d| d.join(p.file_name().unwrap()));
        if m.is_dir() {
            if let Some(d) = &target { fs::create_dir(d).map_err(err)?; }
            total += tree(&p, target.as_deref())?;
        } else {
            total += m.len();
            if let Some(d) = &target { fs::copy(p,d).map_err(err)?; }
        }
    }
    Ok(total)
}
pub fn duplicate(root: &Path, parent: &Path, mc: &str, loader: &str, lv: &str, disabled: &BTreeSet<String>) -> Result<PathBuf> {
    let _lock = backup::lock_profile(root)?;
    let base = parent.canonicalize().map_err(err)?;
    if base.starts_with(root.canonicalize().map_err(err)?) { return Err("Escolha uma pasta fora da instância original.".into()); }
    let dst = base.join(format!("Packpilot-{}-{}", if disabled.is_empty() {"copia"} else {"teste"}, storage::now_secs()));
    fs::create_dir(&dst).map_err(err)?;
    for sub in ["mods","config","defaultconfigs","shaderpacks","resourcepacks","kubejs","scripts","patchouli_books"] {
        let from = root.join(sub);
        if !from.exists() { continue; }
        let to = dst.join(sub);
        fs::create_dir(&to).map_err(err)?;
        tree(&from, Some(&to))?;
    }
    for file in ["options.txt","optionsof.txt","optionsshaders.txt"] {
        let p = root.join(file);
        if p.exists() { plain(&p)?; fs::copy(p,dst.join(file)).map_err(err)?; }
    }
    for name in disabled {
        if !minecraft::safe_basename(name) || name.contains(':') { return Err("Nome inválido.".into()); }
        minecraft::toggle_mod_file(&dst.join("mods").to_string_lossy(), name)?;
    }
    minecraft::write_pack_meta(&dst,"Cópia Packpilot",mc,loader,lv);
    note(root, format!("Cópia sem mundos em {} · {} desativados", dst.display(), disabled.len()))?;
    Ok(dst)
}

mod worlds;
pub use worlds::World;
fn world_dir(root: &Path, world: &Path) -> PathBuf {
    root.join(".packpilot-backups/worlds").join(world.file_name().unwrap())
}
pub fn worlds(root: &Path) -> Result<Vec<World>> {
    let mut list = vec![];
    for path in children(&root.join("saves"))? {
        if !plain(&path)?.is_dir() || !path.join("level.dat").is_file() { continue; }
        let last = plain(&path.join("level.dat"))?.modified().map_err(err)?.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
        let size = tree(&path, None)?;
        let backups = children(&world_dir(root,&path))?.iter().filter(|d| d.join("level.dat").is_file() && d.extension().is_none()).count();
        list.push(World::load(path, last, size, backups));
    }
    list.sort_by_key(|w| std::cmp::Reverse(w.last));
    Ok(list)
}
pub fn backup_world(root: &Path, world: &Path, restore: bool) -> Result<String> {
    if world.parent() != Some(root.join("saves").as_path()) { return Err("Mundo de outra instância.".into()); }
    let _lock = backup::lock_profile(root)?;
    let dir = world_dir(root, world);
    fs::create_dir_all(&dir).map_err(err)?;
    let (from,to) = if restore {
        let last = children(&dir)?.into_iter().filter(|p| p.extension().is_none() && p.join("level.dat").is_file()).last().ok_or("Sem backup.")?;
        (last, root.join("saves").join(format!("Restaurado-{}", storage::now_secs())))
    } else {
        (world.to_owned(),dir.join(storage::now_secs().to_string()))
    };
    if !from.join("level.dat").is_file() || to.exists() { return Err("Origem ou destino inválido.".into()); }
    let tmp = dir.join(format!("{}.partial", storage::now_secs()));
    fs::create_dir(&tmp).map_err(err)?;
    tree(&from, Some(&tmp))?;
    fs::rename(&tmp,&to).map_err(err)?;
    let msg = format!("Cópia criada em {}",to.display());
    note(root,msg.clone())?;
    Ok(msg)
}

pub const PRESETS: [(&str, [i32;5]);3] = [
    ("FPS", [8,5,0,2,120]), ("Equilíbrio",[12,8,1,1,90]), ("Qualidade",[20,12,1,0,120])
];
pub fn options(text: &str, preset: usize) -> Result<String> {
    let (_, values) = PRESETS.get(preset).ok_or("Perfil inválido.")?;
    let mut lines: Vec<_> = text.lines().map(String::from).collect();
    for (key,value) in ["renderDistance","simulationDistance","graphicsMode","particles","maxFps"].iter().zip(values) {
        let prefix = format!("{key}:");
        let replacement = format!("{prefix}{value}");
        if let Some(line) = lines.iter_mut().find(|l| l.starts_with(&prefix)) { *line = replacement; }
        else { lines.push(replacement); }
    }
    Ok(lines.join("\n")+"\n")
}
pub fn tune(root: &Path, preset: usize) -> Result<String> {
    let stage = backup::Stage::new(root)?;
    let rel = "options.txt";
    let path = root.join(rel);
    plain(&path)?;
    let old = fs::read_to_string(&path).map_err(|e| format!("Abra o jogo uma vez para gerar options.txt. {e}"))?;
    let content = options(&old, preset)?;
    let staged = stage.prepare(rel)?;
    fs::write(&staged,content).map_err(err)?;
    let hash = hash(&staged)?;
    let snapshot = stage.snapshot("Antes do perfil gráfico")?.id;
    if fs::read_to_string(&path).map_err(err)? != old { return Err("O jogo alterou as opções. Feche-o e tente de novo.".into()); }
    stage.commit(&[], &[rel.into()], true)?;
    let title = format!("Perfil gráfico · {}",PRESETS[preset].0);
    record(root,vec![Change {title:title.clone(), old:rel.into(),new:rel.into(),hash,snapshot,..Default::default()}])?;
    Ok(title)
}
pub fn undo(root: &Path, c: &Change) -> Result<String> {
    let safe = |s:&str| s=="options.txt" || ["resourcepacks/","shaderpacks/"].iter().any(|folder|
        s.strip_prefix(folder).is_some_and(|v|minecraft::safe_basename(v) && !v.contains(':') && v.to_lowercase().ends_with(".zip"))) || s.strip_prefix("mods/").is_some_and(|v| minecraft::safe_basename(v) && !v.contains(':') && v.to_lowercase().ends_with(".jar"));
    if !safe(&c.new) || (!c.old.is_empty() && !safe(&c.old)) || !minecraft::safe_basename(&c.snapshot) {
        return Err("Alteração sem reversão individual.".into());
    }
    let stage = backup::Stage::new(root)?;
    let notes = load(root)?;
    if notes.pins.iter().any(|n| c.new == format!("mods/{n}")) { return Err("Desfixe este mod antes de desfazer.".into()); }
    if !c.old.is_empty() && c.old != c.new && root.join(&c.old).exists() { return Err("O arquivo anterior já existe.".into()); }
    let mut install = vec![];
    if !c.old.is_empty() {
        let zip = root.join(".packpilot-backups").join(format!("{}.zip",c.snapshot));
        let mut archive = zip::ZipArchive::new(fs::File::open(zip).map_err(|_| "O ponto de restauração expirou.")?).map_err(err)?;
        let mut entry = archive.by_name(&c.old).map_err(err)?;
        let mut dst = fs::File::create_new(stage.prepare(&c.old)?).map_err(err)?;
        std::io::copy(&mut entry,&mut dst).map_err(err)?;
        dst.sync_all().map_err(err)?;
        install.push(c.old.clone());
    }
    stage.snapshot("Antes de desfazer")?;
    if hash(&root.join(&c.new))? != c.hash { return Err("O arquivo mudou depois desta ação. Nada foi substituído.".into()); }
    stage.commit(std::slice::from_ref(&c.new),&install,false)?;
    note(root,format!("Desfez · {}", c.title))?;
    Ok("Alteração desfeita.".into())
}
#[derive(Clone, Debug)]
pub struct Build {
    pub file:String, pub id:String, pub cf:Option<u64>, pub deps:Vec<String>,
    pub folder:&'static str, pub size:u64,
}
pub fn builds(id:&str, cf:bool, kind:&str, mc:&str, ld:&str) -> Result<Vec<Build>> {
    let folder=match kind {
        "shader"=>"shaderpacks", "resourcepack"=>"resourcepacks", "mod"=>"mods", "modpack"=>"modpack",
        _=>return Err("Tipo de projeto inválido.".into()),
    };
    let loader=if matches!(kind,"mod"|"modpack"){ld}else{""};
    let project=if cf {Some(id.parse().map_err(err)?)} else {None};
    let data=if let Some(project)=project {
        crate::curseforge::get_files(project,Some(mc),Some(loader),20)?
    } else {
        crate::modrinth::versions(&serde_json::json!({"slug":id,"projectType":kind,"mcVersion":mc,"loader":loader}))?
    };
    Ok(data[if cf {"files"}else{"versions"}].as_array().ok_or("Resposta inválida.")?.iter().filter_map(|v|{
        let file=v["filename"].as_str()?;
        if !minecraft::safe_basename(file) || file.contains(':') ||
            !file.to_lowercase().ends_with(if kind=="mod"{".jar"}else{".zip"}) {return None;}
        Some(Build{ file:file.into(), folder, size:v["sizeBytes"].as_u64().unwrap_or_default(),
            id:if cf {v["fileId"].as_u64()?.to_string()} else {v["id"].as_str()?.into()},cf:project,
            deps:v["dependencies"].as_array().into_iter().flatten().filter(|d|d["dependencyType"]=="required")
                .filter_map(|d|d["projectId"].as_str().or(d["versionId"].as_str()).map(String::from)).collect()
        })
    }).collect())
}

impl Build {
    pub fn fetch(&self,dir:&Path)->Result<serde_json::Value>{
        match self.cf {
            Some(id) => {
                let v=crate::curseforge::download_file(id,self.id.parse().map_err(err)?,Some(&self.file),dir)?;
                if self.size>0 && fs::metadata(dir.join(&self.file)).map_err(err)?.len()!=self.size {
                    return Err("O tamanho baixado difere do informado pelo CurseForge.".into());
                }
                Ok(v)
            }
            None => crate::modrinth::download(&self.id,&dir.to_string_lossy(),if self.folder=="mods"{".jar"}else{".zip"}),
        }
    }
}

fn validate_zip(path:&Path,folder:&str)->Result<()> {
    let mut zip=zip::ZipArchive::new(fs::File::open(path).map_err(err)?).map_err(|_|"ZIP inválido.")?;
    let mut found=false;
    let mut remaining=2_147_483_648u64;
    for i in 0..zip.len() {
        let mut entry=zip.by_index(i).map_err(err)?;
        let name=entry.name().to_ascii_lowercase();
        if entry.enclosed_name().is_none() || name.contains(['\\',':']) || entry.is_symlink()
            || [".jar",".exe",".dll",".bat",".cmd",".ps1",".sh",".class",".dylib",".so"].iter().any(|ext|name.ends_with(ext)) {
            return Err("ZIP com caminho inseguro ou código executável.".into());
        }
        found |= if folder=="shaderpacks" {name.starts_with("shaders/") && !entry.is_dir()} else {name=="pack.mcmeta"};
        remaining=remaining.checked_sub(entry.size()).ok_or("ZIP grande demais para validar.")?;
        let size=entry.size();
        if std::io::copy(&mut entry.by_ref().take(size+1),&mut std::io::sink()).map_err(err)?!=size {
            return Err("ZIP incompleto.".into());
        }
    }
    if !found {return Err("O ZIP não corresponde ao tipo de conteúdo escolhido.".into());}
    Ok(())
}
pub fn install(root:&Path, b:&Build, loader:&str) -> Result<(String,Vec<String>)> {
    install_with(root,b,loader,|dir|b.fetch(dir))
}
fn install_with(root:&Path,b:&Build,loader:&str,fetch:impl FnOnce(&Path)->Result<serde_json::Value>)->Result<(String,Vec<String>)>{
    if matches!(b.folder,"shaderpacks"|"resourcepacks") {
        if !minecraft::safe_basename(&b.file) || b.file.contains(':') || !b.file.to_lowercase().ends_with(".zip") {
            return Err("Nome de ZIP inválido.".into());
        }
        let stage=backup::Stage::new(root)?;
        let new=format!("{}/{}",b.folder,b.file);
        if root.join(&new).exists(){return Err("O arquivo já existe neste pack.".into());}
        let dst=stage.prepare(&new)?;
        let result=fetch(dst.parent().unwrap())?;
        if result["success"]==false {return Err("O download falhou.".into());}
        validate_zip(&dst,b.folder)?;
        let hash=hash(&dst)?;
        let snapshot=stage.snapshot("Antes da instalação")?.id;
        stage.commit(&[],std::slice::from_ref(&new),false)?;
        let title=format!("Instalou {new}");
        record(root,vec![Change{title:title.clone(),snapshot,new,hash,..Default::default()}])?;
        return Ok((title,vec![]));
    }
    if b.folder!="mods" || !minecraft::safe_basename(&b.file) || b.file.contains(':') || !b.file.to_lowercase().ends_with(".jar") {
        return Err("Arquivo não reconhecido como mod.".into());
    }
    let stage = backup::Stage::new(root)?;
    let new = format!("mods/{}",b.file);
    if root.join(&new).exists() || root.join(format!("{new}.disabled")).exists() { return Err("Este mod já existe.".into()); }
    let dst = stage.prepare(&new)?;
    let dir = dst.parent().unwrap();
    let result = fetch(dir)?;
    if result["success"]==false || !dst.is_file() { return Err("O arquivo recebido não confere com a prévia.".into()); }
    let meta = health::read_jar_meta(&dst).ok_or("JAR inválido ou sem metadados de mod.")?;
    if meta.mod_ids.is_empty() || (loader=="fabric" && !meta.has_fabric) ||
        (matches!(loader,"forge"|"neoforge") && !(meta.has_forge||meta.has_neoforge)) {
        return Err("O mod baixado não corresponde ao loader do perfil.".into());
    }
    let existing = read_inventory(root,loader,None,false)?;
    if existing.iter().any(|f|f.ids.iter().any(|id|meta.mod_ids.contains(id))) { return Err("Já existe outra versão deste mod. Use Atualizar.".into()); }
    let missing: Vec<_> = meta.depends_for(loader).iter().filter(|id|
        !health::BUILTIN_IDS.contains(&id.as_str()) && !meta.nested_ids.contains(id) && !meta.provides.contains(id) && !meta.mod_ids.contains(id) &&
        !existing.iter().any(|f|f.ids.contains(id)||f.provides.contains(id))).cloned().collect();
    let hash = hash(&dst)?;
    let snapshot = stage.snapshot("Antes da instalação")?.id;
    stage.commit(&[],std::slice::from_ref(&new),false)?;
    let title = format!("Instalou {}", b.file);
    record(root,vec![Change { title:title.clone(), snapshot,new,hash,..Default::default() }])?;
    Ok((title,missing))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offline_signatures() {
        let mut health = health::HealthReport::default();
        for (log, expected) in [
            ("UnsupportedClassVersionError: class file version 65", "Java"),
            ("OutOfMemoryError: Java heap space", "memória"),
            ("Missing or unsupported mandatory dependencies", "Dependência"),
            ("Incompatible mod set", "Dependência"),
            ("A requires B", "Dependência"),
            ("OptiFine and Iris", "gráficos"),
            ("Sodium conflicts with Embeddium", "gráficos"),
            ("MixinApplyError: foo.mixins.json:CameraMixin", "foo.mixins.json"),
            ("InvalidInjectionException", "mixin"),
            ("requires version 0.16 or later of Fabric Loader", "loader"),
            ("NeoForge too old", "loader"),
            ("Mod exige NeoForge 21.1.200 ou mais novo", "loader"),
            ("Forge too old", "loader"),
            ("ZipException: invalid CEN header", "corrompido"),
            ("error in opening zip file", "corrompido"),
        ] {
            let hints = analyze_crash(log, &health);
            assert_eq!(hints.len(), 1, "{log}");
            assert!(hints[0].cause.contains(expected), "{log}");
        }
        assert!(analyze_crash("Loaded Sodium and Iris", &health).is_empty());
        health.issues.push("Exemplo requer cloth_config".into());
        assert_eq!(analyze_crash("", &health).len(), 1);
    }

    fn pack(tag:&str)->PathBuf{
        let root=std::env::temp_dir().join(format!("pp-manager-{}-{tag}-{}",std::process::id(),storage::now_secs()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("mods")).unwrap();
        fs::write(root.join("mods/a.jar"),b"before").unwrap();
        fs::write(root.join("options.txt"),"music:0.3\nrenderDistance:9\n").unwrap();
        root
    }
    #[test]
    fn confirmed_session_survives_rotation_and_other_changes_can_be_undone() {
        let root=pack("good");
        mark(&root,"fabric","1.20.1").unwrap();
        tune(&root,0).unwrap();
        let c=load(&root).unwrap().events[0].clone();
        let text=fs::read_to_string(root.join("options.txt")).unwrap();
        assert!(text.contains("music:0.3")&&text.contains("renderDistance:8"));
        undo(&root,&c).unwrap();
        assert!(fs::read_to_string(root.join("options.txt")).unwrap().contains("renderDistance:9"));
        assert!(undo(&root,&c).is_err());
        fs::write(root.join("mods/a.jar"),"after").unwrap();
        for i in 0..10{backup::create_snapshot(&root,&format!("rotate {i}")).unwrap();}
        let n=load(&root).unwrap();
        assert_eq!(diff(&inventory(&root,"fabric").unwrap(),&n.baseline).len(),1);
        assert!(backup::delete_snapshot(&root,&n.good).is_err());
        backup::restore_snapshot(&root,&n.good).unwrap();
        assert_eq!(fs::read(root.join("mods/a.jar")).unwrap(),b"before");
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn group_preserves_dependency_closure_and_comparison_handles_client_mods(){
        let mut a=Entry{name:"core.jar".into(),ids:vec!["core".into()],hash:"1".into(),..Default::default()};
        let b=Entry{name:"b.jar".into(),ids:vec!["b".into()],needs:vec!["core".into()],hash:"2".into(),client:true,..Default::default()};
        let c=Entry{name:"c.jar".into(),needs:vec!["b".into()],hash:"3".into(),..Default::default()};
        let files=vec![a.clone(),b,c];
        assert_eq!(group(&files,&["core.jar".into()]).len(),3);
        assert_eq!(group(&files,&["c.jar".into()]).len(),1);
        a.hash="different".into();
        let d=diff(&files,&[a]);
        assert_eq!(d.len(),3);
        assert!(d[0].contains("Divergente") && d[1].contains("cliente"));
    }
    #[test]
    fn structured_diff_and_client_selection() {
        let a=Entry{name:"a.jar".into(),hash:"1".into(),..Default::default()};
        let b=Entry{name:"b.jar".into(),hash:"2".into(),client:true,..Default::default()};
        let c=Entry{name:"c.jar".into(),hash:"3".into(),..Default::default()};
        let changed=Entry{hash:"4".into(),..a.clone()};
        let mut d=PackDiff::between(&[a.clone(),c.clone()],&[b.clone(),changed.clone()]);
        assert_eq!(d.only_here,[c]);
        assert_eq!(d.divergent,[(a,changed)]);
        assert_eq!(d.missing_here,[b]);
        let root=pack("clients");
        d.local=Some(root.clone());
        let mut plan=Plan::sync(&root,d).unwrap();
        assert_eq!(plan.selected().count(),1);
        plan.clients=false;
        assert_eq!(plan.selected().count(),0);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn local_sync_checks_pins_and_rolls_back_changed_source() {
        use std::io::Write;
        let root=pack("target");
        let other=pack("source");
        for id in ["demo","zebra"] {
            let mut zip=zip::ZipWriter::new(fs::File::create(other.join(format!("mods/{id}.jar"))).unwrap());
            zip.start_file("fabric.mod.json",zip::write::SimpleFileOptions::default()).unwrap();
            write!(zip,r#"{{"schemaVersion":1,"id":"{id}","version":"1.0.0"}}"#).unwrap();
            zip.finish().unwrap();
        }
        let plan=Plan::sync(&root,compare(&root,&other,"fabric").unwrap()).unwrap();
        assert_eq!(plan.items[0].entry.sha1.len(),40);
        change(&root,|n|{n.pins.insert("zebra.jar".into());}).unwrap();
        assert!(plan.apply(&root,"fabric").is_err());
        assert!(!root.join("mods/demo.jar").exists());
        change(&root,|n|n.pins.clear()).unwrap();
        let src=other.join("mods/zebra.jar");
        let bytes=fs::read(&src).unwrap();
        fs::write(&src,b"changed").unwrap();
        assert!(plan.apply(&root,"fabric").is_err());
        assert!(!root.join("mods/demo.jar").exists());
        fs::write(&src,bytes).unwrap();
        plan.apply(&root,"fabric").unwrap();
        assert!(compare(&root,&other,"fabric").unwrap().lines().is_empty());
        assert_eq!(backup::list_snapshots(&root).len(),1);
        assert_eq!(load(&root).unwrap().events.len(),1);
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(other).unwrap();
    }
    #[test]
    fn copies_isolate_saves_and_disabled_mods(){
        let root=pack("world");
        let world=root.join("saves/Meu mundo");
        fs::create_dir_all(&world).unwrap();
        fs::write(world.join("level.dat"),"old").unwrap();
        let parent=root.with_extension("copies");
        fs::create_dir(&parent).unwrap();
        let dst=duplicate(&root,&parent,"1.21","fabric","0.16",&BTreeSet::from(["a.jar".into()])).unwrap();
        assert!(!dst.join("saves").exists());
        assert!(dst.join("mods/a.jar.disabled").exists());
        assert!(root.join("mods/a.jar").is_file());
        assert!(duplicate(&root,&root,"","","",&BTreeSet::new()).is_err());
        backup_world(&root,&world,false).unwrap();
        fs::write(world.join("level.dat"),"new").unwrap();
        backup_world(&root,&world,true).unwrap();
        let worlds=worlds(&root).unwrap();
        assert_eq!(worlds.len(),2);
        assert_eq!(fs::read(world.join("level.dat")).unwrap(),b"new");
        assert_eq!(fs::read(worlds.iter().find(|w|w.path!=world).unwrap().path.join("level.dat")).unwrap(),b"old");
        fs::remove_dir_all(parent).unwrap();
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn memory_and_dropped_log_stay_local(){
        let root=pack("memory");
        let other=pack("other");
        change(&root,|n|{n.goal="Adventure".into();n.pins.insert("a.jar".into());}).unwrap();
        assert!(context(&root).contains("Adventure"));
        assert!(!context(&other).contains("Adventure"));
        let log=root.join("crash.txt");
        fs::write(&log,"Caused by: ExampleException in a.jar").unwrap();
        let r=diagnose(&root,"fabric",Some(&log)).unwrap();
        assert_eq!(r.suspects,["a.jar"]);
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(other).unwrap();
    }
    #[test]
    fn direct_install_previews_and_undo_leave_existing_files_intact(){
        use std::io::Write;
        let root=pack("install");
        let mut b=Build {folder:"mods",size:0,file:"demo.jar".into(),id:"version".into(),cf:None,deps:vec![]};
        let download=|dir:&Path| {
            let file=fs::File::create(dir.join(&b.file)).unwrap();
            let mut zip=zip::ZipWriter::new(file);
            zip.start_file("fabric.mod.json",zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(br#"{"schemaVersion":1,"id":"demo","version":"1.0.0"}"#).unwrap();
            zip.finish().unwrap();
            Ok(serde_json::json!({"success":true}))
        };
        assert!(install_with(&root,&b,"forge",download).is_err());
        assert!(!root.join("mods/demo.jar").exists());
        install_with(&root,&b,"fabric",download).unwrap();
        assert!(root.join("mods/demo.jar").is_file());
        let first=diagnose(&root,"fabric",None).unwrap();
        assert!(first.files.iter().any(|f|f.ids==["demo"]&&f.hash.is_empty()));
        mark(&root,"fabric","1.21").unwrap();
        let second=diagnose(&root,"fabric",None).unwrap();
        assert!(second.changes.is_empty() && second.files.iter().all(|f|!f.hash.is_empty()));
        assert!(install_with(&root,&b,"fabric",download).is_err());
        let c=load(&root).unwrap().events.into_iter().find(|c|c.new=="mods/demo.jar").unwrap();
        change(&root,|n|{n.pins.insert(b.file.clone());}).unwrap();
        assert!(undo(&root,&c).is_err());
        assert!(backup::set_aside(&root,"mods",&[b.file.clone()]).unwrap().removed.is_empty());
        change(&root,|n|n.pins.clear()).unwrap();
        undo(&root,&c).unwrap();
        assert!(!root.join("mods/demo.jar").exists());
        b.file="a.jar".into();
        assert!(install_with(&root,&b,"fabric",|_|panic!("existing file")).is_err());
        assert_eq!(fs::read(root.join("mods/a.jar")).unwrap(),b"before");
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn zip_install_checks_type_records_and_undoes() {
        use std::io::Write;
        let root=pack("zip-install");
        for (folder,marker) in [("shaderpacks","shaders/main.fsh"),("resourcepacks","pack.mcmeta")] {
            let b=Build{folder,size:0,file:"demo.zip".into(),id:"v".into(),cf:None,deps:vec![]};
            let fetch=|name:&str,dir:&Path| {
                let mut zip=zip::ZipWriter::new(fs::File::create(dir.join("demo.zip")).unwrap());
                zip.start_file(name,zip::write::SimpleFileOptions::default()).unwrap();
                zip.write_all(b"{}").unwrap();
                zip.finish().unwrap();
                Ok(serde_json::json!({}))
            };
            assert!(install_with(&root,&b,"",|dir|fetch("../bad.exe",dir)).is_err());
            assert!(install_with(&root,&b,"",|dir|fetch("wrong.txt",dir)).is_err());
            install_with(&root,&b,"",|dir|fetch(marker,dir)).unwrap();
            let path=format!("{folder}/demo.zip");
            let change=load(&root).unwrap().events.into_iter().find(|c|c.new==path).unwrap();
            assert!(root.join(&path).is_file());
            undo(&root,&change).unwrap();
            assert!(!root.join(path).exists());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "queries external catalogs only"]
    fn catalog_live(){
        for (q,cf) in [("sodium",false),("fabric api",true)] {
            let data=if cf {crate::curseforge::search(q,Some("1.20.1"),Some("fabric"),"mod",15).unwrap()}
                else {crate::modrinth::search(&serde_json::json!({"query":q,"mcVersion":"1.20.1","loader":"fabric"})).unwrap()};
            let hit=&data["hits"][0];
            let id=if cf {hit["modId"].to_string()} else {hit["projectId"].as_str().unwrap().into()};
            assert!(!builds(&id,cf,"mod","1.20.1","fabric").unwrap().is_empty());
        }
    }

    #[test]
    fn transfers_reject_short_downloads(){
        let mut out=vec![];
        assert!(crate::http::track("test.jar",8,b"half".as_slice(),&mut out).is_err());
        assert!(crate::http::transfers().iter().any(|t|t.name=="test.jar"&&t.state=="Falhou"));
    }
}

#[test]
fn rc_stress_giant_log_tail() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("latest.log");
    let file = fs::File::create(&path).unwrap();
    file.set_len(32_000_000).unwrap();
    drop(file);
    assert_eq!(tail(&path).unwrap().len(), 2_000_000);
}
