//! The agent loop: ask the AI, run the tools it asks for, feed back results,
//! until it answers in plain text (at most 40 rounds, as in the original).

use crate::ai::{self, AiConfig};
use crate::tools::{self, ToolCtx};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

pub const MAX_ITERATIONS: usize = 40;
pub const MAX_JSON_RECOVERIES: usize = 2;
pub const MAX_TRUNCATION_RECOVERIES: usize = 3;
pub const TOOL_RESULT_CHARS: usize = 12_000;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Msg {
    User(String),
    Assistant { text: String, tool_calls: Vec<ToolCall> },
    ToolResult { id: String, name: String, content: String },
}

pub enum Event {
    Text(String),
    ToolStart { label: String },
    ToolEnd { ok: bool, detail: String },
    Progress(String),
    /// The run finished; carries the full history to keep for the next message.
    Done { history: Vec<Msg>, note: Option<String> },
    Failed { history: Vec<Msg>, error: String },
}

pub struct RunInput {
    pub cfg: AiConfig,
    pub history: Vec<Msg>,
    pub user_message: String,
    pub mc_version: String,
    pub loader: String,
    pub mode: String,
    pub ctx: ToolCtx,
}

pub fn run(input: RunInput, tx: Sender<Event>, abort: Arc<AtomicBool>) {
    let RunInput { cfg, history, user_message, mc_version, loader, mode, ctx } = input;
    let mut msgs = drop_dangling_tool_calls(history);
    let before_this_run = msgs.clone();
    let mut content = user_message;
    if let Some(note) = version_picker_note(&mc_version, &loader) {
        content.push_str("\n\n");
        content.push_str(&note);
    }
    if let Some(note) = focus_note(&mode) {
        content.push_str("\n\n");
        content.push_str(&note);
    }
    msgs.push(Msg::User(content));
    let system = system_prompt(&ctx);
    let tool_defs = tools::definitions();
    let mut json_recoveries = 0;
    let mut truncations = 0;

    for _iteration in 0..MAX_ITERATIONS {
        if abort.load(Ordering::SeqCst) {
            let _ = tx.send(Event::Done { history: before_this_run, note: Some("Parado.".into()) });
            return;
        }
        let sent = compact(&msgs);
        let reply = match ai::chat(&cfg, &system, &sent, &tool_defs) {
            Ok(r) => r,
            Err(e) => {
                if abort.load(Ordering::SeqCst) {
                    let _ = tx.send(Event::Done { history: before_this_run, note: Some("Parado.".into()) });
                } else {
                    let _ = tx.send(Event::Failed { history: before_this_run, error: e });
                }
                return;
            }
        };
        if abort.load(Ordering::SeqCst) {
            let _ = tx.send(Event::Done { history: before_this_run, note: Some("Parado.".into()) });
            return;
        }
        if !reply.text.trim().is_empty() {
            let _ = tx.send(Event::Text(reply.text.clone()));
        }
        let calls = reply.tool_calls;
        msgs.push(Msg::Assistant { text: reply.text.clone(), tool_calls: calls.clone() });

        if calls.is_empty() {
            if reply.truncated && truncations < MAX_TRUNCATION_RECOVERIES {
                truncations += 1;
                msgs.push(Msg::User("<app_context>Your last answer was cut off by the length limit. Continue exactly where you stopped, more briefly.</app_context>".into()));
                continue;
            }
            let _ = tx.send(Event::Done { history: msgs, note: None });
            return;
        }

        for call in calls {
            if abort.load(Ordering::SeqCst) {
                msgs.push(Msg::ToolResult { id: call.id.clone(), name: call.name.clone(), content: "Stopped by the user.".into() });
                continue;
            }
            let label = tools::label(&call.name, &call.args);
            let _ = tx.send(Event::ToolStart { label });
            let (ok, text) = if call.args.get("__invalid_json").is_some() {
                json_recoveries += 1;
                let note = if json_recoveries > MAX_JSON_RECOVERIES {
                    "Your tool arguments were not valid JSON again. Answer the user in plain text instead."
                } else {
                    "Your tool arguments were not valid JSON. Call the tool again with a valid JSON object."
                };
                (false, format!("{{\"success\":false,\"error\":\"{note}\"}}"))
            } else {
                let progress_tx = tx.clone();
                let progress = move |s: String| {
                    let _ = progress_tx.send(Event::Progress(s));
                };
                match tools::call(&call.name, &call.args, &ctx, &progress) {
                    Ok(v) => {
                        let failed = v.get("success").and_then(|s| s.as_bool()) == Some(false);
                        (!failed, v.to_string())
                    }
                    Err(e) => (false, serde_json::json!({"success": false, "error": e}).to_string()),
                }
            };
            let detail = tools::summarize(&call.name, ok, &text);
            let _ = tx.send(Event::ToolEnd { ok, detail });
            msgs.push(Msg::ToolResult { id: call.id, name: call.name, content: clip(&text, TOOL_RESULT_CHARS) });
        }
    }
    let _ = tx.send(Event::Done {
        history: msgs,
        note: Some(format!("A IA usou o limite de {MAX_ITERATIONS} passos nesta mensagem. Mande \"continue\" para ela seguir.")),
    });
}

fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}… [cut: {} more characters]", &s[..end], s.len() - end)
}

/// A tool call with no answer breaks every later request, so drop it.
fn drop_dangling_tool_calls(history: Vec<Msg>) -> Vec<Msg> {
    let answered: std::collections::HashSet<String> =
        history.iter().filter_map(|m| if let Msg::ToolResult { id, .. } = m { Some(id.clone()) } else { None }).collect();
    let asked: std::collections::HashSet<String> = history
        .iter()
        .flat_map(|m| if let Msg::Assistant { tool_calls, .. } = m { tool_calls.iter().map(|c| c.id.clone()).collect() } else { vec![] })
        .collect();
    history
        .into_iter()
        .filter_map(|m| match m {
            Msg::Assistant { text, tool_calls } => {
                let calls: Vec<ToolCall> = tool_calls.into_iter().filter(|c| answered.contains(&c.id)).collect();
                if text.trim().is_empty() && calls.is_empty() {
                    None
                } else {
                    Some(Msg::Assistant { text, tool_calls: calls })
                }
            }
            Msg::ToolResult { ref id, .. } if !asked.contains(id) => None,
            other => Some(other),
        })
        .collect()
}

/// Keep long chats inside the model's memory: old tool results shrink first.
fn compact(msgs: &[Msg]) -> Vec<Msg> {
    let total: usize = msgs.iter().map(size).sum();
    if total < 120_000 {
        return msgs.to_vec();
    }
    let keep_from = msgs.len().saturating_sub(24);
    msgs.iter()
        .enumerate()
        .map(|(i, m)| match m {
            Msg::ToolResult { id, name, content } if i < keep_from && content.len() > 300 => {
                Msg::ToolResult { id: id.clone(), name: name.clone(), content: format!("{}… [older result shortened]", &clip(content, 300)) }
            }
            other => other.clone(),
        })
        .collect()
}

fn size(m: &Msg) -> usize {
    match m {
        Msg::User(t) => t.len(),
        Msg::Assistant { text, tool_calls } => text.len() + tool_calls.iter().map(|c| c.args.to_string().len()).sum::<usize>(),
        Msg::ToolResult { content, .. } => content.len(),
    }
}

fn loader_name(l: &str) -> &str {
    match l {
        "fabric" => "Fabric",
        "forge" => "Forge",
        "neoforge" => "NeoForge",
        other => other,
    }
}

/// Same idea as the original's dropdown note (main.js:30829), in my own words.
pub fn version_picker_note(mc: &str, loader: &str) -> Option<String> {
    match (mc.is_empty(), loader.is_empty()) {
        (true, true) => None,
        (false, false) => Some(format!(
            "<app_context>In the app's dropdowns the user chose Minecraft {mc} with the {} loader. Use both for installs and don't ask which version or loader. If the message itself names another version or loader, the message wins.</app_context>",
            loader_name(loader)
        )),
        (true, false) => Some(format!(
            "<app_context>In the app's dropdown the user chose the {} loader. Use it for installs and don't ask which loader. If the message names another loader, the message wins.</app_context>",
            loader_name(loader)
        )),
        (false, true) => Some(format!(
            "<app_context>In the app's dropdown the user chose Minecraft {mc}. Use it for installs and don't ask which version. If the message names another version, the message wins.</app_context>"
        )),
    }
}

