use super::*;

pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').chars().take(40).collect()
}

pub fn latest_stable_fabric(mc_version: &str) -> Result<String, String> {
    let v = http::get_json(&format!("{FABRIC_META}/versions/loader/{}", http::url_encode(mc_version))).map_err(|e| format!("Fabric's server answered: {e}"))?;
    v.as_array()
        .and_then(|a| a.iter().find(|e| e["loader"]["stable"].as_bool() == Some(true)))
        .and_then(|e| e["loader"]["version"].as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| format!("No stable Fabric loader is available for Minecraft {mc_version}."))
}

pub fn latest_fabric_installer() -> Result<String, String> {
    let v = http::get_json(&format!("{FABRIC_META}/versions/installer")).map_err(|e| format!("Fabric's server answered: {e}"))?;
    v.as_array()
        .and_then(|a| a.iter().find(|e| e["stable"].as_bool() == Some(true)).or_else(|| a.first()))
        .and_then(|e| e["version"].as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| "Could not find a Fabric installer version.".to_string())
}

pub(super) fn now_iso() -> String {
    // Seconds precision is enough for the launcher's "created" field.
    let secs = crate::storage::now_secs() as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", rem / 3600, (rem % 3600) / 60, rem % 60)
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub(super) fn atomic_write(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("modbot-tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Install Fabric for a Minecraft version (main.js:10414 behaviour).
pub fn install_fabric(env: &Env, mc_version: &str, pack_name: Option<&str>, loader_version: Option<&str>) -> Value {
    let mc_version = mc_version.trim();
    if mc_version.is_empty() {
        return json!({"success": false, "error": "mc_version is required."});
    }
    let tag = pack_name.map(slug).filter(|t| !t.is_empty());
    let loader = match loader_version {
        Some(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => match latest_stable_fabric(mc_version) {
            Ok(v) => v,
            Err(e) => return json!({"success": false, "error": e}),
        },
    };
    match env {
        Env::Official { mc_dir } => install_fabric_official(mc_dir, mc_version, &loader, tag.as_deref(), pack_name),
        Env::Prism { instances_dir, .. } => install_fabric_prism(instances_dir, mc_version, &loader, tag.as_deref(), pack_name),
    }
}

fn install_fabric_official(mc: &Path, mc_version: &str, loader: &str, tag: Option<&str>, pack_name: Option<&str>) -> Value {
    let lp_path = mc.join("launcher_profiles.json");
    let Ok(raw) = std::fs::read_to_string(&lp_path) else {
        return json!({"success": false, "error": "launcher_profiles.json not found. The user needs to open the Minecraft Launcher and play vanilla once first."});
    };
    let mut lp: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => return json!({"success": false, "error": format!("Could not read launcher_profiles.json ({e}). Left it untouched.")}),
    };
    if !lp["profiles"].is_object() {
        return json!({"success": false, "error": "launcher_profiles.json has no 'profiles' object. Left it untouched."});
    }
    let url = format!("{FABRIC_META}/versions/loader/{}/{}/profile/json", http::url_encode(mc_version), http::url_encode(loader));
    let body = match http::get_text(&url) {
        Ok(b) => b,
        Err(e) => return json!({"success": false, "error": format!("Fabric's server answered: {e}")}),
    };
    let id = match serde_json::from_str::<Value>(&body).ok().and_then(|v| v["id"].as_str().map(|s| s.to_string())) {
        Some(id) if !id.is_empty() => id,
        _ => return json!({"success": false, "error": "Fabric's profile had no id."}),
    };
    let game_dir = mc.join(MANAGED_DIRNAME).join(match tag {
        Some(t) => format!("{mc_version}-{t}"),
        None => mc_version.to_string(),
    });
    for sub in ["mods", "shaderpacks", "resourcepacks"] {
        if let Err(e) = std::fs::create_dir_all(game_dir.join(sub)) {
            return json!({"success": false, "error": format!("Could not create the profile folders: {e}")});
        }
    }
    let vdir = mc.join("versions").join(&id);
    if let Err(e) = std::fs::create_dir_all(&vdir).map_err(|e| e.to_string()).and_then(|_| atomic_write(&vdir.join(format!("{id}.json")), &body)) {
        return json!({"success": false, "error": format!("Could not write the Fabric profile: {e}")});
    }
    if let Err(e) = std::fs::copy(&lp_path, mc.join("launcher_profiles.json.bak")) {
        return json!({"success": false, "error": format!("Could not back up launcher_profiles.json: {e}")});
    }
    let key = match tag {
        Some(t) => format!("{id}-{t}"),
        None => id.clone(),
    };
    let profiles = lp["profiles"].as_object_mut().unwrap();
    let already = profiles.contains_key(&key);
    let mut final_game_dir = game_dir.clone();
    if already {
        let existing = profiles.get_mut(&key).unwrap();
        match existing["gameDir"].as_str() {
            Some(g) if usable_game_dir(g) => final_game_dir = PathBuf::from(g),
            _ => existing["gameDir"] = json!(s(&game_dir)),
        }
        existing["lastVersionId"] = json!(id);
    } else {
        profiles.insert(
            key.clone(),
            json!({
                "name": match pack_name { Some(p) if tag.is_some() => p.to_string(), _ => format!("fabric-loader-{mc_version}") },
                "type": "custom",
                "created": now_iso(),
                "lastUsed": "1970-01-01T00:00:00.000Z",
                "lastVersionId": id,
                "icon": "Furnace",
                "gameDir": s(&game_dir),
            }),
        );
    }
    let text = serde_json::to_string_pretty(&lp).unwrap_or_default() + "\n";
    if let Err(e) = atomic_write(&lp_path, &text) {
        return json!({"success": false, "error": format!("Could not update launcher_profiles.json: {e}")});
    }
    json!({
        "success": true,
        "launcher": "official",
        "profileName": id,
        "launcherEntryKey": key,
        "loaderVersion": loader,
        "gameDir": s(&final_game_dir),
        "modsDir": s(&final_game_dir.join("mods")),
        "shaderpacksDir": s(&final_game_dir.join("shaderpacks")),
        "resourcepacksDir": s(&final_game_dir.join("resourcepacks")),
        "isolated": true,
        "alreadyExisted": already,
        "nextStep": "Tell the user to restart the Minecraft Launcher and pick this profile.",
    })
}

fn install_fabric_prism(instances: &Path, mc_version: &str, loader: &str, tag: Option<&str>, pack_name: Option<&str>) -> Value {
    let folder = match tag {
        Some(t) => format!("{t}-{mc_version}"),
        None => format!("fabric-{mc_version}"),
    };
    let inst = instances.join(&folder);
    let gd = inst.join(".minecraft");
    let already = inst.join("mmc-pack.json").exists();
    for sub in ["mods", "shaderpacks", "resourcepacks"] {
        if let Err(e) = std::fs::create_dir_all(gd.join(sub)) {
            return json!({"success": false, "error": format!("Could not create the instance folders: {e}")});
        }
    }
    if !already {
        let display = pack_name.map(|p| p.to_string()).unwrap_or_else(|| format!("Fabric {mc_version}"));
        let cfg = format!("[General]\nConfigVersion=1.2\nInstanceType=OneSix\nname={display}\niconKey=default\n");
        let pack = json!({
            "components": [
                {"uid": "net.minecraft", "version": mc_version, "important": true},
                {"uid": "net.fabricmc.intermediary", "version": mc_version, "dependencyOnly": true},
                {"uid": "net.fabricmc.fabric-loader", "version": loader}
            ],
            "formatVersion": 1
        });
        if let Err(e) = atomic_write(&inst.join("instance.cfg"), &cfg).and_then(|_| atomic_write(&inst.join("mmc-pack.json"), &serde_json::to_string_pretty(&pack).unwrap_or_default())) {
            return json!({"success": false, "error": format!("Could not write the Prism instance: {e}")});
        }
    }
    json!({
        "success": true,
        "launcher": "prism",
        "profileName": folder,
        "loaderVersion": loader,
        "gameDir": s(&gd),
        "modsDir": s(&gd.join("mods")),
        "shaderpacksDir": s(&gd.join("shaderpacks")),
        "resourcepacksDir": s(&gd.join("resourcepacks")),
        "isolated": true,
        "alreadyExisted": already,
        "nextStep": "The instance appears in Prism Launcher (restart Prism if it was open).",
    })
}

/// Find a usable Java executable (preferring Minecraft's own bundled Java 21 / 17 runtime,
/// then JAVA_HOME, then `java` on PATH).
pub fn find_java() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = vec![];
    #[cfg(target_os = "windows")]
    {
        let bin = "bin\\java.exe";
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let rt_root = PathBuf::from(&local)
                .join("Packages\\Microsoft.4297127D64EC6_8wekyb3d8bbwe\\LocalCache\\Local\\runtime");
            for rt in ["java-runtime-delta", "java-runtime-gamma", "java-runtime-beta", "java-runtime-alpha"] {
                candidates.push(rt_root.join(rt).join("windows-x64").join(rt).join(bin));
            }
        }
        for prog in ["C:\\Program Files (x86)\\Minecraft Launcher\\runtime", "C:\\Program Files\\Minecraft Launcher\\runtime"] {
            let rt_root = PathBuf::from(prog);
            for rt in ["java-runtime-delta", "java-runtime-gamma", "java-runtime-beta", "java-runtime-alpha"] {
                candidates.push(rt_root.join(rt).join("windows-x64").join(rt).join(bin));
            }
        }
        if let Ok(jh) = std::env::var("JAVA_HOME") {
            candidates.push(PathBuf::from(jh).join(bin));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(jh) = std::env::var("JAVA_HOME") {
            candidates.push(PathBuf::from(jh).join("bin/java"));
        }
        if let Some(home) = dirs::home_dir() {
            let mac_rt = home.join("Library/Application Support/minecraft/runtime");
            for rt in ["java-runtime-delta", "java-runtime-gamma"] {
                candidates.push(mac_rt.join(rt).join("mac-os-arm64").join(rt).join("jre.bundle/Contents/Home/bin/java"));
                candidates.push(mac_rt.join(rt).join("mac-os").join(rt).join("jre.bundle/Contents/Home/bin/java"));
            }
        }
    }
    for c in candidates {
        if c.is_file() {
            return Some(c);
        }
    }
    // Fall back to `java` on PATH
    let probe = if cfg!(target_os = "windows") { "java.exe" } else { "java" };
    let mut cmd = std::process::Command::new(probe);
    cmd.arg("-version");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    if cmd.output().map(|o| o.status.success()).unwrap_or(false) {
        return Some(PathBuf::from(probe));
    }
    None
}

/// Download URL for the official Forge or NeoForge installer `.jar`.
pub fn loader_installer_url(loader: &str, mc_version: &str, loader_ver: &str) -> Result<String, String> {
    match loader {
        "neoforge" => Ok(format!(
            "https://maven.neoforged.net/releases/net/neoforged/neoforge/{loader_ver}/neoforge-{loader_ver}-installer.jar"
        )),
        "forge" => Ok(format!(
            "https://maven.minecraftforge.net/net/minecraftforge/forge/{mc_version}-{loader_ver}/forge-{mc_version}-{loader_ver}-installer.jar"
        )),
        other => Err(format!("Unsupported loader '{other}'.")),
    }
}

/// Automatically install Forge or NeoForge into an isolated profile (Official launcher via Java
/// installer `--installClient`, or Prism Launcher via `mmc-pack.json`).
/// When `loader_version` is given (e.g. pinned by a `.mrpack` like `"21.1.234"`), that exact
/// version is installed instead of silently picking a newer incompatible build.
pub fn install_forge_or_neoforge(
    env: &Env,
    loader: &str,
    mc_version: &str,
    pack_name: Option<&str>,
    loader_version: Option<&str>,
    progress: &dyn Fn(String),
) -> Value {
    let mc_version = mc_version.trim();
    if mc_version.is_empty() {
        return json!({"success": false, "error": "mc_version is required."});
    }
    let requested_lv = loader_version.map(str::trim).filter(|s| !s.is_empty());
    let pretty = if loader == "neoforge" { "NeoForge" } else { "Forge" };
    let label = pack_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("{pretty} {mc_version}"));
    match env {
        Env::Prism { instances_dir, .. } => {
            progress(format!("Criando instância {pretty} {mc_version} no Prism…"));
            prism_loader_instance(instances_dir, mc_version, loader, &label, requested_lv)
        }
        Env::Official { mc_dir } => {
            if !mc_dir.join("launcher_profiles.json").exists() {
                return json!({"success": false, "error": "launcher_profiles.json not found. Open the Minecraft Launcher and launch vanilla once first."});
            }
            // Reuse if already installed in versions/ (must match exact requested loader_version when pinned!)
            let det = detect_official(mc_dir);
            if let Some(existing) = det.profiles.iter().find(|p| {
                p.loader == loader
                    && p.mc_version.as_deref() == Some(mc_version)
                    && requested_lv.map(|req| p.loader_version.as_deref() == Some(req)).unwrap_or(true)
            }) {
                return official_entry(mc_dir, &existing.profile_name, mc_version, &label, existing.loader_version.clone());
            }
            let Some(java) = find_java() else {
                return json!({"success": false, "error": format!("Could not find Java to run the {pretty} installer. Launch Minecraft once (it downloads Java automatically) or install Java 21, then try again.")});
            };
            let loader_ver = match requested_lv {
                Some(v) => v.to_string(),
                None => {
                    progress(format!("Procurando a versão recomendada do {pretty} para {mc_version}…"));
                    match loader_release(loader, mc_version) {
                        Ok(v) => v,
                        Err(e) => return json!({"success": false, "error": e}),
                    }
                }
            };
            let url = match loader_installer_url(loader, mc_version, &loader_ver) {
                Ok(u) => u,
                Err(e) => return json!({"success": false, "error": e}),
            };
            let tmp_jar = std::env::temp_dir().join(format!("modbot-{loader}-{mc_version}-{loader_ver}-installer.jar"));
            progress(format!("Baixando o instalador oficial do {pretty} {loader_ver}…"));
            if let Err(e) = http::download_to(&url, &tmp_jar) {
                let _ = std::fs::remove_file(&tmp_jar);
                return json!({"success": false, "error": format!("Could not download the {pretty} installer: {e}")});
            }
            progress(format!("Instalando {pretty} {loader_ver} (leva cerca de 30–60 segundos)…"));
            let mut cmd = std::process::Command::new(&java);
            cmd.arg("-jar").arg(&tmp_jar).arg("--installClient").arg(mc_dir);
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            let out = cmd.output();
            let _ = std::fs::remove_file(&tmp_jar);
            let output = match out {
                Ok(o) => o,
                Err(e) => return json!({"success": false, "error": format!("Failed to start Java for the {pretty} installer: {e}")}),
            };
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let stdout = String::from_utf8_lossy(&output.stdout);
                let snippet: String = if !stderr.trim().is_empty() { stderr.chars().take(400).collect() } else { stdout.chars().take(400).collect() };
                return json!({"success": false, "error": format!("The {pretty} installer exited with an error: {snippet}")});
            }
            // Find the newly installed version directory (preferring exact loader_ver match)
            let det2 = detect_official(mc_dir);
            let installed_ver = det2
                .profiles
                .iter()
                .find(|p| p.loader == loader && p.mc_version.as_deref() == Some(mc_version) && p.loader_version.as_deref() == Some(loader_ver.as_str()))
                .or_else(|| det2.profiles.iter().find(|p| p.loader == loader && p.mc_version.as_deref() == Some(mc_version)))
                .map(|p| (p.profile_name.clone(), p.loader_version.clone()))
                .unwrap_or_else(|| {
                    let vid = if loader == "neoforge" {
                        format!("neoforge-{loader_ver}")
                    } else {
                        format!("{mc_version}-forge-{loader_ver}")
                    };
                    (vid, Some(loader_ver.clone()))
                });
            official_entry(mc_dir, &installed_ver.0, mc_version, &label, installed_ver.1)
        }
    }
}

