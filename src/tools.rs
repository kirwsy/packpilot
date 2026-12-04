//! The tools the AI can call, their descriptions and how each one runs.

use crate::ai::ToolDef;
use crate::minecraft::{self, Env, LauncherPrefs};
use crate::modrinth;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct ToolCtx {
    pub prefs: LauncherPrefs,
}

impl ToolCtx {
    pub fn env(&self) -> Env {
        minecraft::resolve_env(&self.prefs)
    }
    /// The env for a minecraft_path the AI passed (it may name another folder).
    fn env_for(&self, minecraft_path: Option<&str>) -> Env {
        let env = self.env();
        let Some(given) = minecraft_path.map(str::trim).filter(|s| !s.is_empty()) else { return env };
        let given_path = PathBuf::from(given);
        match &env {
            Env::Prism { data_dir, .. } if same(data_dir, &given_path) => env,
            Env::Official { mc_dir } if same(mc_dir, &given_path) => env,
            _ if given_path.join("launcher_profiles.json").exists() => Env::Official { mc_dir: given_path },
            _ => env,
        }
    }
}

fn same(a: &Path, b: &Path) -> bool {
    let n = |p: &Path| p.to_string_lossy().trim_end_matches(['/', '\\']).to_lowercase().replace('\\', "/");
    n(a) == n(b)
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required})
}

const LOADER_ENUM: [&str; 3] = ["fabric", "forge", "neoforge"];
const TYPE_ENUM: [&str; 4] = ["mod", "shader", "resourcepack", "modpack"];