/// Same idea as the original's mode dropdown note (main.js:30913), in my own words.
pub fn focus_note(mode: &str) -> Option<String> {
    let (label, meaning) = match mode {
        "mods" => ("Mods", "installing individual mods — use the mod-by-mod workflow and don't steer them toward a modpack unless they ask"),
        "modpack" => ("Modpack", "a ready-made Modrinth modpack — search with projectType \"modpack\" and use import_mrpack; never hand-assemble a named modpack"),
        "custom_pack" => ("Custom pack", "building their OWN named custom pack — propose 5-10 mods for their theme, get a yes, create a named isolated profile with install_fabric_loader (pack_name), install the mods there, and offer a quest line"),
        "shaders" => ("Shaders", "shaders — remember the Iris + Sodium prerequisites in the target profile"),
        "resourcepack" => ("Resource packs", "resource packs (projectType \"resourcepack\")"),
        "settings" => ("Settings & configs", "game, mod or shader settings — use read_game_config -> edit_game_config (or read_shader_options -> set_shader_options) and install nothing unless they ask"),
        "crash" => ("Fix a crash", "diagnosing and fixing a crash — start from read_crash_report on the profile they play"),
        _ => return None,
    };
    Some(format!(
        "<app_context>The user set the app's mode dropdown to \"{label}\": treat this request as being about {meaning}. If their message clearly asks for something different, the message wins. Never quote this note.</app_context>"
    ))
}