#[derive(Default)]
pub struct NewPack {
    pub name:String,
    pub mc:String,
    pub loader:String,
    pub launcher:String,
    pub ram:Option<u64>,
}
impl NewPack {
    pub fn validate(&self)->Result<String,String>{
        let tag=slug(&self.name);
        if tag.is_empty() || self.name.chars().any(|c|c.is_control() || "/\\:<>|?*\"".contains(c)) {
            return Err("Use um nome com letras ou números e sem caracteres de caminho.".into());
        }
        if self.mc.is_empty() || !self.mc.starts_with(|c:char|c.is_ascii_digit()) ||
            !self.mc.chars().all(|c|c.is_ascii_alphanumeric() || ".-_".contains(c)) || self.mc.contains("..") {
            return Err("Escolha uma versão do Minecraft.".into());
        }
        if !matches!(self.loader.as_str(),"vanilla"|"fabric"|"forge"|"neoforge") ||
            !matches!(self.launcher.as_str(),"official"|"prism") || self.ram.is_some_and(|n|!(2..=64).contains(&n)) {
            return Err("Confira o loader, o launcher e a memória.".into());
        }
        Ok(tag)
    }

    pub fn create(&self,env:&Env,progress:&dyn Fn(String))->Result<Value,String>{
        let tag=self.validate()?;
        let name=self.name.trim();
        let mc=&self.mc;
        let base=match env {
            Env::Official{mc_dir}=>{
                if !mc_dir.join("launcher_profiles.json").is_file(){
                    return Err("Abra o Minecraft Launcher oficial uma vez antes de criar o modpack.".into());
                }
                if read_launcher_entries(mc_dir).iter().any(|(version, entries)| {
                    (version == mc || version.ends_with(&format!("-{mc}")) || version.starts_with(&format!("{mc}-")))
                        && entries.iter().any(|entry| entry.key == format!("{version}-{tag}"))
                }) {
                    return Err("Já existe um perfil com esse nome no launcher.".into());
                }
                mc_dir.join(MANAGED_DIRNAME).join(format!("{mc}-{tag}"))
            }
            Env::Prism{instances_dir,..}=>instances_dir.join(format!("{tag}-{mc}")),
        };
        if base.try_exists().map_err(|e|e.to_string())? {return Err("Já existe uma instância com esse nome e versão. Escolha outro nome.".into());}
        progress(format!("Preparando Minecraft {mc} · {}…",self.loader));
        let mut result=match self.loader.as_str(){
            "vanilla"=>match env {
                Env::Official{mc_dir}=>official_entry(mc_dir,mc,mc,name,None),
                Env::Prism{..}=>{
                    let game=base.join(".minecraft");
                    std::fs::create_dir_all(base.parent().unwrap()).map_err(|e|e.to_string())?;
                    std::fs::create_dir(&base).map_err(|e|e.to_string())?;
                    let pack=json!({"components":[{"uid":"net.minecraft","version":mc,"important":true}],"formatVersion":1});
                    atomic_write(&base.join("mmc-pack.json"),&pack.to_string())?;
                    atomic_write(&base.join("instance.cfg"),&format!("[General]\nConfigVersion=1.2\nInstanceType=OneSix\nname={name}\n"))?;
                    json!({"success":true,"gameDir":s(&game)})
                }
            },
            "fabric"=>install_fabric(env,mc,Some(name),None),
            loader=>install_forge_or_neoforge(env,loader,mc,Some(name),None,progress),
        };
        if result["success"]!=true {return Err(format!("Falha ao criar o perfil. {}",result["error"].as_str().unwrap_or_default()));}
        if result["alreadyExisted"]==true {return Err("Esse perfil já existe no launcher.".into());}
        let game=PathBuf::from(result["gameDir"].as_str().ok_or("O launcher não informou a pasta da instância.")?);
        for folder in ["mods","shaderpacks","resourcepacks"] {
            std::fs::create_dir_all(game.join(folder)).map_err(|e|e.to_string())?;
        }
        progress("Salvando o perfil e a memória…".into());
        let meta=json!({"name":name,"mcVersion":mc,"loader":self.loader,"loaderVersion":result["loaderVersion"]});
        for file in [".packpilot-pack.json","packpilot-pack.json"] {
            atomic_write(&game.join(file),&meta.to_string())?;
        }
        let mut msg=format!("Modpack criado · {name}");
        if let Some(gb)=self.ram {
            match set_profile_ram(env,&game,gb) {
                Ok(_)=>msg.push_str(&format!(" · {gb} GB de RAM")),
                Err(e)=>msg.push_str(&format!(" · Não foi possível aplicar a memória. {e}")),
            }
        }
        result["message"]=json!(msg);
        Ok(result)
    }
}