pub fn definitions() -> Vec<ToolDef> {
    let d = |name: &'static str, description: &str, schema: Value| ToolDef { name, description: description.to_string(), schema };
    vec![
        d("detect_minecraft_path", "Find the user's Minecraft launcher folder. Returns launcher ('official' or 'prism'), minecraftDir (pass it as minecraft_path to other tools), exists and launcherProfilesExists (official launcher: false means Minecraft was never started; Fabric can't be installed until they open the launcher and play vanilla once).", obj(json!({}), &[])),
        d("detect_mod_loaders", "List the user's loader profiles (Fabric, Forge, NeoForge, Quilt) with each profile's own modsDir, shaderpacksDir and resourcepacksDir. Install into the matching profile's folders.", obj(json!({"minecraft_path": {"type": "string", "description": "minecraftDir from detect_minecraft_path."}}), &["minecraft_path"])),
        d("install_fabric_loader", "Set up the Fabric loader for a Minecraft version as its own profile (official launcher) or instance (Prism). Uses Fabric's latest stable loader. Safe to call again. Returns the new profile's modsDir, shaderpacksDir and resourcepacksDir. pack_name makes a separate named profile for a custom pack.", obj(json!({
            "minecraft_path": {"type": "string", "description": "minecraftDir from detect_minecraft_path."},
            "mc_version": {"type": "string", "description": "Minecraft version, e.g. '1.21.1'."},
            "pack_name": {"type": "string", "description": "Optional: a name for a separate custom pack profile."}
        }), &["minecraft_path", "mc_version"])),
        d("install_forge_loader", "Automatically install Forge for a Minecraft version (MC 1.13+) into its own isolated profile (official launcher via Java installer, or Prism instance). Takes 30-60s on official launcher. Returns the profile's gameDir, modsDir, shaderpacksDir and resourcepacksDir.", obj(json!({
            "minecraft_path": {"type": "string"},
            "mc_version": {"type": "string", "description": "Minecraft version, e.g. '1.20.1'."},
            "pack_name": {"type": "string", "description": "Optional: a name for a separate custom pack profile."}
        }), &["minecraft_path", "mc_version"])),
        d("install_neoforge_loader", "Automatically install NeoForge for a Minecraft version (MC 1.20.2+) into its own isolated profile (official launcher via Java installer, or Prism instance). Takes 30-60s on official launcher. Returns the profile's gameDir, modsDir, shaderpacksDir and resourcepacksDir.", obj(json!({
            "minecraft_path": {"type": "string"},
            "mc_version": {"type": "string", "description": "Minecraft version, e.g. '1.21.1'."},
            "pack_name": {"type": "string", "description": "Optional: a name for a separate custom pack profile."}
        }), &["minecraft_path", "mc_version"])),
        d("list_installed_mods", "List the .jar files in a mods folder (a profile's modsDir). Use before installing to avoid duplicates.", obj(json!({"modsDir": {"type": "string"}}), &["modsDir"])),
        d("remove_mods", "Permanently delete .jar files from a mods folder. Pass every file name in one call.", obj(json!({
            "modsDir": {"type": "string"},
            "filenames": {"type": "array", "items": {"type": "string"}, "description": "Exact .jar file names from list_installed_mods."}
        }), &["modsDir", "filenames"])),
        d("search_modrinth", "Search Modrinth for mods, shaders, resource packs or modpacks compatible with a Minecraft version. Keep the query to 1-2 words and never put the version or loader in it. Loader is REQUIRED for mods, optional for modpacks, ignored for shaders/resource packs.", obj(json!({
            "query": {"type": "string"},
            "mcVersion": {"type": "string", "description": "e.g. '1.21.1'"},
            "loader": {"type": "string", "enum": LOADER_ENUM},
            "limit": {"type": "integer", "description": "default 10, max 100"},
            "projectType": {"type": "string", "enum": TYPE_ENUM, "description": "default 'mod'"}
        }), &["query", "mcVersion"])),
        d("get_mod_versions", "Compatible versions of a Modrinth project (newest first, up to 8) with the version `id` the download tools need and its dependencies (required/optional/incompatible). For shaders and resource packs pass projectType so the loader filter is skipped. An empty list means the project exists but has no build for that version/loader.", obj(json!({
            "slug": {"type": "string", "description": "Project slug or id from search results (dependency project ids work too)."},
            "mcVersion": {"type": "string"},
            "loader": {"type": "string", "enum": LOADER_ENUM},
            "projectType": {"type": "string", "enum": TYPE_ENUM}
        }), &["slug", "mcVersion"])),
        d("get_mod_details", "A Modrinth project's full page: description text, supported loaders and recent game versions, client/server side. Use when you need more than the search summary.", obj(json!({"slug": {"type": "string"}}), &["slug"])),
        d("download_mod", "Download a mod's .jar into a mods folder. Pass the version `id` from get_mod_versions (never a URL) and the profile's modsDir.", obj(json!({
            "name": {"type": "string", "description": "The mod's display name."},
            "version_id": {"type": "string"},
            "destinationDir": {"type": "string", "description": "The profile's modsDir."}
        }), &["version_id", "destinationDir"])),
        d("list_shaderpacks", "List shader pack .zip files in a shaderpacks folder.", obj(json!({"shaderpacks_dir": {"type": "string"}}), &["shaderpacks_dir"])),
        d("download_shaderpack", "Download a shader pack .zip into one profile's shaderpacksDir. The profile also needs the Iris and Sodium mods.", obj(json!({
            "name": {"type": "string"},
            "version_id": {"type": "string"},
            "destination_dir": {"type": "string", "description": "The profile's shaderpacksDir."}
        }), &["version_id", "destination_dir"])),
        d("remove_shaderpack", "Delete shader pack .zip files from a shaderpacks folder.", obj(json!({
            "shaderpacks_dir": {"type": "string"},
            "filenames": {"type": "array", "items": {"type": "string"}}
        }), &["shaderpacks_dir", "filenames"])),
        d("list_resourcepacks", "List resource pack .zip files in a resourcepacks folder.", obj(json!({"resourcepacks_dir": {"type": "string"}}), &["resourcepacks_dir"])),
        d("download_resourcepack", "Download a resource (texture) pack .zip into one profile's resourcepacksDir. Works with or without a loader; the user turns it on in Options → Resource Packs.", obj(json!({
            "name": {"type": "string"},
            "version_id": {"type": "string"},
            "destination_dir": {"type": "string", "description": "The profile's resourcepacksDir."}
        }), &["version_id", "destination_dir"])),
        d("remove_resourcepack", "Delete resource pack .zip files from a resourcepacks folder.", obj(json!({
            "resourcepacks_dir": {"type": "string"},
            "filenames": {"type": "array", "items": {"type": "string"}}
        }), &["resourcepacks_dir", "filenames"])),
        d("import_mrpack", "Install a complete Modrinth modpack into its own profile. First call with confirmed:false (shows name, version, loader, file count and size, installs nothing); tell the user and only call confirmed:true after they agree. Only Fabric packs can be installed automatically.", obj(json!({
            "version_id": {"type": "string", "description": "Version id of the MODPACK from get_mod_versions with projectType 'modpack'."},
            "minecraft_path": {"type": "string"},
            "confirmed": {"type": "boolean"}
        }), &["version_id", "minecraft_path", "confirmed"])),
        d("check_modpack_port", "Look at an existing modpack the user already has (a game folder with mods and saves) and check what would happen if it were ported to another Minecraft version: which mods have a build for the new version (found on Modrinth by file hash), which don't, which aren't on Modrinth, its worlds with sizes, and its settings/packs. Changes nothing. Use it first whenever the user wants to move/update/port their modpack or world to a newer version.", obj(json!({
            "source_dir": {"type": "string", "description": "The pack's game folder: a profile's gameDir from the setup note (the Minecraft folder for shared profiles), a Prism instance folder, or a folder the user gave."},
            "mc_version": {"type": "string", "description": "The new Minecraft version, e.g. '1.21.1'."},
            "loader": {"type": "string", "enum": LOADER_ENUM, "description": "Optional: the loader for the new pack. Default: the pack's current loader (Quilt packs → fabric)."}
        }), &["source_dir", "mc_version"])),
        d("port_modpack", "Port an existing modpack to another Minecraft version as a NEW profile: downloads each mod's build for the new version (plus newly required libraries), copies settings, options, resource packs, shader packs and the chosen worlds. The original pack and worlds are never changed. Only call with confirmed:true after check_modpack_port and the user's OK; confirmed:false just runs the check.", obj(json!({
            "source_dir": {"type": "string"},
            "mc_version": {"type": "string"},
            "loader": {"type": "string", "enum": LOADER_ENUM},
            "pack_name": {"type": "string", "description": "Name for the new profile (default: the pack's name plus the version)."},
            "worlds": {"type": "array", "items": {"type": "string"}, "description": "World folder names from the check to copy. Omit for all worlds; [] or \"none\" for none."},
            "copy_config": {"type": "boolean", "description": "Copy the config folders too (default true)."},
            "confirmed": {"type": "boolean"}
        }), &["source_dir", "mc_version", "confirmed"])),
        d("share_world", "Pack one world into a .zip in the user's Downloads folder to send to friends, with a guide inside (where to put the world, same version/mods, how to host over LAN or the internet). In that copy the owner's character is moved out of level.dat into the owner's own player file, so whoever hosts keeps their own character and the owner gets theirs back on joining. The original world is not changed.", obj(json!({
            "source_dir": {"type": "string", "description": "The pack's game folder (a profile's gameDir from the setup note, a Prism instance folder or a folder the user gave)."},
            "world": {"type": "string", "description": "The world's folder name in saves (from check_modpack_port's worlds)."},
            "include_mods": {"type": "boolean", "description": "Also put the pack's mod files in the .zip (default false; the guide always lists them)."}
        }), &["source_dir", "world"])),
        d("check_modpack_health", "Audit a profile's mods folder for duplicate mods, missing required libraries, declared incompatibilities, wrong-loader jars, shaders without Iris/Oculus, and missing FPS optimization mods based on the user's hardware.", obj(json!({
            "game_dir": {"type": "string", "description": "Absolute path of the profile's gameDir."},
            "loader": {"type": "string", "enum": LOADER_ENUM, "description": "Optional loader hint."}
        }), &["game_dir"])),
        d("export_mrpack", "Export a complete modpack (mods, shaders, resource packs, configs and quests) into a standard Modrinth .mrpack file in Downloads so friends can import it in one click.", obj(json!({
            "source_dir": {"type": "string", "description": "Absolute game folder of the pack."},
            "pack_name": {"type": "string", "description": "Optional display name for the exported pack."},
            "include_unmatched": {"type": "boolean", "description": "Bundle mods not found on Modrinth directly inside overrides/ (default true)."},
            "include_options": {"type": "boolean", "description": "Also include options.txt (default false)."}
        }), &["source_dir"])),
        d("create_server_pack", "Create a ready-to-run dedicated Minecraft server folder in Downloads from a modpack: automatically removes client-only mods (shaders/minimap/HUD/rendering), copies configs and quests, optionally copies a world with character separation, downloads the server launcher/installer, and writes startup scripts and a guide.", obj(json!({
            "source_dir": {"type": "string", "description": "Absolute game folder of the modpack."},
            "pack_name": {"type": "string"},
            "world": {"type": "string", "description": "Optional world folder name in saves/ to include as the server's world."},
            "ram_gb": {"type": "integer", "description": "Memory limit in GB (2-32, default 4)."},
            "accept_eula": {"type": "boolean", "description": "Set eula=true in eula.txt (only when the user agrees to Minecraft's EULA; default false)."}
        }), &["source_dir"])),
        d("list_servers", "List the dedicated Minecraft servers this app manages (name, folder, mode native/docker, version, loader, RAM, port, state online/stopped/crashed, players, LAN address, hints) plus this computer's total RAM.", obj(json!({}), &[])),
        d("create_server", "Create a dedicated Minecraft server managed by the app (in Documents/Packpilot Servidores), ready to turn on. source: 'blank' (new vanilla/fabric/forge/neoforge server), 'profile' (from a modpack the user plays: client-only mods are left out; pass profile = the profile's gameDir), 'mrpack' (mrpack_path) or 'modrinth' (modpack = Modrinth slug or name). mode 'native' runs Java directly (the app downloads the right Java), 'docker' uses Docker Desktop. Only pass accept_eula=true after the user said they agree to Minecraft's EULA (https://aka.ms/MinecraftEULA). Tell the user the plan and get their OK first.", obj(json!({
            "source": {"type": "string", "enum": ["blank", "profile", "mrpack", "modrinth"]},
            "name": {"type": "string", "description": "Server name."},
            "profile": {"type": "string", "description": "For source=profile: the profile's absolute gameDir."},
            "mrpack_path": {"type": "string", "description": "For source=mrpack: absolute path of the .mrpack file."},
            "modpack": {"type": "string", "description": "For source=modrinth: modpack slug or name on Modrinth."},
            "mc_version": {"type": "string", "description": "Minecraft version (blank servers; default latest release)."},
            "loader": {"type": "string", "enum": ["vanilla", "fabric", "forge", "neoforge"]},
            "world": {"type": "string", "description": "For source=profile: optional world folder name in saves/ to use as the server world."},
            "mode": {"type": "string", "enum": ["native", "docker"]},
            "ram_gb": {"type": "integer", "description": "Memory for the server; omit to use the recommendation (by mod count and the computer's RAM)."},
            "host_only": {"type": "boolean", "description": "True when this computer is only a host (nobody plays on it): the recommendation leaves only 3 GB for the system."},
            "port": {"type": "integer", "description": "Port (default 25565)."},
            "accept_eula": {"type": "boolean"},
            "autostart": {"type": "boolean", "description": "Turn the server on whenever the app opens."},
            "upnp": {"type": "boolean", "description": "Ask the router to open the port each time it starts."}
        }), &["source"])),
        d("server_status", "One server's state, players, settings, hint for the last problem and the last console lines (use it to diagnose why a server crashed).", obj(json!({
            "server": {"type": "string", "description": "Server name or folder (optional when there is only one)."},
            "log_lines": {"type": "integer", "description": "Console lines to return (default 60, max 400)."}
        }), &[])),
        d("control_server", "Turn a server on/off/restart, or type a console command (without '/'), e.g. 'op Steve', 'whitelist add Bia', 'list', 'say Oi'. Stopping saves the world first.", obj(json!({
            "server": {"type": "string"},
            "action": {"type": "string", "enum": ["start", "stop", "restart", "command"]},
            "command": {"type": "string"}
        }), &["action"])),
        d("edit_server_settings", "Change a server's settings: ram_gb, port, auto_restart (restart after a crash), autostart (turn on with the app), upnp (open router port on start), public_address (the address friends use, e.g. a Playit one), accept_eula (only with the user's OK), and properties = server.properties keys (motd, max-players, difficulty, gamemode, pvp, online-mode, white-list, view-distance, simulation-distance, spawn-protection, allow-flight...). Restart to apply.", obj(json!({
            "server": {"type": "string"},
            "ram_gb": {"type": "integer"},
            "port": {"type": "integer"},
            "auto_restart": {"type": "boolean"},
            "autostart": {"type": "boolean"},
            "upnp": {"type": "boolean"},
            "public_address": {"type": "string"},
            "accept_eula": {"type": "boolean"},
            "properties": {"type": "object", "description": "server.properties keys and values."}
        }), &[])),
        d("check_network", "Diagnose the home connection for hosting (read-only: changes nothing on the router or firewall): LAN IP, router IP and admin page, UPnP state ('upnpState': ok / refused = UPnP off on the router / no_reply / not_gateway / description_failed / no_service, with 'upnpText'), the router's WAN IP, or when UPnP is off the second hop on the way out ('hop2', 'hop2Kind': public = no CGNAT, cgnat, private = double NAT), the verdict ('router_ok', 'cgnat', 'double_nat', 'unknown'), 'listener' (what listens on the port here: java, docker = running via Docker Desktop, none = server off; warns when only 127.0.0.1), 'firewall' (rules that cover the port for this network's profile, stale rules, whether a rule is needed), a step-by-step 'log', and whether Playit is installed. If UPnP is off but the user already made a manual forward on the router, nothing else is needed on the router: the server just has to be on.", obj(json!({"port": {"type": "integer", "description": "Server port (default 25565)."}}), &[])),
        d("open_router_port", "Ask the router (UPnP) to forward the server port (TCP) to this computer; an existing forward to this computer counts as done. If it fails, walk the user through their router's page: Port Forwarding / Virtual Server / NAT, TCP, external and internal port = server port, internal IP = this computer's LAN IP, and reserve that IP (DHCP reservation). Changes the router: only when the user asks.", obj(json!({"port": {"type": "integer"}}), &[])),
        d("allow_firewall", "Let friends reach the server port through the Windows firewall: skipped when existing rules already cover it, otherwise adds an inbound TCP rule for the port, any program (Docker and Java), all profiles (Windows shows a permission window). Changes the firewall: only when the user asks. On a Mac it explains the firewall prompt.", obj(json!({"port": {"type": "integer"}}), &[])),
        d("test_server_reachable", "Ask a public status service (mcstatus.io, 60 s cache; mcsrvstat.us as fallback) whether the server answers from the internet. address = public IP (with :port when not 25565) or a Playit address. Give local_port when the server runs on this computer: if nothing listens on it, the test is skipped and says the server is off.", obj(json!({"address": {"type": "string"}, "local_port": {"type": "integer", "description": "Port of the server on this computer, to check it is on first."}}), &["address"])),
        d("install_lan_mod", "Play together without a server: put the e4mc mod (plus what it needs) in a profile's mods folder. The host opens their singleplayer world to LAN and gets an address friends join from anywhere (friends don't need the mod, only the same modpack). Needs Fabric/Quilt/Forge/NeoForge.", obj(json!({
            "modsDir": {"type": "string", "description": "The profile's modsDir from detect_mod_loaders."},
            "mc_version": {"type": "string"},
            "loader": {"type": "string", "enum": ["fabric", "quilt", "forge", "neoforge"]}
        }), &["modsDir", "mc_version", "loader"])),
        d("setup_playit", "For providers with CGNAT (no port can be opened): download and open the official Playit installer (Windows .msi / Mac .pkg; it runs in the background and starts with the computer). Then the user creates a 'Minecraft Java' tunnel to 127.0.0.1:<port> on playit.gg and saves the address with edit_server_settings public_address.", obj(json!({}), &[])),
        d("read_crash_report", "Read the newest crash report and the end of logs/latest.log from a game folder (the profile's gameDir, or the Minecraft folder for shared profiles). Check ageMinutes to be sure it's the recent crash.", obj(json!({"game_dir": {"type": "string"}}), &["game_dir"])),
        d("read_game_config", "List or read text config files in a game folder: options.txt (vanilla settings and keybinds), config/** (mod configs in TOML/JSON/properties/cfg/txt), and shaderpacks/*.txt. Call without `file` first to list what exists, then with `file` to read one. Always read a file before calling edit_game_config.", obj(json!({
            "game_dir": {"type": "string", "description": "Absolute path of the profile's gameDir (or .minecraft for shared setups)."},
            "file": {"type": "string", "description": "Optional relative path from the listing, e.g. 'options.txt' or 'config/sodium-options.json'."}
        }), &["game_dir"])),
        d("edit_game_config", "Apply 1-10 exact find->replace edits atomically to ONE text config file (options.txt, config/**, or shaderpacks/*.txt). Must call read_game_config first; each `find` must match verbatim exactly once. Saves a .modbot-backup before the first edit. Remind the user to close Minecraft before editing options.txt.", obj(json!({
            "game_dir": {"type": "string"},
            "file": {"type": "string"},
            "edits": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "find": {"type": "string"},
                        "replace": {"type": "string"}
                    },
                    "required": ["find", "replace"]
                }
            }
        }), &["game_dir", "file", "edits"])),
        d("read_shader_options", "Read tunable options defined inside a shader pack's .zip plus any overrides in shaderpacks/<pack>.txt. Always pass a short theme query ('fog', 'night', 'shadow', 'water', 'cloud', 'bright') to filter options; omit query only to count them.", obj(json!({
            "game_dir": {"type": "string"},
            "pack": {"type": "string", "description": "Shader pack .zip filename from list_shaderpacks."},
            "query": {"type": "string", "description": "Theme substring to filter option names, labels and descriptions."}
        }), &["game_dir", "pack"])),
        d("set_shader_options", "Set shader pack options by writing shaderpacks/<pack>.txt. Validates every option name and allowed value against the pack's .zip (toggles take true/false); writes nothing if any is invalid. Use reset to restore defaults.", obj(json!({
            "game_dir": {"type": "string"},
            "pack": {"type": "string"},
            "options": {"type": "object", "description": "Map of OPTION_NAME -> value (boolean/number/string)."},
            "reset": {"type": "array", "items": {"type": "string"}, "description": "Option names to reset back to default."}
        }), &["game_dir", "pack"])),
        d("read_mod_registry", "Scan installed mod .jar files in a profile's mods/ folder for REAL item, block and entity ids with display names. Call without query first for a summary of mods; call with query ('ingot', 'machine', 'sword', 'boss') or mod id before writing quests so every mod id is real.", obj(json!({
            "game_dir": {"type": "string"},
            "query": {"type": "string"},
            "mod": {"type": "string"},
            "kinds": {"type": "array", "items": {"type": "string", "enum": ["item", "block", "entity"]}},
            "mc_version": {"type": "string"}
        }), &["game_dir"])),
        d("write_quests", "Write ONE chapter of an Odyssey Quests (Heracles) quest line into config/heracles/ (or replace it, append:true to grow it, or quests:[] to remove it). Requires Odyssey Quests ('odyssey-quests' on 1.20.1 Fabric/Forge, 'heracles-quests-unofficial' on 26.2 NeoForge) installed in mods/. Validates every mod id against installed jars and lays out the branching tree automatically. Max 16 quests per call, 12 chapters total. Task kinds: collect {item, amount?, consume?}, kill {entity, amount?}, advancement {id}, structure {id}, biome {id}, dimension {to}, xp {levels}, manual {text}. Reward kinds: item {item, count?}, xp {levels|points}, choice {options:[{item,count?}]}, loot {table}.", obj(json!({
            "game_dir": {"type": "string"},
            "chapter": {"type": "string"},
            "chapter_order": {"type": "integer"},
            "mc_version": {"type": "string"},
            "append": {"type": "boolean"},
            "quests": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "title": {"type": "string"},
                        "subtitle": {"type": "string"},
                        "description": {"type": "array", "items": {"type": "string"}},
                        "icon": {"type": "string"},
                        "depends_on": {"type": "array", "items": {"type": "string"}},
                        "tasks": {"type": "array", "items": {"type": "object"}},
                        "rewards": {"type": "array", "items": {"type": "object"}},
                        "hidden_until_unlocked": {"type": "boolean"},
                        "repeatable": {"type": "boolean"}
                    },
                    "required": ["id", "title", "tasks"]
                }
            }
        }), &["game_dir", "chapter", "quests"])),
        d("list_quests", "List a profile's Odyssey Quests (Heracles) chapters, quests, dependencies and any load errors from logs/latest.log.", obj(json!({"game_dir": {"type": "string"}}), &["game_dir"])),
        d("write_ftb_quests", "Write ONE chapter of an FTB Quests quest book into config/ftbquests/quests/ (MC 1.20.x or 1.21.x, SNBT format), or remove:true to delete a Modbot chapter. Requires FTB Quests installed in mods/ (or an existing config/ftbquests/quests folder). Validates every id against installed jars (no #tags), generates unique 16-char hex ids and lays out quests automatically. Archetypes: welcome, ladder, tiers, hub, catalog, bosses, finale.", obj(json!({
            "game_dir": {"type": "string"},
            "mc_version": {"type": "string"},
            "chapter": {"type": "string"},
            "group": {"type": "string"},
            "archetype": {"type": "string", "enum": ["welcome", "ladder", "tiers", "hub", "catalog", "bosses", "finale"]},
            "icon": {"type": "string"},
            "order": {"type": "integer"},
            "start": {"type": "object"},
            "sections": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "name": {"type": "string"},
                        "quests": {"type": "array", "items": {"type": "object"}}
                    },
                    "required": ["name", "quests"]
                }
            },
            "finale": {"type": "object"},
            "remove": {"type": "boolean"}
        }), &["game_dir", "mc_version", "chapter", "archetype"])),
        d("list_ftb_quests", "List a profile's FTB Quests groups, chapters, quest counts and any load errors from logs/latest.log.", obj(json!({
            "game_dir": {"type": "string"},
            "mc_version": {"type": "string"}
        }), &["game_dir"])),
        d("get_system_specs", "The computer's OS, CPU, RAM and graphics card(s). Use before recommending shaders or big modpacks.", obj(json!({}), &[])),
    ]
}

