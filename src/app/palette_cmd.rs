use super::*;
use egui::{Key, Modifiers};
use shell::NavAct;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

const PAGES: [(View, &str, &str); 9] = [
    (View::Chat, "Início", "Home"),
    (View::Catalog, "Buscar", "Search"),
    (View::Installed, "Meus modpacks", "My modpacks"),
    (View::Calendar, "Calendário", "Calendar"),
    (View::Desk, "Diagnóstico", "Diagnostics"),
    (View::Port, "Migrar e compartilhar", "Migrate and share"),
    (View::Server, "Servidores", "Servers"),
    (View::Quests, "Missões", "Quests"),
    (View::Settings, "Configurações", "Settings"),
];

enum Action {
    Page(View),
    Pack(usize, bool),
    Chat(usize),
    Server(PathBuf),
    Theme,
    HighContrast,
    ScaleDelta(i16),
    ScaleReset,
    Guide,
    Updates,
    Support,
    ClearCache,
    Language,
    NewPack,
    Collections,
    Picker,
}

struct Entry {
    title: String,
    search: String,
    action: Action,
}
#[derive(Default)]
pub(super) struct Commands {
    query: String,
    selected: usize,
    entries: Vec<Entry>,
}

fn fold(s: &str) -> String {
    s.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect()
}
fn step(index: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        0
    } else {
        (index as isize + delta).rem_euclid(len as isize) as usize
    }
}

impl Commands {
    fn add(&mut self, title: impl Into<String>, action: Action) {
        let title = title.into();
        self.entries.push(Entry {
            search: fold(&title),
            title,
            action,
        });
    }
    fn matches(&self) -> Vec<usize> {
        let q = fold(&self.query);
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| q.split_whitespace().all(|word| e.search.contains(word)))
            .map(|(i, _)| i)
            .collect()
    }
}