/// A separate profile (official launcher) or instance (Prism) for a ported pack, so the
/// person's original setup is never touched. Fabric, Forge and NeoForge are all set up
/// automatically.
pub fn create_pack_profile(env: &Env, mc_version: &str, loader: &str, pack_name: &str) -> Value {
    match loader {
        "fabric" => install_fabric(env, mc_version, Some(pack_name), None),
        "forge" | "neoforge" => install_forge_or_neoforge(env, loader, mc_version, Some(pack_name), None, &|_| {}),
        other => json!({"success": false, "error": format!("A pack can't be ported to the '{other}' loader here; use fabric, forge or neoforge.")}),
    }
}

/// A new launcher entry that runs an already-installed version with its own game folder.
fn official_entry(mc: &Path, version_id: &str, mc_version: &str, pack_name: &str, loader_version: Option<String>) -> Value {
    let lp_path = mc.join("launcher_profiles.json");
    let Ok(raw) = std::fs::read_to_string(&lp_path) else {
        return json!({"success": false, "error": "launcher_profiles.json not found. The user needs to open the Minecraft Launcher once first."});
    };
    let mut lp: Value = match serde_json::from_str::<Value>(&raw) {
        Ok(v) if v["profiles"].is_object() => v,
        _ => return json!({"success": false, "error": "Could not read launcher_profiles.json. Left it untouched."}),
    };
    let tag = slug(pack_name);
    let game_dir = mc.join(MANAGED_DIRNAME).join(format!("{mc_version}-{tag}"));
    for sub in ["mods", "shaderpacks", "resourcepacks"] {
        if let Err(e) = std::fs::create_dir_all(game_dir.join(sub)) {
            return json!({"success": false, "error": format!("Could not create the profile folders: {e}")});
        }
    }
    if let Err(e) = std::fs::copy(&lp_path, mc.join("launcher_profiles.json.bak")) {
        return json!({"success": false, "error": format!("Could not back up launcher_profiles.json: {e}")});
    }
    let key = format!("{version_id}-{tag}");
    let profiles = lp["profiles"].as_object_mut().unwrap();
    let already = profiles.contains_key(&key);
    if !already {
        profiles.insert(
            key.clone(),
            json!({"name": pack_name, "type": "custom", "created": now_iso(), "lastUsed": "1970-01-01T00:00:00.000Z", "lastVersionId": version_id, "icon": "Furnace", "gameDir": s(&game_dir)}),
        );
        let text = serde_json::to_string_pretty(&lp).unwrap_or_default() + "\n";
        if let Err(e) = atomic_write(&lp_path, &text) {
            return json!({"success": false, "error": format!("Could not update launcher_profiles.json: {e}")});
        }
    }
    json!({
        "success": true, "launcher": "official", "profileName": version_id, "launcherEntryKey": key,
        "loaderVersion": loader_version, "gameDir": s(&game_dir), "modsDir": s(&game_dir.join("mods")),
        "shaderpacksDir": s(&game_dir.join("shaderpacks")), "resourcepacksDir": s(&game_dir.join("resourcepacks")),
        "isolated": true, "alreadyExisted": already,
        "nextStep": format!("Tell the user to restart the Minecraft Launcher and pick the profile \"{pack_name}\"."),
    })
}