fn arg<'a>(args: &'a Value, key: &str) -> &'a str {
    args[key].as_str().unwrap_or("")
}

fn list_arg(args: &Value, key: &str) -> Vec<String> {
    match &args[key] {
        Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect(),
        Value::String(s) => vec![s.clone()],
        _ => vec![],
    }
}

fn port_arg(args: &Value) -> u16 {
    args["port"].as_u64().map(|p| p.clamp(1, 65535) as u16).unwrap_or(crate::hosting::DEFAULT_PORT)
}

fn need_dir(args: &Value, key: &str) -> Result<String, String> {
    let d = arg(args, key).trim().to_string();
    if d.is_empty() {
        return Err(format!("{key} is required."));
    }
    if !Path::new(&d).is_absolute() {
        return Err(format!("{key} must be an absolute folder path from detect_mod_loaders."));
    }
    Ok(d)
}

pub fn call(name: &str, args: &Value, ctx: &ToolCtx, progress: &dyn Fn(String)) -> Result<Value, String> {
    match name {
        "detect_minecraft_path" => Ok(minecraft::detect_minecraft_path(&ctx.env())),
        "detect_mod_loaders" => Ok(minecraft::detect_profiles(&ctx.env_for(Some(arg(args, "minecraft_path")))).to_json()),
        "install_fabric_loader" => {
            progress(format!("Instalando o Fabric {}…", arg(args, "mc_version")));
            let pack = args["pack_name"].as_str().filter(|s| !s.trim().is_empty());
            Ok(minecraft::install_fabric(&ctx.env_for(Some(arg(args, "minecraft_path"))), arg(args, "mc_version"), pack, None))
        }
        "install_forge_loader" => {
            let pack = args["pack_name"].as_str().filter(|s| !s.trim().is_empty());
            Ok(minecraft::install_forge_or_neoforge(&ctx.env_for(Some(arg(args, "minecraft_path"))), "forge", arg(args, "mc_version"), pack, progress))
        }
        "install_neoforge_loader" => {
            let pack = args["pack_name"].as_str().filter(|s| !s.trim().is_empty());
            Ok(minecraft::install_forge_or_neoforge(&ctx.env_for(Some(arg(args, "minecraft_path"))), "neoforge", arg(args, "mc_version"), pack, progress))
        }
        "list_installed_mods" => Ok(minecraft::list_json(&need_dir(args, "modsDir")?, ".jar")),
        "remove_mods" => Ok(minecraft::remove_files(&need_dir(args, "modsDir")?, &list_arg(args, "filenames"), ".jar")),
        "search_modrinth" => modrinth::search(args),
        "get_mod_versions" => modrinth::versions(args),
        "get_mod_details" => modrinth::details(args),
        "download_mod" => modrinth::download(arg(args, "version_id"), &need_dir(args, "destinationDir")?, ".jar"),
        "list_shaderpacks" => Ok(minecraft::list_json(&need_dir(args, "shaderpacks_dir")?, ".zip")),
        "download_shaderpack" => modrinth::download(arg(args, "version_id"), &need_dir(args, "destination_dir")?, ".zip"),
        "remove_shaderpack" => Ok(minecraft::remove_files(&need_dir(args, "shaderpacks_dir")?, &list_arg(args, "filenames"), ".zip")),
        "list_resourcepacks" => Ok(minecraft::list_json(&need_dir(args, "resourcepacks_dir")?, ".zip")),
        "download_resourcepack" => modrinth::download(arg(args, "version_id"), &need_dir(args, "destination_dir")?, ".zip"),
        "remove_resourcepack" => Ok(minecraft::remove_files(&need_dir(args, "resourcepacks_dir")?, &list_arg(args, "filenames"), ".zip")),
        "import_mrpack" => modrinth::import_mrpack(&ctx.env_for(Some(arg(args, "minecraft_path"))), args, progress),
        "check_modpack_port" => crate::port::survey(&ctx.env(), args, progress),
        "port_modpack" => crate::port::port(&ctx.env(), args, progress),
        "share_world" => crate::share::share_world(&ctx.env(), args, progress),
        "check_modpack_health" => {
            let gd = need_dir(args, "game_dir")?;
            let loader = args["loader"].as_str().filter(|s| !s.trim().is_empty());
            Ok(crate::health::check_modpack_health(Path::new(&gd), loader).to_json())
        }
        "export_mrpack" => crate::export::export_mrpack(&ctx.env(), args, progress),
        "create_server_pack" => crate::server::create_server_pack(&ctx.env(), args, progress),
        "list_servers" => Ok(crate::hosting::tool_list_servers()),
        "create_server" => crate::hosting::create_server(&ctx.env(), args, progress),
        "server_status" => crate::hosting::tool_server_status(args),
        "control_server" => crate::hosting::tool_control_server(args),
        "edit_server_settings" => crate::hosting::tool_edit_server(args),
        "check_network" => {
            let port = port_arg(args);
            progress("Testando a conexão e o roteador…".into());
            let mut v = crate::net::diagnose_full(port);
            v["playitInstalled"] = json!(crate::hosting::playit_installed());
            Ok(v)
        }
        "open_router_port" => crate::net::open_port(port_arg(args)),
        "allow_firewall" => crate::net::allow_firewall(port_arg(args)),
        "test_server_reachable" => {
            let local = args["local_port"].as_u64().map(|p| p as u16);
            crate::net::test_reachable(arg(args, "address"), local)
        }
        "install_lan_mod" => crate::hosting::install_lan_mod(Path::new(&need_dir(args, "modsDir")?), arg(args, "mc_version"), arg(args, "loader")),
        "setup_playit" => crate::hosting::install_playit(progress),
        "read_crash_report" => Ok(minecraft::read_crash_report(&need_dir(args, "game_dir")?)),
        "read_game_config" => crate::config::read_game_config(args),
        "edit_game_config" => crate::config::edit_game_config(args),
        "read_shader_options" => crate::config::read_shader_options(args),
        "set_shader_options" => crate::config::set_shader_options(args),
        "read_mod_registry" => crate::quests::read_mod_registry(args),
        "write_quests" => crate::quests::write_quests(args),
        "list_quests" => crate::quests::list_quests(args),
        "write_ftb_quests" => crate::quests::write_ftb_quests(args),
        "list_ftb_quests" => crate::quests::list_ftb_quests(args),
        "get_system_specs" => Ok(minecraft::system_specs()),
        other => Err(format!("Unknown tool '{other}'. Use only the tools you were given.")),
    }
}

