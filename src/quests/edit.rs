//! Transaction shared by the inspector, layout editor and batch translator.
use super::*;
use std::fs;
pub(super) type Res<T> = Result<T, String>;
#[derive(Default)]
struct File {
    original: Option<String>,
    lines: Vec<String>,
    edits: BTreeMap<usize, (usize, Vec<String>)>,
    json: Option<Value>,
    raw: Option<String>,
}
impl File {
    fn patch(&mut self, start: usize, end: usize, lines: Vec<String>) {
        let e = self.edits.entry(start).or_insert((end, vec![]));
        e.0 = e.0.max(end);
        e.1.extend(lines);
    }
    fn render(mut self) -> Res<Option<String>> {
        if let Some(text) = self.raw {
            return Ok(Some(text));
        }
        if let Some(v) = self.json {
            return Ok(Some(
                serde_json::to_string_pretty(&v).map_err(|e| e.to_string())? + "\n",
            ));
        }
        if self.edits.is_empty() {
            return Ok(None);
        }
        for (i, (end, repl)) in self.edits.into_iter().rev() {
            self.lines.splice(i..end, repl);
        }
        Ok(Some(self.lines.join("\n") + "\n"))
    }
}
pub(super) struct Book {
    root: PathBuf,
    files: BTreeMap<PathBuf, File>,
    heracles: BTreeMap<String, PathBuf>,
    lang: HashMap<String, (PathBuf, Snbt)>,
}
fn field(
    lines: &[String],
    range: (usize, usize),
    level: usize,
    key: &str,
) -> Res<Option<(usize, usize)>> {
    let pad = "\t".repeat(level);
    for i in range.0 + 1..range.1 {
        let Some(rest) = lines[i].strip_prefix(&format!("{pad}{key}:")) else {
            continue;
        };
        let rest = rest.trim();
        let close = match rest {
            "[" => "]",
            "{" => "}",
            _ => return Ok(Some((i, i + 1))),
        };
        for (j, line) in lines.iter().enumerate().take(range.1).skip(i + 1) {
            if line.trim_end() == format!("{pad}{close}") {
                return Ok(Some((i, j + 1)));
            }
        }
        return Err(format!("Campo incompleto no SNBT: {key}."));
    }
    Ok(None)
}
fn bounds(lines: &[String], id: &str) -> Res<(usize, usize)> {
    if id.is_empty() {
        let first = lines
            .iter()
            .position(|s| s.trim() == "{")
            .ok_or("Início de SNBT inválido.")?;
        let last = lines
            .iter()
            .rposition(|s| s.trim() == "}")
            .filter(|&i| i > first)
            .ok_or("Fim de SNBT inválido.")?;
        Ok((first, last))
    } else {
        ftb_quest_range(lines, id).ok_or_else(|| format!("Missão {id} não encontrada."))
    }
}
fn text_lines(val: &Snbt) -> Vec<String> {
    match val {
        Snbt::Str(s) => vec![s.clone()],
        Snbt::List(a) => a.iter().flat_map(text_lines).collect(),
        _ => vec![],
    }
}
impl Book {
    pub(super) fn new(root: &Path) -> Res<Self> {
        let mut b = Self {
            root: root.into(),
            files: Default::default(),
            heracles: scan_heracles_disk(&root.join("config/heracles/quests")),
            lang: Default::default(),
        };
        let ftb = root.join("config/ftbquests/quests");
        let lang = ftb.join("lang");
        let files = ftb_lang_files(&ftb);
        for locale in ["en_us", "pt_br"] {
            for p in &files {
                if *p != lang.join(format!("{locale}.snbt")) && !p.starts_with(lang.join(locale)) {
                    continue;
                }
                let target = if locale == "pt_br" {
                    p.clone()
                } else if let Ok(rel) = p.strip_prefix(lang.join(locale)) {
                    lang.join("pt_br").join(rel)
                } else {
                    lang.join("pt_br.snbt")
                };
                for entry in parse_ftb_lang(&b.file(p, false)?.lines) {
                    b.lang.insert(entry.key, (target.clone(), entry.val));
                }
            }
        }
        Ok(b)
    }
    fn file(&mut self, path: &Path, create: bool) -> Res<&mut File> {
        if !path.starts_with(self.root.join("config")) {
            return Err("Arquivo fora do modpack.".into());
        }
        if !self.files.contains_key(path) {
            let original = match fs::read_to_string(path) {
                Ok(s) => Some(s),
                Err(e) if create && e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(e.to_string()),
            };
            let mut lines: Vec<_> = original
                .as_deref()
                .unwrap_or("{\n}")
                .lines()
                .map(String::from)
                .collect();
            if lines.len() == 1 && lines[0].trim() == "{}" {
                lines = vec!["{".into(), "}".into()]
            }
            self.files.insert(
                path.into(),
                File {
                    original,
                    lines,
                    ..Default::default()
                },
            );
        }
        Ok(self.files.get_mut(path).unwrap())
    }
    fn json(&mut self, id: &str) -> Res<&mut Value> {
        let path = self
            .heracles
            .get(id)
            .ok_or("Missão não encontrada.")?
            .clone();
        let f = self.file(&path, false)?;
        if f.json.is_none() {
            f.json = Some(
                serde_json::from_str(f.original.as_deref().unwrap()).map_err(|e| e.to_string())?,
            )
        }
        Ok(f.json.as_mut().unwrap())
    }
    fn snbt(&mut self, ch: &QuestChapterView, id: &str, key: &str, value: Snbt) -> Res<()> {
        let f = self.file(Path::new(&ch.source_file), false)?;
        let range = bounds(&f.lines, id)?;
        let level = if id.is_empty() { 1 } else { 3 };
        let (i, j) = field(&f.lines, range, level, key)?.unwrap_or((range.1, range.1));
        f.patch(i, j, render_lang_entry(key, &value, level));
        Ok(())
    }
    // Keep raw text (including color codes and empty lines), independent of viewer fallbacks.
    pub(super) fn text(
        &mut self,
        ch: &QuestChapterView,
        id: &str,
        key: &str,
        change: Option<Vec<String>>,
    ) -> Res<Vec<String>> {
        if ch.system != "FTB Quests" {
            if id.is_empty() {
                if let Some(lines) = change {
                    self.rename_group(ch, &lines[0])?
                }
                return Ok(vec![ch.name.clone()]);
            }
            let v = self.json(id)?;
            if change.is_none()
                && v["display"].get(key).is_none()
                && (key != "description" || v.get(key).is_none())
            {
                return Ok(vec![]);
            }
            let slot = if key == "description" {
                if v.get(key).is_some() {
                    &mut v[key]
                } else {
                    &mut v["display"][key]
                }
            } else {
                let obj = &mut v["display"][key];
                if obj.is_string() {
                    obj
                } else if change.is_none() && obj.get("text").is_none() {
                    return Ok(vec![]);
                } else if obj.is_null() || obj.is_object() {
                    &mut obj["text"]
                } else {
                    return Err("Texto da missão em formato desconhecido.".into());
                }
            };
            let old = if let Some(a) = slot.as_array() {
                a.iter()
                    .map(|v| {
                        v.as_str()
                            .map(String::from)
                            .ok_or("Descrição estruturada não suportada.")
                    })
                    .collect::<Result<Vec<_>, _>>()?
            } else {
                slot.as_str().map(String::from).into_iter().collect()
            };
            if let Some(lines) = change {
                *slot = if key == "description" && !slot.is_string() {
                    json!(lines)
                } else {
                    json!(lines.join("\n"))
                }
            }
            return Ok(old);
        }
        let f = self.file(Path::new(&ch.source_file), false)?;
        let range = bounds(&f.lines, id)?;
        let inline = field(&f.lines, range, if id.is_empty() { 1 } else { 3 }, key)?;
        let lang_key = if id.is_empty() {
            format!("chapter.{}.title", ch.id)
        } else {
            format!(
                "quest.{id}.{}",
                match key {
                    "description" => "quest_desc",
                    "subtitle" => "quest_subtitle",
                    _ => key,
                }
            )
        };
        let raw = inline.map(|(i, j)| snbt_strings(&f.lines[i..j].join("\n")));
        let old = raw.unwrap_or_else(|| {
            self.lang
                .get(&lang_key)
                .map(|(_, v)| text_lines(v))
                .unwrap_or_default()
        });
        if let Some(lines) = change {
            let val = if key == "description" {
                Snbt::List(lines.into_iter().map(Snbt::Str).collect())
            } else {
                Snbt::Str(lines.join("\n"))
            };
            let root = self.root.join("config/ftbquests/quests");
            if inline.is_some() || !ftb_uses_lang(&root) {
                self.snbt(ch, id, key, val)?
            } else {
                let path = self
                    .lang
                    .get(&lang_key)
                    .map(|(p, _)| p.clone())
                    .unwrap_or_else(|| {
                        let lang = root.join("lang");
                        if lang.join("pt_br").is_dir() || lang.join("en_us").is_dir() {
                            lang.join("pt_br/chapters")
                                .join(Path::new(&ch.source_file).file_name().unwrap())
                        } else {
                            lang.join("pt_br.snbt")
                        }
                    });
                let f = self.file(&path, true)?;
                let end = bounds(&f.lines, "")?.1;
                let (i, j) = parse_ftb_lang(&f.lines)
                    .into_iter()
                    .find(|e| e.key == lang_key)
                    .map(|e| (e.start, e.end + 1))
                    .unwrap_or((end, end));
                if j > end {
                    return Err("Arquivo de idioma incompleto.".into());
                }
                f.patch(i, j, render_lang_entry(&lang_key, &val, 1));
            }
        }
        Ok(old)
    }
    fn rename_group(&mut self, ch: &QuestChapterView, name: &str) -> Res<()> {
        if name == ch.name {
            return Ok(());
        }
        if name.contains(['\n', '\r']) || name.trim().is_empty() {
            return Err("Nome de capítulo inválido.".into());
        }
        for q in &ch.quests {
            let groups = self.json(&q.id)?["display"]["groups"]
                .as_object_mut()
                .ok_or("Grupos inválidos.")?;
            if groups.contains_key(name) {
                return Err("Já existe um capítulo com esse nome.".into());
            }
            let data = groups.remove(&ch.name).ok_or("Capítulo mudou no disco.")?;
            groups.insert(name.into(), data);
        }
        let dir = self.root.join("config/heracles");
        let path = dir.join("groups.txt");
        if path.exists() {
            let f = self.file(&path, false)?;
            let src = f.raw.as_deref().or(f.original.as_deref()).unwrap();
            if src.lines().any(|s| s.trim() == name) {
                return Err("Nome de capítulo repetido.".into());
            }
            f.raw = Some(
                src.lines()
                    .map(|s| if s.trim() == ch.name { name } else { s })
                    .collect::<Vec<_>>()
                    .join("\n")
                    + "\n",
            );
        }
        let path = dir.join(".modbot-quests.json");
        if path.exists() {
            let f = self.file(&path, false)?;
            let mut m: HeraclesManifest =
                serde_json::from_str(f.raw.as_deref().or(f.original.as_deref()).unwrap())
                    .map_err(|e| e.to_string())?;
            if let Some(rec) = m.chapters.remove(&ch.name) {
                m.chapters.insert(name.into(), rec);
                f.raw = Some(serde_json::to_string_pretty(&m).unwrap())
            }
        }
        Ok(())
    }
    pub(super) fn commit(self, label: &str) -> Res<()> {
        let stage = crate::backup::Stage::new(&self.root)?;
        let mut paths = vec![];
        for (path, f) in self.files {
            let now = match fs::read_to_string(&path) {
                Ok(s) => Some(s),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(e.to_string()),
            };
            if now != f.original {
                return Err("O livro mudou no disco. Atualize e tente novamente.".into());
            }
            let Some(text) = f.render()? else { continue };
            if Some(&text) == now.as_ref() {
                continue;
            }
            let rel = path
                .strip_prefix(&self.root)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            fs::write(stage.prepare(&rel)?, text).map_err(|e| e.to_string())?;
            paths.push(rel);
        }
        if paths.is_empty() {
            return Ok(());
        }
        stage.snapshot(label)?;
        stage.commit(&[], &paths, true)?;
        crate::packs::note(&self.root, label.into())
    }
}
#[derive(Clone, Default)]
pub struct Fields {
    pub title: String,
    pub subtitle: String,
    pub desc: String,
    pub icon: String,
    pub size: f32,
}
impl Fields {
    pub fn load(root: &Path, ch: &QuestChapterView, q: &QuestNodeView) -> Res<Self> {
        let mut b = Book::new(root)?;
        let mut get = |key| b.text(ch, &q.id, key, None).map(|v| v.join("\n"));
        Ok(Self {
            title: get("title")?,
            subtitle: get("subtitle")?,
            desc: get("description")?,
            icon: q.icon_id.clone(),
            size: q.size,
        })
    }
    pub fn save(&self, root: &Path, ch: &QuestChapterView, q: &QuestNodeView) -> Res<()> {
        let mut b = Book::new(root)?;
        for (key, s) in [
            ("title", &self.title),
            ("subtitle", &self.subtitle),
            ("description", &self.desc),
        ] {
            let old = b.text(ch, &q.id, key, None)?;
            if old.join("\n") != *s {
                let lines = if s.is_empty() {
                    vec![]
                } else if key == "description" {
                    s.split('\n').map(String::from).collect()
                } else {
                    vec![s.clone()]
                };
                b.text(ch, &q.id, key, Some(lines))?;
            }
        }
        let ftb = ch.system == "FTB Quests";
        if self.icon != q.icon_id {
            if !is_valid_resource_id(&self.icon, false) {
                return Err("Use um ícone como minecraft:diamond.".into());
            }
            if ftb {
                b.snbt(
                    ch,
                    &q.id,
                    "icon",
                    ftb_icon_val(
                        ftb_uses_lang(&root.join("config/ftbquests/quests")),
                        &self.icon,
                    ),
                )?
            } else {
                b.json(&q.id)?["display"]["icon"] = json!({"type":"heracles:item","item":self.icon})
            }
        }
        if ftb && self.size != q.size {
            if !(0.25..=8.).contains(&self.size) {
                return Err("Tamanho inválido.".into());
            }
            b.snbt(ch, &q.id, "size", Snbt::Double(self.size.into()))?;
        }
        b.commit("Edição de missão")
    }
}
pub fn positions(
    root: &Path,
    ch: &QuestChapterView,
    offsets: &HashMap<String, egui::Vec2>,
) -> Res<()> {
    let mut b = Book::new(root)?;
    for q in &ch.quests {
        let Some(d) = offsets.get(&q.id) else {
            continue;
        };
        let (x, y) = (q.x + d.x, q.y + d.y);
        if !x.is_finite() || !y.is_finite() {
            return Err("Posição inválida.".into());
        }
        if ch.system == "FTB Quests" {
            b.snbt(ch, &q.id, "x", Snbt::Double((x / 58.).into()))?;
            b.snbt(ch, &q.id, "y", Snbt::Double((y / 54.).into()))?;
        } else {
            b.json(&q.id)?["display"]["groups"][&ch.name]["position"] =
                json!([(x / 1.9).round() as i32, (y / 1.9).round() as i32])
        }
    }
    b.commit("Posições das missões")
}