/// Newest Forge (recommended, else latest) or NeoForge release for a Minecraft version.
pub fn loader_release(loader: &str, mc_version: &str) -> Result<String, String> {
    if loader == "forge" {
        let v = http::get_json("https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json").map_err(|e| format!("Forge's server answered: {e}"))?;
        return v["promos"][format!("{mc_version}-recommended")]
            .as_str()
            .or_else(|| v["promos"][format!("{mc_version}-latest")].as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| format!("Forge has no release for Minecraft {mc_version}."));
    }
    // NeoForge numbers its releases after the game: 1.21.1 → 21.1.x, 1.21 → 21.0.x, 26.1 → 26.1.x.
    let prefix = match mc_version.strip_prefix("1.") {
        Some(rest) if rest.contains('.') => format!("{rest}."),
        Some(rest) => format!("{rest}.0."),
        None => format!("{mc_version}."),
    };
    let v = http::get_json("https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge").map_err(|e| format!("NeoForge's server answered: {e}"))?;
    let all: Vec<String> = v["versions"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
    let matching: Vec<&String> = all.iter().filter(|x| x.starts_with(&prefix)).collect();
    // On Minecraft 1.21.1, NeoForge 21.1.262+ breaks Forgified Fabric API < 0.116.15 (bundled in
    // txnilib/Create packs) with `Failed encoding custom payload fabric:accepted_attachments_v1`.
    // Unless a modpack explicitly pins a newer version, prefer the newest stable release <= 21.1.261.
    if mc_version == "1.21.1" {
        if let Some(safe) = matching
            .iter()
            .rev()
            .find(|x| !x.contains("beta") && !x.contains("alpha") && !is_neoforge_ffapi_broken(x))
        {
            return Ok((*safe).clone());
        }
    }
    matching
        .iter()
        .rev()
        .find(|x| !x.contains("beta") && !x.contains("alpha"))
        .or_else(|| matching.last())
        .map(|s| s.to_string())
        .ok_or_else(|| format!("NeoForge has no release for Minecraft {mc_version}."))
}

pub(super) fn prism_loader_instance(
    instances: &Path,
    mc_version: &str,
    loader: &str,
    pack_name: &str,
    requested_lv: Option<&str>,
) -> Value {
    let loader_version = match requested_lv.map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => v.to_string(),
        None => {
            let existing = detect_prism(instances)
                .profiles
                .into_iter()
                .find(|p| p.loader == loader && p.mc_version.as_deref() == Some(mc_version))
                .and_then(|p| p.loader_version)
                .filter(|v| !(loader == "neoforge" && is_neoforge_ffapi_broken(v)));
            match existing {
                Some(v) => v,
                None => match loader_release(loader, mc_version) {
                    Ok(v) => v,
                    Err(e) => return json!({"success": false, "error": e}),
                },
            }
        }
    };
    let folder = format!("{}-{mc_version}", slug(pack_name));
    let inst = instances.join(&folder);
    let gd = inst.join(".minecraft");
    let already = inst.join("mmc-pack.json").exists();
    for sub in ["mods", "shaderpacks", "resourcepacks"] {
        if let Err(e) = std::fs::create_dir_all(gd.join(sub)) {
            return json!({"success": false, "error": format!("Could not create the instance folders: {e}")});
        }
    }
    let uid = if loader == "forge" { "net.minecraftforge" } else { "net.neoforged" };
    if !already {
        let cfg = format!("[General]\nConfigVersion=1.2\nInstanceType=OneSix\nname={pack_name}\niconKey=default\n");
        let pack = json!({
            "components": [
                {"uid": "net.minecraft", "version": mc_version, "important": true},
                {"uid": uid, "version": loader_version}
            ],
            "formatVersion": 1
        });
        if let Err(e) = atomic_write(&inst.join("instance.cfg"), &cfg).and_then(|_| atomic_write(&inst.join("mmc-pack.json"), &serde_json::to_string_pretty(&pack).unwrap_or_default())) {
            return json!({"success": false, "error": format!("Could not write the Prism instance: {e}")});
        }
    } else if requested_lv.is_some() {
        let _ = set_prism_loader_version(&inst, uid, &loader_version);
    }
    json!({
        "success": true, "launcher": "prism", "profileName": folder, "loaderVersion": loader_version,
        "gameDir": s(&gd), "modsDir": s(&gd.join("mods")), "shaderpacksDir": s(&gd.join("shaderpacks")),
        "resourcepacksDir": s(&gd.join("resourcepacks")), "isolated": true, "alreadyExisted": already,
        "nextStep": "The instance appears in Prism Launcher (restart Prism if it was open); Prism downloads the loader on the first start.",
    })
}

