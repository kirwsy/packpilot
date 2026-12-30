use super::*;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Recovery {
    scanned: BTreeSet<PathBuf>,
    queue: Vec<PathBuf>,
    running: Option<Receiver<Result<(), String>>>,
    error: Option<String>,
}

impl App {
    pub(super) fn recovery_dialog(&mut self, ctx: &egui::Context) {
        if self.screenshot.is_some() || self.guide.open() {
            return;
        }
        let state = &mut self.recovery;
        if let Some(d) = &self.detection {
            for profile in &d.profiles {
                let Some(path) = std::path::Path::new(&profile.mods_dir).parent() else {
                    continue;
                };
                if state.scanned.insert(path.to_owned()) && crate::backup::interrupted(path) {
                    state.queue.push(path.to_owned());
                }
            }
        }
        let Some(root) = state.queue.last().cloned() else {
            return;
        };
        if let Some(rx) = &state.running {
            match rx.try_recv() {
                Ok(Ok(())) => {
                    state.running = None;
                    state.queue.pop();
                    state.scanned.remove(&root);
                    self.installed = None;
                    self.invalidate_pack_checks();
                    self.desk.invalidate();
                    self.desk.refresh_recovered(&root);
                    return;
                }
                Ok(Err(err)) => {
                    state.error = Some(err);
                    state.running = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    state.error =
                        Some(tr("Recuperação interrompida.", "Recovery interrupted.").into());
                    state.running = None;
                }
                Err(_) => ctx.request_repaint_after(std::time::Duration::from_millis(150)),
            }
        }
        egui::Modal::new(egui::Id::new("pending_operation")).show(ctx, |ui| {
            ui.set_width(448.0);
            ui.heading(tr("Alteração interrompida", "Interrupted change"));
            ui.label(root.display().to_string());
            ui.label(tr("Feche o jogo antes de recuperar os arquivos da operação interrompida. Arquivos editados depois da interrupção impedem a recuperação automática.",
                "Close the game before restoring files from the interrupted operation. Later edits will block automatic recovery."));
            if let Some(msg) = &state.error { ui.colored_label(ui.visuals().error_fg_color, msg); }
            if state.running.is_some() { ui.spinner(); return; }
            ui.horizontal_wrapped(|ui| {
                if ui.button(tr("Recuperar arquivos", "Recover files")).clicked() {
                    let (tx, rx) = channel();
                    state.running = Some(rx);
                    state.error = None;
                    std::thread::spawn(move || { let _ = tx.send(crate::backup::recover(&root)); });
                }
                if ui.button(tr("Mais tarde", "Later")).clicked() {
                    state.queue.pop();
                    state.error = None;
                }
            });
        });
    }

    pub(super) fn request_recovery(&mut self, root: &std::path::Path) {
        if !self.recovery.queue.iter().any(|p| p == root) {
            self.recovery.queue.insert(0, root.to_owned());
        }
    }
}
