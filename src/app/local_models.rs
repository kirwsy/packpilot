use super::*;

#[derive(Default)]
pub(super) struct Discovery {
    url: String,
    rx: Option<Receiver<Result<Vec<String>, String>>>,
    result: Option<Result<Vec<String>, String>>,
}

impl App {
    pub(super) fn local_chips(&mut self, ui: &mut egui::Ui, id: &'static str) -> bool {
        let cfg = self.settings.providers.get(id).cloned().unwrap_or_default();
        let url = if cfg.base_url.trim().is_empty() {
            storage::preset(id).base_url.into()
        } else {
            cfg.base_url
        };
        let state = self.local_discovery.entry(id).or_default();
        let mut refresh = state.url != url;
        ui.horizontal(|ui| {
            ui.strong(if id == "ollama" {
                "Ollama"
            } else {
                "LM Studio"
            });
            refresh |= ui.small_button(tr("Atualizar", "Refresh")).clicked();
        });
        if refresh {
            let (tx, rx) = channel();
            state.url = url.clone();
            state.rx = Some(rx);
            state.result = None;
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(ai::local_models(id, &url, &cfg.api_key));
                ctx.request_repaint();
            });
        }
        if let Some(rx) = &state.rx {
            match rx.try_recv() {
                Ok(result) => {
                    state.result = Some(result);
                    state.rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    state.rx = None;
                    state.result = Some(Err(tr("Busca interrompida.", "Search interrupted.").into()));
                }
                Err(_) => {
                    ui.spinner();
                }
            }
        }
        let mut picked = false;
        match &state.result {
            Some(Ok(names)) if names.is_empty() => {
                ui.small(crate::i18n::tr("Nenhum modelo disponível.", "No models available."));
            }
            Some(Ok(names)) => {
                ui.horizontal_wrapped(|ui| {
                    for name in names {
                        if ui
                            .selectable_label(
                                self.settings.provider == id && cfg.model == *name,
                                name,
                            )
                            .clicked()
                        {
                            self.settings.provider = id.into();
                            self.settings.current_mut().model = name.clone();
                            picked = true;
                        }
                    }
                });
            }
            Some(Err(e)) => {
                ui.small(e);
            }
            None => (),
        }
        picked
    }
}