/// Safe proven NeoForge 1.21.1 version prior to the `21.1.262+` networking change that breaks
/// older Forgified Fabric API (`< 0.116.15`, e.g. bundled in `txnilib`) with
/// `Failed encoding custom payload fabric:accepted_attachments_v1: UnsupportedOperationException`.
pub const SAFE_NEOFORGE_1_21_1_FFAPI: &str = "21.1.234";

pub fn parse_neoforge_triplet(ver: &str) -> Option<(u32, u32, u32)> {
    let mut parts = ver.trim().split('.');
    let maj = parts.next()?.parse::<u32>().ok()?;
    let min = parts.next()?.parse::<u32>().ok()?;
    let patch_raw = parts.next()?;
    let digits: String = patch_raw.chars().take_while(|c| c.is_ascii_digit()).collect();
    let patch = digits.parse::<u32>().ok()?;
    Some((maj, min, patch))
}

/// Returns true when a NeoForge 1.21.1 version is `>= 21.1.262`, where Forgified Fabric API
/// versions `< 0.116.15` crash on world join with `fabric:accepted_attachments_v1`.
pub fn is_neoforge_ffapi_broken(ver: &str) -> bool {
    matches!(parse_neoforge_triplet(ver), Some((21, 1, patch)) if patch >= 262)
}

