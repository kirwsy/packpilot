use super::*;
use crate::quests::{edit, translate::Plan, QuestChapterView};
use std::path::Path;
enum Event {
    Progress(String),
    Done(Result<(), String>),
}
struct Job {
    root: PathBuf,
    stop: Arc<AtomicBool>,
    rx: Receiver<Event>,
    status: String,
}
#[derive(Default)]
pub(super) struct Translator {
    job: Option<Job>,
    pub(super) plan: Option<Plan>,
    all: bool,
}
impl QuestViewer {
    pub(super) fn inspect(
        &mut self,
        root: &str,
        ch: &QuestChapterView,
        q: &crate::quests::QuestNodeView,
    ) {
        match edit::Fields::load(Path::new(root), ch, q) {
            Ok(fields) => {
                self.edit_quest = Some(EditQuestModal {
                    chapter: ch.clone(),
                    quest: q.clone(),
                    fields,
                    ai_note: String::new(),
                    root: root.into(),
                })
            }
            Err(e) => self.notice = Some((false, e)),
        }
    }
    pub(super) fn reload_book(&mut self, root: &Path) {
        self.tree = Some(crate::quests::load_quest_tree(root));
        self.fit_needed = true;
    }
}
impl App {
    pub(super) fn book_actions(
        &mut self,
        ui: &mut egui::Ui,
        dir: &str,
        chapters: &[QuestChapterView],
    ) {
        let root = Path::new(dir);
        let idx = self.quests.chapter_idx;
        let ch = &chapters[idx];
        let cfg = self.ai_config();
        let ai_ready = self.ai_ready_live();
        let warn_col = hex(0xd99a2b);
        let q = &mut self.quests;
        if let Some(job) = &mut q.translator.job {
            let mut done = None;
            loop {
                match job.rx.try_recv() {
                    Ok(Event::Progress(s)) => job.status = s,
                    Ok(Event::Done(result)) => {
                        done = Some(result);
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(_) => {
                        done = Some(Err("A tradução foi interrompida.".into()));
                        break;
                    }
                }
            }
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label(&job.status);
                if !job.status.starts_with("Criando") && ui.button(tr("Cancelar tradução", "Cancel translation")).clicked()
                {
                    job.stop.store(true, Ordering::Relaxed)
                }
            });
            if let Some(result) = done {
                let same = job.root == root;
                q.translator.job = None;
                if same {
                    q.notice = Some(match result {
                        Ok(()) => {
                            q.reload_book(root);
                            (true, "Missões traduzidas para PT-BR.".into())
                        }
                        Err(e) => (false, e),
                    })
                }
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(150));
            return;
        }
        if !q.drag_offsets.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if ui.button(tr("Salvar posições", "Save positions")).clicked() {
                    q.notice = Some(match edit::positions(root, ch, &q.drag_offsets) {
                        Ok(()) => {
                            q.drag_offsets.clear();
                            q.reload_book(root);
                            (true, "Posições salvas.".into())
                        }
                        Err(e) => (false, e),
                    });
                }
                if ui.button(tr("Descartar posições", "Discard positions")).clicked() {
                    q.drag_offsets.clear()
                }
            });
            return;
        }
        if ui.button(tr("Traduzir missões para PT-BR", "Translate quests into Brazilian Portuguese")).clicked() {
            q.translator.all = false;
            match Plan::extract(root, std::slice::from_ref(ch)) {
                Ok(p) => q.translator.plan = Some(p),
                Err(e) => q.notice = Some((false, e)),
            }
        }
        if q.translator.plan.is_none() {
            return;
        }
        egui::Modal::new("translate_quests".into()).show(ui.ctx(), |ui| {
            ui.set_max_width(440.);
            ui.heading(tr("Traduzir missões para PT-BR", "Translate quests into Brazilian Portuguese"));
            let old = q.translator.all;
            ui.radio_value(&mut q.translator.all, false, "Apenas capítulo atual");
            ui.radio_value(&mut q.translator.all, true, "Todos os capítulos");
            if old != q.translator.all {
                match Plan::extract(
                    root,
                    if q.translator.all {
                        chapters
                    } else {
                        std::slice::from_ref(ch)
                    },
                ) {
                    Ok(plan) => q.translator.plan = Some(plan),
                    Err(e) => {
                        q.notice = Some((false, e));
                        q.translator.plan = None;
                        return;
                    }
                }
            }
            let (n, t) = q.translator.plan.as_ref().unwrap().counts();
            ui.strong(format!("Capítulos: {n} · Textos: {t}"));
            ui.label(tr("Os textos serão enviados à IA configurada. O Packpilot cria um backup antes de salvar.", "Text will be sent to the configured AI. Packpilot creates a backup before saving."));
            if !ai_ready {
                ui.colored_label(
                    warn_col,
                    "Conecte uma IA (em Configurações ou no seletor do chat) antes de iniciar a tradução.",
                );
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(t > 0 && ai_ready, egui::Button::new(tr("Iniciar tradução", "Start translation")))
                    .clicked()
                {
                    let plan = q.translator.plan.take().unwrap();
                    let (tx, rx) = channel();
                    let stop = Arc::new(AtomicBool::new(false));
                    q.translator.job = Some(Job {
                        root: root.into(),
                        stop: stop.clone(),
                        rx,
                        status: "Preparando tradução…".into(),
                    });
                    std::thread::spawn(move || {
                        let result = plan.run(cfg, stop, |s| {
                            let _ = tx.send(Event::Progress(s));
                        });
                        let _ = tx.send(Event::Done(result));
                    });
                }
                if ui.button(tr("Cancelar","Cancel")).clicked() {
                    q.translator.plan = None;
                }
            });
        });
    }
}