impl App {
    pub(super) fn toggle_commands(&mut self) {
        if self.commands.take().is_some() {
            return;
        }
        self.ensure_detection();
        let mut c = Commands::default();
        for (page, pt, en) in PAGES {
            c.add(tr(pt, en), Action::Page(page));
        }
        c.add(tr("Reabrir guia inicial","Reopen setup guide"),Action::Guide);
        c.add(tr("Verificar atualizações","Check for updates"),Action::Updates);
        c.add(tr("Exportar pacote de suporte (.zip)","Export support bundle (.zip)"),Action::Support);
        c.add(tr("Nova conversa", "New chat"), Action::Page(View::Chat));
        c.add(tr("Novo modpack", "New modpack"), Action::NewPack);
        c.add(tr("Coleções", "Collections"), Action::Collections);
        c.add(tr("Seletor de IA", "AI picker"), Action::Picker);
        c.add(
            if self.settings.dark {
                tr("Tema claro", "Light theme")
            } else {
                tr("Tema escuro", "Dark theme")
            },
            Action::Theme,
        );
        c.add(
            if self.settings.high_contrast {
                tr("Desativar alto contraste", "Disable high contrast")
            } else {
                tr("Ativar alto contraste", "Enable high contrast")
            },
            Action::HighContrast,
        );
        c.add(tr("Aumentar escala da interface (Ctrl +)", "Zoom in interface (Ctrl +)"), Action::ScaleDelta(1));
        c.add(tr("Diminuir escala da interface (Ctrl -)", "Zoom out interface (Ctrl -)"), Action::ScaleDelta(-1));
        c.add(tr("Escala padrão 100% (Ctrl 0)", "Reset interface scale 100% (Ctrl 0)"), Action::ScaleReset);
        c.add(tr("Limpar cache em disco", "Clear disk cache"), Action::ClearCache);
        c.add(
            tr("Idioma · English", "Language · Português (Brasil)"),
            Action::Language,
        );
        if let Some(det) = &self.detection {
            for (i, pr) in det.profiles.iter().enumerate() {
                let name = shell::instance_name(pr);
                for (diagnose, label) in [
                    (false, tr("Meus modpacks", "My modpacks")),
                    (true, tr("Diagnóstico", "Diagnostics")),
                ] {
                    c.add(
                        format!("{label} · {name} · {}", pr.loader),
                        Action::Pack(i, diagnose),
                    );
                }
            }
        }
        for (i, chat) in self
            .chats
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.items.is_empty())
        {
            c.add(format!("Chat · {}", chat.title), Action::Chat(i));
        }
        for server in crate::hosting::list_servers() {
            c.add(
                format!("{} · {}", tr("Servidor", "Server"), server.name),
                Action::Server(server.dir),
            );
        }
        self.commands = Some(c);
    }

    fn dispatch_command(&mut self, action: Action) {
        if !matches!(action, Action::Theme | Action::HighContrast | Action::ScaleDelta(_) | Action::ScaleReset | Action::ClearCache | Action::Language) {
            self.ex.map_fullscreen = false;
            self.show_ai_switcher = false;
        }
        match action {
            Action::Guide=>self.guide.reopen(),
            Action::Updates=>{self.view=View::Settings;self.check_updates_now();}
            Action::Support=>self.ex.support_open=true,
            Action::Page(View::Chat) => self.go_home(),
            Action::Page(v) => self.apply_nav(NavAct::View(v)),
            Action::Chat(i) => self.apply_nav(NavAct::Chat(i)),
            Action::Pack(i, diagnose) => {
                self.ensure_detection();
                if let Some(pr) = self.detection.as_ref().and_then(|d| d.profiles.get(i)) {
                    let target = desk::Target::from(pr);
                    if diagnose {
                        self.desk.go(target, desk::Tab::Diagnose, None);
                        self.view = View::Desk;
                    } else {
                        self.settings.last_pack = target.root.to_string_lossy().into_owned();
                        self.apply_nav(NavAct::Instance(i));
                    }
                }
            }
            Action::Server(dir) => {
                self.apply_nav(NavAct::View(View::Server));
                self.select_server(dir);
            }
            Action::Theme => self.settings.dark = !self.settings.dark,
            Action::HighContrast => self.settings.high_contrast = !self.settings.high_contrast,
            Action::ScaleDelta(d) => self.step_ui_scale(d),
            Action::ScaleReset => self.settings.ui_scale_pct = 100,
            Action::ClearCache => {
                let _ = crate::storage::cache::clear();
            }
            Action::Language => {
                self.settings.language = match Lang::resolve(&self.settings.language) {
                    Lang::PtBr => "en",
                    Lang::En => "pt-BR",
                }
                .into();
            }
            Action::NewPack => {
                self.apply_nav(NavAct::View(View::Installed));
                self.begin_new_pack();
            }
            Action::Collections => {
                let target = self.active_target();
                self.kits.open(target, None);
            }
            Action::Picker => {
                self.view = View::Chat;
                self.picker_provider = if crate::cli::cli_spec(&self.settings.provider).is_some() {
                    self.settings.provider.clone()
                } else {
                    "__other".into()
                };
                self.picker_search.clear();
                self.show_ai_switcher = true;
            }
        }
    }

    fn dismiss_overlay(&mut self) -> bool {
        if self.commands.take().is_some()
            || self.lightbox.take().is_some()
            || std::mem::take(&mut self.show_ai_switcher)
        {
            return true;
        }
        if let Some(pending) = self.pending_ai_confirm.take() {
            let _ = pending.reply.send(vec![false]);
            return true;
        }
        self.kits.dismiss()
            || self.desk.dismiss()
            || self.new_pack.take().is_some()
            || self.pending_delete_pack.take().is_some()
            || self.pending_restore.take().is_some()
            || self.pending_remove.take().is_some()
            || self.pending_purge.take().is_some()
            || std::mem::take(&mut self.show_history)
            || (!self.srv.closing && std::mem::take(&mut self.srv.close_prompt))
            || std::mem::take(&mut self.quests.add_chapter_open)
            || self.quests.translator.plan.take().is_some()
            || self.quests.edit_quest.take().is_some()
            || self.quests.edit_chapter.take().is_some()
            || self.editor.dismiss_shader()
    }

    pub(super) fn shortcuts(&mut self, ctx: &egui::Context) {
        let key = |k| ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, k));
        if key(Key::K) {
            self.toggle_commands();
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.dismiss_overlay() {
                ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            }
            return;
        }
        if self.commands.is_some()
            || ctx.wants_keyboard_input()
            || self.show_ai_switcher
            || self.lightbox.is_some()
            || self.pending_ai_confirm.is_some()
        {
            return;
        }
        if key(Key::N) {
            self.dispatch_command(Action::Page(View::Chat));
        } else if key(Key::Comma) {
            self.dispatch_command(Action::Page(View::Settings));
        } else if key(Key::Plus) || key(Key::Equals) {
            self.step_ui_scale(1);
        } else if key(Key::Minus) {
            self.step_ui_scale(-1);
        } else if key(Key::Num0) {
            self.settings.ui_scale_pct = 100;
        } else {
            for (idx, k) in [
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
            ]
            .into_iter()
            .enumerate()
            {
                if key(k) {
                    self.dispatch_command(Action::Page(PAGES[idx].0));
                    break;
                }
            }
        }
    }

    pub(super) fn command_palette(&mut self, ctx: &egui::Context) {
        let Some(c) = &mut self.commands else { return };
        let mut run = None;
        let modal = egui::Modal::new(egui::Id::new("commands")).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 60.).clamp(160., 520.));
            ui.heading(tr("Comandos", "Commands"));
            let pressed = |k| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
            let delta = pressed(Key::ArrowDown) as isize - pressed(Key::ArrowUp) as isize;
            let enter = pressed(Key::Enter);
            let search = ui.add(
                egui::TextEdit::singleline(&mut c.query)
                    .desired_width(f32::INFINITY)
                    .hint_text(tr(
                        "Buscar comando, modpack, conversa ou servidor",
                        "Find a command, modpack, chat or server",
                    )),
            );
            search.request_focus();
            if search.changed() {
                c.selected = 0;
            }
            let hits = c.matches();
            c.selected = step(c.selected, hits.len(), delta);
            if hits.is_empty() {
                ui.label(tr("Nenhum resultado", "No results"));
            }
            egui::ScrollArea::vertical()
                .max_height(ctx.screen_rect().height() * 0.5)
                .show(ui, |ui| {
                    for (pos, idx) in hits.into_iter().enumerate() {
                        let selected = pos == c.selected;
                        let r = ui.selectable_label(selected, &c.entries[idx].title);
                        if selected && (delta != 0 || search.changed()) {
                            r.scroll_to_me(None);
                        }
                        if r.clicked() || (selected && enter) {
                            run = Some(idx);
                        }
                    }
                });
        });
        if let Some(i) = run {
            let action = c.entries.swap_remove(i).action;
            self.commands = None;
            self.dispatch_command(action);
        } else if modal.should_close() {
            self.commands = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn press(ctx: &egui::Context, app: &mut App, key: Key, modifiers: Modifiers) {
        let raw = egui::RawInput {
            modifiers,
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            app.shortcuts(ctx);
            app.command_palette(ctx);
        });
    }

    #[test]
    fn shortcuts_respect_focus_and_dispatch_pages() {
        let ctx = egui::Context::default();
        let mut app = crate::app::tests::test_app();
        press(&ctx, &mut app, Key::Num2, Modifiers::COMMAND);
        assert!(app.view == View::Catalog);
        let id = egui::Id::new("focused_input");
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.add(egui::TextEdit::singleline(&mut app.input).id(id))
                    .request_focus();
            });
        });
        press(&ctx, &mut app, Key::N, Modifiers::COMMAND);
        assert!(app.view == View::Catalog);
        ctx.memory_mut(|m| m.surrender_focus(id));
        press(&ctx, &mut app, Key::Comma, Modifiers::COMMAND);
        assert!(app.view == View::Settings);
    }

    #[test]
    fn enter_runs_selected_command_and_escape_only_dismisses_top_overlay() {
        let ctx = egui::Context::default();
        let mut app = crate::app::tests::test_app();
        let mut c = Commands::default();
        c.add("Home", Action::Page(View::Chat));
        c.add("Search", Action::Page(View::Catalog));
        app.commands = Some(c);
        press(&ctx, &mut app, Key::ArrowUp, Modifiers::NONE);
        press(&ctx, &mut app, Key::Enter, Modifiers::NONE);
        assert!(app.commands.is_none() && app.view == View::Catalog);
        app.show_history = true;
        app.commands = Some(Commands::default());
        press(&ctx, &mut app, Key::Escape, Modifiers::NONE);
        assert!(app.commands.is_none() && app.show_history);
    }

    #[test]
    fn live_language_updates_home_and_next_request() {
        let mut app = crate::app::tests::test_app();
        app.settings.language = "pt-BR".into();
        crate::i18n::set_ui(Lang::PtBr);
        assert_eq!(modes()[0].2, "Quais mods vamos instalar?");
        app.dispatch_command(Action::Language);
        assert_eq!(app.settings.language, "en");
        crate::i18n::set_ui(Lang::resolve(&app.settings.language));
        assert_eq!(modes()[0].2, "Which mods should we install?");
        app.dispatch_command(Action::Language);
        assert_eq!(app.settings.language, "pt-BR");
        crate::i18n::set_ui(Lang::PtBr);
    }

    #[test]
    fn accents() {
        assert_eq!(fold("Diagnóstico"), "diagnostico");
        assert_eq!(fold("MISSÕES"), "missoes");
    }
    #[test]
    fn navigation() {
        assert_eq!(step(0, 3, -1), 2);
        assert_eq!(step(2, 3, 1), 0);
        assert_eq!(step(0, 0, -1), 0);
    }
    #[test]
    fn matched_action() {
        let mut c = Commands::default();
        c.add("Buscar", Action::Page(View::Catalog));
        c.add("Diagnóstico · Teste", Action::Pack(4, true));
        c.query = "teste DIAGNOSTICO".into();
        assert_eq!(c.matches(), vec![1]);
        assert!(matches!(
            c.entries[c.matches()[0]].action,
            Action::Pack(4, true)
        ));
    }

    #[test]
    fn zoom_and_high_contrast_shortcuts_and_commands() {
        let ctx = egui::Context::default();
        let mut app = crate::app::tests::test_app();
        assert_eq!(app.settings.clamped_ui_scale_pct(), 100);
        assert!(!app.settings.high_contrast);

        press(&ctx, &mut app, Key::Equals, Modifiers::COMMAND);
        assert_eq!(app.settings.ui_scale_pct, 110);
        press(&ctx, &mut app, Key::Plus, Modifiers::COMMAND);
        assert_eq!(app.settings.ui_scale_pct, 120);
        press(&ctx, &mut app, Key::Plus, Modifiers::COMMAND);
        assert_eq!(app.settings.ui_scale_pct, 125);
        press(&ctx, &mut app, Key::Plus, Modifiers::COMMAND);
        assert_eq!(app.settings.ui_scale_pct, 125);

        press(&ctx, &mut app, Key::Minus, Modifiers::COMMAND);
        assert_eq!(app.settings.ui_scale_pct, 120);
        press(&ctx, &mut app, Key::Num0, Modifiers::COMMAND);
        assert_eq!(app.settings.ui_scale_pct, 100);
        press(&ctx, &mut app, Key::Minus, Modifiers::COMMAND);
        assert_eq!(app.settings.ui_scale_pct, 90);
        press(&ctx, &mut app, Key::Minus, Modifiers::COMMAND);
        assert_eq!(app.settings.ui_scale_pct, 90);

        app.dispatch_command(Action::HighContrast);
        assert!(app.settings.high_contrast);
        app.dispatch_command(Action::ScaleDelta(1));
        assert_eq!(app.settings.ui_scale_pct, 100);
        app.dispatch_command(Action::ScaleDelta(1));
        assert_eq!(app.settings.ui_scale_pct, 110);
        app.dispatch_command(Action::ScaleReset);
        assert_eq!(app.settings.ui_scale_pct, 100);

        app.toggle_commands();
        let entries = &app.commands.as_ref().unwrap().entries;
        assert!(entries.iter().any(|e| matches!(e.action, Action::HighContrast)));
        assert!(entries.iter().any(|e| matches!(e.action, Action::ScaleDelta(1))));
        assert!(entries.iter().any(|e| matches!(e.action, Action::ScaleDelta(-1))));
        assert!(entries.iter().any(|e| matches!(e.action, Action::ScaleReset)));
        assert!(entries.iter().any(|e| matches!(e.action, Action::ClearCache)));
    }
}