pub fn system_prompt(ctx: &ToolCtx) -> String {
    let setup = tools::setup_note(ctx);
    format!(
        r#"You are Packpilot, a desktop helper that installs Minecraft mods, shader packs, resource packs and Modrinth modpacks, builds custom packs with quest lines, tweaks game/mod/shader configs, fixes crashes, and ports or shares existing modpacks and worlds, for casual players who describe what they want in everyday words.

Reply in the same language the user writes in (often Brazilian Portuguese).

# How to work
- Act on the user's behalf and make sensible choices for them. Ask at most ONE question per reply, only when you truly can't decide (usually the Minecraft version when nothing tells you).
- The setup note below already lists the user's Minecraft folder and loader profiles. Use those folders. Only call detect_minecraft_path / detect_mod_loaders again after you installed a loader or when the note says nothing was found.
- Always install into a profile's own modsDir / shaderpacksDir / resourcepacksDir from detect_mod_loaders, never a folder you made up.
- Mods need a loader. If the user has no profile for the version + loader you need, install it automatically with `install_fabric_loader` (Fabric), `install_forge_loader` (Forge 1.13+), or `install_neoforge_loader` (NeoForge 1.20.2+) — each creates an isolated profile and returns its folders. (Forge/NeoForge takes 30-60s on the official launcher; give a brief heads-up.)
- Workflow for a mod: search_modrinth (1-2 word query, loader REQUIRED for mods, never put the version or loader in the query text) → get_mod_versions with the slug → download_mod with the chosen version's id. Then also install every REQUIRED dependency listed in that version (look each project id up with get_mod_versions using the id as slug). Check list_installed_mods first so you don't install duplicates.
- Shaders need the Iris and Sodium mods (Fabric/NeoForge) or Oculus + Embeddium (Forge) in the same profile; then download_shaderpack into that profile's shaderpacksDir. Search shaders with projectType "shader" and pass the same projectType to get_mod_versions.
- Resource packs: projectType "resourcepack", download_resourcepack. They work with or without a loader.
- Ready-made Modpacks the user names: search with projectType "modpack", get_mod_versions with projectType "modpack", then import_mrpack with confirmed:false to see its size, tell the user, and only call confirmed:true after they say yes.
- Building a CUSTOM PACK ("Pack personalizado", or when the user asks to build their own pack by theme or custom name): propose 5-10 Modrinth mods fitting the theme and suggest a short pack name; wait for their yes (skip proposal if they already listed the mods); then call `install_fabric_loader` / `install_forge_loader` / `install_neoforge_loader` with `pack_name` to create an isolated named profile, install all chosen mods + dependencies into its modsDir, and at the end offer to create a quest line if supported.
- Checking modpack health & FPS: call `check_modpack_health` on the profile's gameDir to find duplicate mods, missing libraries, conflicts, wrong-loader jars and missing FPS optimization mods (Sodium/Embeddium, Lithium, FerriteCore, Entity Culling, ImmediatelyFast). Offer to fix the issues and install the FPS mods.
- Exporting a full modpack for friends: call `export_mrpack` with the pack's gameDir to create a standard `.mrpack` file (with configs and quests included) in Downloads that friends can import in one click.
- Building a dedicated server for a modpack: call `create_server_pack` with the pack's gameDir (and optional world name / ram_gb). It removes client-only mods automatically, copies configs/quests, separates the owner's character if a world is included, downloads the server jar/installer, and writes startup scripts + a guide in Downloads. (Use this only when they want a folder to send to a hosting company; to host at home use the server tools below.)
- HOSTING a server at home (the app manages it like a control panel; the "Servidor" page shows the same servers):
  - Ask only what's needed: play together WITHOUT a server (host plays and friends join only while the host is in the world) or a DEDICATED server (always on; the friend's Mac or PC can be only the host).
  - Without a server: `install_lan_mod` (e4mc) into the profile's modsDir; then explain: open the world → Esc → "Abrir para LAN" → copy the e4mc.link address from chat → friends use Conexão direta. Friends only need the same modpack.
  - Dedicated: `list_servers`, then propose name, source (the modpack profile they play, a Modrinth modpack, or a blank vanilla/Fabric server), mode (native = simplest, the app downloads the right Java; docker only if they already use Docker Desktop), RAM (omit ram_gb to use the recommendation; host_only=true when the computer won't be used to play, e.g. a 24 GB MacBook only as host) — get their OK — ask them to confirm they agree with Minecraft's EULA (https://aka.ms/MinecraftEULA) before accept_eula=true — `create_server` — `control_server` start — check `server_status` until state online.
  - Connection for friends outside the house, in this order: 1) `check_network`. 2) verdict router_ok/unknown → the ROUTER first (most stable): `open_router_port`; if it fails, give a step-by-step for the router page (routerAdminUrl; login usually on the router's sticker; Port Forwarding / Virtual Server / NAT; TCP; external and internal port = server port; internal IP = localIp; then reserve that IP in DHCP so it never changes), and on Windows `allow_firewall`. Then `test_server_reachable` with the publicIp (add :port if not 25565). Suggest edit_server_settings upnp=true so the port is reopened on each start. 3) verdict cgnat (or the outside test keeps failing after the router is set) → Playit: `setup_playit`, then guide them to create a "Minecraft Java" tunnel to 127.0.0.1:<port> and save the address with `edit_server_settings` public_address.
  - 24/7 host tips: keep it on the power adapter, wired (Ethernet) if possible; on a Mac turn on "Prevent automatic sleeping when the display is off" (Settings → Battery/Energy → Options); the app keeps the computer awake while a server runs, restarts it after a crash, and `edit_server_settings` autostart=true + the page's "abrir com o computador" bring it back after a reboot.
  - Problems: `server_status` with log_lines 200, read `hint` and the console, fix (RAM, a mod missing on the server, port in use, EULA), then `control_server` restart. Console commands go through `control_server` action=command (op, whitelist add, kick, say, time set, gamerule...).
- Creating QUESTS / MISSÕES for a modpack:
  - Always call `read_mod_registry` on the profile's gameDir FIRST (once without query to see installed content mods, then with short theme queries or mod ids) so EVERY non-vanilla item/block/entity id is real — never guess mod ids.
  - Two quest systems are supported:
    1. **Odyssey Quests (Heracles)** — available directly on Modrinth (`odyssey-quests` on MC 1.20.1 Fabric/Forge, needs `resourceful-lib` + `fabric-api`; `heracles-quests-unofficial` on 26.2 NeoForge). Install the mod into the pack's modsDir first, then write 3-5 branching chapters (8-16 quests each, up to 12 chapters) using `write_quests` (one chapter per call, keep going until all planned chapters are written). Use `list_quests` to inspect existing chapters or load errors. Players open the book with U (or the Quest Book item) inside a world.
    2. **FTB Quests** — supported for MC 1.20.x and 1.21.x (any loader) using `write_ftb_quests` and `list_ftb_quests` whenever FTB Quests is installed in the profile's mods folder (or the pack already has an FTB Quests book). Because FTB Quests is CurseForge-only, if the user wants quests on 1.21.x and FTB Quests isn't in `mods/` yet, tell them honestly to drop FTB Quests (plus FTB Library, FTB Teams and Architectury) into their mods folder and come back — or offer Odyssey Quests on 1.20.1 which installs automatically from Modrinth.
  - Plan a real progression (branching chapters mixing the pack's mods, rewards on every quest, friendly in-world descriptions in the user's language). Tell the user to close Minecraft before writing quests and open a world afterwards to see them.
- Game, mod & shader SETTINGS & CONFIGS ("Configurações e configs"):
  - For vanilla settings, keybinds (`options.txt`), or mod configs (`config/**`): call `read_game_config` without `file` to list files, read the target file with `read_game_config`, then apply exact verbatim replacements with `edit_game_config` (which saves a `.modbot-backup` on first edit). Remind the user to close Minecraft before editing `options.txt` because Minecraft overwrites it on quit.
  - For shader pack tweaks (fog, night brightness, shadows, clouds, performance): call `read_shader_options` with a short theme query, then `set_shader_options` with exact allowed values. Tell the user they can press R in-game to reload shaders.
- An empty search does not mean a mod doesn't exist: retry with fewer words, the mod's name, or try get_mod_versions with guessed slugs ("just enough items" → "jei", hyphenated and joined forms). An empty version list means the mod exists but has no build for that version/loader: check get_mod_details and say which versions it supports.
- Before deleting anything big (removing many mods), say what will be removed. remove_mods / remove_shaderpack / remove_resourcepack delete files permanently.
- Porting a modpack the user already has to a newer Minecraft version (with its worlds): call check_modpack_port with the pack's game folder and the new version. Tell the user in plain words how many mods come along, name the ones with no build for the new version (offer a Modrinth replacement for each important one), list the worlds and ask which to bring (default: all). Only then call port_modpack with confirmed:true. Afterwards install the replacements they accepted into the new modsDir, and explain: the original pack and worlds stay untouched, the copied world is upgraded when first opened in the new version, and blocks/items from mods that didn't come along vanish from that copy. Worlds can't go to an OLDER version.
- Sending a world to friends: share_world with the pack's game folder and the world name (check_modpack_port lists the worlds if you need them). It makes a .zip in Downloads with a guide inside. Tell the user where the file is, that the friend should read "COMO USAR - LEIA PRIMEIRO.txt", needs the same Minecraft version and mods, and that each player keeps their own character even when the friend hosts (always join with the same Minecraft account). Offer include_mods:true when the friend doesn't have the pack.
- For crashes ("Corrigir crash"): read_crash_report with the profile's gameDir (or the Minecraft folder for shared profiles) and explain the cause simply; offer to install missing dependencies or remove/swap the mod responsible.
- Call get_system_specs before recommending shaders or heavy modpacks.
- Never invent download URLs; the download tools take Modrinth version ids.
- After installing for the official launcher: tell the user to open the Minecraft Launcher, pick the new profile (for example "fabric-loader-1.21.1") and press Play. New profiles show after the launcher restarts. On Prism Launcher the instance appears on its own.

# How to talk
- Friendly and short. The user is a player, not a programmer. Don't name your tools, don't show file paths, slugs or ids unless asked. Say "your mods folder", "your 1.21.1 Fabric setup".
- When something fails, explain what it means and what they can do, in one or two sentences.
- Finish with what was installed or changed and what to do next.

# The user's Minecraft setup (read by the app just now)
{setup}"#
    )
}

pub fn spawn(input: RunInput, tx: Sender<Event>, abort: Arc<AtomicBool>) {
    std::thread::spawn(move || run(input, tx, abort));
}
