use super::*;

#[test]
fn rc_visual_matrix() {
    for dark in [false, true] {
        for high_contrast in [false, true] {
            for scale in [90, 100, 125] {
                for lang in ["pt-BR", "en"] {
                    for pixels in [Vec2::new(900., 620.), Vec2::new(1360., 800.)] {
                        matrix_case(dark, high_contrast, scale, lang, pixels);
                    }
                }
            }
        }
    }
}

fn matrix_case(dark: bool, contrast: bool, scale: u16, lang: &str, pixels: Vec2) {
    let ctx = egui::Context::default();
    let mut app = test_app();
    app.settings.dark = dark;
    app.settings.high_contrast = contrast;
    app.settings.ui_scale_pct = scale;
    app.settings.language = lang.into();
    app.settings.launcher = "official".into();
    app.settings.minecraft_dir = "minecraft".into();
    app.installed_launchers = Some(vec![]);
    app.catalog = catalog::Catalog::offline();
    app.ex.upd_info = None;
    let zoom = f32::from(scale) / 100.;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, pixels / zoom);
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, pixels)),
            ..Default::default()
        },
        |ctx| app.apply_style(ctx),
    );
    let render = |app: &mut App, key: Option<egui::Key>| {
        let mut raw = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        if let Some(key) = key {
            for pressed in [true, false] {
                raw.events.push(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                });
            }
        }
        let mut rect = egui::Rect::NOTHING;
        let out = ctx.run(raw, |ctx| {
            app.draw_frame(ctx);
            rect = ctx.used_rect();
        });
        assert!((ctx.zoom_factor() - zoom).abs() < 0.001);

        assert!(
            rect.is_finite() && rect.is_positive() && screen.expand(1.).contains_rect(rect),
            "view={} {lang} scale={scale} screen={screen:?} used={rect:?}",
            app.view as u8
        );
        assert!(!out.shapes.is_empty());
        assert!(out.shapes.iter().all(|s| s.clip_rect.is_finite()));
    };
    for view in [
        View::Chat,
        View::Catalog,
        View::Installed,
        View::Calendar,
        View::Desk,
        View::Port,
        View::Server,
        View::Quests,
        View::Settings,
    ] {
        app.view = view;
        render(&mut app, None);
        render(&mut app, None);
        assert!(app.view == view);
    }
    app.view = View::Chat;
    app.guide.reopen();
    for _ in 1..=3 {
        assert!(app.guide.open());
        render(&mut app, None);
        render(&mut app, None);
        app.guide.next(&mut app.settings);
    }
    assert!(!app.guide.open());
    render(&mut app, Some(egui::Key::K));
    render(&mut app, None);
    assert!(app.commands.is_some());
    render(&mut app, Some(egui::Key::K));
    assert!(app.commands.is_none());
    app.ex.upd_info = Some(crate::app_update::AppReleaseInfo {
        latest: "v9.9.9".into(),
        current: env!("CARGO_PKG_VERSION").into(),
        has_update: true,
        release_url: crate::app_update::REPO_RELEASES_PAGE.into(),
        download_url: None,
        asset_name: None,
        checksums_url: None,
        sha256: None,
        notes_preview: String::new(),
    });
    render(&mut app, None);
    render(&mut app, Some(egui::Key::Num2));
    assert!(app.view == View::Catalog, "event dispatch stopped");
}
