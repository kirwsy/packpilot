use super::*;

impl App {
    pub(super) fn delete_pack_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(survey) = self.pending_delete_pack.clone() else { return };
        let answer = Self::delete_pack_window(ctx, p, &survey, false);
        if answer == Some(true) {
            let env = minecraft::resolve_env(&self.prefs());
            let gd = std::path::PathBuf::from(survey.game_dir);
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(minecraft::delete_modpack(&env, &gd, true));
            });
            self.delete_pack_rx = Some(rx);
            self.pending_delete_pack = None;
            self.installed_notice = None;
        } else if answer == Some(false) {
            self.pending_delete_pack = None;
        }
    }

    /// The AI asked to do something that can't be undone: it only happens after a yes here,
    /// whatever page is open. Stopping the run closes the window (the run takes it as a no).
    pub(super) fn ai_confirm_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(pending) = &mut self.pending_ai_confirm else { return };
        if self.running.as_ref().is_none_or(|r| r.abort.load(Ordering::SeqCst)) {
            self.pending_ai_confirm = None;
            return;
        }
        let answer = match &mut pending.request {
            crate::tools::Confirmation::Plan{actions,selected}=>{
                let mut decision=None;
                egui::Modal::new(egui::Id::new("ai_plan")).show(ctx,|ui|{
                    ui.set_width(480.0_f32.min(ctx.screen_rect().width()-48.0));
                    ui.heading(tr("Plano da IA", "AI plan"));
                    ui.label(crate::i18n::fmt!("{} alterações propostas. Confira antes de aplicar.", "{} proposed changes. Review before applying.",actions.len()));
                    egui::ScrollArea::vertical().max_height(ctx.screen_rect().height()*0.55).show(ui,|ui|{
                        for (i,((label,details),checked)) in actions.iter().zip(selected.iter_mut()).enumerate(){
                            ui.push_id(i,|ui|{
                                ui.checkbox(checked,label.as_str());
                                ui.collapsing(tr("Ver detalhes", "View details"),|ui|{ui.monospace(details);});
                            });
                        }
                    });
                    ui.horizontal_wrapped(|ui|{
                        if ui.button(tr("Cancelar", "Cancel")).clicked(){decision=Some(false);}
                        let n=selected.iter().filter(|x|**x).count();
                        if n>0 && n<selected.len() && ui.button(tr("Aplicar selecionadas", "Apply selected")).clicked(){decision=Some(true);}
                        if ui.button(tr("Aprovar tudo", "Approve all")).clicked(){selected.fill(true);decision=Some(true);}
                    });
                });
                decision
            }
            crate::tools::Confirmation::DeleteModpack(survey) => Self::delete_pack_window(ctx, p, survey, true),
            crate::tools::Confirmation::Edit { destination, action, details } => {
                let mut decision=None;
                egui::Window::new(tr("Revisar pedido da IA", "Review AI request")).anchor(egui::Align2::CENTER_CENTER,Vec2::ZERO)
                    .collapsible(false).default_width(460.0).show(ctx,|ui|{
                        ui.heading(action.as_str());
                        ui.label(destination.as_str());
                        ui.separator();
                        egui::ScrollArea::vertical().max_height(260.0).show(ui,|ui|{ui.monospace(details.as_str());});
                        ui.horizontal(|ui|{
                            if ui.button(tr("Cancelar", "Cancel")).clicked(){decision=Some(false);}
                            if ui.add(egui::Button::new(RichText::new(tr("Permitir alteração", "Allow change")).color(p.on_accent)).fill(p.accent)).clicked(){decision=Some(true);}
                        });
                    });
                decision
            }
        };
        if let Some(yes) = answer {
            if let Some(pending) = self.pending_ai_confirm.take() {
                let answers=match pending.request{
                    crate::tools::Confirmation::Plan{selected,..} if yes=>selected,
                    _=>vec![yes],
                };
                let _ = pending.reply.send(answers);
            }
            ctx.request_repaint();
        }
    }

    /// The "delete this modpack?" window: Some(true) = delete, Some(false) = cancel, None = still open.
    fn delete_pack_window(ctx: &egui::Context, p: &Palette, survey: &minecraft::DeleteModpackSurvey, asked_by_ai: bool) -> Option<bool> {
        let mut close = false;
        let mut confirm = false;
        let size_txt = if survey.size_mb() >= 1024.0 {
            format!("{:.2} GB", survey.size_mb() / 1024.0)
        } else {
            format!("{:.0} MB", survey.size_mb())
        };
        let launcher_lbl = minecraft::launcher_display_name(&survey.launcher);
        egui::Window::new(tr("Excluir modpack?", "Delete modpack?"))
            .id(egui::Id::new(if asked_by_ai { "ai_delete_pack_window" } else { "delete_pack_window" }))
            .collapsible(false)
            .resizable(false)
            .max_width(460.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                if asked_by_ai {
                    ui.label(
                        RichText::new(tr("A sua IA pediu para excluir este modpack. Confira se é o certo antes de confirmar.", "Your AI requested deletion of this modpack. Check the name before confirming."))
                            .size(12.5)
                            .color(p.secondary),
                    );
                    ui.add_space(6.0);
                }
                ui.label(
                    RichText::new(crate::i18n::fmt!("Tem certeza que deseja excluir \"{}\"?", "Are you sure you want to delete \"{}\"?", survey.name))
                        .strong()
                        .size(14.5),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(crate::i18n::fmt!("Launcher: {launcher_lbl} · {} mod(s) · {size_txt} serão liberados no disco.", "Launcher: {launcher_lbl} · {} mod(s) · {size_txt} will be freed.",
                        survey.mod_count
                    ))
                    .size(12.5)
                    .color(p.secondary),
                );
                ui.label(RichText::new(crate::i18n::fmt!("Pasta: {}", "Folder: {}", survey.delete_root)).size(11.5).color(p.muted));
                if !survey.worlds.is_empty() {
                    ui.add_space(8.0);
                    egui::Frame::new()
                        .fill(p.danger.gamma_multiply(0.14))
                        .stroke(Stroke::new(1.0_f32, p.danger.gamma_multiply(0.55)))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(crate::i18n::fmt!("Atenção: {} mundo(s) salvo(s) serão apagados junto com este modpack:", "Warning: {} saved world(s) will be deleted with this modpack:",
                                    survey.worlds.len()
                                ))
                                .strong()
                                .size(12.5)
                                .color(p.danger),
                            );
                            let listed: Vec<String> = survey.worlds.iter().take(6).cloned().collect();
                            let mut txt = listed.join(", ");
                            if survey.worlds.len() > 6 {
                                txt.push_str(&format!(" e mais {}", survey.worlds.len() - 6));
                            }
                            ui.label(RichText::new(txt).size(12.0).color(p.text));
                            ui.label(
                                RichText::new(tr("Se quiser guardar algum mundo, use Portar / Exportar antes de excluir.", "To keep your worlds, use Migrate / Export before deleting."))
                                    .size(11.5)
                                    .color(p.muted),
                            );
                        });
                } else {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(tr("Nenhum mundo salvo encontrado neste modpack. Esta ação não pode ser desfeita.", "No saved worlds found in this modpack. This action cannot be undone."))
                            .size(12.0)
                            .color(p.muted),
                    );
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button(tr("Cancelar", "Cancel")).clicked() {
                        close = true;
                    }
                    let btn = egui::Button::new(RichText::new(tr("Excluir permanentemente", "Delete permanently")).strong().color(p.on_danger))
                        .fill(p.danger)
                        .corner_radius(7);
                    if ui.add(btn).clicked() {
                        confirm = true;
                    }
                });
            });
        if confirm {
            Some(true)
        } else if close {
            Some(false)
        } else {
            None
        }
    }

    pub(super) fn restore_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some((gd, snap_id, label, preview)) = self.pending_restore.clone() else { return };
        let mut close = false;
        let mut confirm = false;
        egui::Window::new(tr("Restaurar backup?", "Restore backup?"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(crate::i18n::fmt!("Voltar os mods e configurações para o ponto \"{label}\"?", "Restore mods and settings to \"{label}\"?"));
                ui.label(RichText::new(tr("Seus mundos salvos (saves) não serão alterados.", "Your saved worlds will be preserved.")).size(12.5).color(p.muted));
                ui.add_space(8.0);
                let ready = preview.show(ui);
                ui.horizontal(|ui| {
                    if ui.button(tr("Cancelar", "Cancel")).clicked() {
                        close = true;
                    }
                    if ui.add_enabled(ready, egui::Button::new(RichText::new(tr("Restaurar agora", "Restore now")).color(p.on_accent)).fill(p.accent)).clicked() {
                        confirm = true;
                    }
                });
            });
        if confirm {
            let g_path = std::path::PathBuf::from(&gd);
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let r = crate::backup::restore_snapshot(&g_path, &snap_id)
                    .map(|res| format!("Backup \"{}\" restaurado ({} mod(s) e {} arquivo(s)).", res.label, res.restored_mods, res.restored_files));
                let _ = tx.send(r);
            });
            self.backup_busy_rx = Some(PackTask::new(&gd, rx));
            self.pending_restore = None;
        } else if close {
            self.pending_restore = None;
        }
    }

    pub(super) fn purge_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some((gd, removal)) = self.pending_purge.clone() else { return };
        let mut close = false;
        egui::Window::new(tr("Apagar de vez?", "Delete permanently?")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.label(format!("{} ({}):", removal.title(), format_size(removal.size_bytes)));
            ui.label(RichText::new(removal.files.iter().take(6).cloned().collect::<Vec<_>>().join(", ")).size(12.5).color(p.muted));
            if removal.files.len() > 6 {
                ui.label(RichText::new(format!("e mais {}", removal.files.len() - 6)).size(12.5).color(p.muted));
            }
            ui.add_space(4.0);
            ui.label(tr("Depois disso não dá mais para restaurar.", "This action cannot be undone."));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Cancelar", "Cancel")).clicked() {
                    close = true;
                }
                if ui.add(egui::Button::new(RichText::new(tr("Apagar de vez", "Delete permanently")).color(p.on_danger)).fill(p.danger)).clicked() {
                    if let Err(e) = crate::backup::delete_removal(std::path::Path::new(&gd), &removal.id) {
                        self.installed_notice = Some((false, e));
                    }
                    self.installed = None;
                    close = true;
                }
            });
        });
        if close {
            self.pending_purge = None;
        }
    }

    pub(super) fn remove_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(pend) = &self.pending_remove else { return };
        let mut close = false;
        let mut confirm = false;
        egui::Window::new(tr("Remover arquivo?", "Remove file?")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label(crate::i18n::fmt!("Tirar \"{}\" deste modpack?", "Remove \"{}\" from this modpack?", pend.file));
            ui.label(RichText::new(tr("Dá para trazer de volta em Saúde & RAM, na lista \"Arquivos removidos\".", "You can restore it under Health & RAM in the \"Removed files\" list.")).size(12.5).color(p.muted));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(RichText::new(tr("Remover", "Remove")).color(p.on_danger)).fill(p.danger)).clicked() {
                    confirm = true;
                }
                if ui.button(tr("Cancelar", "Cancel")).clicked() {
                    close = true;
                }
            });
        });
        if confirm {
            let failed = match minecraft::remove_files(&pend.dir, &[pend.file.clone()]) {
                Ok(v) => v["errors"][0]["error"].as_str().map(String::from),
                Err(e) => Some(e),
            };
            self.installed_notice = Some(match failed {
                None => (true, format!("\"{}\" removido. Dá para trazer de volta em Saúde & RAM.", pend.file)),
                Some(e) => (false, format!("Não consegui remover \"{}\": {e}. Se o jogo estiver aberto, feche e tente de novo.", pend.file)),
            });
            self.installed = None;
            self.invalidate_pack_checks();
            close = true;
        }
        if close {
            self.pending_remove = None;
        }
    }
}

