use crate::i18n::tr;
use crate::config::{self, visual::*};
use egui::{ScrollArea, TextEdit, Ui};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
#[derive(Default)]
pub(super) struct Editor {
    data: super::preferences::DataPanel,
    root: PathBuf,
    paths: Vec<String>,
    filter: String,
    file: String,
    old: String,
    text: String,
    base: String,
    fields: Vec<Field>,
    edits: std::collections::BTreeSet<usize>,
    lines: Vec<String>,
    query: String,
    raw: bool,
    status: String,
    shader: Option<Shader>,
}
#[derive(Default)]
struct Shader {
    pack: String,
    options: Vec<Value>,
    values: std::collections::BTreeMap<String, String>,
    query: String,
    status: String,
    original: String,
}
fn preview(ui: &mut Ui, lines: &[String]) {
    ui.strong(tr("Revisar alterações", "Review changes"));
    ScrollArea::vertical()
        .id_salt("diff")
        .max_height(116.)
        .show(ui, |ui| {
            for line in lines {
                ui.colored_label(
                    if line.starts_with('-') {
                        egui::Color32::LIGHT_RED
                    } else {
                        egui::Color32::from_rgb(60, 185, 120)
                    },
                    egui::RichText::new(line).monospace(),
                );
            }
        });
}
fn toggle(ui: &mut Ui, v: &mut String) -> bool {
    let mut yes = v == "true";
    if ui.checkbox(&mut yes, "").changed() {
        *v = yes.to_string();
        true
    } else {
        false
    }
}
impl Editor {
    fn bind(&mut self, root: &Path) {
        if self.root != root {
            *self = Self {
                root: root.into(),
                ..Default::default()
            };
            self.refresh()
        }
    }
    pub fn refresh(&mut self) {
        if !self.root.is_absolute() {
            return;
        }
        match files(&self.root) {
            Ok(v) => self.paths = v,
            Err(e) => self.status = e,
        }
    }
    pub fn configs(&mut self, ui: &mut Ui, root: &Path) {
        if !root.is_absolute() || !root.is_dir() {
            ui.label(crate::i18n::tr("Escolha uma pasta de modpack válida.", "Select a valid modpack folder."));
            return;
        }
        self.bind(root);
        if self.data.show(ui,root) {return;}
        let h = ui.available_height().max(280.);
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.filter)
                        .desired_width((ui.available_width() - 90.).max(65.))
                        .hint_text(tr("Arquivo ou mod", "File or mod")),
                );
                if ui.button(tr("Atualizar", "Refresh")).clicked() {
                    self.refresh()
                }
            });
            let q = self.filter.to_lowercase();
            ScrollArea::vertical()
                .id_salt("configs")
                .max_height(h - 40.)
                .show(ui, |ui| {
                    if self.paths.is_empty() {
                        ui.label(crate::i18n::tr("Nenhuma configuração encontrada.", "No settings found."));
                    }
                    for file in &self.paths {
                        if file.to_lowercase().contains(&q)
                            && ui.selectable_label(self.file == *file, file).clicked()
                        {
                            if self.old != self.text {
                                self.status =
                                    "Salve ou descarte as alterações antes de trocar de arquivo."
                                        .into();
                                continue;
                            }
                            match read(root, file) {
                                Ok(v) => {
                                    self.old = v.clone();
                                    self.text = v;
                                    self.file = file.clone();
                                    self.base = self.text.clone();
                                    self.fields =
                                        fields(&self.base, file.to_lowercase().ends_with(".json"));
                                    self.edits.clear();
                                    self.lines.clear();
                                    self.query.clear();
                                    self.status.clear();
                                }
                                Err(e) => self.status = e,
                            }
                        }
                    }
                });
            let ui = &mut cols[1];
            ui.label(&self.status);
            if self.file.is_empty() {
                ui.label(crate::i18n::tr("Escolha um arquivo para editar.", "Select a file to edit."));
                return;
            }
            ui.strong(&self.file);
            ui.horizontal_wrapped(|ui| {
                if ui.checkbox(&mut self.raw, tr("Texto completo", "Full text")).changed() && !self.raw {
                    self.parse();
                }
                if has_backup(root, &self.file) && ui.button(tr("Restaurar backup", "Restore backup")).clicked() {
                    self.write(None)
                }
            });
            if !self.lines.is_empty() {
                preview(ui, &self.lines);
                ui.horizontal(|ui| {
                    if ui.button(tr("Salvar alterações", "Save changes")).clicked() {
                        self.write(Some(self.text.clone()))
                    }
                    if ui.button(tr("Descartar", "Discard")).clicked() {
                        self.text = self.old.clone();
                        self.parse();
                        self.lines.clear()
                    }
                });
            }
            if !self.raw {
                ui.add(TextEdit::singleline(&mut self.query).hint_text(tr("Buscar opção", "Search options")));
            }
            ScrollArea::vertical()
                .id_salt(("fields", &self.file))
                .max_height(ui.available_height().max(110.))
                .show(ui, |ui| {
                    if self.raw {
                        if ui
                            .add(
                                TextEdit::multiline(&mut self.text)
                                    .code_editor()
                                    .desired_width(f32::INFINITY),
                            )
                            .changed()
                        {
                            self.lines = diff(&self.old, &self.text);
                        }
                        return;
                    }
                    let q = self.query.to_lowercase();
                    if self.fields.is_empty() {
                        ui.label(crate::i18n::tr("Use Texto completo para editar este formato.", "Use Full text to edit this format."));
                    }
                    let mut changed = false;
                    for (i, f) in self.fields.iter_mut().enumerate() {
                        if !f.key.to_lowercase().contains(&q) {
                            continue;
                        }
                        ui.push_id(i, |ui| {
                            ui.label(&f.key);
                            let edited = if f.toggle {
                                toggle(ui, &mut f.value)
                            } else {
                                ui.text_edit_singleline(&mut f.value).changed()
                            };
                            if edited {
                                self.edits.insert(i);
                                changed = true;
                            }
                        });
                    }
                    if changed {
                        self.text.clone_from(&self.base);
                        for i in self.edits.iter().rev() {
                            self.fields[*i].apply(&mut self.text)
                        }
                        self.lines = diff(&self.old, &self.text);
                    }
                });
        });
    }
    fn parse(&mut self) {
        self.base.clone_from(&self.text);
        self.fields = fields(&self.base, self.file.to_lowercase().ends_with(".json"));
        self.edits.clear();
    }
    fn write(&mut self, new: Option<String>) {
        match save(&self.root, &self.file, &self.old, new.as_deref()) {
            Ok(v) => {
                self.old = v.clone();
                self.text = v;
                self.parse();
                self.lines.clear();
                self.status = tr("Configuração salva.", "Configuration saved.").into()
            }
            Err(e) => self.status = e,
        }
    }
    pub(super) fn dismiss_shader(&mut self) -> bool { self.shader.take().is_some() }
    pub fn open_shader(&mut self, root: &Path, pack: &str) {
        self.bind(root);
        let mut s = Shader {
            pack: pack.into(),
            ..Default::default()
        };
        if let Err(e) = s.load(root) {
            s.status = format!("Não foi possível abrir o shader. {e}")
        }
        self.shader = Some(s);
    }
    pub fn shader(&mut self, ui: &mut Ui, root: &Path) {
        self.bind(root);
        let Some(s) = &mut self.shader else { return };
        let mut open = true;
        egui::Window::new(format!("{} · {}", tr("Configurar", "Configure"), s.pack))
            .open(&mut open)
            .default_width(500.)
            .show(ui.ctx(), |ui| {
                ui.label(&s.status);
                ui.horizontal_wrapped(|ui| {
                    for (i, name) in [tr("Leve / FPS", "Lightweight / FPS"), tr("Equilibrado", "Balanced"), tr("Cinematográfico", "Cinematic")]
                        .iter()
                        .enumerate()
                    {
                        if ui.button(*name).clicked() {
                            for o in &s.options {
                                if let Some(v) = preset(o, i) {
                                    s.values.insert(o["name"].as_str().unwrap().into(), v);
                                }
                            }
                        }
                    }
                });
                let file = format!("shaderpacks/{}.txt", s.pack);
                if has_backup(root, &file) && ui.button(tr("Restaurar backup", "Restore backup")).clicked() {
                    s.status = match save(root, &file, &s.original, None).and_then(|_| s.load(root))
                    {
                        Ok(()) => tr("Backup restaurado.", "Backup restored.").into(),
                        Err(e) => e,
                    };
                }
                let mut changes = serde_json::Map::new();
                let mut lines = vec![];
                for o in &s.options {
                    let k = o["name"].as_str().unwrap();
                    let old = current(o);
                    let v = &s.values[k];
                    if v != old {
                        changes.insert(k.to_owned(), json!(v));
                        lines.push(format!("- {k} = {old}"));
                        lines.push(format!("+ {k} = {v}"));
                    }
                }
                if !changes.is_empty() {
                    preview(ui, &lines);
                    if ui.button(tr("Salvar opções", "Save options")).clicked() {
                        s.status = match s.write(root, &file, changes) {
                            Ok(()) => tr("Opções salvas.", "Options saved.").into(),
                            Err(e) => format!("Falha ao salvar. {e}"),
                        };
                    }
                }
                ui.add(TextEdit::singleline(&mut s.query).hint_text(tr("Buscar opção do shader", "Search shader options")));
                let q = s.query.to_lowercase();
                ScrollArea::vertical()
                    .max_height((ui.ctx().screen_rect().height() - 360.).clamp(130., 430.))
                    .show(ui, |ui| {
                        if s.options.is_empty() {
                            ui.label(tr("Nenhuma opção reconhecida.", "No recognized options."));
                        }
                        for o in &s.options {
                            let k = o["name"].as_str().unwrap();
                            let label = o["label"].as_str().unwrap();
                            if !format!("{k} {label}").to_lowercase().contains(&q) {
                                continue;
                            }
                            let v = s.values.get_mut(k).unwrap();
                            ui.horizontal_wrapped(|ui| {
                                if o["kind"] == "toggle" {
                                    toggle(ui, v);
                                } else {
                                    egui::ComboBox::from_id_salt(k).selected_text(&*v).show_ui(
                                        ui,
                                        |ui| {
                                            for a in o["allowed"].as_array().unwrap() {
                                                let a = a.as_str().unwrap();
                                                ui.selectable_value(v, a.into(), a);
                                            }
                                        },
                                    );
                                }
                                ui.strong(if label.is_empty() { k } else { label })
                                    .on_hover_text(format!(
                                        "{}\n{}",
                                        k,
                                        o["description"].as_str().unwrap()
                                    ));
                                ui.small(format!(
                                    "Atual: {} · Padrão: {}",
                                    current(o),
                                    o["default"].as_str().unwrap()
                                ));
                            });
                        }
                    });
            });
        if !open {
            self.shader = None
        }
    }
}
fn current(o: &Value) -> &str {
    o["current"]
        .as_str()
        .unwrap_or_else(|| o["default"].as_str().unwrap())
}
impl Shader {
    fn load(&mut self, root: &Path) -> Result<(), String> {
        let file = format!("shaderpacks/{}.txt", self.pack);
        self.original = if root.join(&file).exists() {
            read(root, &file)?
        } else {
            String::new()
        };
        let mut v =
            config::read_shader_options(&json!({"game_dir":root,"pack":self.pack,"editor":true}))?;
        self.options = serde_json::from_value(v["options"].take()).map_err(|e| e.to_string())?;
        self.values = self
            .options
            .iter()
            .map(|o| (o["name"].as_str().unwrap().into(), current(o).into()))
            .collect();
        Ok(())
    }
    fn write(
        &mut self,
        root: &Path,
        file: &str,
        changes: serde_json::Map<String, Value>,
    ) -> Result<(), String> {
        let _lock = crate::backup::lock_profile(root)?;
        if (root.join(file).exists() || !self.original.is_empty())
            && read(root, file)? != self.original
        {
            return Err("O arquivo mudou. Abra o shader novamente.".into());
        }
        config::set_shader_options(
            &json!({"game_dir":root,"pack":self.pack,"editor":true,"options":changes}),
        )?;
        crate::packs::note(root, format!("Configurou {}", self.pack))?;
        self.load(root)
    }
}
