use super::*;

#[path = "rc_tests.rs"]
mod rc_tests;

#[test]
fn checks_never_follow_the_selected_profile() {
    let ctx = egui::Context::default();
    let (tx, rx) = channel();
    let mut task = Some(PackTask::new("pack A", rx));
    tx.send(42).unwrap();
    assert_eq!(PackTask::poll(&mut task, "pack B", &ctx), None);
    assert!(task.is_none());
    let (tx, rx) = channel();
    let mut task = Some(PackTask::new("pack B", rx));
    tx.send(99).unwrap();
    assert_eq!(PackTask::poll(&mut task, "pack B", &ctx), Some(99));
    assert!(task.is_none());
}

pub(super) fn test_app() -> App {
    let settings = Settings::default();
    let chats = vec![Chat::new()];
    let (chat_image_tx, chat_image_rx) = channel();
    App {
        guide: onboarding::Guide::new(false),
        recovery: Default::default(),
        commands: None,
        editor: Default::default(),
        kits: Default::default(),
        desk: Default::default(),
        saved_settings: settings.clone(),
        settings_readonly: false,
        settings_error: None,
        migrate_settings: false,
        settings,
        chats,
        current: 0,
        view: View::Chat,
        input: String::new(),
        attachments: vec![],
        draft_key: String::new(),
        drafts: Default::default(),
        running: None,
        progress: None,
        scroll_to_bottom: false,
        versions: vec!["1.21.1".into()],
        versions_rx: None,
        mode: String::new(),
        show_history: false,
        popular: vec![],
        popular_rx: None,
        popular_tex: vec![],
        new_mods: vec![],
        new_mods_rx: None,
        new_mods_tex: vec![],
        cal: calendar_page::CalendarPage::for_test(),
        catalog: catalog::Catalog::default(),
        port: PortForm::default(),
        quests: QuestViewer::default(),
        show_ai_switcher: false,
        fav_name_input: String::new(),
        detection: Some(Detection {
            shared_mods_dir: String::new(),
            shared_shaderpacks_dir: String::new(),
            shared_resourcepacks_dir: String::new(),
            profiles: vec![],
        }),
        profile_idx: 0,
        installed_custom_dir: String::new(),
        installed: None,
        installed_tab: InstalledTab::Mods,
        installed_filter: String::new(),
        installed_state_filter: ModStateFilter::All,
        quests_preload_rx: None,
        mod_visuals: std::collections::HashMap::new(),
        mod_visuals_dir: String::new(),
        mod_visuals_rx: vec![],
        pack_icons: std::collections::HashMap::new(),
        pack_icons_requested: std::collections::HashSet::new(),
        pack_icons_rx: vec![],
        installed_notice: None,
        installed_scroll_top: false,
        pending_remove: None,
        health_rx: None,
        health_report: None,
        libfix_rx: None,
        libfix_msg: None,
        update_check_rx: None,
        update_plan: None,
        selected_updates: Default::default(),
        update_apply_rx: None,
        backup_busy_rx: None,
        pending_restore: None,
        pending_purge: None,
        ram_shader_tier: minecraft::ShaderRamTier::Auto,
        ram_selected_gb: 0,
        ram_cached: None,
        installed_launchers: None,
        launch_rx: None,
        launch_progress_rx: None,
        launch_status: None,
        pending_delete_pack: None,
        delete_pack_rx: None,
        local_discovery:Default::default(),
        streaming:false,
        pending_ai_confirm: None,
        new_pack: None,
        import_pack_rx: None,
        import_pack_progress_rx: None,
        import_pack_status: None,
        show_key: false,
        models: vec![],
        models_rx: None,
        test_rx: None,
        status: None,
        settings_api_tab: false,
        cli_search: String::new(),
        cli_selected: "cli_gemini".into(),
        cli_statuses: vec![],
        cli_probe_rx: None,
        cli_update_rx: None,
        picker_provider: "cli_gemini".into(),
        picker_search: String::new(),
        picker_show_legacy: false,
        cli_models_catalog: std::collections::BTreeMap::new(),
        cli_models_rx: None,
        screenshot: None,
        frame: 0,
        shot_requested: false,
        style_key: None,
        brand_tex: None,
        srv: server_page::ServerPage::default(),
        ex: extras::Extras::new(false),
        shell: shell::Shell::new(),
        chat_images: std::collections::HashMap::new(),
        chat_image_tx,
        chat_image_rx,
        paste_img_rx: None,
        paste_notice: None,
        prev_ctrl_v: false,
        last_paste_instant: None,
        expanded_pack_cards: std::collections::HashSet::new(),
        pack_card_filters: std::collections::HashMap::new(),
        pack_card_tabs: std::collections::HashMap::new(),
        lightbox: None,
    }
}