fn parse_ffapi_triplet(name: &str) -> Option<(u32, u32, u32)> {
    let low = name.to_ascii_lowercase();
    let idx = low.find("forgified-fabric-api-")?;
    let rest = &low[idx + "forgified-fabric-api-".len()..];
    let core = rest.split(['+', '_', '-']).next()?;
    let mut parts = core.split('.');
    let a = parts.next()?.parse::<u32>().ok()?;
    let b = parts.next()?.parse::<u32>().ok()?;
    let c = parts.next()?.parse::<u32>().ok()?;
    Some((a, b, c))
}

fn ffapi_is_older_than_0_116_15(name: &str) -> bool {
    match parse_ffapi_triplet(name) {
        Some((a, b, c)) => (a, b, c) < (0, 116, 15),
        None => true,
    }
}

/// Inspect a modpack folder to check if it hits the NeoForge `21.1.262+` + Forgified Fabric API
/// `< 0.116.15` `custom_payload` (`fabric:accepted_attachments_v1`) crash.
/// Returns `Some((current_neoforge_ver, reason))` if affected.
pub fn detect_neoforge_ffapi_issue(
    game_dir: &Path,
    loader: Option<&str>,
    loader_version: Option<&str>,
) -> Option<(String, String)> {
    if !loader.map(|l| l.eq_ignore_ascii_case("neoforge")).unwrap_or(false) {
        return None;
    }
    let nf_ver = loader_version.map(str::trim).filter(|s| !s.is_empty())?;
    if !is_neoforge_ffapi_broken(nf_ver) {
        return None;
    }

    // 1. Fast check: did latest.log already record the exact FFAPI custom_payload crash?
    if let Ok(log) = std::fs::read_to_string(game_dir.join("logs").join("latest.log")) {
        if log.contains("fabric:accepted_attachments_v1") || log.contains("NeoNetworkRegistrar") {
            return Some((
                nf_ver.to_string(),
                format!(
                    "NeoForge {nf_ver} é incompatível com o Forgified Fabric API deste modpack (causa o erro clientbound/minecraft:custom_payload ao entrar no mundo)."
                ),
            ));
        }
    }

    // 2. Scan mods/ (top-level jars and jar-in-jar META-INF/jarjar/metadata.json) for Forgified Fabric API < 0.116.15.
    let mods_dir = game_dir.join("mods");
    let Ok(rd) = std::fs::read_dir(&mods_dir) else { return None };
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy().to_string();
        let low = fname.to_ascii_lowercase();
        if !low.ends_with(".jar") {
            continue;
        }
        if low.contains("forgified-fabric-api") && ffapi_is_older_than_0_116_15(&low) {
            return Some((
                nf_ver.to_string(),
                format!("NeoForge {nf_ver} conflita com {fname} (Forgified Fabric API < 0.116.15)."),
            ));
        }
        if let Ok(file) = std::fs::File::open(&p) {
            if let Ok(mut za) = zip::ZipArchive::new(file) {
                if let Ok(mut meta) = za.by_name("META-INF/jarjar/metadata.json") {
                    let mut buf = String::new();
                    use std::io::Read;
                    if meta.read_to_string(&mut buf).is_ok() && buf.to_ascii_lowercase().contains("forgified-fabric-api") {
                        let low_buf = buf.to_ascii_lowercase();
                        if ffapi_is_older_than_0_116_15(&low_buf) {
                            return Some((
                                nf_ver.to_string(),
                                format!("NeoForge {nf_ver} conflita com o Forgified Fabric API embutido em {fname}."),
                            ));
                        }
                    }
                }
            }
        }
    }
    None
}

