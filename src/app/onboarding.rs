use super::*;

pub(super) struct Guide(u8, Option<std::collections::BTreeMap<&'static str, usize>>);

impl Guide {
    pub fn new(open: bool) -> Self {
        Self(open.into(), None)
    }
    pub fn reopen(&mut self) {
        self.0 = 1;
        self.1 = None;
    }
    fn finish(&mut self, settings: &mut Settings) {
        settings.onboarding_done = true;
        self.0 = 0;
    }
    pub(super) fn next(&mut self, settings: &mut Settings) {
        if self.0 == 3 {
            self.finish(settings);
        } else {
            self.0 += 1;
        }
    }
    pub fn open(&self) -> bool {
        self.0 != 0
    }
}

impl App {
    pub(super) fn setup_guide(&mut self, ctx: &egui::Context) {
        let step = self.guide.0;
        if step == 0 {
            return;
        }
        egui::Modal::new("setup_guide".into()).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 64.).clamp(190., 490.));
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("Packpilot  ·  {step}/3"));
                if ui.button(tr("Pular", "Skip")).clicked() {
                    self.guide.finish(&mut self.settings);
                }
            });
            ui.add(egui::ProgressBar::new(step as f32 / 3.));
            egui::ScrollArea::vertical()
                .max_height(ctx.screen_rect().height() * 0.57)
                .show(ui, |ui| {
                    ui.add_space(10.);
                    match step {
                        1 => {
                            ui.heading(tr("Idioma e aparência", "Language and appearance"));
                            self.appearance_controls(ui, &self.pal());
                        }
                        2 => {
                            ui.heading(tr("Launcher e modpacks", "Launcher and modpacks"));
                            self.ensure_detection();
                            let profiles = &self.detection.as_ref().unwrap().profiles;
                            ui.label(format!(
                                "{} · {}",
                                profiles.len(),
                                tr("perfis encontrados", "profiles found")
                            ));
                            let counts = self.guide.1.get_or_insert_with(|| {
                                let mut counts = std::collections::BTreeMap::new();
                                for p in profiles {
                                    *counts.entry(minecraft::launcher_id(p)).or_default() += 1;
                                }
                                counts
                            });
                            let launchers = self
                                .installed_launchers
                                .get_or_insert_with(minecraft::detect_installed_launchers);
                            for (id, name) in [
                                ("official", tr("Oficial", "Official")),
                                ("prism", "Prism"),
                                ("modrinth", "Modrinth App"),
                                ("curseforge", "CurseForge"),
                                ("atlauncher", "ATLauncher"),
                            ] {
                                let count = counts.get(id).copied().unwrap_or_default();
                                let installed = count > 0
                                    || launchers.iter().any(|l| l.id == id && l.installed);
                                ui.label(format!(
                                    "{} {name} · {count}",
                                    if installed { "✓" } else { "–" }
                                ));
                            }
                            ui.separator();
                            ui.strong(tr(
                                "Launcher padrão para jogar",
                                "Default launcher for play",
                            ));
                            ui.horizontal_wrapped(|ui| {
                                for (id, name) in [
                                    ("auto", tr("Automático", "Automatic")),
                                    ("official", tr("Oficial", "Official")),
                                    ("prism", "Prism"),
                                    ("modrinth", "Modrinth App"),
                                    ("curseforge", "CurseForge"),
                                ] {
                                    ui.radio_value(
                                        &mut self.settings.play_launcher,
                                        id.to_string(),
                                        name,
                                    );
                                }
                            });
                        }
                        _ => {
                            ui.heading(tr("Conectar sua IA", "Connect your AI"));
                            if self.cli_probe_rx.is_some() {
                                ui.spinner();
                            }
                            if !self.cli_statuses.iter().any(|s| s.installed) {
                                ui.label(tr(
                                    "Nenhuma CLI detectada até agora.",
                                    "No CLI detected yet.",
                                ));
                            }
                            for cli in self.cli_statuses.iter().filter(|s| s.installed) {
                                ui.label(format!(
                                    "{} · {}",
                                    cli.id,
                                    if cli.logged_in {
                                        tr("Autenticada", "Signed in")
                                    } else {
                                        tr("Login necessário", "Sign in required")
                                    }
                                ));
                            }
                            if ui
                                .button(tr(
                                    "Configurar API, Ollama ou LM Studio",
                                    "Set up API, Ollama or LM Studio",
                                ))
                                .clicked()
                            {
                                self.settings_api_tab = true;
                                self.view = View::Settings;
                                self.guide.finish(&mut self.settings);
                            }
                            ui.label(tr(
                                "Você pode concluir e conectar depois em Configurações.",
                                "You can finish now and connect later in Settings.",
                            ));
                        }
                    }
                });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(step > 1, egui::Button::new(tr("Voltar", "Back")))
                    .clicked()
                {
                    self.guide.0 -= 1;
                }
                if ui
                    .button(if step == 3 {
                        tr("Concluir", "Finish")
                    } else {
                        tr("Próximo", "Next")
                    })
                    .clicked()
                {
                    self.guide.next(&mut self.settings);
                }
            });
        });
    }
}

#[test]
fn guide_navigation() {
    let mut s = Settings::default();
    let mut g = Guide::new(true);
    assert_eq!(g.0, 1);
    g.next(&mut s);
    assert_eq!(g.0, 2);
    g.next(&mut s);
    assert_eq!(g.0, 3);
    g.next(&mut s);
    assert!(!g.open() && s.onboarding_done);
    g.reopen();
    assert_eq!(g.0, 1);
    s.onboarding_done = false;
    g.finish(&mut s);
    assert!(!g.open() && s.onboarding_done);
}