#[test]
fn ai_delete_request_shows_a_window_and_answers_from_its_buttons() {
    let ctx = egui::Context::default();
    let mut app = test_app();
    let window_id = egui::Id::new("ai_delete_pack_window");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1180.0, 760.0));
    let survey = minecraft::survey_delete_modpack(
        &minecraft::Env::Official { mc_dir: std::env::temp_dir() },
        &std::env::temp_dir().join("pp-no-such-pack"),
    );
    let run_frame = |app: &mut App, events: Vec<egui::Event>| {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        raw.focused = true;
        raw.events = events;
        let _ = ctx.run(raw, |ctx| {
            app.apply_style(ctx);
            let p = app.pal();
            app.ai_confirm_dialog(ctx, &p);
        });
    };
    let start = |app: &mut App| {
        let (_tx, rx) = channel();
        let abort = Arc::new(AtomicBool::new(false));
        app.running = Some(Running { rx, abort: abort.clone(), chat_id: "c".into() });
        let (reply, answer) = channel();
        app.pending_ai_confirm = Some(PendingAiConfirm { request: crate::tools::Confirmation::DeleteModpack(survey.clone()), reply });
        (abort, answer)
    };

    // The window shows (whatever page is open) and nothing is answered until a button is pressed.
    let (_abort, answer) = start(&mut app);
    run_frame(&mut app, vec![]);
    run_frame(&mut app, vec![]);
    let rect = ctx.memory(|m| m.area_rect(window_id)).expect("confirmation window shown");
    assert!(answer.try_recv().is_err());
    assert!(app.pending_ai_confirm.is_some());

    // "Cancelar" (bottom-left button) answers no and closes the window.
    let cancel = egui::pos2(rect.left() + 34.0, rect.bottom() - 18.0);
    run_frame(&mut app, vec![
        egui::Event::PointerMoved(cancel),
        egui::Event::PointerButton { pos: cancel, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
    ]);
    run_frame(&mut app, vec![egui::Event::PointerButton { pos: cancel, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
    assert_eq!(answer.try_recv(), Ok(vec![false]));
    assert!(app.pending_ai_confirm.is_none());

    // Stopping the run closes the window without a yes.
    let (abort, answer) = start(&mut app);
    abort.store(true, Ordering::SeqCst);
    run_frame(&mut app, vec![]);
    assert!(app.pending_ai_confirm.is_none());
    assert!(answer.try_recv().is_err_and(|e| e == std::sync::mpsc::TryRecvError::Disconnected));
}

#[test]
fn ai_label_distinguishes_probing_login_and_ready_states() {
    let mut app = test_app();
    app.settings.provider = "cli_gemini".into();
    app.settings.current_mut().model = "gemini-4-neon-high".into();

    // No probe running, no status -> fallback
    assert_eq!(app.ai_label(), "Conectar minha IA");

    // Probe in flight before status arrives -> Verificando…
    let (_tx, rx) = channel();
    app.cli_probe_rx = Some(rx);
    assert!(app.ai_probing_current());
    assert_eq!(app.ai_label(), "Gemini · Verificando…");

    // Probe reports installed but not signed in -> Conectar Gemini
    app.cli_statuses.push(crate::cli::CliStatus {
        id: "cli_gemini".into(),
        installed: true,
        version: "1.6.5".into(),
        logged_in: false,
        account: String::new(),
    });
    assert!(!app.ai_probing_current());
    assert!(app.ai_needs_login());
    assert_eq!(app.ai_label(), "Conectar Gemini");

    // Signed in -> provider + model
    app.cli_statuses[0].logged_in = true;
    assert!(app.ai_ready_live());
    assert!(app.ai_label().starts_with("Gemini · "));
}

#[test]
fn home_fits_long_model_names_and_keeps_shortcut_targets() {
    let mut app = test_app();
    app.settings.provider = "cli_chatgpt".into();
    app.settings.current_mut().model = "test-with-a-very-long-model-name".repeat(4);
    app.settings.loader = "neoforge".into();
    app.settings.mc_version = "1.21.1".into();
    app.mode = "custom_pack".into();
    app.popular = fallback_popular();
    let ctx = egui::Context::default();
    install_fonts(&ctx);

    for (width, height, dark) in [(616.0, 520.0, true), (695.0, 662.0, false), (1100.0, 900.0, true)] {
        app.settings.dark = dark;
        let mut render = |events| {
            let mut prompt = None;
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(width, height))),
                events, ..Default::default()
            };
            let output = ctx.run(raw, |ctx| {
                app.apply_style(ctx);
                egui::CentralPanel::default().frame(egui::Frame::new()).show(ctx, |ui| {
                    prompt = app.home(ui, width, height);
                    assert!(ui.min_rect().right() <= width + 1.0, "layout exceeded {width} points");
                });
            });
            (output, prompt)
        };
        let (output, _) = render(vec![]);
        let label_center = |label: &str| output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() / 2.0),
            _ => None,
        }).unwrap_or_else(|| panic!("missing label: {label}"));
        assert!(label_center("Entity Culling").x < width);
        for (label, target) in [("Mudar versão", PORT_CHIP), ("Enviar mundo", SHARE_CHIP)] {
            let pos = label_center(label);
            assert!(pos.y < height);
            let click = |pressed| egui::Event::PointerButton {
                pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
            };
            render(vec![egui::Event::PointerMoved(pos), click(true)]);
            let (_, prompt) = render(vec![click(false)]);
            assert_eq!(prompt.as_deref(), Some(target));
        }
    }
}