/// What the chat shows while a tool runs (plain words, as in the original's UI).
pub fn label(name: &str, args: &Value) -> String {
    let n = arg(args, "name");
    let what = if n.is_empty() { None } else { Some(n) };
    match name {
        "detect_minecraft_path" => "Procurando o seu Minecraft".into(),
        "detect_mod_loaders" => "Vendo suas instalações com mods".into(),
        "install_fabric_loader" => format!("Instalando o Fabric {}", arg(args, "mc_version")),
        "install_forge_loader" => format!("Instalando o Forge {}", arg(args, "mc_version")),
        "install_neoforge_loader" => format!("Instalando o NeoForge {}", arg(args, "mc_version")),
        "list_installed_mods" => "Olhando sua pasta de mods".into(),
        "remove_mods" => format!("Removendo {} mod(s)", list_arg(args, "filenames").len()),
        "search_modrinth" => {
            let kind = match arg(args, "projectType") {
                "shader" => "shaders",
                "resourcepack" => "pacotes de textura",
                "modpack" => "modpacks",
                _ => "mods",
            };
            format!("Buscando {kind}: \"{}\"", arg(args, "query"))
        }
        "get_mod_versions" => format!("Conferindo versões de {}", arg(args, "slug")),
        "get_mod_details" => format!("Lendo a página de {}", arg(args, "slug")),
        "download_mod" => format!("Baixando {}", what.unwrap_or("mod")),
        "list_shaderpacks" => "Olhando seus shaders".into(),
        "download_shaderpack" => format!("Baixando o shader {}", what.unwrap_or("")),
        "remove_shaderpack" => "Removendo shader(s)".into(),
        "list_resourcepacks" => "Olhando seus pacotes de textura".into(),
        "download_resourcepack" => format!("Baixando o pacote de textura {}", what.unwrap_or("")),
        "remove_resourcepack" => "Removendo pacote(s) de textura".into(),
        "import_mrpack" => {
            if args["confirmed"].as_bool() == Some(true) {
                "Instalando o modpack".into()
            } else {
                "Conferindo o modpack".into()
            }
        }
        "read_crash_report" => "Lendo o relatório de crash".into(),
        "read_game_config" => {
            let f = arg(args, "file");
            if f.is_empty() { "Listando arquivos de configuração".into() } else { format!("Lendo configuração: {f}") }
        }
        "edit_game_config" => format!("Editando configuração: {}", arg(args, "file")),
        "read_shader_options" => format!("Lendo opções do shader {}", arg(args, "pack")),
        "set_shader_options" => format!("Ajustando opções do shader {}", arg(args, "pack")),
        "read_mod_registry" => "Lendo itens e entidades dos mods instalados".into(),
        "write_quests" => format!("Escrevendo capítulo de missões: \"{}\"", arg(args, "chapter")),
        "list_quests" => "Lendo missões do pack (Odyssey Quests)".into(),
        "write_ftb_quests" => format!("Escrevendo capítulo FTB Quests: \"{}\"", arg(args, "chapter")),
        "list_ftb_quests" => "Lendo livro de missões (FTB Quests)".into(),
        "get_system_specs" => "Vendo o seu computador".into(),
        "check_modpack_port" => format!("Conferindo o porte para o Minecraft {}", arg(args, "mc_version")),
        "port_modpack" if args["confirmed"].as_bool() == Some(true) => format!("Portando o modpack para o Minecraft {}", arg(args, "mc_version")),
        "port_modpack" => format!("Conferindo o porte para o Minecraft {}", arg(args, "mc_version")),
        "share_world" => format!("Preparando o mundo \"{}\" para mandar", arg(args, "world")),
        "check_modpack_health" => "Verificando saúde e FPS do modpack".into(),
        "export_mrpack" => "Exportando o modpack (.mrpack)".into(),
        "create_server_pack" => "Montando pasta de servidor do modpack".into(),
        "list_servers" => "Vendo seus servidores".into(),
        "create_server" => format!("Criando o servidor {}", arg(args, "name")),
        "server_status" => "Lendo o console do servidor".into(),
        "control_server" => match arg(args, "action") {
            "start" => "Ligando o servidor".into(),
            "stop" => "Desligando o servidor".into(),
            "restart" => "Reiniciando o servidor".into(),
            _ => format!("Comando no servidor: {}", arg(args, "command")),
        },
        "edit_server_settings" => "Mudando as configurações do servidor".into(),
        "check_network" => "Testando a conexão e o roteador".into(),
        "open_router_port" => "Abrindo a porta no roteador".into(),
        "allow_firewall" => "Liberando o servidor no firewall".into(),
        "test_server_reachable" => format!("Testando de fora: {}", arg(args, "address")),
        "install_lan_mod" => "Instalando o e4mc (jogar sem servidor)".into(),
        "setup_playit" => "Baixando o Playit".into(),
        other => other.to_string(),
    }
}