/// Save pinned pack metadata (`.packpilot-pack.json`) when installing a modpack so repairs/syncs
/// always know the author's exact tested loader version (and optional icon URL).
pub fn write_pack_meta(game_dir: &Path, name: &str, mc_version: &str, loader: &str, loader_version: &str) {
    write_pack_meta_with_icon(game_dir, name, mc_version, loader, loader_version, None);
}

pub fn write_pack_meta_with_icon(
    game_dir: &Path,
    name: &str,
    mc_version: &str,
    loader: &str,
    loader_version: &str,
    icon_url: Option<&str>,
) {
    let mut meta = json!({
        "name": name,
        "mcVersion": mc_version,
        "loader": loader,
        "loaderVersion": loader_version,
    });
    if let Some(u) = icon_url.map(str::trim).filter(|s| !s.is_empty()) {
        meta["iconUrl"] = json!(u);
    }
    let _ = atomic_write(
        &game_dir.join(".packpilot-pack.json"),
        &(serde_json::to_string_pretty(&meta).unwrap_or_default() + "\n"),
    );
}

pub(super) fn read_pinned_loader_version(game_dir: &Path) -> Option<String> {
    let txt = std::fs::read_to_string(game_dir.join(".packpilot-pack.json")).ok()?;
    let v: Value = serde_json::from_str(&txt).ok()?;
    v["loaderVersion"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_string())
}

