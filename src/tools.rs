//! The tools the AI can call, their descriptions and how each one runs.

mod pack;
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
const TYPE_ENUM: [&str; 5] = ["datapack", "mod", "shader", "resourcepack", "modpack"];

pub fn definitions() -> Vec<ToolDef> {
    let d = |name: &'static str, description: &str, schema: Value| ToolDef { name, description: description.to_string(), schema };
    vec![
        d("read_player_memory","Read global player preferences.",obj(json!({}),&[])),
        d("update_player_memory","Replace only supplied global preferences, on explicit request.",obj(json!({"preferred_loader":{"type":"string"},"preferred_mc_version":{"type":"string"},"favorite_mods":{"type":"array","items":{"type":"string"}},"playstyle_and_rules":{"type":"string"},"hardware_notes":{"type":"string"}}),&[])),
        d("list_datapacks","List world and global datapacks.",obj(json!({"game_dir":{"type":"string"}}),&["game_dir"])),
        d("install_datapack","Install a Modrinth datapack version in an existing world (folder name) or global folder.",obj(json!({"game_dir":{"type":"string"},"version_id":{"type":"string"},"world":{"type":"string"},"global":{"type":"string","enum":["datapacks","openloader/data","config/paxi/datapacks"]}}),&["game_dir","version_id"])),
        d("list_kubejs_scripts","List KubeJS scripts or read one by relative path.",obj(json!({"game_dir":{"type":"string"},"path":{"type":"string"}}),&["game_dir"])),
        d("write_kubejs_script","Save complete script, e.g. kubejs/server_scripts/recipes.js. Backs up prior content.",obj(json!({"game_dir":{"type":"string"},"path":{"type":"string"},"content":{"type":"string"}}),&["game_dir","path","content"])),
        d("read_pack_memory","Read pack goal, preferences, fixes, pinned mods, last working session and recent events.",obj(json!({"game_dir":{"type":"string"}}),&["game_dir"])),
        d("update_pack_memory","Replace only supplied notes. Pin/unpin exact .jar filenames.",obj(json!({"game_dir":{"type":"string"},"goal":{"type":"string"},"preferences":{"type":"string"},"fixes":{"type":"string"},"pin_mods":{"type":"array","items":{"type":"string"}},"unpin_mods":{"type":"array","items":{"type":"string"}}}),&["game_dir"])),
        d("run_pack_diagnosis","Check pack health, changes, crash hints, suspects and errors. Optional log_path under logs or crash-reports.",obj(json!({"game_dir":{"type":"string"},"loader":{"type":"string"},"log_path":{"type":"string"}}),&["game_dir"])),
        d("undo_pack_change","List reversible events first (list_only). Undo by index and/or exact title, respecting pins and file hashes.",obj(json!({"game_dir":{"type":"string"},"event_index":{"type":"integer","minimum":0},"title":{"type":"string"},"list_only":{"type":"boolean"}}),&["game_dir"])),
        d("apply_graphics_preset","Back up and apply a graphics profile to options.txt.",obj(json!({"game_dir":{"type":"string"},"preset":{"type":"string","enum":["fps","equilibrio","qualidade"]}}),&["game_dir","preset"])),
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
            "pack_name": {"type": "string", "description": "Optional: a name for a separate custom pack profile."},
            "loader_version": {"type": "string", "description": "Optional exact Forge version (e.g. '47.3.0') when a mod needs a minimum; default the recommended/latest one."}
        }), &["minecraft_path", "mc_version"])),
        d("install_neoforge_loader", "Automatically install NeoForge for a Minecraft version (MC 1.20.2+) into its own isolated profile (official launcher via Java installer, or Prism instance). Takes 30-60s on official launcher. Returns the profile's gameDir, modsDir, shaderpacksDir and resourcepacksDir.", obj(json!({
            "minecraft_path": {"type": "string"},
            "mc_version": {"type": "string", "description": "Minecraft version, e.g. '1.21.1'."},
            "pack_name": {"type": "string", "description": "Optional: a name for a separate custom pack profile."},
            "loader_version": {"type": "string", "description": "Optional exact NeoForge version (e.g. '21.1.238') when a mod needs a minimum; default the latest one."}
        }), &["minecraft_path", "mc_version"])),
        d("list_installed_mods", "List the .jar files in a mods folder (a profile's modsDir). Use before installing to avoid duplicates.", obj(json!({"modsDir": {"type": "string"}}), &["modsDir"])),
        d("remove_mods", "Take .jar files out of a modpack's (or server's) mods folder. Pass every file name in one call. The files are kept and can be put back with restore_removed_files. To only test without a mod, prefer disabling it.", obj(json!({
            "modsDir": {"type": "string"},
            "filenames": {"type": "array", "items": {"type": "string"}, "description": "Exact .jar file names from list_installed_mods."}
        }), &["modsDir", "filenames"])),
        d("restore_removed_files", "Undo a removal made with remove_mods, remove_shaderpack or remove_resourcepack (or with the app's remove button). Without removal_id: lists what can still be put back in that profile, newest first. With removal_id: puts those files back (all, or only `filenames`). Never overwrites files and skips a mod the pack already has in another version.", obj(json!({
            "game_dir": {"type": "string", "description": "The profile's gameDir (the parent folder of its modsDir)."},
            "removal_id": {"type": "string", "description": "removalId from the removal's result or from this tool's list."},
            "filenames": {"type": "array", "items": {"type": "string"}, "description": "Optional: only these files of that removal."}
        }), &["game_dir"])),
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
        d("get_mod_details", "A Modrinth project's full page: description text, icon, gallery photos, supported loaders and recent game versions, client/server side. Use when you need more than the search summary.", obj(json!({"slug": {"type": "string"}}), &["slug"])),
        d("inspect_modpack", "Show a modpack's real photos/screenshots and inspect everything inside it (main mods vs libraries with descriptions, shaders, resource packs, quests, worlds, configs, size, MC version and loader), displaying a visual card with photos directly in chat. Works for: (1) a Modrinth or CurseForge modpack by `slug` or `curseforge_id` (no API key needed), (2) a local attached `.mrpack` via `mrpack_path`, or (3) an installed profile via `game_dir`. Use whenever the user wants to see a modpack, its photos, or know what's inside it.", obj(json!({
            "slug": {"type": "string", "description": "Modpack slug, project id, or display name (e.g. 'aeroscapes' or 'Prominence II')."},
            "curseforge_id": {"type": "string", "description": "Optional CurseForge numeric modpack ID or 'cf:<id>' (works without an API key)."},
            "mcVersion": {"type": "string", "description": "Optional Minecraft version to pick the matching version."},
            "mrpack_path": {"type": "string", "description": "Absolute path to a local or attached .mrpack file."},
            "game_dir": {"type": "string", "description": "Absolute game folder path of an already-installed modpack."}
        }), &[])),
        d("download_mod", "Download a mod's .jar into a mods folder. Pass the version `id` from get_mod_versions (never a URL) and the profile's modsDir. It refuses a build for another loader or Minecraft version than the pack's, and won't add a second copy of a mod that's already installed (alreadyInstalled:true). The result lists requiredDependencies (project ids) to install next.", obj(json!({
            "name": {"type": "string", "description": "The mod's display name."},
            "version_id": {"type": "string"},
            "destinationDir": {"type": "string", "description": "The profile's modsDir."},
            "replace_existing": {"type": "boolean", "description": "Only when the user wants this version instead of the copy already installed: the old jar is moved to a backup."}
        }), &["version_id", "destinationDir"])),
        d("list_shaderpacks", "List shader pack .zip files in a shaderpacks folder.", obj(json!({"shaderpacks_dir": {"type": "string"}}), &["shaderpacks_dir"])),
        d("download_shaderpack", "Download a shader pack .zip into one profile's shaderpacksDir. The profile also needs the Iris and Sodium mods.", obj(json!({
            "name": {"type": "string"},
            "version_id": {"type": "string"},
            "destination_dir": {"type": "string", "description": "The profile's shaderpacksDir."}
        }), &["version_id", "destination_dir"])),
        d("remove_shaderpack", "Take shader pack .zip files out of a profile's shaderpacks folder. They are kept and can be put back with restore_removed_files.", obj(json!({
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
        d("import_mrpack", "Install a complete Modrinth modpack (by `version_id` or a local downloaded `.mrpack` via `mrpack_path`) into its own profile and automatically configure recommended Minecraft RAM. First call with confirmed:false (shows name, version, loader, file count and size, installs nothing); tell the user and ask if they will use shaders so you can pass shader_tier or ram_gb; only call confirmed:true after they agree.", obj(json!({
            "version_id": {"type": "string", "description": "Version id of the MODPACK from get_mod_versions with projectType 'modpack' (omit if using mrpack_path)."},
            "mrpack_path": {"type": "string", "description": "Optional absolute path to a local downloaded .mrpack file."},
            "minecraft_path": {"type": "string"},
            "launcher": {"type": "string", "enum": ["auto", "official", "prism"], "description": "Optional target launcher ('prism' installs directly into Prism Launcher)."},
            "confirmed": {"type": "boolean"},
            "shader_tier": {"type": "string", "enum": ["auto", "none", "standard", "heavy"], "description": "Optional: 'standard' (+2 GB) or 'heavy' (+4 GB) if the user plans to play with shaders."},
            "ram_gb": {"type": "integer", "description": "Optional explicit RAM in GB to allocate in the launcher profile."}
        }), &["confirmed"])),
        d("delete_modpack", "Safely delete an unused isolated modpack/instance (works across Official Launcher, Prism Launcher, CurseForge App, and Modrinth App; refuses to delete shared .minecraft). ALWAYS call with confirmed:false first to inspect disk space freed and ANY worlds inside saves/; warn the user clearly about those worlds and only call with confirmed:true after they explicitly confirm.", obj(json!({
            "game_dir": {"type": "string", "description": "Absolute gameDir of the isolated modpack profile to delete (from detect_mod_loaders)."},
            "confirmed": {"type": "boolean", "description": "false = inspect size and worlds without deleting; true = permanently delete the modpack."}
        }), &["game_dir", "confirmed"])),
        d("recommend_minecraft_ram", "Calculate the recommended Minecraft client RAM for a profile (combining mod count or explicit modpack recommendation + shader bonus: +2 GB for standard shaders, +4 GB for heavy/PBR/ray-traced shaders + HD resource pack bonus, safely clamped to this PC's RAM) and read the profile's current RAM in its launcher (Official, Prism, Modrinth App or CurseForge).", obj(json!({
            "game_dir": {"type": "string", "description": "Absolute path of the profile's gameDir."},
            "pack_recommended_gb": {"type": "integer", "description": "Optional base RAM in GB recommended by the modpack author (e.g. 6)."},
            "shader_tier": {"type": "string", "enum": ["auto", "none", "standard", "heavy"], "description": "'auto' inspects shaderpacks/, 'none' = no shaders, 'standard' = +2 GB (Complementary/BSL/Sildur's), 'heavy' = +4 GB (SEUS PTGI/Bliss/Kappa/Rethinking Voxels)."},
            "hd_resourcepack": {"type": "boolean", "description": "Optional: true if using 64x-512x HD/PBR resource packs (+1 to +2 GB)."}
        }), &["game_dir"])),
        d("set_minecraft_ram", "Save the Minecraft RAM allocation (in GB) directly into the launcher profile (Official Minecraft Launcher launcher_profiles.json -Xmx, Prism instance.cfg, CurseForge minecraftinstance.json, or Modrinth App) so the next time the player opens Minecraft it ALREADY launches with that RAM (e.g. changing 6 GB -> 10 GB).", obj(json!({
            "game_dir": {"type": "string", "description": "Absolute path of the profile's gameDir."},
            "ram_gb": {"type": "integer", "description": "Target RAM in GB (e.g. 6, 8, 10, 12)."}
        }), &["game_dir", "ram_gb"])),
        d("set_neoforge_version", "Change the NeoForge version of a Prism Launcher instance directly (edits the instance's loader version; Prism downloads it on next launch). Use it to FIX 'Missing or unsupported mandatory dependencies ... neoforge' errors: pass the version the failing mod expects (e.g. 21.1.238) — keep it between that minimum and 21.1.261. Do this yourself instead of telling the user to do it by hand. Ask the user to close Prism and Minecraft first.", obj(json!({
            "game_dir": {"type": "string", "description": "Absolute path of the instance's gameDir (.minecraft)."},
            "version": {"type": "string", "description": "NeoForge version, e.g. 21.1.238."}
        }), &["game_dir", "version"])),
        d("launch_modpack", "Launch a Minecraft modpack through the user's chosen launcher ('auto' = the pack's own launcher, 'official' = Official Minecraft Launcher with the profile pre-selected, 'prism' = Prism Launcher directly launching the instance via --launch, 'modrinth' = Modrinth App, 'curseforge' = CurseForge App). Use whenever the user asks to open/run/play a modpack.", obj(json!({
            "game_dir": {"type": "string", "description": "Absolute path of the profile's gameDir."},
            "launcher": {"type": "string", "enum": ["auto", "official", "prism", "modrinth", "curseforge"], "description": "Which launcher to use (default 'auto')."},
            "profile_name": {"type": "string", "description": "Optional display name of the modpack."}
        }), &["game_dir"])),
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
        d("search_server_plugins", "Find compatible Paper/Purpur plugins and versions.", obj(json!({
            "server":{"type":"string"}, "query":{"type":"string"}, "source":{"type":"string","enum":["Modrinth","Hangar"]}
        }), &["server","query","source"])),
        d("install_server_plugin", "Install a compatible plugin after user approval. Use exact source, project and version from search_server_plugins.", obj(json!({
            "server":{"type":"string"}, "source":{"type":"string","enum":["Modrinth","Hangar"]}, "project":{"type":"string"}, "version":{"type":"string"}
        }), &["server","source","project","version"])),
        d("create_server", "Create a dedicated Minecraft server managed by the app (in Documents/Packpilot Servidores), ready to turn on. source: 'blank' (new vanilla/fabric/forge/neoforge/paper/purpur server), 'profile' (from a modpack the user plays: client-only mods are left out; pass profile = the profile's gameDir), 'mrpack' (mrpack_path) or 'modrinth' (modpack = Modrinth slug or name). mode 'native' runs Java directly (the app downloads the right Java), 'docker' uses Docker Desktop. Only pass accept_eula=true after the user said they agree to Minecraft's EULA (https://aka.ms/MinecraftEULA). Tell the user the plan and get their OK first.", obj(json!({
            "source": {"type": "string", "enum": ["blank", "profile", "mrpack", "modrinth"]},
            "name": {"type": "string", "description": "Server name."},
            "profile": {"type": "string", "description": "For source=profile: the profile's absolute gameDir."},
            "mrpack_path": {"type": "string", "description": "For source=mrpack: absolute path of the .mrpack file."},
            "modpack": {"type": "string", "description": "For source=modrinth: modpack slug or name on Modrinth."},
            "mc_version": {"type": "string", "description": "Minecraft version (blank servers; default latest release)."},
            "loader": {"type": "string", "enum": ["vanilla", "fabric", "forge", "neoforge", "paper", "purpur"]},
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
        d("write_ftb_quests", "Write ONE NEW chapter of an FTB Quests book (MC 1.20.x / 1.21.x; the file format and the translation files are handled for you), grow it with append:true, or remove:true to delete a chapter Packpilot wrote. Never use it on a chapter that came with the pack (it refuses: use edit_quest there). Requires FTB Quests in mods/ (or an existing config/ftbquests/quests folder). Every item/entity id is checked against the installed mods (no #tags): get real ids from read_mod_registry first. Quest ids, 16-char hex ids and the layout are made for you. At most 24 quests per call: for a bigger chapter send the first part, then call again with the same chapter and append:true for the rest (quests already written stay; sending an id again replaces that quest).\nQUEST object: {id: 'snake_case', title, subtitle?, description?: [lines], icon?: item id, depends_on?: [ids of quests in this chapter, or the 16-char id of any quest already in the book from read_quest_book], tasks: [1-5 tasks], rewards?: [0-4 rewards], optional?: bool, hidden?: bool, boss?: bool}.\nTASK kinds: {kind:'collect', item, count?, consume?} | {kind:'kill', entity, count?} | {kind:'advancement', id} | {kind:'structure', id} | {kind:'biome', id} | {kind:'dimension', id} | {kind:'xp', levels} | {kind:'checkmark'} (player ticks it).\nREWARD kinds: {kind:'item', item, count?} | {kind:'xp', levels} or {kind:'xp', points} | {kind:'choice', options:[{item, count?}, ...2-6]}. A quest without rewards gets a small XP reward.", obj(json!({
            "game_dir": {"type": "string"},
            "mc_version": {"type": "string", "description": "The pack's Minecraft version (the pack's own version is used when Packpilot can read it)."},
            "chapter": {"type": "string", "description": "Chapter title (1-48 characters). Must not be the name of a chapter that came with the pack."},
            "group": {"type": "string", "description": "Chapter group shown in the book's sidebar (default 'Main Questline')."},
            "archetype": {"type": "string", "enum": ["welcome", "ladder", "tiers", "hub", "catalog", "bosses", "finale"], "description": "Look of the chapter (default ladder)."},
            "icon": {"type": "string", "description": "Item id for the chapter icon."},
            "order": {"type": "integer", "description": "Position of the chapter in the book (1 = first)."},
            "append": {"type": "boolean", "description": "Keep the quests this chapter already has and add (or replace by id) the ones sent now."},
            "start": {"type": "object", "description": "Optional first quest (a QUEST object), drawn bigger."},
            "sections": {
                "type": "array",
                "description": "Groups of quests (each a list of QUEST objects); the section name becomes the subtitle of its first quest.",
                "items": {
                    "type": "object",
                    "properties": {
                        "name": {"type": "string"},
                        "quests": {"type": "array", "items": {"type": "object", "properties": {
                            "id": {"type": "string"},
                            "title": {"type": "string"},
                            "subtitle": {"type": "string"},
                            "description": {"type": "array", "items": {"type": "string"}},
                            "icon": {"type": "string"},
                            "depends_on": {"type": "array", "items": {"type": "string"}},
                            "tasks": {"type": "array", "items": {"type": "object"}},
                            "rewards": {"type": "array", "items": {"type": "object"}},
                            "optional": {"type": "boolean"},
                            "hidden": {"type": "boolean"},
                            "boss": {"type": "boolean"}
                        }, "required": ["id", "title", "tasks"]}}
                    },
                    "required": ["name", "quests"]
                }
            },
            "finale": {"type": "object", "description": "Optional last quest (a QUEST object), drawn bigger."},
            "remove": {"type": "boolean"}
        }), &["game_dir", "chapter"])),
        d("list_ftb_quests", "List a profile's FTB Quests groups, chapters, quest counts and any load errors from logs/latest.log.", obj(json!({
            "game_dir": {"type": "string"},
            "mc_version": {"type": "string"}
        }), &["game_dir"])),
        d("read_quest_book", "Read the pack's WHOLE quest book (FTB Quests and Odyssey Quests, including chapters that came with the pack): every chapter with its quests' real ids and titles. With chapter: that chapter's quests in full (texts, tasks, rewards, dependencies, icon). ALWAYS call this before editing, fixing or adding to quests, and to understand what a pack's progression is about.", obj(json!({
            "game_dir": {"type": "string"},
            "chapter": {"type": "string", "description": "Optional chapter name (or part of it) for full details."}
        }), &["game_dir"])),
        d("edit_quest", "Change an EXISTING quest in any chapter (also chapters that came with a ready-made pack), keeping everything else as it is: new title/subtitle/description, replace_item {from, to} to swap an item a task asks for or a reward gives (the new id is checked against installed mods), remove:true to delete the quest and every link to it, or new_chapter_name to rename an FTB chapter. Identify the quest by quest_id (from read_quest_book) or its title. A copy of the file is kept before each change. Use this instead of rewriting a whole chapter when the user asks to fix or change some quests.", obj(json!({
            "game_dir": {"type": "string"},
            "chapter": {"type": "string"},
            "quest_id": {"type": "string"},
            "quest": {"type": "string", "description": "The quest's title, when you don't have its id."},
            "title": {"type": "string"},
            "subtitle": {"type": "string"},
            "description": {"type": "array", "items": {"type": "string"}, "description": "One string per line."},
            "replace_item": {"type": "object", "properties": {"from": {"type": "string"}, "to": {"type": "string"}}},
            "remove": {"type": "boolean"},
            "new_chapter_name": {"type": "string"},
            "mc_version": {"type": "string"}
        }), &["game_dir", "chapter"])),
        d("check_mods_security", "Safety check of every .jar in a mods folder (use whenever the user worries about viruses, fake copies or account theft, after installing mods from outside Modrinth, or before sharing a pack). Looks inside each jar (and the jars inside it) for known malware (Fractureiser and copies), account/token stealers (launcher account files read by code that also sends data out), browser passwords, crypto wallets, Windows start-up persistence, hidden Windows scripts and download-and-run code, and checks each file's hash against Modrinth's official files. Changes nothing. Returns counts, a summary and the flagged files with reasons and a VirusTotal link.", obj(json!({
            "modsDir": {"type": "string", "description": "The profile's modsDir."}
        }), &["modsDir"])),
        d("show_mod_map", "How the mods in a folder connect: which libraries each mod needs, which libraries many mods share, required dependencies that are missing (with who needs them), and declared conflicts. Changes nothing. The same map is drawn on the Installed page (Mapa dos mods).", obj(json!({
            "modsDir": {"type": "string"}
        }), &["modsDir"])),
        d("complete_modpack", "Fix a modpack that crashes or won't start because a required library is missing (e.g. 'NoClassDefFoundError dev/ftb/...', 'requires ftbquests', 'Missing mandatory dependencies'). Finds every missing required library and installs it automatically WITHOUT any key: FTB mods (FTB Library, Quests, Teams, Chunks, XMod Compat…) from FTB's own public server, everything else from Modrinth; repeats until nothing is missing. Removes nothing. Use this FIRST for any missing-library crash.", obj(json!({
            "game_dir": {"type": "string", "description": "Absolute gameDir of the pack (the folder the player launches, e.g. the Prism instance's .minecraft)."},
            "mcVersion": {"type": "string", "description": "Optional; read from the pack when omitted."},
            "loader": {"type": "string", "enum": LOADER_ENUM, "description": "Optional; read from the pack when omitted."}
        }), &["game_dir"])),
        d("update_mods", "Update mods of a pack to their newest build for the SAME Minecraft version and loader (Modrinth), safely: a backup of mods and configs is taken first, every download is checked, the old file is replaced (never two copies), then the pack's health is checked. First call confirmed:false to see which mods have updates; then confirmed:true (optionally only:[exact installed filenames from the preview] to update just some). Use this for any 'atualizar mod(s)' request instead of downloading by hand.", obj(json!({
            "game_dir": {"type": "string", "description": "The pack's gameDir (folder with mods/)."},
            "mcVersion": {"type": "string", "description": "Optional; read from the pack when omitted."},
            "loader": {"type": "string", "enum": LOADER_ENUM, "description": "Optional; read from the pack when omitted."},
            "only": {"type": "array", "items": {"type": "string"}, "description": "Optional: exact installed filenames from the preview (file field). Omit to update all."},
            "confirmed": {"type": "boolean"}
        }), &["game_dir", "confirmed"])),
        d("get_system_specs", "The computer's OS, CPU, RAM and graphics card(s). Use before recommending shaders or big modpacks.", obj(json!({}), &[])),
        d("browse_mod_calendar", "Browse new Minecraft mods, daily releases, updates and upcoming launches synced live from https://romanbearman.com/ (Bearman release calendar). Use when the user asks what new mods came out recently, this week, or on a specific date.", obj(json!({
            "from_date": {"type": "string", "description": "Optional start date YYYY-MM-DD of the 7-day window (default: 6 days ago through today)."},
            "event_type": {"type": "string", "enum": ["release", "update", "upcoming", "all"], "description": "Filter events: 'release' for newly launched mods (default), 'update', 'upcoming', or 'all'."},
            "project_type": {"type": "string", "enum": ["Mod", "Modpack", "Shader", "Resource pack", "Data pack", "World", "Plugin", "all"], "description": "Project type (default: 'Mod')."},
            "category": {"type": "string", "description": "Optional Bearman category slug (e.g. adventure-rpg, technology, magic, performance, world-gen, horror, food, cosmetic)."},
            "query": {"type": "string", "description": "Optional search filter."},
            "sort": {"type": "string", "enum": ["downloads-desc", "default", "downloads-asc", "title-asc", "title-desc"]},
            "limit": {"type": "integer", "description": "Max entries to return (1-50, default 20)."}
        }), &[])),
        d("search_curseforge", "Search CurseForge for Minecraft mods, modpacks, shaders or resource packs WITHOUT any API key. Returns numeric modId, slug, downloads, loaders, gameVersions, Modrinth mirror if available, and clone/impostor safety warnings.", obj(json!({
            "query": {"type": "string", "description": "Short project name, slug, or CurseForge numeric ID."},
            "mcVersion": {"type": "string", "description": "Optional Minecraft version filter, e.g. '1.20.1'."},
            "loader": {"type": "string", "enum": LOADER_ENUM},
            "projectType": {"type": "string", "enum": TYPE_ENUM, "description": "default 'mod'"},
            "limit": {"type": "integer", "description": "default 10, max 20"}
        }), &["query"])),
        d("get_curseforge_files", "List compatible downloadable files for a CurseForge project (by numeric mod_id) WITHOUT any API key. Returns fileId, filename, loaders, gameVersions and releaseType.", obj(json!({
            "mod_id": {"type": "integer", "description": "Numeric CurseForge project ID from search_curseforge or browse_mod_calendar."},
            "mcVersion": {"type": "string", "description": "Optional Minecraft version filter."},
            "loader": {"type": "string", "enum": LOADER_ENUM},
            "limit": {"type": "integer", "description": "default 10, max 20"}
        }), &["mod_id"])),
        d("install_curseforge_mod", "Download and install a CurseForge mod, shader or resource pack directly into the target profile folder WITHOUT any API key (with automatic malware scan on every .jar).", obj(json!({
            "mod_id": {"type": "integer", "description": "Numeric CurseForge project ID."},
            "file_id": {"type": "integer", "description": "Optional exact CurseForge fileId from get_curseforge_files (if omitted, picks newest matching mcVersion + loader)."},
            "mcVersion": {"type": "string", "description": "Target Minecraft version, e.g. '1.20.1'."},
            "loader": {"type": "string", "enum": LOADER_ENUM},
            "projectType": {"type": "string", "enum": ["mod", "shader", "resourcepack"], "description": "default 'mod'"},
            "destinationDir": {"type": "string", "description": "Target folder (profile's modsDir, shaderpacksDir or resourcepacksDir)."}
        }), &["mod_id", "destinationDir"])),
        d("install_curseforge_modpack", "Install a complete CurseForge modpack (by numeric mod_id) into its own isolated profile WITHOUT any API key, automatically downloading its mods, overrides, icon and setting recommended RAM. ALWAYS call with confirmed:false first to check size/version and ask the user; call confirmed:true after they say yes.", obj(json!({
            "mod_id": {"type": "integer", "description": "Numeric CurseForge modpack project ID from search_curseforge."},
            "file_id": {"type": "integer", "description": "Optional specific fileId."},
            "mcVersion": {"type": "string", "description": "Optional Minecraft version."},
            "launcher": {"type": "string", "enum": ["auto", "official", "prism"]},
            "confirmed": {"type": "boolean"},
            "shader_tier": {"type": "string", "enum": ["auto", "none", "standard", "heavy"]},
            "ram_gb": {"type": "integer"}
        }), &["mod_id", "confirmed"])),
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

fn update_selection<'a>(args: &Value, available: impl Iterator<Item = &'a str>) -> Result<Vec<String>, String> {
    let Some(requested) = args.get("only") else { return Ok(vec![]) };
    let names = requested.as_array().filter(|a| !a.is_empty())
        .ok_or("Informe os nomes exatos da prévia ou omita only para atualizar todos.")?;
    let files: std::collections::HashSet<_> = available.collect();
    names.iter().map(|n| {
        let file = n.as_str().ok_or("Nome de mod inválido.")?;
        if !files.contains(file) {
            return Err(format!("O arquivo {file} não consta na lista atual. Consulte a prévia novamente."));
        }
        Ok(file.to_owned())
    }).collect()
}

#[test]
fn selecting_mods_never_expands_partial_or_empty_names() {
    let files = ["sodium.jar", "sodium-extra.jar"];
    let select = |args| update_selection(&args, files.into_iter());
    assert!(select(json!({"only": ["sodium"]})).is_err());
    assert!(select(json!({"only": []})).is_err());
    assert!(select(json!({"only": ["sodium.jar", "missing.jar"]})).is_err());
    assert_eq!(select(json!({"only": ["sodium.jar"]})).unwrap(), ["sodium.jar"]);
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

/// Something the AI asked for that can't be undone: the app shows it on screen and runs the
/// tool only after the person says yes there (the AI's word alone is not enough).
#[derive(Clone, Debug)]
pub enum Confirmation {
    Plan { actions: Vec<(String,String)>, selected: Vec<bool> },
    Edit { destination:String, action:String, details:String },
    DeleteModpack(minecraft::DeleteModpackSurvey),
}

impl Confirmation {
    /// One line for the developer `--ask` check.
    pub fn summary(&self) -> String {
        match self {
            Confirmation::Plan { actions,.. } => actions.iter().map(|(a,d)|format!("{a} · {d}")).collect::<Vec<_>>().join("\n"),
            Confirmation::Edit { destination,action,.. } => format!("{action} · {destination}"),
            Confirmation::DeleteModpack(s) => {
                format!("excluir \"{}\" em {} ({:.0} MB, {} mundo(s))", s.name, s.delete_root, s.size_mb(), s.worlds.len())
            }
        }
    }
}

/// The on-screen confirmation this call needs before it runs, if any. A call that would be
/// refused anyway (e.g. a folder that isn't a modpack) needs none: the tool reports the refusal.
pub fn confirmation_for(name: &str, args: &Value, ctx: &ToolCtx) -> Option<Confirmation> {
    match name {
        "delete_modpack" if args["confirmed"].as_bool() == Some(true) => {
            let gd = need_dir(args, "game_dir").ok()?;
            let survey = minecraft::survey_delete_modpack(&ctx.env(), Path::new(&gd));
            survey.can_delete.then_some(Confirmation::DeleteModpack(survey))
        }
        _ if !matches!(name,"update_mods"|"delete_modpack") && changes_pack(name,args) => {
            let destination=pack_root(args).map(|p|p.display().to_string()).unwrap_or_else(||"Instalação do Minecraft".into());
            let details=serde_json::to_string_pretty(args).unwrap_or_default();
            Some(Confirmation::Edit { destination, action:label(name,args), details })
        }
        _ => None,
    }
}

pub fn changes_pack(name:&str,args:&Value)->bool {
    match name {
        "delete_modpack"|"update_mods"|"import_mrpack"|"install_curseforge_modpack" => args["confirmed"]==true,
        "update_player_memory"|"install_datapack"|"write_kubejs_script"|"update_pack_memory"|"apply_graphics_preset"=>true,
        "undo_pack_change"=>args["list_only"]!=true && (args["event_index"].is_u64() || !arg(args,"title").is_empty()),
        "restore_removed_files"=>!arg(args,"removal_id").is_empty(),
        "remove_mods"|"remove_shaderpack"|"remove_resourcepack"|"download_mod"|"download_shaderpack"|
        "download_resourcepack"|"edit_game_config"|"set_shader_options"|"set_minecraft_ram"|"set_neoforge_version"|
        "write_quests"|"write_ftb_quests"|"edit_quest"|"complete_modpack"|"install_curseforge_mod"|"install_lan_mod"|
        "install_fabric_loader"|"install_forge_loader"|"install_neoforge_loader"=>true,
        _=>false,
    }
}

pub fn pack_root(args:&Value)->Option<std::path::PathBuf>{
    for key in ["game_dir","gameDir","destinationDir","destination_dir","modsDir","shaderpacks_dir","resourcepacks_dir"]{
        let raw=arg(args,key);
        if raw.is_empty(){continue;}
        let p=Path::new(raw);
        if matches!(key,"game_dir"|"gameDir"){return Some(p.to_owned());}
        if matches!(p.file_name()?.to_str()?,"mods"|"shaderpacks"|"resourcepacks"){return p.parent().map(Path::to_owned);}
    }
    None
}

/// The tool result when the person says no on the confirmation screen.
pub fn declined_result(name: &str) -> Value {
    json!({
        "success": false,
        "declinedByUser": true, "cancelled": true,
        "error": "Cancelado por você na janela de confirmação: nada foi alterado.",
        "next": format!("The user said NO in the app's confirmation window, so nothing was done. Tell them nothing was deleted and do not call {name} with confirmed:true again unless they ask for it again.")
    })
}

/// Remove files for the AI: only from a real game folder, and always in a way that can be undone.
fn remove_tool(args: &Value, ctx: &ToolCtx, dir_key: &str, folder: &str) -> Result<Value, String> {
    let dir = need_dir(args, dir_key)?;
    if let Some(why) = minecraft::removal_block_reason(&ctx.env(), Path::new(&dir), folder) {
        return Err(why);
    }
    let mut v = minecraft::remove_files(&dir, &list_arg(args, "filenames"))?;
    if v["removalId"].is_string() {
        v["next"] = json!("The files were kept, not deleted. Tell the user they can undo this: in Instalados > Saúde & RAM > Arquivos removidos, or by asking you (restore_removed_files with this gameDir and removalId).");
    }
    Ok(v)
}

fn restore_tool(args: &Value, ctx: &ToolCtx) -> Result<Value, String> {
    let gd = need_dir(args, "game_dir")?;
    let game_dir = Path::new(&gd);
    if !minecraft::is_game_folder(&ctx.env(), game_dir) {
        return Err(format!("\"{gd}\" não é a pasta de um modpack, do Minecraft ou de um servidor."));
    }
    let id = arg(args, "removal_id").trim();
    if id.is_empty() {
        let list: Vec<Value> = crate::backup::list_removals(game_dir)
            .into_iter()
            .map(|r| json!({"removalId": r.id, "when": crate::backup::format_age(r.created_unix), "folder": r.folder, "files": r.files, "sizeMb": r.size_bytes / (1024 * 1024)}))
            .collect();
        return Ok(json!({"gameDir": gd, "removals": list}));
    }
    let res = crate::backup::restore_removal(game_dir, id, &list_arg(args, "filenames"))?;
    let skipped: Vec<Value> = res.skipped.iter().map(|(f, why)| json!({"filename": f, "reason": why})).collect();
    Ok(json!({"success": !res.restored.is_empty(), "restored": res.restored, "notRestored": skipped}))
}

pub fn call(name: &str, args: &Value, ctx: &ToolCtx, progress: &dyn Fn(String)) -> Result<Value, String> {
    call_with_preview(name, args, ctx, progress, &|_| {}, &|_|true)
}

pub fn call_with_preview(
    name: &str,
    args: &Value,
    ctx: &ToolCtx,
    progress: &dyn Fn(String),
    on_preview: &dyn Fn(crate::storage::ModpackPreview),
    review_update: &dyn Fn(Confirmation)->bool,
) -> Result<Value, String> {
    match name {
        "read_player_memory"|"update_player_memory"|"list_datapacks"|"install_datapack"|"list_kubejs_scripts"|"write_kubejs_script"|
        "read_pack_memory"|"update_pack_memory"|"run_pack_diagnosis"|"undo_pack_change"|"apply_graphics_preset"=>pack::call(name,args,ctx),
        "detect_minecraft_path" => Ok(minecraft::detect_minecraft_path(&ctx.env())),
        "detect_mod_loaders" => Ok(minecraft::detect_profiles(&ctx.env_for(Some(arg(args, "minecraft_path")))).to_json()),
        "install_fabric_loader" => {
            progress(format!("Instalando o Fabric {}…", arg(args, "mc_version")));
            let pack = args["pack_name"].as_str().filter(|s| !s.trim().is_empty());
            Ok(minecraft::install_fabric(&ctx.env_for(Some(arg(args, "minecraft_path"))), arg(args, "mc_version"), pack, None))
        }
        "install_forge_loader" => {
            let pack = args["pack_name"].as_str().filter(|s| !s.trim().is_empty());
            let lv = args["loader_version"].as_str().filter(|s| !s.trim().is_empty());
            Ok(minecraft::install_forge_or_neoforge(&ctx.env_for(Some(arg(args, "minecraft_path"))), "forge", arg(args, "mc_version"), pack, lv, progress))
        }
        "install_neoforge_loader" => {
            let pack = args["pack_name"].as_str().filter(|s| !s.trim().is_empty());
            let lv = args["loader_version"].as_str().filter(|s| !s.trim().is_empty());
            Ok(minecraft::install_forge_or_neoforge(&ctx.env_for(Some(arg(args, "minecraft_path"))), "neoforge", arg(args, "mc_version"), pack, lv, progress))
        }
        "list_installed_mods" => Ok(minecraft::list_json(&need_dir(args, "modsDir")?, ".jar")),
        "remove_mods" => remove_tool(args, ctx, "modsDir", "mods"),
        "restore_removed_files" => restore_tool(args, ctx),
        "search_modrinth" => modrinth::search(args),
        "get_mod_versions" => modrinth::versions(args),
        "get_mod_details" => {
            let (v, preview) = modrinth::details_with_preview(args)?;
            if let Some(p) = preview {
                on_preview(p);
            }
            Ok(v)
        }
        "inspect_modpack" => {
            let mrpack = arg(args, "mrpack_path").trim();
            let game_dir = arg(args, "game_dir").trim();
            let cf_id = arg(args, "curseforge_id")
                .trim()
                .to_string();
            let cf_id = if cf_id.is_empty() {
                args["curseforge_id"].as_u64().map(|n| n.to_string()).unwrap_or_default()
            } else {
                cf_id
            };
            let mc = args["mcVersion"].as_str().filter(|s| !s.trim().is_empty());
            let (v, preview) = if !mrpack.is_empty() {
                modrinth::inspect_mrpack_file(Path::new(mrpack), progress)?
            } else if !game_dir.is_empty() {
                modrinth::inspect_local_modpack(Path::new(game_dir), progress)?
            } else if !cf_id.is_empty() {
                crate::curseforge::inspect_modpack(&cf_id, mc, progress)?
            } else {
                let slug = arg(args, "slug");
                let slug = if slug.trim().is_empty() { arg(args, "name") } else { slug };
                match modrinth::inspect_modpack(slug, mc, progress) {
                    Ok(ok) => ok,
                    Err(_) => crate::curseforge::inspect_modpack(slug, mc, progress)?,
                }
            };
            on_preview(preview);
            Ok(v)
        }
        "download_mod" => modrinth::download_with(
            arg(args, "version_id"),
            &need_dir(args, "destinationDir")?,
            ".jar",
            args["replace_existing"].as_bool().unwrap_or(false),
        ),
        "list_shaderpacks" => Ok(minecraft::list_json(&need_dir(args, "shaderpacks_dir")?, ".zip")),
        "download_shaderpack" => modrinth::download(arg(args, "version_id"), &need_dir(args, "destination_dir")?, ".zip"),
        "remove_shaderpack" => remove_tool(args, ctx, "shaderpacks_dir", "shaderpacks"),
        "list_resourcepacks" => Ok(minecraft::list_json(&need_dir(args, "resourcepacks_dir")?, ".zip")),
        "download_resourcepack" => modrinth::download(arg(args, "version_id"), &need_dir(args, "destination_dir")?, ".zip"),
        "remove_resourcepack" => remove_tool(args, ctx, "resourcepacks_dir", "resourcepacks"),
        "import_mrpack" => {
            let explicit_l = arg(args, "launcher").trim().to_ascii_lowercase();
            let play_l = crate::storage::load_settings().play_launcher;
            let use_prism = explicit_l == "prism"
                || (explicit_l.is_empty() && ctx.prefs.launcher == "auto" && play_l == "prism");
            let env = if use_prism {
                minecraft::prism_env_for_prefs(&ctx.prefs).unwrap_or_else(|| ctx.env_for(Some(arg(args, "minecraft_path"))))
            } else {
                ctx.env_for(Some(arg(args, "minecraft_path")))
            };
            let (mut v, preview) = modrinth::import_mrpack_with_preview(&env, args, progress)?;
            if let Some(p) = preview {
                on_preview(p);
            }
            // Check right away whether the pack as published is complete (Modrinth re-uploads of
            // CurseForge packs often lack CurseForge-only libraries and crash at start).
            // ...and complete it on the spot, with no key (FTB's own server, then Modrinth).
            if let Some(gd) = v["gameDir"].as_str().map(String::from) {
                progress("Conferindo se o modpack veio completo…".into());
                let rep = crate::health::check_modpack_health(Path::new(&gd), v["loader"].as_str());
                if !rep.missing.is_empty() {
                    match crate::libfix::complete_pack(Path::new(&gd), v["mcVersion"].as_str(), v["loader"].as_str(), progress) {
                        Ok(fix) => {
                            if fix["success"].as_bool() != Some(true) {
                                v["next"] = json!("Some required libraries are still missing (stillMissing): the pack would crash. Tell the user plainly which ones; never remove the mods that need them.");
                            }
                            v["completedLibraries"] = fix;
                        }
                        Err(e) => v["completedLibraries"] = json!({"success": false, "error": e}),
                    }
                }
            }
            Ok(v)
        }
        "delete_modpack" => {
            let gd = need_dir(args, "game_dir")?;
            let confirmed = args["confirmed"].as_bool().unwrap_or(false);
            minecraft::delete_modpack(&ctx.env(), Path::new(&gd), confirmed)
        }
        "recommend_minecraft_ram" => {
            let gd = need_dir(args, "game_dir")?;
            let pack_gb = args["pack_recommended_gb"].as_u64();
            let tier = minecraft::ShaderRamTier::from_str_opt(args["shader_tier"].as_str());
            let hd = args["hd_resourcepack"].as_bool();
            Ok(minecraft::recommend_profile_ram(&ctx.env(), Path::new(&gd), pack_gb, tier, hd).to_json())
        }
        "set_minecraft_ram" => {
            let gd = need_dir(args, "game_dir")?;
            let ram_gb = args["ram_gb"]
                .as_u64()
                .or_else(|| arg(args, "ram_gb").trim().parse().ok())
                .ok_or("ram_gb is required (integer GB, e.g. 8 or 10).")?;
            minecraft::set_profile_ram(&ctx.env(), Path::new(&gd), ram_gb)
        }
        "set_neoforge_version" => {
            let gd = need_dir(args, "game_dir")?;
            minecraft::set_prism_neoforge_version(Path::new(&gd), arg(args, "version"))
        }
        "launch_modpack" => {
            let gd = need_dir(args, "game_dir")?;
            let chosen = arg(args, "launcher");
            let chosen = if chosen.trim().is_empty() { "auto" } else { chosen };
            let hints = minecraft::LaunchHints {
                name: args["profile_name"].as_str().filter(|s| !s.trim().is_empty()).map(|s| s.to_string()),
                ..Default::default()
            };
            minecraft::launch_profile_with_hints(&ctx.env(), Path::new(&gd), chosen, &hints, progress)
        }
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
        "search_server_plugins" => crate::hosting::plugins::tool(args, false),
        "install_server_plugin" => crate::hosting::plugins::tool(args, true),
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
        "read_quest_book" => crate::quests::read_quest_book(args),
        "edit_quest" => crate::quests::edit_quest(args),
        "check_mods_security" => {
            let dir = need_dir(args, "modsDir")?;
            progress("Verificando a segurança dos mods…".into());
            Ok(crate::security::scan_mods_folder(Path::new(&dir)).to_json())
        }
        "show_mod_map" => Ok(crate::modmap::build(Path::new(&need_dir(args, "modsDir")?)).to_json()),
        "complete_modpack" => {
            let gd = need_dir(args, "game_dir")?;
            crate::libfix::complete_pack(Path::new(&gd), args["mcVersion"].as_str(), args["loader"].as_str(), progress)
        }
        "get_system_specs" => Ok(minecraft::system_specs()),
        "update_mods" => {
            let gd = need_dir(args, "game_dir")?;
            let game_dir = Path::new(&gd);
            let (pmc, pld) = crate::libfix::pack_versions(game_dir);
            let mc = Some(arg(args, "mcVersion").trim().to_string()).filter(|s| !s.is_empty()).or(pmc).ok_or(
                "I couldn't read this pack's Minecraft version: pass mcVersion (from the setup note or inspect_modpack).",
            )?;
            let loader = Some(arg(args, "loader").trim().to_lowercase()).filter(|s| !s.is_empty()).or(pld).ok_or(
                "I couldn't read this pack's loader: pass loader (fabric, forge, neoforge or quilt).",
            )?;
            let mods_dir = game_dir.join("mods");
            progress("Procurando atualizações dos mods…".into());
            let plan = crate::updater::check_updates(&mods_dir, &mc, &loader)?;
            let only = update_selection(args, plan.available.iter().map(|u| u.old_filename.as_str()))?;
            let chosen: Vec<_> = plan.available.iter()
                .filter(|u| only.is_empty() || only.contains(&u.old_filename))
                .cloned()
                .collect();
            let list: Vec<Value> = chosen
                .iter()
                .map(|u| json!({"file": u.old_filename, "from": u.old_version, "to": u.new_version, "newFile": u.new_filename}))
                .collect();
            if args["confirmed"].as_bool() != Some(true) {
                return Ok(json!({
                    "mcVersion": mc, "loader": loader,
                    "checked": plan.checked_count, "upToDate": plan.up_to_date_count, "unverified": plan.unrecognized_count, "pinned":plan.fixed_count,
                    "updates": list,
                    "next": if list.is_empty() { "No matching updates found. Report the unverified count separately. Do not claim unverified mods are up to date." } else { "Tell the user in plain words which mods can be updated and ask; then call again with confirmed:true (only:[...] to pick some). In a ready-made pack update only what the user asks for." },
                }));
            }
            if chosen.is_empty() {
                return Ok(json!({"success": true, "updated": 0, "unverified": plan.unrecognized_count, "note": "No matching updates found."}));
            }
            let details=chosen.iter().map(|u|format!("{} → {}",u.old_filename,u.new_filename)).collect::<Vec<_>>().join("\n");
            if !review_update(Confirmation::Edit{destination:gd.clone(),action:format!("Atualizar {} mods com backup",chosen.len()),details}){
                return Ok(declined_result(name));
            }
            progress(format!("Atualizando {} mod(s)…", chosen.len()));
            let res = crate::updater::apply_updates(game_dir, &mods_dir, &chosen)?;
            let health = crate::health::check_modpack_health(game_dir, Some(&loader));
            Ok(json!({
                "success": true, "unverified": plan.unrecognized_count,
                "updated": res.updated_count,
                "updatedMods": list,
                "failed": [],
                "backup": res.backup_label,
                "healthIssues": health.issues,
                "next": if health.issues.is_empty() { "Updated and the pack looks healthy. Tell the user to open the game." } else { "Some health issues appeared: fix them (complete_modpack for missing libraries) before telling the user it's done; the backup can undo everything." },
            }))
        }
        "browse_mod_calendar" => {
            progress("Sincronizando calendário de mods (romanbearman.com)…".into());
            crate::calendar::agent_tool_browse_calendar(args)
        }
        "search_curseforge" => {
            let q = arg(args, "query");
            let mc = args["mcVersion"].as_str().or_else(|| args["mc_version"].as_str());
            let loader = args["loader"].as_str();
            let pt = args["projectType"].as_str().or_else(|| args["project_type"].as_str()).unwrap_or("mod");
            let lim = args["limit"].as_u64().unwrap_or(10) as u32;
            crate::curseforge::search(q, mc, loader, pt, lim)
        }
        "get_curseforge_files" => {
            let mod_id = args["mod_id"]
                .as_u64()
                .or_else(|| args["mod_id"].as_str().and_then(crate::curseforge::parse_cf_id))
                .ok_or("mod_id (numérico do CurseForge) é obrigatório.")?;
            let mc = args["mcVersion"].as_str().or_else(|| args["mc_version"].as_str());
            let loader = args["loader"].as_str();
            let lim = args["limit"].as_u64().unwrap_or(10) as u32;
            crate::curseforge::get_files(mod_id, mc, loader, lim)
        }
        "install_curseforge_mod" => {
            let mod_id = args["mod_id"]
                .as_u64()
                .or_else(|| args["mod_id"].as_str().and_then(crate::curseforge::parse_cf_id))
                .ok_or("mod_id (numérico do CurseForge) é obrigatório.")?;
            let file_id = args["file_id"].as_u64().or_else(|| args["file_id"].as_str().and_then(|s| s.parse().ok()));
            let mc = args["mcVersion"].as_str().or_else(|| args["mc_version"].as_str()).unwrap_or("");
            let loader = args["loader"].as_str().unwrap_or("");
            let pt = args["projectType"].as_str().or_else(|| args["project_type"].as_str()).unwrap_or("mod");
            let dir = need_dir(args, "destinationDir").or_else(|_| need_dir(args, "modsDir"))?;
            crate::curseforge::install_mod(mod_id, mc, loader, Path::new(&dir), pt, file_id, progress)
        }
        "install_curseforge_modpack" => {
            let mod_id = args["mod_id"]
                .as_u64()
                .or_else(|| args["mod_id"].as_str().and_then(crate::curseforge::parse_cf_id))
                .ok_or("mod_id (numérico do modpack no CurseForge) é obrigatório.")?;
            let file_id = args["file_id"].as_u64().or_else(|| args["file_id"].as_str().and_then(|s| s.parse().ok()));
            let mc = args["mcVersion"].as_str().or_else(|| args["mc_version"].as_str());
            let confirmed = args["confirmed"].as_bool().unwrap_or(false);
            let explicit_l = arg(args, "launcher").trim().to_ascii_lowercase();
            let play_l = crate::storage::load_settings().play_launcher;
            let use_prism = explicit_l == "prism"
                || (explicit_l.is_empty() && ctx.prefs.launcher == "auto" && play_l == "prism");
            let env = if use_prism {
                minecraft::prism_env_for_prefs(&ctx.prefs).unwrap_or_else(|| ctx.env())
            } else {
                ctx.env()
            };
            let tier = args["shader_tier"].as_str();
            let ram = args["ram_gb"].as_u64();
            crate::curseforge::install_modpack(&env, mod_id, file_id, mc, confirmed, tier, ram, progress)
        }
        other => Err(unknown_tool_message(other)),
    }
}

/// A wrong tool name gets the closest real ones, so the AI corrects itself instead of telling
/// the user the tool "isn't available".
fn unknown_tool_message(other: &str) -> String {
    let words: Vec<String> = other.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| w.len() > 2).map(String::from).collect();
    let mut close: Vec<(usize, String)> = definitions()
        .into_iter()
        .map(|t| {
            let score = words.iter().filter(|w| t.name.contains(w.as_str())).count();
            (score, t.name.to_string())
        })
        .filter(|(s, _)| *s > 0)
        .collect();
    close.sort_by(|a, b| b.0.cmp(&a.0));
    let names: Vec<String> = close.into_iter().take(6).map(|(_, n)| n).collect();
    if names.is_empty() {
        format!("Unknown tool '{other}'. Only the tools listed under 'Available tools' exist; pick one of them and call it again.")
    } else {
        format!("Unknown tool '{other}'. Did you mean one of: {}? Call the right one now (they all work).", names.join(", "))
    }
}

/// What the chat shows while a tool runs (plain words, as in the original's UI).
pub fn label(name: &str, args: &Value) -> String {
    let n = arg(args, "name");
    let what = if n.is_empty() { None } else { Some(n) };
    match name {
        "read_player_memory"=>"Lendo a memória global".into(),
        "update_player_memory"=>"Atualizando a memória global".into(),
        "list_datapacks"=>"Listando datapacks".into(),
        "install_datapack"=>"Instalando datapack".into(),
        "list_kubejs_scripts"=>"Consultando scripts do KubeJS".into(),
        "write_kubejs_script"=>"Salvando script do KubeJS".into(),
        "read_pack_memory"=>"Lendo a memória do modpack".into(),
        "update_pack_memory"=>"Atualizando a memória do modpack".into(),
        "run_pack_diagnosis"=>"Verificando a saúde do modpack".into(),
        "undo_pack_change" if !changes_pack(name,args)=>"Listando alterações reversíveis".into(),
        "undo_pack_change"=>"Desfazendo uma alteração do modpack".into(),
        "apply_graphics_preset"=>format!("Aplicando perfil gráfico · {}",arg(args,"preset")),
        "detect_minecraft_path" => "Procurando o seu Minecraft".into(),
        "detect_mod_loaders" => "Vendo suas instalações com mods".into(),
        "install_fabric_loader" => format!("Instalando o Fabric {}", arg(args, "mc_version")),
        "install_forge_loader" => format!("Instalando o Forge {}", arg(args, "mc_version")),
        "install_neoforge_loader" => format!("Instalando o NeoForge {}", arg(args, "mc_version")),
        "list_installed_mods" => "Olhando sua pasta de mods".into(),
        "remove_mods" => format!("Removendo {} mod(s)", list_arg(args, "filenames").len()),
        "restore_removed_files" if arg(args, "removal_id").trim().is_empty() => "Vendo o que dá para trazer de volta".into(),
        "restore_removed_files" => "Trazendo de volta o que foi removido".into(),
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
        "inspect_modpack" => {
            let s = arg(args, "slug").trim();
            if !s.is_empty() {
                format!("Vendo fotos e conteúdo de {s}")
            } else {
                "Vendo o que tem no modpack".into()
            }
        }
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
        "delete_modpack" => {
            if args["confirmed"].as_bool() == Some(true) {
                "Excluindo o modpack".into()
            } else {
                "Verificando tamanho e mundos do modpack".into()
            }
        }
        "recommend_minecraft_ram" => "Calculando a RAM ideal do Minecraft".into(),
        "set_minecraft_ram" => format!("Ajustando a RAM do Minecraft para {} GB", args["ram_gb"].as_u64().unwrap_or(0)),
        "set_neoforge_version" => format!("Trocando o NeoForge para {}", arg(args, "version")),
        "launch_modpack" => {
            let l = arg(args, "launcher");
            if l.is_empty() || l == "auto" {
                "Abrindo o modpack no launcher".into()
            } else {
                format!("Abrindo o modpack no {}", minecraft::launcher_display_name(l))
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
        "read_quest_book" => match args["chapter"].as_str().filter(|s| !s.trim().is_empty()) {
            Some(c) => format!("Lendo as missões do capítulo \"{c}\""),
            None => "Lendo o livro de missões do pack".into(),
        },
        "edit_quest" => format!("Editando missão em \"{}\"", arg(args, "chapter")),
        "update_mods" => if args["confirmed"].as_bool() == Some(true) { "Atualizando os mods".into() } else { "Procurando atualizações dos mods".into() },
        "check_mods_security" => "Verificando a segurança dos mods".into(),
        "show_mod_map" => "Montando o mapa dos mods".into(),
        "complete_modpack" => "Completando as bibliotecas que faltam no modpack".into(),
        "get_system_specs" => "Vendo o seu computador".into(),
        "browse_mod_calendar" => "Consultando calendário de mods novos (Bearman)".into(),
        "search_curseforge" => format!("Buscando no CurseForge: \"{}\"", arg(args, "query")),
        "get_curseforge_files" => "Vendo versões no CurseForge".into(),
        "install_curseforge_mod" => "Instalando do CurseForge (sem chave)".into(),
        "install_curseforge_modpack" if args["confirmed"].as_bool() == Some(true) => "Instalando modpack do CurseForge (sem chave)".into(),
        "install_curseforge_modpack" => "Conferindo modpack no CurseForge".into(),
        "check_modpack_port" => format!("Conferindo o porte para o Minecraft {}", arg(args, "mc_version")),
        "port_modpack" if args["confirmed"].as_bool() == Some(true) => format!("Portando o modpack para o Minecraft {}", arg(args, "mc_version")),
        "port_modpack" => format!("Conferindo o porte para o Minecraft {}", arg(args, "mc_version")),
        "share_world" => format!("Preparando o mundo \"{}\" para mandar", arg(args, "world")),
        "check_modpack_health" => "Verificando saúde e FPS do modpack".into(),
        "export_mrpack" => "Exportando o modpack (.mrpack)".into(),
        "create_server_pack" => "Montando pasta de servidor do modpack".into(),
        "list_servers" => "Vendo seus servidores".into(),
        "search_server_plugins" => "Buscando plugins compatíveis".into(),
        "install_server_plugin" => "Instalando plugin no servidor".into(),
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
        "read_player_memory"=>"Memória global carregada".into(),
        "update_player_memory"=>"Memória global atualizada".into(),
        "list_datapacks"=>"Datapacks encontrados".into(),
        "install_datapack"=>"Datapack instalado".into(),
        "list_kubejs_scripts"=>"Scripts consultados".into(),
        "write_kubejs_script"=>"Script salvo".into(),
        "read_pack_memory"=>"Memória carregada".into(),
        "update_pack_memory"=>"Memória atualizada".into(),
        "run_pack_diagnosis"=>format!("{} problemas e {} avisos",v["issues"].as_array().map_or(0,Vec::len),v["warnings"].as_array().map_or(0,Vec::len)),
        "undo_pack_change"|"apply_graphics_preset"=>v["message"].as_str().unwrap_or("Histórico consultado").into(),
        "search_modrinth" => format!("{} resultado(s)", v["hits"].as_array().map(|a| a.len()).unwrap_or(0)),
        "browse_mod_calendar" => format!(
            "{} projeto(s) ({} na semana)",
            v["shown"].as_u64().unwrap_or(0),
            v["totalMatchingInWeek"].as_u64().unwrap_or(0)
        ),
        "search_curseforge" => format!("{} resultado(s) no CurseForge", v["hits"].as_array().map(|a| a.len()).unwrap_or(0)),
        "get_curseforge_files" => format!("{} arquivo(s) no CurseForge", v["files"].as_array().map(|a| a.len()).unwrap_or(0)),
        "install_curseforge_mod" if v["alreadyInstalled"].as_bool() == Some(true) => "já estava instalado, nada adicionado".into(),
        "install_curseforge_mod" => format!("{} ({} KB)", v["filename"].as_str().unwrap_or(""), v["bytesWritten"].as_u64().unwrap_or(0) / 1024),
        "install_curseforge_modpack" if v["needsConfirmation"].as_bool() == Some(true) => {
            format!("{} (~{} MB)", v["name"].as_str().unwrap_or("modpack"), v["sizeMb"])
        }
        "install_curseforge_modpack" => format!("{} de {} arquivo(s) instalados", v["filesInstalled"], v["filesTotal"]),
        "get_mod_versions" => format!("{} versão(ões) compatível(is)", v["versions"].as_array().map(|a| a.len()).unwrap_or(0)),
        "download_mod" if v["alreadyInstalled"].as_bool() == Some(true) => "já estava instalado, nada adicionado".to_string(),
        "download_mod" | "download_shaderpack" | "download_resourcepack" => {
            format!("{} ({} KB)", v["filename"].as_str().unwrap_or(""), v["bytesWritten"].as_u64().unwrap_or(0) / 1024)
        }
        "list_installed_mods" | "list_shaderpacks" | "list_resourcepacks" => format!("{} arquivo(s)", v["count"].as_u64().unwrap_or(0)),
        "remove_mods" | "remove_shaderpack" | "remove_resourcepack" => match v["removed"].as_array().map(|a| a.len()).unwrap_or(0) {
            0 => "nada foi removido".into(),
            n => format!("{n} removido(s), dá para desfazer"),
        },
        "restore_removed_files" => match (v["removals"].as_array(), v["restored"].as_array()) {
            (Some(list), _) => format!("{} remoção(ões) para desfazer", list.len()),
            (_, restored) => format!("{} arquivo(s) de volta", restored.map(|a| a.len()).unwrap_or(0)),
        },
        "detect_mod_loaders" => format!("{} instalação(ões) com loader", v["profiles"].as_array().map(|a| a.len()).unwrap_or(0)),
        "install_fabric_loader" => format!("Fabric {} pronto", v["loaderVersion"].as_str().unwrap_or("")),
        "install_forge_loader" => format!("Forge {} pronto", v["loaderVersion"].as_str().unwrap_or("")),
        "install_neoforge_loader" => format!("NeoForge {} pronto", v["loaderVersion"].as_str().unwrap_or("")),
        "import_mrpack" if v["survey"].as_bool() == Some(true) => {
            format!("{}: {} arquivos, ~{} MB", v["name"].as_str().unwrap_or(""), v["fileCount"], v["totalMb"])
        }
        "import_mrpack" => format!("{} arquivos instalados", v["filesInstalled"]),
        "delete_modpack" if v["confirmed"].as_bool() == Some(true) => {
            format!("{} excluído (~{} MB liberados)", v["deletedName"].as_str().unwrap_or("modpack"), v["freedMb"])
        }
        "delete_modpack" => {
            let w = v["worlds"].as_array().map(|a| a.len()).unwrap_or(0);
            format!("{} (~{} MB, {} mundo(s))", v["name"].as_str().unwrap_or("modpack"), v["sizeMb"], w)
        }
        "recommend_minecraft_ram" => {
            let rec = v["recommendedGb"].as_u64().unwrap_or(0);
            let cur = v["currentRamGb"].as_u64();
            match cur {
                Some(c) => format!("atual {c} GB · recomendado {rec} GB"),
                None => format!("recomendado {rec} GB"),
            }
        }
        "set_minecraft_ram" => {
            let new_gb = v["newRamGb"].as_u64().unwrap_or(0);
            let warn = if v["launcherRunning"].as_bool() == Some(true) {
                " (feche o launcher aberto e aplique de novo)"
            } else {
                ""
            };
            match v["previousRamGb"].as_u64() {
                Some(prev) if prev != new_gb => format!("{prev} GB → {new_gb} GB salvo no launcher{warn}"),
                _ => format!("{new_gb} GB salvo no launcher{warn}"),
            }
        }
        "launch_modpack" => v["launcherLabel"].as_str().unwrap_or("aberto").to_string(),
        "inspect_modpack" => {
            let photos = v["photoCount"].as_u64().unwrap_or(0);
            let mods = v["mainModsCount"].as_u64().unwrap_or(0);
            if photos > 0 && mods > 0 {
                format!("{photos} foto(s) · {mods} mods principais")
            } else if photos > 0 {
                format!("{photos} foto(s)")
            } else if mods > 0 {
                format!("{mods} mods principais")
            } else {
                v["title"].as_str().unwrap_or("").to_string()
            }
        }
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
        "search_server_plugins" => format!("{} versão(ões) compatível(is)", v.as_array().map_or(0, Vec::len)),
        "install_server_plugin" => v["message"].as_str().unwrap_or("Plugin instalado").to_string(),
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
        "check_mods_security" => {
            let c = v["criticalCount"].as_u64().unwrap_or(0);
            let w = v["warningCount"].as_u64().unwrap_or(0);
            if c > 0 {
                format!("PERIGO: {c} mod(s) suspeito(s) de {}", v["scannedCount"])
            } else if w > 0 {
                format!("{} mod(s) sem vírus conhecido · {w} aviso(s)", v["scannedCount"])
            } else {
                format!("{} mod(s) verificados: tudo limpo", v["scannedCount"])
            }
        }
        "show_mod_map" => v["summary"].as_str().unwrap_or("").to_string(),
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
        "list_ftb_quests" | "read_quest_book" => format!("{} capítulo(s)", v["chapters"].as_array().map(|a| a.len()).unwrap_or(0)),
        "update_mods" => match v["updated"].as_u64() {
            Some(n) => format!("{n} mod(s) atualizado(s)"),
            None => format!("{} atualização(ões) disponível(is)", v["updates"].as_array().map(|a| a.len()).unwrap_or(0)),
        },
        "edit_quest" => v["changed"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default(),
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