#[test]
fn composer_focus_and_typing_work_in_home_and_active_chat() {
    let ctx = egui::Context::default();
    let mut app = test_app();
    let input_id = egui::Id::new("composer_input");

    for (case_name, active_chat) in [("home", false), ("active_chat", true)] {
        app.input.clear();
        app.chats[0].items = if active_chat { vec![Item::User("oi".into())] } else { vec![] };
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1180.0, 760.0));
        let mut te_rect = egui::Rect::NOTHING;

        let run_frame = |app: &mut App, events: Vec<egui::Event>, te_rect: &mut egui::Rect| {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(screen);
            raw.focused = true;
            raw.events = events;
            let _ = ctx.run(raw, |ctx| {
                app.apply_style(ctx);
                let p = app.pal();
                if active_chat {
                    egui::TopBottomPanel::bottom("composer_panel")
                        .show_separator_line(false)
                        .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin { left: 24, right: 24, top: 8, bottom: 10 }))
                        .show(ctx, |ui| app.composer(ui, &p, false));
                }
                egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::symmetric(24, 6))).show(ctx, |ui| {
                    app.chat_view(ui);
                });
                if let Some(r) = ctx.read_response(input_id) {
                    *te_rect = r.rect;
                }
            });
        };

        // Warmup frame (2 frames so bottom panel settles to its content height).
        run_frame(&mut app, vec![], &mut te_rect);
        run_frame(&mut app, vec![], &mut te_rect);
        assert!(te_rect.width() > 200.0 && te_rect.height() >= 50.0 && te_rect.height() < 200.0, "[{case_name}] unexpected te_rect={te_rect:?}");
        let click_pos = te_rect.center();

        // Click press + release inside the text box
        run_frame(&mut app, vec![
            egui::Event::PointerMoved(click_pos),
            egui::Event::PointerButton { pos: click_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
        ], &mut te_rect);
        run_frame(&mut app, vec![
            egui::Event::PointerButton { pos: click_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ], &mut te_rect);
        assert!(ctx.memory(|m| m.has_focus(input_id)), "[{case_name}] composer should have focus after click");

        // Type text
        run_frame(&mut app, vec![
            egui::Event::Text("quero instalar o Sodium".into()),
        ], &mut te_rect);
        assert_eq!(app.input, "quero instalar o Sodium", "[{case_name}] typed text should appear in input");
    }
}