fn set_prism_loader_version(inst_dir: &Path, uid: &str, new_ver: &str) -> Result<bool, String> {
    let mmc_path = inst_dir.join("mmc-pack.json");
    let raw = std::fs::read_to_string(&mmc_path).map_err(|e| format!("Não consegui ler mmc-pack.json: {e}"))?;
    let mut pack: Value = serde_json::from_str(&raw).map_err(|e| format!("mmc-pack.json inválido: {e}"))?;
    let mut changed = false;
    if let Some(comps) = pack["components"].as_array_mut() {
        for c in comps.iter_mut() {
            if c["uid"].as_str() == Some(uid) {
                if c["version"].as_str() != Some(new_ver) {
                    c["version"] = json!(new_ver);
                    if let Some(obj) = c.as_object_mut() {
                        obj.remove("cachedVersion");
                    }
                    changed = true;
                }
            }
        }
    }
    if changed {
        atomic_write(&mmc_path, &(serde_json::to_string_pretty(&pack).unwrap_or_default() + "\n"))?;
    }
    Ok(changed)
}

/// Switch the NeoForge version of a Prism instance (edits its mmc-pack.json; Prism downloads the
/// new loader on the next launch). Used when a mod asks for a newer NeoForge than the pack has.
pub fn set_prism_neoforge_version(game_dir: &Path, version: &str) -> Result<Value, String> {
    let version = version.trim();
    if parse_neoforge_triplet(version).is_none() {
        return Err("Versão do NeoForge inválida (exemplo: 21.1.238).".into());
    }
    let inst = find_prism_instance_dir(game_dir).ok_or("Só consigo trocar o NeoForge de instâncias do Prism Launcher; neste perfil troque pelo launcher.")?;
    let old = std::fs::read_to_string(inst.join("mmc-pack.json"))
        .ok()
        .and_then(|r| serde_json::from_str::<Value>(&r).ok())
        .and_then(|v| v["components"].as_array()?.iter().find(|c| c["uid"].as_str() == Some("net.neoforged")).and_then(|c| c["version"].as_str().map(String::from)));
    let changed = set_prism_loader_version(&inst, "net.neoforged", version)?;
    Ok(json!({
        "success": true,
        "changed": changed,
        "previousVersion": old,
        "newVersion": version,
        "note": "Feche o Prism e o Minecraft antes (senão o Prism sobrescreve). Ao abrir a instância pela primeira vez, o Prism baixa o NeoForge novo (precisa de internet)."
    }))
}

/// Automatically repair an existing modpack stuck on NeoForge `21.1.262+` with an incompatible
/// Forgified Fabric API (`< 0.116.15`) by switching its loader to its pinned version (or `21.1.234`).
pub fn repair_neoforge_ffapi_compat(
    env: &Env,
    game_dir: &Path,
    loader: Option<&str>,
    loader_version: Option<&str>,
    progress: &dyn Fn(String),
) -> Result<Option<(String, String)>, String> {
    let Some((old_ver, _why)) = detect_neoforge_ffapi_issue(game_dir, loader, loader_version) else {
        return Ok(None);
    };
    let target_ver = read_pinned_loader_version(game_dir)
        .filter(|v| !is_neoforge_ffapi_broken(v))
        .unwrap_or_else(|| SAFE_NEOFORGE_1_21_1_FFAPI.to_string());

    // Prism instance: update mmc-pack.json in place (instant!).
    if let Some(inst_dir) = find_prism_instance_dir(game_dir) {
        progress(format!("Corrigindo NeoForge {old_ver} → {target_ver} para evitar erro de custom_payload…"));
        if set_prism_loader_version(&inst_dir, "net.neoforged", &target_ver)? {
            return Ok(Some((old_ver, target_ver)));
        }
        return Ok(None);
    }

    // Official launcher: install target NeoForge version if needed and repoint this profile's lastVersionId.
    if let Some(mc_dir) = find_official_mc_dir(env, game_dir) {
        progress(format!("Corrigindo NeoForge {old_ver} → {target_ver} no Launcher oficial…"));
        let env_off = Env::Official { mc_dir: mc_dir.clone() };
        let res = install_forge_or_neoforge(&env_off, "neoforge", "1.21.1", None, Some(&target_ver), progress);
        if res["success"].as_bool() != Some(true) {
            return Err(res["error"].as_str().unwrap_or("Falha ao instalar NeoForge compatível.").to_string());
        }
        let new_vid = res["profileName"].as_str().unwrap_or(&format!("neoforge-{target_ver}")).to_string();
        let lp_path = mc_dir.join("launcher_profiles.json");
        if let Ok(raw) = std::fs::read_to_string(&lp_path) {
            if let Ok(mut lp) = serde_json::from_str::<Value>(&raw) {
                let target_norm = norm_path_str(game_dir);
                if let Some(profiles) = lp["profiles"].as_object_mut() {
                    let mut updated = false;
                    for (_k, e) in profiles.iter_mut() {
                        let gd = e["gameDir"].as_str().unwrap_or("").trim();
                        if !gd.is_empty() && norm_path_str(Path::new(gd)) == target_norm {
                            e["lastVersionId"] = json!(new_vid);
                            updated = true;
                        }
                    }
                    if updated {
                        let _ = std::fs::copy(&lp_path, mc_dir.join("launcher_profiles.json.bak"));
                        let _ = atomic_write(&lp_path, &(serde_json::to_string_pretty(&lp).unwrap_or_default() + "\n"));
                        return Ok(Some((old_ver, target_ver)));
                    }
                }
            }
        }
    }
    Ok(None)
}
