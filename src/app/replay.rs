use super::*;
use agent::Msg;

pub(super) type Action = (usize, Option<String>);

fn prompt(text: &str) -> &str {
    text.rsplit_once("\n\nAnexos: ").map_or(text, |(t, _)| t)
}

pub(super) fn edit_ui(
    ui: &mut egui::Ui,
    id: &str,
    index: usize,
    text: &str,
    p: &Palette,
    action: &mut Option<Action>,
) {
    let key = egui::Id::new(("edit_prompt", id, index, text));
    if let Some(mut draft) = ui.data(|d| d.get_temp::<String>(key)) {
        ui.label(tr("Editar mensagem", "Edit message"));
        ui.add(
            egui::TextEdit::multiline(&mut draft)
                .desired_width(f32::INFINITY)
                .desired_rows(3)
                .id(key.with("input")),
        );
        ui.small(tr("O reenvio substitui as respostas seguintes e mantém as alterações no modpack.", "Resending replaces later replies and preserves changes to the modpack."));
        let mut close = false;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!draft.trim().is_empty(), egui::Button::new(tr("Reenviar", "Resend")))
                .clicked()
            {
                *action = Some((index, Some(draft.trim().into())));
                close = true;
            }
            close |= ui.small_button(tr("Cancelar", "Cancel")).clicked();
        });
        ui.data_mut(|d| {
            if close {
                d.remove::<String>(key)
            } else {
                d.insert_temp(key, draft)
            }
        });
    } else {
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if ui
                .add(
                    egui::Button::new(RichText::new(tr("Editar", "Edit")).size(11.5).color(p.muted))
                        .frame(false),
                )
                .clicked()
            {
                ui.data_mut(|d| d.insert_temp(key, prompt(text).to_owned()));
                ui.memory_mut(|m| m.request_focus(key.with("input")));
            }
        });
    }
}

fn user(item: &Item) -> Option<&str> {
    match item {
        Item::User(t) | Item::UserMedia { text: t, .. } => Some(t),
        _ => None,
    }
}

// Older chats can contain failed prompts absent from history and synthetic continuation
// messages absent from the UI. Match actual prompts in order instead of counting bubbles.
fn rewind(
    chat: &mut Chat,
    (index, edit): Action,
) -> Option<(String, Vec<storage::ImageAttachment>)> {
    let pos = chat
        .items
        .get(..=index)?
        .iter()
        .rposition(|i| user(i).is_some())?;
    let mut history = chat
        .history
        .iter()
        .enumerate()
        .filter_map(|(i, m)| match m {
            Msg::User(t) | Msg::UserWithImages { text: t, .. }
                if !t.starts_with("<app_context>Your last answer was cut off") =>
            {
                Some((i, t))
            }
            _ => None,
        })
        .peekable();
    let mut cut = 0;
    let mut original = None;
    for (i, item) in chat.items[..=pos].iter().enumerate() {
        let Some(t) = user(item) else { continue };
        cut = history.peek().map_or(chat.history.len(), |(j, _)| *j);
        if let Some((_, model)) = history.next_if(|(_, model)| {
            model
                .strip_prefix(prompt(t))
                .is_some_and(|rest| rest.is_empty() || rest.starts_with("\n\n"))
        }) {
            if i == pos {
                original = Some(model.clone());
            }
        }
    }
    let visible = user(&chat.items[pos])?;
    let old = prompt(visible);
    let new = edit.as_deref().unwrap_or(old);
    let model = match original {
        Some(s) => format!("{new}{}", &s[old.len()..]),
        None if visible == old && chat.pack_dir.is_none() => new.to_owned(),
        None => return None,
    };
    let displayed = format!("{new}{}", &visible[old.len()..]);
    let images = match &mut chat.items[pos] {
        Item::User(t) => {
            *t = displayed;
            vec![]
        }
        Item::UserMedia { text, images } => {
            *text = displayed;
            images.clone()
        }
        _ => return None,
    };
    chat.items.truncate(pos + 1);
    chat.history.truncate(cut);
    chat.history = agent::drop_dangling_tool_calls(std::mem::take(&mut chat.history));
    Some((model, images))
}

impl App {
    pub(super) fn replay(&mut self, ci: usize, action: Action) {
        if self.running.is_some() {
            return;
        }
        if !self.ai_ready_live() {
            self.view = View::Settings;
            return;
        }
        let cfg = self.ai_config();
        let prefs = self.prefs();
        let chat = &mut self.chats[ci];
        let Some((user_message, images)) = rewind(chat, action) else {
            chat.items.push(Item::Notice(
                "O contexto original não está disponível. Envie uma nova mensagem.".into(),
            ));
            return;
        };
        let input = RunInput {
            lang: crate::i18n::Lang::resolve(&self.settings.language),
            cfg,
            history: chat.history.clone(),
            user_message,
            images,
            mc_version: String::new(),
            loader: String::new(),
            mode: String::new(),
            ctx: ToolCtx { prefs },
        };
        let (tx, rx) = channel();
        let abort = Arc::new(AtomicBool::new(false));
        self.running = Some(Running {
            rx,
            abort: abort.clone(),
            chat_id: chat.id.clone(),
        });
        storage::save_chat(chat);
        agent::spawn(input, tx, abort);
        self.scroll_to_bottom = true;
        self.shell.pack.scroll_to_bottom = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn conversation() -> Chat {
        let mut c = Chat::new();
        let images = vec![storage::ImageAttachment {
            name: "a".into(),
            path: "a.png".into(),
            media_type: "image/png".into(),
        }];
        c.items = vec![
            Item::User("A".into()),
            Item::Assistant("B".into()),
            Item::UserMedia {
                text: "C".into(),
                images: images.clone(),
            },
            Item::Assistant("D".into()),
            Item::User("E".into()),
        ];
        c.history = vec![
            Msg::User("A".into()),
            Msg::Assistant {
                text: "B".into(),
                tool_calls: vec![agent::ToolCall {
                    id: "missing".into(),
                    name: "test".into(),
                    args: serde_json::Value::Null,
                }],
            },
            Msg::UserWithImages {
                text: "C\n\n<selected_modpack>pack</selected_modpack>".into(),
                images,
            },
            Msg::Assistant {
                text: "D".into(),
                tool_calls: vec![],
            },
            Msg::User("E".into()),
        ];
        c
    }
    #[test]
    fn regenerate_with_context() {
        let mut chat = conversation();
        let (text, images) = rewind(&mut chat, (3, None)).unwrap();
        assert!(text.starts_with("C\n\n<selected_modpack>"));
        assert_eq!(images.len(), 1);
        assert_eq!(chat.items.len(), 3);
        assert_eq!(chat.history.len(), 2);
        assert!(matches!(&chat.history[1],Msg::Assistant{tool_calls,..} if tool_calls.is_empty()));
    }
    #[test]
    fn edit_keeps_media_and_discards_followups() {
        let mut chat = conversation();
        let (text, images) = rewind(&mut chat, (2, Some("Nova".into()))).unwrap();
        assert!(text.starts_with("Nova\n\n<selected_modpack>"));
        assert_eq!(images.len(), 1);
        assert_eq!(user(chat.items.last().unwrap()), Some("Nova"));
        assert_eq!(chat.history.len(), 2);
    }
}