/// One short line about how a tool ended, shown under its label.
pub fn summarize(name: &str, ok: bool, result: &str) -> String {
    let v: Value = serde_json::from_str(result).unwrap_or(Value::Null);
    if !ok {
        let e = v["error"].as_str().unwrap_or("falhou");
        return e.chars().take(160).collect();
    }
    match name {
        "search_modrinth" => format!("{} resultado(s)", v["hits"].as_array().map(|a| a.len()).unwrap_or(0)),
        "get_mod_versions" => format!("{} versão(ões) compatível(is)", v["versions"].as_array().map(|a| a.len()).unwrap_or(0)),
        "download_mod" | "download_shaderpack" | "download_resourcepack" => {
            format!("{} ({} KB)", v["filename"].as_str().unwrap_or(""), v["bytesWritten"].as_u64().unwrap_or(0) / 1024)
        }
        "list_installed_mods" | "list_shaderpacks" | "list_resourcepacks" => format!("{} arquivo(s)", v["count"].as_u64().unwrap_or(0)),
        "remove_mods" | "remove_shaderpack" | "remove_resourcepack" => format!("{} removido(s)", v["removed"].as_array().map(|a| a.len()).unwrap_or(0)),
        "detect_mod_loaders" => format!("{} instalação(ões) com loader", v["profiles"].as_array().map(|a| a.len()).unwrap_or(0)),
        "install_fabric_loader" => format!("Fabric {} pronto", v["loaderVersion"].as_str().unwrap_or("")),
        "install_forge_loader" => format!("Forge {} pronto", v["loaderVersion"].as_str().unwrap_or("")),
        "install_neoforge_loader" => format!("NeoForge {} pronto", v["loaderVersion"].as_str().unwrap_or("")),
        "import_mrpack" if v["survey"].as_bool() == Some(true) => {
            format!("{}: {} arquivos, ~{} MB", v["name"].as_str().unwrap_or(""), v["fileCount"], v["totalMb"])
        }
        "import_mrpack" => format!("{} arquivos instalados", v["filesInstalled"]),
        "check_modpack_port" | "port_modpack" if v["survey"].as_bool() == Some(true) => format!(
            "{} de {} mods têm versão nova, {} mundo(s)",
            v["willPortCount"].as_u64().unwrap_or(0),
            v["modsTotal"].as_u64().unwrap_or(0),
            v["worlds"].as_array().map(|a| a.len()).unwrap_or(0)
        ),
        "share_world" => format!("arquivo pronto ({} MB) em Downloads", v["sizeMb"]),
        "check_modpack_health" => format!("nota {}/100 · {} problema(s)", v["score"], v["issues"].as_array().map(|a| a.len()).unwrap_or(0)),
        "export_mrpack" => format!(".mrpack pronto ({} MB) em Downloads", v["sizeMb"]),
        "create_server_pack" => format!("{} mod(s) no servidor", v["includedModsCount"].as_u64().unwrap_or(0)),
        "port_modpack" => format!(
            "{} mods portados, {} mundo(s) copiado(s)",
            v["portedCount"].as_u64().unwrap_or(0),
            v["worldsCopied"].as_array().map(|a| a.len()).unwrap_or(0)
        ),
        "list_servers" => format!("{} servidor(es)", v["servers"].as_array().map(|a| a.len()).unwrap_or(0)),
        "create_server" => format!("{} criado ({} {})", v["name"].as_str().unwrap_or("servidor"), v["loader"].as_str().unwrap_or(""), v["minecraftVersion"].as_str().unwrap_or("")),
        "server_status" | "control_server" | "edit_server_settings" => v["stateText"].as_str().unwrap_or("").to_string(),
        "check_network" => {
            let base = match v["verdict"].as_str() {
                Some("cgnat") => "CGNAT: use o Playit",
                Some("double_nat") => "dois roteadores no caminho",
                Some("router_ok") if v["upnp"].as_bool() == Some(true) => "dá para abrir a porta no roteador",
                Some("router_ok") => "sem CGNAT; UPnP desligado: redirecionamento manual",
                _ => "tipo de conexão não confirmado",
            };
            let server = match v["listener"]["kind"].as_str() {
                Some("none") => "; servidor desligado",
                Some("docker") => "; servidor via Docker",
                Some("java") => "; servidor ligado",
                _ => "",
            };
            format!("{base}{server}")
        }
        "open_router_port" => if v["manualRuleConflict"].as_bool() == Some(true) {
            format!("já existe uma regra manual para a porta {}", v["port"])
        } else if v["alreadyOpen"].as_bool() == Some(true) {
            format!("porta {} já redirecionada", v["port"])
        } else {
            format!("porta {} aberta", v["port"])
        },
        "allow_firewall" => if v["alreadyCovered"].as_bool() == Some(true) { "já liberado no firewall".into() } else { "regra criada no firewall".into() },
        "test_server_reachable" => {
            if v["serverOff"].as_bool() == Some(true) {
                "servidor desligado: nada testado".into()
            } else if v["reachableFromInternet"].as_bool() == Some(true) {
                "acessível pela internet".into()
            } else {
                "não respondeu de fora".into()
            }
        }
        "install_lan_mod" => format!("{} instalado(s)", v["installed"].as_array().map(|a| a.len()).unwrap_or(0)),
        "get_system_specs" => format!("{}, {} MB de RAM", v["cpu"].as_str().unwrap_or("CPU"), v["ramMb"].as_u64().unwrap_or(0)),
        "read_crash_report" => if v["found"].as_bool() == Some(true) { "relatório encontrado".into() } else { "nenhum relatório".into() },
        "read_game_config" => {
            if v["mode"].as_str() == Some("list") {
                format!("{} arquivo(s)", v["files"].as_array().map(|a| a.len()).unwrap_or(0))
            } else {
                format!("{} bytes", v["size"].as_u64().unwrap_or(0))
            }
        }
        "edit_game_config" => format!("{} ajuste(s) salvo(s)", v["editsApplied"].as_u64().unwrap_or(0)),
        "read_shader_options" => format!("{} opção(ões)", v["matchCount"].as_u64().or(v["totalOptions"].as_u64()).unwrap_or(0)),
        "set_shader_options" => format!("{} opção(ões) aplicada(s)", v["applied"].as_array().map(|a| a.len()).unwrap_or(0)),
        "read_mod_registry" => {
            if v["mode"].as_str() == Some("summary") {
                format!("{} mod(s) lido(s)", v["mods"].as_array().map(|a| a.len()).unwrap_or(0))
            } else {
                format!("{} item(ns)/entidade(s)", v["total"].as_u64().unwrap_or(0))
            }
        }
        "write_quests" | "write_ftb_quests" => {
            if v["removed"].as_bool() == Some(true) {
                "capítulo removido".into()
            } else {
                format!("{} missão(ões) escrita(s)", v["questsWritten"].as_u64().unwrap_or(0))
            }
        }
        "list_quests" => format!("{} missão(ões)", v["totalQuests"].as_u64().unwrap_or(0)),
        "list_ftb_quests" => format!("{} capítulo(s)", v["chapters"].as_array().map(|a| a.len()).unwrap_or(0)),
        _ => String::new(),
    }
}

