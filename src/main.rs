#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod environment;
#[cfg(test)]
mod rc_stress;
use environment::{env_os, env_var};

mod agent;
mod i18n;
mod ai;
mod app;
mod app_update;
mod backup;
mod packs;
mod calendar;
mod cli;
mod config;
mod curseforge;
mod export;
mod health;
mod hosting;
mod http;
mod libfix;
mod minecraft;
mod mod_icons;
mod modmap;
mod modrinth;
mod nbt;
mod net;
mod port;
mod quests;
mod datapacks;
mod security;
mod server;
mod share;
mod storage;
mod support;
mod tools;
mod updater;

use std::path::PathBuf;

/// Embedded 128x128 transparent PNG icon for the window titlebar, taskbar, and in-app brand emblem.
pub const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon-128.png");

fn load_window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData { rgba: img.into_raw(), width, height })
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    #[cfg(windows)]
    if !args.iter().any(|a| a == "--screenshot") {
        app_update::cleanup_old();
    }
    // Developer check: `--tool <name> '<json args>'` runs one tool and prints its result.
    if let Some(i) = args.iter().position(|a| a == "--tool") {
        let name = args.get(i + 1).cloned().unwrap_or_default();
        let json: serde_json::Value = args.get(i + 2).and_then(|s| serde_json::from_str(s).ok()).unwrap_or(serde_json::json!({}));
        let mut s = storage::load_settings();
        // Test switches: point the tool at a scratch Minecraft (official) or Prism folder.
        if let Some(d) = crate::env_var("MCDIR") {
            s.launcher = "official".into();
            s.minecraft_dir = d;
        }
        if let Some(d) = crate::env_var("PRISMDIR") {
            s.launcher = "prism".into();
            s.prism_dir = d;
        }
        let ctx = tools::ToolCtx { prefs: minecraft::LauncherPrefs { launcher: s.launcher, minecraft_dir: s.minecraft_dir, prism_dir: s.prism_dir } };
        let progress = |p: String| eprintln!("… {p}");
        match tools::call(&name, &json, &ctx, &progress) {
            Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default()),
            Err(e) => println!("ERROR: {e}"),
        }
        return Ok(());
    }
    // Developer check: `--check-updates <mods dir> <mc version> <loader>` lists available updates
    // (read-only: nothing is downloaded or changed).
    if let Some(i) = args.iter().position(|a| a == "--check-updates") {
        let get = |k: usize| args.get(i + k).cloned().unwrap_or_default();
        match updater::check_updates(std::path::Path::new(&get(1)), &get(2), &get(3)) {
            Ok(plan) => {
                println!(
                    "{} checked, {} updates, {} up to date, {} not recognised",
                    plan.checked_count,
                    plan.available.len(),
                    plan.up_to_date_count,
                    plan.unrecognized_count
                );
                for u in plan.available.iter().take(15) {
                    println!("  {u:?}");
                }
            }
            Err(e) => println!("ERROR: {e}"),
        }
        let profiles = minecraft::detect_modrinth_app(&dirs::data_dir().unwrap_or_default().join("ModrinthApp").join("profiles"));
        for p in profiles {
            println!("modrinth profile: {:?} mc={:?} loader={} lv={:?}", p.display_name, p.mc_version, p.loader, p.loader_version);
        }
        return Ok(());
    }
    // Developer check: `--serve <server name or folder>` turns a server on, prints its console
    // until it is online (or stops), types `list`, then stops it and waits for it to save.
    if let Some(i) = args.iter().position(|a| a == "--serve") {
        let key = args.get(i + 1).cloned().unwrap_or_default();
        let Some(cfg) = hosting::find_server(&key) else {
            println!("ERROR: no server {key}");
            return Ok(());
        };
        if let Err(e) = hosting::start_server(&cfg.dir) {
            println!("ERROR: {e}");
            return Ok(());
        }
        let h = hosting::handle(&cfg.dir);
        let mut shown = 0usize;
        let started = std::time::Instant::now();
        let mut show = |h: &hosting::Handle| {
            let all = h.tail(5000);
            let total = h.log_len();
            let new = total.saturating_sub(shown).min(all.len());
            for l in &all[all.len() - new..] {
                println!("  | {l}");
            }
            shown = total;
        };
        while h.is_running() && h.state() != hosting::State::Online && started.elapsed().as_secs() < 900 {
            std::thread::sleep(std::time::Duration::from_millis(500));
            show(&h);
        }
        println!("STATE: {:?}", h.state());
        if h.state() == hosting::State::Online {
            let _ = hosting::send_command(&cfg.dir, "list");
            std::thread::sleep(std::time::Duration::from_secs(2));
            show(&h);
            println!("STATUS: {}", hosting::status_json(&cfg, 0));
            let _ = hosting::stop_server(&cfg.dir);
            while h.is_running() {
                std::thread::sleep(std::time::Duration::from_millis(300));
                show(&h);
            }
            println!("STATE AFTER STOP: {:?}", h.state());
        }
        return Ok(());
    }
    // Developer check: `--ask "<message>"` runs one agent turn with the saved AI settings and prints events.
    if let Some(i) = args.iter().position(|a| a == "--ask") {
        let message = args.get(i + 1).cloned().unwrap_or_default();
        let s = storage::load_settings();
        let c = s.current();
        let env = |k: &str, d: String| env_var(k).unwrap_or(d);
        let format = match crate::env_var("FORMAT").as_deref() {
            Some("anthropic") => storage::ApiFormat::Anthropic,
            Some("openai") => storage::ApiFormat::OpenAi,
            _ => s.format(),
        };
        let input = agent::RunInput {
            lang: crate::i18n::Lang::resolve(&s.language),
            cfg: ai::AiConfig { format, base_url: env("BASE", c.base_url), api_key: env("KEY", c.api_key), model: env("MODEL", c.model), effort: c.effort, max_tokens: s.max_tokens, cli_id: s.provider.clone() },
            history: vec![],
            user_message: message,
            images: vec![],
            mc_version: s.mc_version.clone(),
            loader: s.loader.clone(),
            mode: String::new(),
            ctx: tools::ToolCtx { prefs: minecraft::LauncherPrefs { launcher: s.launcher, minecraft_dir: s.minecraft_dir, prism_dir: s.prism_dir } },
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let abort = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        agent::spawn(input, tx, abort);
        for ev in rx {
            match ev {
                agent::Event::TextDelta(_) => (),
                agent::Event::Text(t) => println!("AI: {t}"),
                agent::Event::ToolStart { label } => println!("[tool] {label}"),
                agent::Event::ToolEnd { ok, detail } => println!("[tool {}] {detail}", if ok { "ok" } else { "FAIL" }),
                agent::Event::ModpackPreview(p) => println!("[modpack] {} ({} fotos, {} mods)", p.title, p.photos.len(), p.mods_count),
                agent::Event::Progress(p) => println!("… {p}"),
                agent::Event::Confirm { request, reply } => {
                    use std::io::Write;
                    print!("[confirmar] {}? (s/N) ", request.summary());
                    let _ = std::io::stdout().flush();
                    let mut answer = String::new();
                    let _ = std::io::stdin().read_line(&mut answer);
                    let count=match request { tools::Confirmation::Plan{actions,..}=>actions.len(), _=>1 };
                    let _ = reply.send(vec![matches!(answer.trim().to_lowercase().as_str(), "s" | "sim" | "y" | "yes"); count]);
                }
                agent::Event::Done { history, note } => {
                    println!("DONE ({} messages) {}", history.len(), note.unwrap_or_default());
                    break;
                }
                agent::Event::Failed { error, .. } => {
                    println!("FAILED: {error}");
                    break;
                }
            }
        }
        return Ok(());
    }
    let screenshot = args.iter().position(|a| a == "--screenshot").and_then(|i| args.get(i + 1)).map(PathBuf::from);
    let window_size = if screenshot.is_some() {
        args.iter()
            .find_map(|arg| arg.strip_prefix("--size=").and_then(|size| {
                let (width, height) = size.split_once('x')?;
                let width = width.parse::<f32>().ok()?;
                let height = height.parse::<f32>().ok()?;
                (width >= 760.0 && height >= 520.0 && width <= 3840.0 && height <= 2160.0).then_some([width, height])
            }))
            .unwrap_or([979.0, 662.0])
    } else {
        [979.0, 662.0]
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Packpilot")
        .with_inner_size(window_size)
        .with_min_inner_size([760.0, 520.0]);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }
    if screenshot.is_some() {
        // A check must never steal focus from what the person is doing.
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        viewport,
        vsync: true,
        dithering: false,
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    if screenshot.is_some() {
        options.event_loop_builder = Some(Box::new(|builder| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_activate_ignoring_other_apps(false);
        }));
    }
    eframe::run_native("Packpilot", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, screenshot)))))
}