#[test]
fn modpack_card_renders_photos_and_contents_and_parses_md_images() {
    assert_eq!(
        parse_standalone_md_image("![Ilha](https://cdn.modrinth.com/data/x/images/a.png)"),
        Some(("Ilha".into(), "https://cdn.modrinth.com/data/x/images/a.png".into()))
    );
    assert_eq!(parse_standalone_md_image("![local](http://insecure.local/a.png)"), None);

    let ctx = egui::Context::default();
    let mut app = test_app();
    let (w, h, px) = sample_preview_image(0);
    let tex = ctx.load_texture("t0", egui::ColorImage::from_rgba_unmultiplied([w, h], &px), egui::TextureOptions::LINEAR);
    app.chat_images.insert("sample://sky1".into(), ChatImageState::Ready { tex, size: [w, h] });
    app.chats[0].items = vec![Item::ModpackCard(storage::ModpackPreview {
        id: "modrinth:test".into(),
        title: "Isabel's Aeroscapes".into(),
        slug: "aeroscapes".into(),
        source: "Modrinth".into(),
        mc_version: "1.21.1".into(),
        loader: "NeoForge".into(),
        mods_count: 2,
        photos: vec![storage::ModpackPhoto {
            url: "sample://sky1".into(),
            raw_url: "sample://sky1".into(),
            title: "Vista".into(),
            description: "Nuvens".into(),
        }],
        contents: vec![
            storage::ModpackContentEntry { name: "Create: Aeronautics".into(), summary: "Dirigíveis".into(), kind: "mod".into() },
            storage::ModpackContentEntry { name: "Terralith".into(), summary: "Biomas".into(), kind: "mod".into() },
        ],
        ..Default::default()
    })];
    app.expanded_pack_cards.insert("0:modrinth:test".into());
    let mut raw = egui::RawInput::default();
    raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1100.0, 760.0)));
    let _ = ctx.run(raw, |ctx| {
        app.apply_style(ctx);
        let p = app.pal();
        egui::CentralPanel::default().show(ctx, |ui| app.chat_view(ui));
        app.draw_lightbox(ctx, &p);
    });
}

