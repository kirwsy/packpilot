use super::{plugins, ServerCfg};

pub fn flags(c: &ServerCfg, java: u32) -> (String, Option<&'static str>) {
    let baseline = "-XX:+UseG1GC -XX:+ParallelRefProcEnabled -XX:MaxGCPauseMillis=200";
    match c.jvm_profile.as_str() {
        "zgc" if java >= 24 => ("-XX:+UseZGC".into(), None),
        "zgc" if java >= 21 => ("-XX:+UseZGC -XX:+ZGenerational".into(), None),
        "zgc" => (
            baseline.into(),
            Some("O ZGC geracional precisa do Java 21 ou superior. Usando G1GC nesta sessão."),
        ),
        "aikar" => {
            let (min, max, region, reserve, ihop) = if c.ram_gb >= 12 {
                (40, 50, 16, 15, 20)
            } else {
                (30, 40, 8, 20, 15)
            };
            (format!("{baseline} -XX:+UnlockExperimentalVMOptions -XX:+DisableExplicitGC -XX:+AlwaysPreTouch -XX:G1NewSizePercent={min} -XX:G1MaxNewSizePercent={max} -XX:G1HeapRegionSize={region}M -XX:G1ReservePercent={reserve} -XX:G1HeapWastePercent=5 -XX:G1MixedGCCountTarget=4 -XX:InitiatingHeapOccupancyPercent={ihop} -XX:G1MixedGCLiveThresholdPercent=90 -XX:G1RSetUpdatingPauseTimePercent=5 -XX:SurvivorRatio=32 -XX:+PerfDisableSharedMem -XX:MaxTenuringThreshold=1"),None)
        }
        _ => (baseline.into(), None),
    }
}

pub fn installed(c: &ServerCfg) -> bool {
    let folder = if plugins::supported(&c.loader) {
        "plugins"
    } else {
        "mods"
    };
    c.dir
        .join(folder)
        .read_dir()
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| {
            let n = e.file_name().to_string_lossy().to_ascii_lowercase();
            e.path().is_file()
                && n.ends_with(".jar")
                && (n == "chunky.jar" || n.starts_with("chunky-") || n.starts_with("chunky_"))
        })
}
pub fn install(c: &ServerCfg) -> Result<String, String> {
    const PROJECT: &str = "fALzjamp";
    let missing = "Não encontrei uma versão do Chunky compatível com este servidor.";
    if installed(c) {
        return Err("O Chunky já está instalado.".into());
    }
    if plugins::supported(&c.loader) {
        let choices = plugins::versions(c, "Modrinth", PROJECT, "Chunky")?;
        return plugins::install(c, choices.first().ok_or(missing)?);
    }
    let v = super::newest_version_for(PROJECT, &c.mc_version, &c.loader).ok_or(missing)?;
    let dir = c.dir.join("mods");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    crate::packs::plain(&dir)?;
    let tmp = tempfile::tempdir_in(&dir).map_err(|e| e.to_string())?;
    let result = crate::modrinth::download(
        v["id"].as_str().ok_or(missing)?,
        &tmp.path().to_string_lossy(),
        ".jar",
    )?;
    let name = result["filename"].as_str().ok_or(missing)?;
    let target = dir.join(name);
    if target.exists() || installed(c) {
        return Err("Já existe um arquivo do Chunky.".into());
    }
    std::fs::rename(tmp.path().join(name), target).map_err(|e| e.to_string())?;
    Ok("Chunky instalado. Ligue o servidor para carregar o mod.".into())
}
pub fn commands(action: &str, radius: u32) -> Result<Vec<String>, String> {
    match action {
        "start" => Ok(vec![
            format!("chunky radius {}", radius.clamp(500, 5000)),
            "chunky start".into(),
        ]),
        "pause" | "continue" | "cancel" => Ok(vec![format!("chunky {action}")]),
        _ => Err("Ação inválida para o Chunky.".into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profiles() {
        let mut c: ServerCfg = serde_json::from_str("{}").unwrap();
        assert_eq!(c.jvm_profile, "default");
        assert!(flags(&c, 17).0.contains("UseG1GC"));
        c.jvm_profile = "aikar".into();
        for (ram, min, max) in [(11, 30, 40), (12, 40, 50)] {
            c.ram_gb = ram;
            let opts = flags(&c, 21).0;
            assert!(opts.contains(&format!("G1NewSizePercent={min}")));
            assert!(opts.contains(&format!("G1MaxNewSizePercent={max}")));
        }
        c.jvm_profile = "zgc".into();
        assert!(flags(&c, 17).1.is_some());
        assert!(flags(&c, 17).0.contains("UseG1GC"));
        assert_eq!(flags(&c, 21).0, "-XX:+UseZGC -XX:+ZGenerational");
        assert_eq!(flags(&c, 25).0, "-XX:+UseZGC");
    }
    #[test]
    fn active_chunky_only() {
        let root = tempfile::tempdir().unwrap();
        for (loader, folder) in [("paper", "plugins"), ("fabric", "mods")] {
            let cfg = ServerCfg {
                dir: root.path().into(),
                loader: loader.into(),
                ..Default::default()
            };
            let dir = cfg.dir.join(folder);
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(dir.join("Chunky-1.jar.disabled"), b"").unwrap();
            assert!(!installed(&cfg));
            std::fs::write(dir.join("Chunky-1.jar"), b"").unwrap();
            assert!(installed(&cfg));
        }
    }
    #[test]
    fn chunky() {
        assert_eq!(
            commands("start", 0).unwrap(),
            ["chunky radius 500", "chunky start"]
        );
        assert_eq!(commands("start", 9999).unwrap()[0], "chunky radius 5000");
        for a in ["pause", "continue", "cancel"] {
            assert_eq!(commands(a, 0).unwrap(), [format!("chunky {a}")]);
        }
        assert!(commands("stop", 1).is_err());
    }
}