/// The setup the app reads before each message (like the original's setup note).
pub fn setup_note(ctx: &ToolCtx) -> String {
    let env = ctx.env();
    let path = minecraft::detect_minecraft_path(&env);
    let det = minecraft::detect_profiles(&env);
    let mut lines = vec![format!(
        "launcher: {}, minecraftDir: {}, exists: {}, ready for installs: {}",
        path["launcher"].as_str().unwrap_or(""),
        path["minecraftDir"].as_str().unwrap_or(""),
        path["exists"],
        path["launcherProfilesExists"]
    )];
    if det.profiles.is_empty() {
        lines.push("No mod loader profiles found yet.".into());
    }
    for p in &det.profiles {
        lines.push(format!(
            "- {} {} (loader {}), name: {}, gameDir: {}, modsDir: {}, shaderpacksDir: {}, resourcepacksDir: {}{}",
            p.loader,
            p.mc_version.clone().unwrap_or_else(|| "?".into()),
            p.loader_version.clone().unwrap_or_else(|| "?".into()),
            p.display_name.clone().unwrap_or_else(|| p.profile_name.clone()),
            p.game_dir.clone().unwrap_or_else(|| path["minecraftDir"].as_str().unwrap_or("").to_string()),
            p.mods_dir,
            p.shaderpacks_dir,
            p.resourcepacks_dir,
            p.note.as_ref().map(|n| format!(" NOTE: {n}")).unwrap_or_default()
        ));
    }
    lines.join("\n")
}
