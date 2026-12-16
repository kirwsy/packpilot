# Modbot — how the original works (evidence sheet)

The original Modbot.exe is an Electron app; all of its logic lives in
`resources/app.asar` → `out/main/main.js` (JavaScript, not native code), so the
"addresses" below are line numbers in that file (app.asar sha256
0ccee8f7…b99, version 0.3.36). The native Modbot.exe is only the stock
Electron/Chromium shell. Nothing below was copied as code; the rebuild is
written from these notes.

## The native program (Modbot.exe), decompiled

Opened with core_target_open (sha256 3bd40268…f3a1, 235 MB PE x86_64, stripped).
Ghidra timed out on it (more than 28 734 s), so I used the built-in decompiler.

| Address | What it is | Evidence |
|---|---|---|
| 0x142f88a70 | `entry`: calls the security-cookie setup, then tail-calls 0x142f888fc | ev_1a5e9d2b… |
| 0x142f888fc | MSVC `__scrt_common_main_seh` (`mov ecx,1; call initialize_crt; … initterm`), which starts Electron's Chromium main | ev_50a1f501… |
| 0x14b3958bb / 0x14b3958c4 | strings `app.asar`, `default_app.asar`: Electron's package loader (no static references) | ev_952c2712…, ev_99ec9934… |
| 0x14b3f8103 | "Failed to locate a valid package to load (app, app.asar or default_app.asar)" | ev_952c2712… |
| file 0xb6c55f0 | Electron fuse wire v1: RunAsNode on, asar integrity validation OFF, OnlyLoadAppFromAsar OFF, file:// extra privileges on | ev_7f19796e… |

There are no strings for `modrinth`, `deepseek`, `MOD_PROVIDER` or `fabricmc`
in the native file (ev_952c2712…). Every rule Modbot follows (AI provider,
tools, limits) is JavaScript in `resources/app.asar`, read below. The rebuild is
a single native Rust program, so it needs no asar, fuses or Node runtime. That
also removes the original's weak fuse settings: nobody can run code as Node
through it or swap in an unchecked app.asar.

## The AI (what the person wants to replace)