#[test]
fn image_attachment_encoding_and_user_media_render() {
    assert_eq!(storage::base64_encode(b"Packpilot"), "UGFja3BpbG90");
    assert!(storage::is_image_extension("erro.PNG"));
    assert!(storage::is_image_extension("print.webp"));
    assert!(!storage::is_image_extension("latest.log"));

    let tmp = std::env::temp_dir().join(format!("pp-img-test-{}.png", std::process::id()));
    let (w, h, px) = sample_preview_image(0);
    image::save_buffer(&tmp, &px, w as u32, h as u32, image::ColorType::Rgba8).unwrap();
    let (mime, b64) = storage::encode_image_for_ai(&tmp).unwrap();
    assert_eq!(mime, "image/png");
    assert!(b64.len() > 100);

    let ctx = egui::Context::default();
    let mut app = test_app();
    app.chats[0].items = vec![Item::UserMedia {
        text: "Olha esse erro no Minecraft".into(),
        images: vec![storage::ImageAttachment {
            name: "erro.png".into(),
            path: tmp.to_string_lossy().to_string(),
            media_type: "image/png".into(),
        }],
    }];
    let mut raw = egui::RawInput::default();
    raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1000.0, 700.0)));
    let _ = ctx.run(raw, |ctx| {
        app.apply_style(ctx);
        egui::CentralPanel::default().show(ctx, |ui| app.chat_view(ui));
    });
    let _ = std::fs::remove_file(&tmp);

    // Verify native RGBA clipboard PNG saver works and produces valid PNG bytes
    let saved = save_rgba_clipboard_png(w, h, &px).expect("save_rgba_clipboard_png should succeed");
    let saved_path = PathBuf::from(&saved.path);
    assert!(saved_path.is_file());
    let (m2, b2) = storage::encode_image_for_ai(&saved_path).unwrap();
    assert_eq!(m2, "image/png");
    assert!(b2.len() > 100);
    let _ = std::fs::remove_file(&saved_path);

    // Verify Ctrl+V key-release (when egui-winit swallows pressed=true on non-text clipboard) triggers paste
    let mut app2 = test_app();
    let mut raw2 = egui::RawInput::default();
    raw2.focused = true;
    raw2.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1000.0, 700.0)));
    raw2.events.push(egui::Event::Key {
        key: egui::Key::V,
        physical_key: Some(egui::Key::V),
        pressed: false,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    let _ = ctx.run(raw2, |ctx| {
        app2.apply_style(ctx);
        egui::CentralPanel::default().show(ctx, |ui| app2.chat_view(ui));
    });
    assert!(app2.paste_img_rx.is_some(), "Ctrl+V release without text paste must trigger clipboard image grab");
}

#[test]
fn separate_drafts_survive_switches_paste_and_missing_provider() {
    let mut app = test_app();
    app.settings = Settings::default();
    app.main_draft();
    app.input = "home".into();
    let origin = app.draft_key.clone();
    let (tx, rx) = channel();
    app.paste_img_rx = Some(rx);
    let pk = pack_chat::PackInfo { game_dir: "C:/pack".into(), ..Default::default() };
    app.pack_draft(&pk);
    assert!(app.input.is_empty());
    app.input = "draft".into();
    tx.send((origin, true, vec![storage::ImageAttachment {
        name: "test.png".into(), path: "missing.png".into(), media_type: "image/png".into(),
    }])).unwrap();
    app.poll(&egui::Context::default());
    assert!(app.attachments.is_empty());
    app.send_pack_message(app.input.clone(), &pk, true);
    assert_eq!(app.input, "draft");
    app.main_draft();
    assert_eq!(app.input, "home");
    assert_eq!(app.attachments.len(), 1);
    app.send_with(app.input.clone(), None, true);
    assert_eq!(app.input, "home");
    assert_eq!(app.attachments.len(), 1);
    app.pack_draft(&pk);
    assert_eq!(app.input, "draft");
    assert!(app.attachments.is_empty());
}

#[test]
fn pack_chat_binds_to_modpack_renders_and_preserves_home_chat() {
    let ctx = egui::Context::default();
    let mut app = test_app();
    let pk = pack_chat::PackInfo {
        name: "Prominence™ II: Hasturian Era".into(),
        game_dir: r"C:\Games\Prism\instances\Prominence\.minecraft".into(),
        mods_dir: r"C:\Games\Prism\instances\Prominence\.minecraft\mods".into(),
        mc: Some("1.20.1".into()),
        loader: Some("fabric".into()),
        mods: 465,
    };

    // Existing conversation for this pack is matched regardless of path slashes/casing.
    let mut pc = Chat::new();
    pc.pack_dir = Some(pack_chat::norm("c:/games/prism/instances/prominence/.minecraft/"));
    pc.title = "Prominence™ II: explicar".into();
    pc.items.push(Item::User("O que tem nesse pack?".into()));
    pc.items.push(Item::Assistant("É um modpack RPG de Fabric 1.20.1.".into()));
    app.chats.insert(0, pc);
    app.current = 1; // home empty chat

    assert_eq!(app.pack_chat_index(&pk.game_dir), Some(0));

    // go_home must never pick an empty pack-bound chat.
    let mut empty_pack = Chat::new();
    empty_pack.pack_dir = Some(pack_chat::norm(r"C:\Games\Other"));
    app.chats.insert(0, empty_pack);
    app.current = 1; // non-empty pack chat
    app.go_home();
    assert!(app.chats[app.current].items.is_empty());
    assert!(app.chats[app.current].pack_dir.is_none());

    // Render active pack chat panel and verify typing into its composer works.
    let input_id = egui::Id::new("pack_chat_input");
    let mut te_rect = egui::Rect::NOTHING;
    let run_frame = |app: &mut App, events: Vec<egui::Event>, te_rect: &mut egui::Rect| {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1400.0, 900.0)));
        raw.events = events;
        let _ = ctx.run(raw, |ctx| {
            app.apply_style(ctx);
            let p = app.pal();
            egui::CentralPanel::default().show(ctx, |ui| {
                egui::SidePanel::right("pack_chat")
                    .default_width(390.0)
                    .show_inside(ui, |ui| app.pack_chat_panel(ui, &p, &pk));
            });
            if let Some(r) = ctx.read_response(input_id) {
                *te_rect = r.rect;
            }
        });
    };
    run_frame(&mut app, vec![], &mut te_rect);
    run_frame(&mut app, vec![], &mut te_rect);
    assert!(te_rect.width() > 150.0 && te_rect.height() >= 30.0);

    let click_pos = te_rect.center();
    run_frame(&mut app, vec![
        egui::Event::PointerMoved(click_pos),
        egui::Event::PointerButton { pos: click_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
    ], &mut te_rect);
    run_frame(&mut app, vec![
        egui::Event::PointerButton { pos: click_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
    ], &mut te_rect);
    assert!(ctx.memory(|m| m.has_focus(input_id)), "pack chat input should gain focus on click");

    run_frame(&mut app, vec![egui::Event::Text("adicione um minimapa".into())], &mut te_rect);
    assert_eq!(app.input, "adicione um minimapa");

    // Fresh empty state renders cleanly too.
    app.shell.pack.fresh = true;
    run_frame(&mut app, vec![], &mut te_rect);
}

#[test]
fn ui_scale_and_cache_limit_clamping_apply_cleanly() {
    let ctx = egui::Context::default();
    let mut app = test_app();

    app.settings.ui_scale_pct = 0;
    assert_eq!(app.settings.clamped_ui_scale_pct(), 100);
    app.settings.ui_scale_pct = 50;
    assert_eq!(app.settings.clamped_ui_scale_pct(), 90);
    app.settings.ui_scale_pct = 200;
    assert_eq!(app.settings.clamped_ui_scale_pct(), 125);

    app.settings.cache_limit_mb = 0;
    assert_eq!(app.settings.clamped_cache_limit_mb(), 256);
    app.settings.cache_limit_mb = 10;
    assert_eq!(app.settings.clamped_cache_limit_mb(), 64);
    app.settings.cache_limit_mb = 9999;
    assert_eq!(app.settings.clamped_cache_limit_mb(), 1024);

    app.settings.ui_scale_pct = 120;
    app.settings.high_contrast = true;
    let _ = ctx.run(Default::default(), |ctx| {
        app.apply_style(ctx);
    });
    let _ = ctx.run(Default::default(), |_| {});
    assert!((ctx.zoom_factor() - 1.2).abs() < 0.001);
    assert_eq!(app.style_key, Some((app.settings.dark, true, 120)));
}
