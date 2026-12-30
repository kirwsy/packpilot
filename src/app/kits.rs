use crate::i18n::tr;
use super::desk::Target;
use crate::{
    packs::{self, Plan},
    storage::{self, CollectionMod, ModCollection},
};
use egui::{Context, ScrollArea, TextEdit, Ui};
use std::sync::mpsc::{self, Receiver};

enum Reply {
    Review(Plan),
    Captured(Vec<CollectionMod>, Vec<String>),
    Done(String),
}
#[derive(Default)]
pub(super) struct Kits {
    open: bool,
    sync: bool,
    target: Option<Target>,
    all: Vec<ModCollection>,
    index: usize,
    pending: Option<CollectionMod>,
    plan: Option<Plan>,
    worker: Option<Receiver<Result<Reply, String>>>,
    status: String,
    name: String,
    delete: bool,
    failed: bool,
}
impl Kits {
    pub(super) fn dismiss(&mut self) -> bool {
        if !self.open { return false; }
        if self.worker.is_none() { self.open = false; }
        true
    }
    pub fn open(&mut self, target: Option<Target>, pending: Option<CollectionMod>) {
        *self = Self {
            open: true,
            target,
            pending,
            ..Default::default()
        };
        match storage::collections() {
            Ok(v) => self.all = v,
            Err(e) => {
                self.status = e;
                self.failed = true
            }
        }
    }
    pub fn sync(&mut self, t: Target, d: packs::PackDiff) {
        *self = Self {
            open: true,
            target: Some(t.clone()),
            sync: true,
            ..Default::default()
        };
        self.start(tr("Conferindo mods faltantes…", "Checking for missing mods…"), move || {
            Plan::sync(&t.root, d).map(Reply::Review)
        })
    }
    fn start(&mut self, msg: &str, f: impl FnOnce() -> Result<Reply, String> + Send + 'static) {
        self.status = msg.into();
        let (tx, rx) = mpsc::channel();
        self.worker = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
    }
    fn save(&mut self) -> bool {
        match storage::save_collections(&self.all) {
            Ok(()) => {
                self.status = tr("Coleções salvas.", "Collections saved.").into();
                true
            }
            Err(e) => {
                self.status = format!("Não foi possível salvar. {e}");
                false
            }
        }
    }
    fn poll(&mut self, ctx: &Context) -> bool {
        let Some(rx) = &self.worker else { return false };
        let r = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return false;
            }
            Err(_) => Err(tr("Operação interrompida.", "Operation interrupted.").into()),
        };
        self.worker = None;
        match r {
            Err(e) => self.status = e,
            Ok(Reply::Review(p)) => {
                self.status.clear();
                self.plan = Some(p)
            }
            Ok(Reply::Done(s)) => {
                self.status = s;
                self.plan = None;
                return true;
            }
            Ok(Reply::Captured(items, missing)) => {
                for item in items {
                    self.all[self.index].add(item)
                }
                if self.save() && !missing.is_empty() {
                    self.status = format!("Sem correspondência no Modrinth: {}", missing.join(", "))
                }
            }
        }
        false
    }
    pub fn show(&mut self, ctx: &Context) -> bool {
        if !self.open {
            return false;
        }
        let changed = self.poll(ctx);
        egui::Modal::new(egui::Id::new("pack_kits")).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 70.).clamp(270., 575.));
            ui.heading(if self.sync {
                tr("Sincronizar faltantes", "Sync missing mods")
            } else {
                tr("Coleções", "Collections")
            });
            if let Some(t) = &self.target {
                ui.strong(format!("{} · Minecraft {} · {}", t.name, t.mc, t.loader));
            }
            ScrollArea::vertical()
                .max_height((ctx.screen_rect().height() - 190.).max(160.))
                .show(ui, |ui| {
                    if !self.status.is_empty() {
                        ui.label(&self.status);
                    }
                    if self.worker.is_some() {
                        ui.spinner();
                        return;
                    }
                    if self.plan.is_some() {
                        self.review(ui)
                    } else if !self.sync && !self.failed {
                        self.manage(ui)
                    }
                });
            ui.separator();
            if self.worker.is_none() && ui.button(tr("Fechar", "Close")).clicked() {
                self.open = false
            }
        });
        changed
    }
    fn review(&mut self, ui: &mut Ui) {
        let p = self.plan.as_mut().unwrap();
        ui.strong(&p.title);
        ui.label(
            "Um backup será criado antes da instalação. Os arquivos existentes serão mantidos.",
        );
        if p.items.iter().any(|c| c.entry.client) {
            ui.checkbox(&mut p.clients, tr("Incluir mods só cliente", "Include client-only mods"));
        }
        for c in &mut p.items {
            let client = c.entry.client;
            ui.add_enabled(
                !client || p.clients,
                egui::Checkbox::new(
                    &mut c.selected,
                    format!(
                        "{}{}",
                        c.entry.name,
                        if client { tr(" · só cliente", " · client only") } else { "" }
                    ),
                ),
            );
        }
        for s in &p.skipped {
            ui.label(s);
        }
        let n = p.selected().count();
        if ui
            .add_enabled(
                n > 0,
                egui::Button::new(format!("Confirmar instalação ({n})")),
            )
            .clicked()
        {
            let t = self.target.clone().unwrap();
            let p = self.plan.take().unwrap();
            self.start(tr("Verificando e instalando mods…", "Checking and installing mods…"), move || {
                p.apply(&t.root, &t.loader).map(Reply::Done)
            });
        } else if ui.button(tr("Cancelar", "Cancel")).clicked() {
            self.plan = None;
            self.open = !self.sync;
        }
    }
    fn manage(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.add(TextEdit::singleline(&mut self.name).hint_text(tr("Nome da nova coleção", "New collection name")));
            if ui
                .add_enabled(
                    !self.name.trim().is_empty(),
                    egui::Button::new(tr("Criar coleção", "Create collection")),
                )
                .clicked()
            {
                self.index = self.all.len();
                self.delete = false;
                self.all.push(ModCollection {
                    id: format!(
                        "kit-{}",
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos()
                    ),
                    name: std::mem::take(&mut self.name),
                    description: String::new(),
                    items: vec![],
                });
                self.save();
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (i, c) in self.all.iter().enumerate() {
                if ui.selectable_value(&mut self.index, i, &c.name).clicked() {
                    self.delete = false
                }
            }
        });
        if self.all.is_empty() {
            return;
        }
        if let Some(item) = &self.pending {
            if ui
                .button(format!("Adicionar {} à coleção selecionada", item.title))
                .clicked()
            {
                self.all[self.index].add(self.pending.take().unwrap());
                self.save();
            }
        }
        ui.separator();
        let kit = &mut self.all[self.index];
        ui.text_edit_singleline(&mut kit.name);
        ui.add(TextEdit::singleline(&mut kit.description).hint_text(tr("Descrição", "Description")));
        let mut remove = None;
        for (i, m) in kit.items.iter_mut().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.strong(&m.title);
                ui.small(format!("{} · {}", m.source, m.project));
                if ui.small_button(tr("Remover", "Remove")).clicked() {
                    remove = Some(i)
                }
            });
            ui.add(
                TextEdit::singleline(m.note.get_or_insert_with(String::new))
                    .hint_text(tr("Observação opcional", "Optional note")),
            );
        }
        if let Some(i) = remove {
            kit.items.remove(i);
            self.save();
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr("Salvar edição", "Save changes")).clicked() {
                self.save();
            }
            if ui
                .button(if self.delete {
                    tr("Confirmar exclusão", "Confirm deletion")
                } else {
                    tr("Excluir coleção", "Delete collection")
                })
                .clicked()
            {
                if self.delete {
                    self.all.remove(self.index);
                    self.index = 0;
                    self.save();
                    self.delete = false
                } else {
                    self.delete = true
                }
            }
        });
        if self.all.is_empty() {
            return;
        }
        if let Some(t) = self.target.clone() {
            ui.separator();
            ui.small(
                "Para identificar mods instalados, o Packpilot consulta os hashes no Modrinth.",
            );
            if ui
                .button(tr("Adicionar mods deste pack", "Add mods from this pack"))
                .on_hover_text("Consulta os hashes dos mods ativos no Modrinth.")
                .clicked()
            {
                self.start("Identificando mods no Modrinth…", move || {
                    packs::capture(&t.root, &t.loader).map(|(a, b)| Reply::Captured(a, b))
                });
            } else if ui
                .add_enabled(
                    !self.all[self.index].items.is_empty(),
                    egui::Button::new(tr("Aplicar neste pack", "Apply to this pack")),
                )
                .clicked()
            {
                let kit = self.all[self.index].clone();
                self.start(tr("Buscando versões compatíveis…", "Finding compatible versions…"), move || {
                    packs::collection_plan(&t.root, &t.mc, &t.loader, kit).map(Reply::Review)
                });
            }
        } else {
            ui.label(crate::i18n::tr("Abra Coleções em Meus modpacks para aplicar um kit.", "Open Collections under My modpacks to apply a kit."));
        }
    }
}