| What | Original value | Source |
|---|---|---|
| Default provider | `MOD_PROVIDER` env, default `anthropic`; shipped app forces `proxy` (Modbot's paid Cloudflare worker `modbot-proxy.modbot.workers.dev`) | main.js:1151, 35310 |
| Proxy model | `deepseek-v4-flash` (also its "fast" model) | main.js:1156 |
| Direct DeepSeek | base `https://api.deepseek.com/anthropic`, model `deepseek-v4-flash` | main.js:1173-1186 |
| Direct Anthropic | `claude-sonnet-4-6`, fast `claude-haiku-4-5-20251001` | main.js:1188-1195 |
| Wire format | Anthropic Messages API (streamed), tools in Anthropic schema | main.js:31166 |
| Max agent iterations per message | 40 | main.js:30967 |
| max_tokens per call | 16384 | main.js:30980 |
| Malformed tool-JSON retries | 2 | main.js:30968 |
| Truncation recoveries | 3 | main.js:30981 |
| Paywall | HTTP 402 from proxy ⇒ "paywall" event (subscription) | main.js:31210 |

**Rebuild:** the person picks any provider in two ways:
1. **CLI providers (no API key needed, OpenBots-style):** connects directly to the user's own installed CLI tools (`ChatGPT` via `codex` / `@openai/codex`, `Claude` via `claude` / `@anthropic-ai/claude-code`, `Gemini (Antigravity)` via `agy` / Antigravity CLI, and `OpenCode` via `opencode` / `opencode-ai`). Modbot Livre detects installed versions and logged-in accounts in parallel (`agy --version` + `agy usage` for Antigravity), opens the CLI's own browser login flow on click, updates via `agy update` or `npm install -g <pkg>@latest` in the **Runtime** card, and runs non-interactive turns (`codex exec --skip-git-repo-check --sandbox read-only -o <tmp> -`, `claude -p --output-format text --no-session-persistence --tools ""`, `agy --output-format text --disable-slash-commands --print <prompt>`, `opencode run --pure -f <tmp>`) with a fenced ```` ```modbot_tool ```` JSON protocol so all 40-iteration agent tools work identically (`cli.rs`).
2. **API key / local AI tab:** OpenAI-compatible chat completions (OpenAI, DeepSeek, OpenRouter, Groq, Google Gemini, Mistral, xAI, Ollama, LM Studio, or any custom URL) or the Anthropic Messages API, with their own key and model name.

No proxy, no credits, no paywall. Unlimited agent iterations per message (original 40-step limit removed per user request; stoppable anytime via the UI Stop button); 16384 tokens for Anthropic; OpenAI-format leaves the limit to the server unless the person sets one.

## Tools the agent can call (names kept, behaviour re-implemented)

Defined at main.js:25617-26900, dispatched at main.js:29122.

| Tool | Behaviour | Source |
|---|---|---|
| detect_minecraft_path | Windows: `%APPDATA%\.minecraft`; macOS: `~/Library/Application Support/minecraft`; Linux: `~/.minecraft` or Flatpak path. Returns minecraftDir, modsDir, exists, launcherProfilesExists | main.js:607-625 |
| detect_mod_loaders | Scan `versions/`; folder names `fabric-loader-<loader>-<mc>`, `<mc>-forge-<v>`, `neoforge-<v>`; match launcher_profiles.json entries by lastVersionId; isolated if entry has a gameDir; modsDir/shaderpacksDir/resourcepacksDir under gameDir else shared `.minecraft/*` | main.js:1923-2105 |
| install_fabric_loader | Fabric meta `https://meta.fabricmc.net/v2/versions/loader/<mc>` → first `loader.stable==true`; profile JSON from `/versions/loader/<mc>/<loader>/profile/json` written to `versions/<id>/<id>.json`; back up launcher_profiles.json to `.bak`; add entry `{name:"fabric-loader-<mc>", type:"custom", lastVersionId:<id>, icon:"Furnace", gameDir:<mc>/modbot-profiles/<mc>}`; creates mods/, shaderpacks/, resourcepacks/ there. Refuses if launcher_profiles.json is missing | main.js:10413-10617 |
| list_installed_mods | `.jar` files in a folder | main.js:24131 |
| remove_mods | remove listed `.jar` basenames; report removed / notFound / errors. Packpilot change: files are never deleted, they move to `<game_dir>/.packpilot-backups/removed/<id>/` (see "Recoverable removals"), and the folder must be a real game's | main.js:25128, backup.rs `set_aside`, minecraft.rs `removal_block_reason` |
| restore_removed_files | Packpilot addition: lists a profile's removals, or puts one back (all or chosen files) | backup.rs `list_removals`, `restore_removal` |
| list/download/remove_shaderpack(s) | same, `.zip` in shaderpacks/ | main.js:25901-25951 |
| list/download/remove_resourcepack(s) | same, `.zip` in resourcepacks/ | main.js:25954-26004 |
| search_modrinth | `GET https://api.modrinth.com/v2/search`, facets `[[versions:<mc>],[project_type:<type>]]` + `[categories:<loader>]` for mod/modpack; default limit 10; loader REQUIRED for mods; strip noise words (forge, fabric, neoforge, quilt, minecraft, mc, mod, mods, version numbers; packs keep mc/mod words); if no hits, retry dropping words from the end | main.js:25333-25409 |
| get_mod_versions | `GET /project/<slug>/version?loaders=[..]&game_versions=[..]` (loader filter only for mod/modpack); primary file; non-embedded dependencies; newest 8 | main.js:13703-13736 |
| get_mod_details | project page incl. body, loaders, versions, client/server side | main.js:13586 |
| download_mod / download_shaderpack / download_resourcepack | resolve version id → primary file URL from Modrinth (never a URL from the model); sanitize to basename; write into destination folder. Packpilot addition for mods: refuses a build whose loaders / game_versions don't match the pack (quilt accepts fabric); a jar whose mod id is already in `mods/` is not added (`alreadyInstalled`) unless `replace_existing:true`, which moves the old jar to `.packpilot-backups/replaced-mods/`; result lists `requiredDependencies` | main.js:12894-12923, modrinth.rs `download_with` |
| import_mrpack | two-step (confirmed:false survey, then true); formatVersion 1, game minecraft; refuse quilt; exactly one loader; files need sha1+sha512, https hosts in {cdn.modrinth.com, github.com, raw.githubusercontent.com, gitlab.com}; no path traversal; skip env.client=="unsupported"; extract `overrides/` then `client-overrides/` (wins) — never server-overrides; profile in `modbot-profiles/<mc>-<packslug>` | main.js:12040-12470, 26044 |
| read_crash_report | newest `crash-reports/crash-*.txt` + tail of `logs/latest.log`, with ageMinutes | main.js:24697 |
| read_game_config / edit_game_config | list/read `options.txt`, `config/**` (TOML/JSON/properties/cfg/ini/txt/yml/snbt), `shaderpacks/*.txt` (max 131072 bytes); atomic verbatim find→replace (max 10 edits/call); saves `<file>.modbot-backup` on first edit | main.js:16970, 23799-23853 |
| read_shader_options / set_shader_options | scan `.glsl`/`.vsh`/`.fsh`/etc. and `shaders/lang/en_us.lang` inside `shaderpacks/<pack>.zip` for `#define` toggles & `[values]` choices; validate & write `shaderpacks/<pack>.txt` with backup | main.js:23855-24075 |
| read_mod_registry | scan `mods/*.jar` (+ vanilla jar if present) for `assets/<ns>/lang/en_us.json` (`item.*`/`block.*`/`entity.*`), `fabric.mod.json`/`mods.toml`, nested jars, and `data/<ns>/*` (structures, biomes, advancements, dimensions, item tags, loot tables); max 300 rows | main.js:17343-17556 |
| write_quests / list_quests | Odyssey Quests (Heracles, Modrinth `odyssey-quests` on 1.20.1 Fabric/Forge, `heracles-quests-unofficial` on 26.2 NeoForge): JSON in `config/heracles/quests/<folder>/mb_<chapter>_<id>.json`, `groups.txt`, `.modbot-quests.json`; max 12 chapters, 16 quests/call, 4 tasks, 3 rewards, 6 deps; DAG layout `col * 64`, `row * 40` | main.js:15340-15450, 17557-18563 |
| write_ftb_quests / list_ftb_quests | FTB Quests (MC 1.20.x `v2001` inline text & 1.21.x `v2101` `lang/en_us.snbt` + `{id, count}`): SNBT in `config/ftbquests/quests/chapters/mb_<slug>.snbt`, `data.snbt`, `chapter_groups.snbt`, `reward_tables/*.snbt`, `.modbot-ftbquests.json`; 16-char uppercase hex IDs; max 40 chapters, 24 quests/call, 10 sections. Packpilot additions: `append:true` adds to a chapter (max 96 quests/chapter, ids kept between rewrites); depends_on may name a pack quest's 16-char id; texts go to every lang file that has the key (en_us, pt_br, split `lang/<locale>/chapters/`); pack chapters are never overwritten | main.js:14821-15058, 20687-21100, 23727-23762, quests.rs `write_ftb_quests` |
| install_forge_loader / install_neoforge_loader | Forge (1.13+) & NeoForge (1.20.2+): downloads official installer jar from Maven, locates bundled Minecraft Java or JAVA_HOME/PATH, runs `java -jar <installer> --installClient <mc_dir>` (or writes Prism `mmc-pack.json`), creates isolated profile in `modbot-profiles/` | main.js:29837-29838, minecraft.rs `install_forge_or_neoforge` |
| check_modpack_health | scans `mods/*.jar` (including nested `META-INF/jars/` & `META-INF/jarjar/`), flags duplicates, missing required deps, declared `breaks`/incompatibilities, wrong-loader jars, shaders without Iris/Oculus, and suggests FPS mods (`Sodium`/`Embeddium`, `Lithium`, `FerriteCore`, `Entity Culling`, `ModernFix`, `ImmediatelyFast`) | health.rs `check_modpack_health` |
| export_mrpack | hashes `mods/`, `shaderpacks/`, `resourcepacks/` (SHA-1 + SHA-512), resolves Modrinth download URLs via `POST /v2/version_files`, bundles unmatched jars + `config/` (incl. quests) + `defaultconfigs/` into `overrides/` (skipping private/token files), writes standard formatVersion 1 `.mrpack` to Downloads | main.js:13868, export.rs `export_mrpack` |
| create_server_pack | filters client-only mods (`environment=="client"`, `clientSideOnly=true`, Modrinth `server_side=="unsupported"`, known visual/HUD mod list), copies `config/` + quests + optional world (with `Data.Player` separated into `playerdata/<owner_uuid>.dat`), downloads Fabric server launcher jar or Forge/NeoForge installer, writes `server.properties`, `eula.txt`, `iniciar-servidor.bat`/`.sh`, and guide | server.rs `create_server_pack` |
| Quest tree viewer ("Missões" tab) | loads Odyssey Quests (`config/heracles/quests/**/*.json` + `groups.txt`) and FTB Quests (`config/ftbquests/quests/chapters/*.snbt` + `lang/en_us.snbt`) into an interactive pan/zoom node graph with dependency arrows, side inspector, and one-click AI edit/translate prompts | quests.rs `load_quest_tree`, app.rs `quests_view` |
| Quick AI switcher, icon rail & effort | OpenBots-style chat picker popup anchored cleanly below/above the composer AI button, left provider icon rail (`Claude`, `ChatGPT`, `OpenCode`, `Gemini / Antigravity`, optional `★` favorites/API, and `+` Settings), 100% live model catalogs queried directly from each CLI and persisted in `cli_models_cache.json` for instant reopen (`claude` `initialize` control_response, `~/.codex/models_cache.json` / `codex app-server` `model/list`, `agy models`, `opencode models`) grouped with `Modelos anteriores` and live search, and a bottom `Esforço` selector adapting per model's real supported effort levels (`--effort` for Claude & Antigravity, `-c model_reasoning_effort=...` for Codex, `--variant` for OpenCode) | cli.rs, storage.rs `load_cli_models_cache`, app.rs `draw_ai_picker_popup` |
| Extra launcher auto-detection | Auto-detects instances from Official Launcher (incl. `.minecraft/modbot-profiles/*` fallback), Prism Launcher, Modrinth App (`ModrinthApp/profiles/*/profile.json` + `app.db`), and CurseForge App (both Overwolf/Standalone `MinecraftGameInstance.json` across custom drives and default `curseforge/minecraft/Instances/*/minecraftinstance.json`), deduplicated by `mods` path | minecraft.rs `detect_modrinth_app`, `detect_curseforge_from_registry`, `detect_curseforge` |
| Safe modpack deletion & local archive import | Safe 2-step modpack deletion (`survey_delete_modpack` / `delete_modpack` tool + `Excluir modpack` modal on Instalados): calculates MB freed, lists any worlds in `saves/`, refuses to delete shared `.minecraft` or root launcher dirs, cleans launcher registries (`.bak` backup on `launcher_profiles.json` / `MinecraftGameInstance.json`, best-effort `app.db` cleanup on Modrinth), and deletes the isolated instance. 1-click `Importar modpack…` button + `import_mrpack` `mrpack_path` installs local `.mrpack` (directly into Prism or Official with recommended RAM) or forwards CurseForge `.zip` (`manifest.json`) to Prism (`--import`). | minecraft.rs `survey_delete_modpack`, `delete_modpack`, `prism_import_archive`, modrinth.rs `import_local_modpack_archive`, app.rs `delete_pack_dialog` |
| Mod toggle, 1-click updater & snapshot backups | Toggle individual mods on/off without deleting (`.jar` ↔ `.jar.disabled`); 1-click Modrinth update check & apply via `POST /v2/version_files/update` (SHA-1 verified, automatic snapshot before updating); profile snapshot backups (`<game_dir>/.packpilot-backups/<id>.zip`, max 8 snapshots, saves `mods/` + `config/` + `options.txt`, never touches `saves/` worlds) with 1-click restore | minecraft.rs `toggle_mod_file`, updater.rs, backup.rs |
| Recoverable removals | Mods, shaders and resource packs removed by the AI or the `Remover` button move to `<game_dir>/.packpilot-backups/removed/<id>/` with a `removed.json` (time + source folder). The AI may only remove from the `mods` / `shaderpacks` / `resourcepacks` folder of a modpack, `.minecraft` or a server. Restoring (card `Arquivos removidos` on Saúde & RAM, or `restore_removed_files`) never overwrites a file, skips a mod already present in another version and a jar with critical malware signs. Kept at least 7 days; after that only the 20 newest stay | backup.rs, minecraft.rs `removal_block_reason`, `is_game_folder`, installed_page.rs `removed_files_card` |
| Chat file attachments & drag-and-drop | Drag-and-drop, click `+`, or press `Ctrl+V` (clipboard screenshot paste via Windows Forms STA / macOS osascript) in the composer to attach error screenshots (`.png`/`.jpg`/`.jpeg`/`.webp`), crash logs (`.txt`/`.log`), configs, or `.mrpack` files directly into chat. Images are persisted in `attachments/`, previewed as thumbnails in the composer and user bubble (click-to-zoom lightbox), and sent multimodally to OpenAI (`image_url` data URI), Anthropic (`image` base64), Codex (`-i`), OpenCode (`-f`), Claude CLI (`stream-json` base64 `image` block), and Antigravity CLI (`<attached_image path="..."/>` read via built-in viewer). | storage.rs `persist_image_attachment`, `encode_image_for_ai`, ai.rs, cli.rs, app.rs `attach_path`, `grab_clipboard_image`, `composer`, `send` |
| get_system_specs | OS, CPU model + cores, RAM MB, GPUs (Windows: `Get-CimInstance Win32_VideoController`, VRAM capped below 4 GB reading) | main.js:13739-13830 |

Left out of the rebuild (they need Modbot's own servers or bundled tools):
port_mod / port_status / install_port (paid port service), share_pack (modbot.gg
links), screenshot vision compare, billing. CurseForge downloads are back in a
different form (see below): through the official CurseForge API with the person's own
free key, instead of Modbot's bundled Prism driver.

| New tool (Packpilot) | Behaviour | Source |
|---|---|---|
| check_mods_security {modsDir} | Static safety check of every .jar (never runs them) + Modrinth SHA-1 match | security.rs |
| show_mod_map {modsDir} | Who-needs-who graph: mods, libraries, missing deps, any-version conflicts | modmap.rs |
| search_curseforge {query, mcVersion, loader, projectType, limit} | CurseForge API v1 `/v1/mods/search` (gameId 432; classId 6 mods, 4471 modpacks, 12 resource packs, 6552 shaders), each hit with listing safety warnings | curseforge.rs |
| install_curseforge_mod {modId, mcVersion, loader, destinationDir} | Newest release file for version+loader, SHA-1 checked, safety-scanned, required deps followed 2 levels; refuses listings with critical warnings | curseforge.rs `install_with_deps` |

## Mod safety check (new in Packpilot)

Answer to the 2023 Fractureiser incident and the CurseForge clone/leak wave. Nothing is
executed; each .jar is opened as a zip and read.

- Every entry up to 512 KB is read; nested jars (jar-in-jar) up to 16 MB are opened one
  level deep. Jars are scanned in parallel (one worker per CPU thread, 1-12).
- Critical (download blocked / red): known Fractureiser files and strings
  (`dev/neko/nekoclient`, `Utility.class` loader pattern, its known C2 addresses);
  Windows scripts inside a jar (.ps1 .vbs .scr .hta); browser/Discord/wallet secret paths
  (Chrome "Login Data", Discord leveldb, Exodus wallet), autostart (`CurrentVersion\Run`,
  Startup folder); one class that reads the launcher account file AND sends data out;
  one class that runs cmd/PowerShell AND downloads from a URL.
- Warning (yellow, still installable): Discord/Telegram webhooks (chat mods use them),
  account files alone, cmd/PowerShell alone, .exe/.bat/.cmd inside, URLClassLoader with
  a web address.
- Combinations are only counted inside the same class file, so big mods with networking
  in one place and process code in another are not flagged.
- Modrinth match: SHA-1 sent to `POST /v2/version_files`; identical files are shown as
  "Oficial". Each flagged file gets a VirusTotal link (`virustotal.com/gui/file/<sha256>`)
  and a Remove button.
- Every Modrinth and CurseForge download is scanned before it is kept; Critical files are
  deleted at once.
- CurseForge listing warnings (impostor check): same name/slug as a popular mod (Sodium,
  JEI, Create, OptiFine, Iris, …) by a different author with fewer than 5000 downloads
  is Critical (Install is disabled); fewer than 250 downloads is a Warning.
- Real packs: Prominence II (447 mods) 0 critical / 1 legit warning, 396 identical to
  Modrinth; Reclamation (166) 0 critical / 4 legit warnings. ~13 s on 450 mods.

## Mod map (new in Packpilot)

- Built from each jar's fabric.mod.json `depends` (Fabric/Quilt) or mods.toml
  `[[dependencies]]` mandatory entries (Forge/NeoForge) — the pack's dominant loader picks
  which list a multi-loader jar uses. `fabric-*` module ids count as Fabric API; ids a jar
  carries inside itself are skipped; disabled jars draw no lines.
- Conflicts: only `breaks`/`incompatible` for any version (`*`, empty, `[0,)`); ranged
  breaks are not drawn (they are usually about old versions).
- Library = known library id, or needed by 2+ mods while needing at most 1 itself (green);
  missing = red with a ring on the mod that needs it. Layout: Fruchterman–Reingold,
  220 iterations (120 above 300 nodes).
- Labels shown for the selected mod and its neighbours, search matches, missing nodes,
  mods used by 6+ others (2+ in maps of up to 150 nodes), or everything at zoom ≥ 1.15.

## Update notice (new in Packpilot)

- On start (not in screenshots) `GET api.github.com/repos/kirwsy/packpilot/releases/latest`;
  semver compare against the running version; a green bar offers the Windows/Mac asset
  and the release notes. ✖ remembers that release and hides it.

## Installed page extras (new in Packpilot)

- Modrinth App packs: the current Modrinth App keeps no profile.json; the pack's
  Minecraft version, loader and loader version live in its `app.db`
  (`instances.applied_content_set_id` -> `instance_content_sets.game_version / loader /
  loader_version`). Packpilot opens it read-only and falls back to it.
- One-click update: SHA-1 of every active .jar -> `POST /v2/version_files` (current) and
  `POST /v2/version_files/update` (newest for the pack's loader + game version). A result
  whose version number or publish date is older than the installed one is skipped (seen
  on a real 461-mod pack: 4.0.8 -> 4.0.1 was offered). A snapshot backup is taken first.
- Mod on/off: `name.jar` <-> `name.jar.disabled`; snapshots keep the newest 8.

## Porting a whole modpack (new in Modbot Livre)

The original's "Ports" tab (renderer `ports-tab`; main.js `portMod`@13231,
`portStatus`@13321, `installPortJar`@13398, `portsBaseUrl`@13146) sends single
mod jars to Modbot's paid server to be recompiled. That can't be rebuilt without
their server, so Modbot Livre ports the **whole pack** a different way, using
only Modrinth:

| Step | Rule | Where |
|---|---|---|
| Find the pack | a profile's gameDir, a Prism instance (`mmc-pack.json`, game files in `.minecraft`/`minecraft`), a CurseForge instance (`minecraftinstance.json` → `gameVersion`, `baseModLoader.name`), or any folder with `mods/` | port.rs `resolve_source` |
| Know each mod | SHA-1 of every `mods/*.jar` → `POST /v2/version_files {hashes, algorithm:"sha1"}` (200 per call); `.jar.disabled` files are listed, not ported | port.rs `build_plan` |
| Old loader / version | from the launcher records; else the most common loader / game version among the recognised mods (ties: neoforge, forge, fabric, quilt). Quilt packs port to Fabric | port.rs `most_common` |
| New build | `POST /v2/version_files/update {hashes, algorithm, loaders:[L], game_versions:[V]}`; a beta/alpha answer is swapped for the newest `release` of that project when one exists | port.rs `build_plan` |
| New profile | Fabric: same as install_fabric_loader with a pack name. Forge/NeoForge on the official launcher: a new launcher entry reusing a version already installed for V (else the person runs the installer once). Prism: an instance with `net.minecraftforge` (promotions_slim.json, recommended then latest) or `net.neoforged` (newest release whose number starts with the game version, 1.21.1 → `21.1.`) | minecraft.rs `create_pack_profile` |
| Mods | primary file of each new build, only from the Modrinth file hosts, SHA-1 checked; then every *required* dependency the new builds have that the pack didn't | port.rs `port` |
| Copied | `config/` and `defaultconfigs/` (unless copy_config is false), `options.txt`, `resourcepacks/`, `shaderpacks/`, the chosen `saves/<world>` folders (never `session.lock`, never overwriting; a clash gets " (2)") | port.rs `copy_tree` |
| Safety | the original folder is only read; worlds never go to an older version; a report `porte-modbot-livre.txt` is written in the new profile | port.rs |

Two tools: `check_modpack_port` (survey, changes nothing) and `port_modpack`
(confirmed:true after the person's OK). Tested on scratch folders: a 1.20.1
Fabric pack (Fabric API, Sodium, Lithium, one unknown jar, two worlds) ported to
1.21.1 Fabric (official launcher) and to 1.21.1 NeoForge (Prism, NeoForge
21.1.268); the unknown jar and Fabric API (for NeoForge) were reported as not
ported.

## Sharing a world with friends (new in Modbot Livre)

Available both directly in the **Portar → Mandar mundo para amigos** sub-tab (no
AI call needed) and as the AI tool `share_world`:

| Step | Rule | Where |
|---|---|---|
| Pack / Minecraft folder | Any profile gameDir, Prism/CurseForge instance, or folder with `saves/` (works for modded packs and vanilla Minecraft) | port.rs `resolve_source_flex` |
| Separate characters | Read gzipped NBT `level.dat`; remove `Data.Player` from the copy's `level.dat` and write it as `playerdata/<owner_uuid>.dat` (root compound `""`), replacing any stale owner `.dat`/`.dat_old`. Owner UUID comes from `Data.Player.UUID` (IntArray, 1.16+) or `UUIDMost`/`UUIDLeast` (Longs, ≤1.15.2), falling back to launcher account records (id and name only; tokens untouched). All other `playerdata/*.dat`, `advancements/`, and `stats/` files stay intact. | nbt.rs, share.rs `share_world` |
| Files skipped | `session.lock` (locked while open) and `level.dat_old` (still holds `Data.Player`, which would undo character separation if restored) | share.rs `SKIP` |
| Archive & guide | Writes `<world> - para amigos.zip` (with ` (2)` on clash) into Downloads, containing `<world>/`, optional `mods do pack/`, and `COMO USAR - LEIA PRIMEIRO.txt` (UTF-8 BOM + CRLF for Windows Notepad) with `saves` folder paths for Official/Prism/CurseForge/Mac/Linux, version & mod list, LAN & e4mc/Essential hosting steps, and character-separation notes. Original world is never modified. | share.rs `share_world`, `guide_text` |

## Prompt notes kept

- Version picker note: "The user pre-selected Minecraft X and the Y loader in
  the app's dropdowns… do NOT ask which version or loader" (main.js:30829).
- Mode picker options (8 modes): Auto, Mods, Modpack, Custom pack, Shaders,
  Resource packs, Settings & configs, Fix a crash (index-Czwp2Ke3.js:60622-60655,
  main.js:30913-30951).
- Behaviour rules (main.js:29820-29900): one question per turn max, never
  name tools, plain words for casual players, don't search before install is
  possible, retry empty searches with shorter queries / slug guesses, install
  required dependencies, Iris + Sodium needed for shaders.

## UI (renderer CSS/JS)

- Accent green `#4d8c2a` (light) / `#6aaf3e` (dark); backgrounds `#ffffff` /
  `#161616`, soft `#f7f7f7` / `#1f1f1f`, borders `#ececec` / `#353535`
  (index-DagUvW3i.css lines 41-123).
- Composer placeholder "Tell me what mods you want…"; sidebar "New chat",
  "Installed", "Settings"; version dropdown fallback list 1.21.4, 1.21.3,
  1.21.1, 1.20.6, 1.20.4, 1.20.1, 1.19.4, 1.19.2, 1.18.2, 1.16.5
  (index-Czwp2Ke3.js:59058).

## Hosting servers (the "Servidor" page; new in Packpilot)

The original only builds a server folder to hand to a hosting company. Packpilot also
runs servers on the person's own Windows PC or Mac, like a small control panel.

| What | How | Where |
|---|---|---|
| Play without a server | Installs e4mc (Modrinth, server-only/client-optional) + required deps into the chosen profile; the host uses "Open to LAN" and shares the `*.e4mc.link` address. Friends need only the same pack. | hosting.rs `install_lan_mod` |
| Create a server | From a played profile (client-only mods removed, optional world), a Modrinth modpack (newest `.mrpack`, server-side files + `overrides/` + `server-overrides/`), a `.mrpack` file, or blank vanilla/Fabric/Forge/NeoForge. Folder in Documents/Packpilot Servidores, settings in `packpilot-server.json`. | hosting.rs `create_server`, modrinth.rs `install_mrpack_server`, server.rs `write_runtime` |
| Run directly | Right Java per version (21 for ≥1.20.5, 17 for 1.17–1.20.4, 8 older, 25 for 26.x — estimated) found on the computer or downloaded once (Eclipse Temurin JRE). Forge/NeoForge installer runs on first start, then `@user_jvm_args.txt @…/win_args.txt` (or `unix_args.txt`) `nogui`. G1GC flags, `-Xmx` = chosen RAM. | hosting.rs `ensure_java`, `run_native_once` |
| Run with Docker | `docker-compose.yml` with `itzg/minecraft-server:java{N}`, `restart: unless-stopped`, folder mounted at `/data`, chosen port → 25565. Commands via `mc-send-to-console`. Docker servers keep running when the app closes and are re-attached at start. | hosting.rs `compose_yaml`, `run_docker_once` |
| Control | Live console (3000 lines), online on "Done (… help", players from joined/left/`list`, hints for port in use, out of memory, EULA, wrong Java, missing mods. Stop = `stop` then 60 s grace then forced close. Auto-restart after a crash only when it had run ≥60 s, max 5 times. Keeps the computer awake while on. | hosting.rs `parse_line`, `supervise`, `stop_server` |
| Settings | RAM, port, MOTD, max players, difficulty, game mode, view distance, PvP, whitelist, online-mode (edits `server.properties` keeping other lines), auto-restart, start with the app, open router port on start (UPnP), friends' address, open Packpilot with the computer (Run key / LaunchAgent). | hosting.rs `edit_settings`, `set_launch_at_login` |
| Closing the app | If a server runs directly, the close is cancelled and the person chooses "Minimizar (servidor continua)" or "Desligar e fechar" (saves first). | server_page.rs `srv_close_guard` |
| Connection | Local IP, router IP (UPnP or routing table), router WAN IP vs public IP (ipify) → `router_ok`, `cgnat` (100.64/10, private, or different) or `unknown`. Router first: UPnP port mapping (permanent, else 7 days) or a filled-in step-by-step with DHCP reservation; Windows firewall rule (elevated `netsh`); outside test via mcsrvstat.us; Playit official installer (signed .msi / .pkg) when CGNAT. | net.rs, hosting.rs `install_playit` |
| AI tools | `list_servers`, `create_server`, `server_status`, `control_server`, `edit_server_settings`, `check_network`, `open_router_port`, `allow_firewall`, `test_server_reachable`, `install_lan_mod`, `setup_playit`; the prompt orders router first, Playit on CGNAT, EULA only with the person's OK. | tools.rs, agent.rs |

Verified on this PC: a blank Fabric 1.21.1 server was created, came online in 10.4 s,
answered `list`, saved and stopped cleanly; e4mc 6.2.3 + Fabric API installed for 1.21.1;
the connection check found the router (UPnP off, so the manual guide is shown).

## Modpack photos & contents inspection (new in Packpilot)

| What | How | Where |
|---|---|---|
| Modrinth gallery & body photos | `GET /v2/project/{slug}` returns `gallery` (`url` `_350.webp`, `raw_url`, `title`, `description`, `featured`, `ordering`) plus `icon_url`. If `gallery` is empty, falls back to `![alt](url)` / `<img src="url">` image links in `body` (skipping badge hosts like `shields.io`). | modrinth.rs `extract_gallery_photos`, `details_with_preview` |
| Modpack contents inspection (`inspect_modpack`) | Resolves Modrinth modpacks, attached `.mrpack` files, local installed profiles (`game_dir`), or CurseForge modpacks (`curseforge_id`). For `.mrpack`, reads `modrinth.index.json` + `overrides/` / `client-overrides/`, extracts Modrinth project IDs from CDN download URLs (`cdn.modrinth.com/data/<id>/...`), and calls bulk `GET /v2/projects?ids=[...]` (chunks of 100) to classify main mods, libraries, shaders, resource packs, quests (`ftbquests`, `heracles`, `betterquesting`), KubeJS scripts, datapacks, and worlds. For local folders, uses jar metadata + `POST /v2/version_files` + `profile.json` linked project lookup. | modrinth.rs `inspect_modpack`, `inspect_mrpack_file`, `inspect_local_modpack`, curseforge.rs `inspect_modpack`, tools.rs |
| In-chat visual card & lightbox | `Item::ModpackCard(ModpackPreview)` renders the modpack header, horizontal photo strip (`224x126` cover thumbnails fetched asynchronously over HTTPS with `image` png/webp/jpeg), click-to-zoom lightbox (`raw_url` full image, `<` / `>` navigation, Esc/backdrop close), summary pills, and an expandable/filterable full contents list. Standalone markdown images `![alt](url)` in assistant replies also render as clickable thumbnails. | storage.rs `ModpackPreview`, app.rs `draw_modpack_card`, `draw_lightbox`, `markdown_with_images` |

## Minecraft client RAM recommendation & persistence (new in Packpilot)

| What | How | Where |
|---|---|---|
| Base modpack RAM | Mod count tiers: `0-25` → 4 GB, `26-80` → 6 GB, `81-160` → 8 GB, `161-260` → 10 GB, `261+` → 12 GB, taking `max` with any explicit RAM hint parsed from the modpack description (`parse_recommended_ram_hint`). | minecraft.rs `recommend_profile_ram`, `parse_recommended_ram_hint` |
| Shader & HD texture bonus | Standard shaders (Complementary, BSL, Sildur's, etc.) add `+2 GB`; heavy/PBR/ray-traced shaders (SEUS PTGI, Bliss, Kappa, Continuum, Rethinking Voxels, Photon, etc.) add `+4 GB`; HD/PBR resource packs add `+1` to `+2 GB`. Clamped safely to the PC's physical RAM (`safe_client_ram_max_gb`, leaving ≥4 GB for the OS, max 16 GB). | minecraft.rs `classify_shader_name`, `recommend_profile_ram`, `safe_client_ram_max_gb` |
| Launcher persistence | Saves directly to the profile's launcher config so the next launch opens with the new RAM: Official Launcher (`launcher_profiles.json` `javaArgs` `-Xmx<N>G` with `.bak` backup), Prism Launcher (`instance.cfg` `OverrideMemory=true` + `MaxMemAlloc`/`MinMemAlloc`), CurseForge App (`minecraftinstance.json` `isMemoryOverride=true` + `allocatedMemory`), Modrinth App (`profile.json` or `app.db` `settings.mc_memory_max`). Auto-applied on `import_mrpack`, available via `recommend_minecraft_ram` / `set_minecraft_ram` AI tools and 1-click bar in Instalados. | minecraft.rs `read_profile_ram_mb`, `set_profile_ram`, modrinth.rs `import_mrpack_with_preview`, tools.rs, app.rs |
| Launching modpacks via chosen launcher | `detect_installed_launchers` finds Official Minecraft Launcher (Win32 exe or Microsoft Store `shell:AppsFolder\Microsoft.4297127D64EC6_*!Minecraft`), Prism Launcher (`prismlauncher.exe --launch <instance>` for direct launch), Modrinth App, and CurseForge (standalone or Overwolf `-launchapp`). When launching a modpack from another launcher in Prism, `provision_prism_instance` automatically creates/syncs the Prism instance (`mmc-pack.json`, `instance.cfg` with RAM, and incremental sync of `mods/`, `shaderpacks/`, `resourcepacks/`, `config/`, `defaultconfigs/`, `kubejs/`, `datapacks/`, `options.txt`, and `saves/` skipping `session.lock` and existing worlds) before calling `--launch`. When launching in Official Launcher, `ensure_official_profile_for_launch` registers the profile pointing to `gameDir` (installing Fabric/Forge/NeoForge metadata if missing), sets RAM, and bumps `lastUsed`. | minecraft.rs `detect_installed_launchers`, `provision_prism_instance`, `ensure_official_profile_for_launch`, `launch_profile_with_hints`, tools.rs, app.rs |

## Bearman Mod Calendar live sync (new in Packpilot)

Live synchronization with `https://romanbearman.com/` requested by the user ("aba de calendário sincronizada mostrando mods novos também").

| What | How | Where |
|---|---|---|
| Live calendar feed | `GET https://romanbearman.com/api/calendar-feed` (POST fallback >5500 chars) with `from` (7-day rolling window, default `today - 6` through `today`), `q`, `sort` (`default`, `downloads-desc`, `downloads-asc`, `title-asc`, `title-desc`), `kinds` (`Mod`, `Modpack`, `Shader`, `Resource pack`, `Data pack`, `World`, `Plugin`), `types` (`release`, `update`, `upcoming`), `categories` (Bearman slugs), `featured`, `savedOnly` + `savedIds`, `fillEmpty=1`, `refresh=1`, plus per-day cursor pagination (`day` + `cursor`, 20 items/page). | calendar.rs `fetch_feed`, `fetch_day_page` |
| Global search & project details | `GET /api/search?q=<q>&stage=live&limit=12&offset=0`, `GET /api/project?id=<id>`, and `GET /api/versions?id=<id>` (HTML description cleaned to readable text/bullets; Modrinth + CurseForge icons/media resolved including relative `./media/...` paths). | calendar.rs `search_projects`, `fetch_project_detail`, `strip_html_to_text` |
| Calendar UI tab & Home new-mods strip | Sidebar tab **Calendário** (`View::Calendar`) with preset modes (**Todos os eventos**, **Novos mods**, **Lançamentos**, **Atualizações**, **Em breve**, **Salvos**), 7-day selector strip with daily counts, **Só Modrinth** toggle, **Lista** (responsive card grid) and **Semana** (Bearman side-by-side vertical day columns) views, display-ordered lazy async icon loading, local bookmarks (`calendar_saved.json`), offline cache (`calendar_cache.json`), in-app detail modal with categories, license, versions and 1-click **Instalar com minha IA**. Home screen also shows a **Novos mods da semana** strip below Popular mods. | app/calendar_page.rs, app/shell.rs, app.rs |
| AI agent tool | `browse_mod_calendar` lets the user's AI query newly launched mods and daily updates from `romanbearman.com` directly in chat (documented in `system_prompt`). | calendar.rs `agent_tool_browse_calendar`, tools.rs, agent.rs |

## Keyless CurseForge integration & Modpack icons (new in Packpilot)

| What | How | Where |
|---|---|---|
| Keyless CurseForge catalogue & downloads | Connects to CurseForge with ZERO API key using public catalogues (`romanbearman.com/api/search`, `/api/project`, `/api/versions` + `api.cfwidget.com/<id>`) and CurseForge's public file CDN (`mediafilez.forgecdn.net/files/{id/1000}/{id%1000}/{filename}`, fallback `edge.forgecdn.net`). Supports `search_curseforge`, `get_curseforge_files`, `install_curseforge_mod`, `install_curseforge_modpack`, `inspect_modpack` (`curseforge_id`), and 1-click local CurseForge `.zip` import (`manifest.json` + `overrides/`), running `security::scan_jar` and clone/impostor checks on every install. | curseforge.rs, tools.rs, modrinth.rs, security.rs, agent.rs |
| Modpack & loader icons | Resolves real modpack artwork (local `.packpilot-icon.png` / `icon.png` / `pack.png`, CurseForge `minecraftinstance.json`, Modrinth `profile.json`, Prism `instance.cfg` `iconKey`, disk cache `pack_icons_cache/`, and keyless CurseForge/Modrinth lookup) and draws crisp rounded-square artwork or vector loader emblems (NeoForge fox, Fabric scroll, Forge anvil, Quilt tiles, Minecraft block) in the Sidebar, Instalados bar, and Pack Chat header. | mod_icons.rs `spawn_pack_icons_loader`, app/shell.rs `draw_pack_icon`, app.rs, app/pack_chat.rs |
| Modbot-style tabbed Instalados layout | Pinned compact pack header (icon, title, loader/MC/mods subtitle, Play, Pack Chat toggle, and Opções menu) + segmented tab bar with live counts (`Mods`, `Shaders`, `Texturas`, `Missões`, `Mapa`, `Saúde & RAM`) + `Atualizar`, O(visible) virtualized `ScrollArea::show_rows` for Mods/ResourcePacks, background quest count preload, and responsive 2-column / stacked quest split. | app/installed_page.rs, app.rs |