#[derive(Clone)]
pub(super) struct RestorePreview(std::sync::Arc<std::sync::OnceLock<Result<crate::backup::SnapshotDiff, String>>>);

impl RestorePreview {
    pub(super) fn start(root: &std::path::Path, id: &str) -> Self {
        let preview = Self(Default::default());
        let result = preview.0.clone();
        let root = root.to_owned();
        let id = id.to_owned();
        std::thread::spawn(move || {
            let _ = result.set(crate::backup::diff_snapshot(&root, &id));
        });
        preview
    }

    pub(super) fn show(&self, ui: &mut egui::Ui) -> bool {
        let Some(result) = self.0.get() else {
            ui.label(tr("Comparando os mods com o backup…", "Comparing mods with backup…"));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            return false;
        };
        match result {
            Err(e) => {
                ui.label(format!("Não foi possível comparar os mods. {e}"));
                false
            }
            Ok(diff) => {
                ui.strong(diff.summary());
                egui::ScrollArea::vertical().id_salt("snapshot_mod_changes").max_height(190.0).show(ui, |ui| {
                    ui.set_max_width(440.0);
                    for (title, names) in [(tr("Restaurar", "Restore"), &diff.added), (tr("Remover", "Remove"), &diff.removed), (tr("Alterar", "Change"), &diff.changed)] {
                        if !names.is_empty() {
                            ui.strong(title);
                            for name in names { ui.label(name); }
                        }
                    }
                });
                true
            }
        }
    }
}
