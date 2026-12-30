use super::*;

impl App {
    pub(super) fn installed_view(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        if self.detection.is_none() {
            self.detection = Some(minecraft::detect_profiles(&minecraft::resolve_env(&self.prefs())));
            self.installed = None;
        }
        let det = self.detection.as_ref().unwrap();
        let profiles_count = det.profiles.len();
        // options: (label, mods_dir, shaderpacks_dir, resourcepacks_dir, mc_version, loader)
        let mut options: Vec<(String, String, String, String, Option<String>, Option<String>)> = det
            .profiles
            .iter()
            .map(|pr| {
                (
                    pr.title(),
                    pr.mods_dir.clone(),
                    pr.shaderpacks_dir.clone(),
                    pr.resourcepacks_dir.clone(),
                    pr.mc_version.clone(),
                    Some(pr.loader.clone()),
                )
            })
            .collect();
        if !self.installed_custom_dir.trim().is_empty() {
            let gd = std::path::PathBuf::from(self.installed_custom_dir.trim());
            let name = gd.file_name().and_then(|n| n.to_str()).unwrap_or("Modpack");
            options.push((
                format!("{name} (pasta escolhida)"),
                gd.join("mods").to_string_lossy().to_string(),
                gd.join("shaderpacks").to_string_lossy().to_string(),
                gd.join("resourcepacks").to_string_lossy().to_string(),
                None,
                None,
            ));
        }
        options.push((
            "Pastas compartilhadas".into(),
            det.shared_mods_dir.clone(),
            det.shared_shaderpacks_dir.clone(),
            det.shared_resourcepacks_dir.clone(),
            None,
            None,
        ));
        if self.profile_idx >= options.len() {
            self.profile_idx = 0;
        }
        let (_, mods_dir, sh_dir, rp_dir, mut cur_mc, mut cur_loader) = options[self.profile_idx].clone();
        let cur_game_dir = std::path::Path::new(&mods_dir)
            .parent()
            .map(|x| x.to_string_lossy().to_string())
            .unwrap_or_default();
        if self.installed.is_none() {
            let mods = minecraft::list_files(&mods_dir, ".jar").1;
            let shaders = minecraft::list_files(&sh_dir, ".zip").1;
            let packs = minecraft::list_files(&rp_dir, ".zip").1;
            let snapshots = crate::backup::list_snapshots(std::path::Path::new(&cur_game_dir));
            let snaps_count = snapshots.len();
            let (detected_mc, detected_loader) = if cur_mc.is_none() || cur_loader.is_none() {
                if let Ok((src, _, _)) = crate::port::local_info(&minecraft::resolve_env(&self.prefs()), &cur_game_dir, false) {
                    (cur_mc.clone().or(src.mc), cur_loader.clone().or(src.loader))
                } else {
                    (cur_mc.clone(), cur_loader.clone())
                }
            } else {
                (cur_mc.clone(), cur_loader.clone())
            };
            if self.mod_visuals_dir != mods_dir {
                self.mod_visuals.clear();
                self.mod_visuals_rx.clear();
                self.mod_visuals_dir = mods_dir.clone();
            }
            let missing_mods: Vec<FileEntry> = mods
                .iter()
                .filter(|f| {
                    let k = format!("{mods_dir}\n{}", crate::mod_icons::canonical_filename(&f.name));
                    !self.mod_visuals.contains_key(&k)
                })
                .cloned()
                .collect();
            if !missing_mods.is_empty() {
                let rx = crate::mod_icons::spawn_loader(
                    PathBuf::from(&mods_dir),
                    missing_mods,
                    true,
                    self.screenshot.is_none(),
                    ui.ctx().clone(),
                );
                self.mod_visuals_rx.push((mods_dir.clone(), rx));
            }
            let missing_packs: Vec<FileEntry> = packs
                .iter()
                .filter(|f| {
                    let k = format!("{rp_dir}\n{}", crate::mod_icons::canonical_filename(&f.name));
                    !self.mod_visuals.contains_key(&k)
                })
                .cloned()
                .collect();
            if !missing_packs.is_empty() {
                let rx = crate::mod_icons::spawn_loader(
                    PathBuf::from(&rp_dir),
                    missing_packs,
                    false,
                    false,
                    ui.ctx().clone(),
                );
                self.mod_visuals_rx.push((rp_dir.clone(), rx));
            }
            if !cur_game_dir.is_empty() && self.quests.scanned != cur_game_dir && self.quests_preload_rx.is_none() {
                let gd_bg = cur_game_dir.clone();
                let repaint = ui.ctx().clone();
                let (qtx, qrx) = channel();
                std::thread::spawn(move || {
                    let tree = crate::quests::load_quest_tree(std::path::Path::new(&gd_bg));
                    let _ = qtx.send((gd_bg, tree));
                    repaint.request_repaint();
                });
                self.quests_preload_rx = Some(qrx);
            }
            self.installed = Some(InstalledCache {
                mods,
                shaders,
                packs,
                snaps_count,
                snapshots,
                removals: crate::backup::list_removals(std::path::Path::new(&cur_game_dir)),
                detected_mc,
                detected_loader,
            });
        }
        if let Some(c) = &self.installed {
            if cur_mc.is_none() {
                cur_mc = c.detected_mc.clone();
            }
            if cur_loader.is_none() {
                cur_loader = c.detected_loader.clone();
            }
        }
        if let Some(res) = PackTask::poll(&mut self.libfix_rx, &cur_game_dir, ui.ctx()) {
            self.update_check_rx = None;
            self.update_plan = None;
            self.libfix_msg = Some(match res {
                Ok(v) => {
                    let added: Vec<String> = v["installed"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|x| x["file"].as_str().map(String::from)).collect())
                        .unwrap_or_default();
                    let left: Vec<String> = v["stillMissing"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|x| x["modId"].as_str().map(String::from)).collect())
                        .unwrap_or_default();
                    if left.is_empty() {
                        (format!("Pronto! Adicionei {} biblioteca(s) que faltavam: {}. Nenhum mod foi removido. Pode abrir o jogo.", added.len(), added.join(", ")), true)
                    } else {
                        (format!("Adicionei {}, mas ainda faltam: {}. Essas não estão no Modrinth nem no servidor da FTB.", if added.is_empty() { "nada".to_string() } else { added.join(", ") }, left.join(", ")), false)
                    }
                }
                Err(e) => (e, false),
            });
            self.installed = None;
            // Check again so the card shows the pack as it is now.
            let gd = std::path::PathBuf::from(&cur_game_dir);
            let ld = cur_loader.clone();
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(crate::health::check_modpack_health(&gd, ld.as_deref()));
            });
            self.health_rx = Some(PackTask::new(&cur_game_dir, rx));
        }
        if let Some(rep) = PackTask::poll(&mut self.health_rx, &cur_game_dir, ui.ctx()) {
            self.health_report = Some((cur_game_dir.clone(), rep));
        }
        if let Some(res) = PackTask::poll(&mut self.update_check_rx, &cur_game_dir, ui.ctx()) {
            match res {
                Ok(plan) => {
                    self.installed_notice = plan.notice();
                    self.selected_updates = plan.available.iter().map(|u| u.old_filename.clone()).collect();
                    self.update_plan = Some((cur_game_dir.clone(), plan));
                }
                Err(e) => self.installed_notice = Some((false, e)),
            }
        }
        let applied = PackTask::poll(&mut self.update_apply_rx, &cur_game_dir, ui.ctx())
            .map(|result| result.map(|r| format!("{} mod(s) atualizados. Backup automático salvo.", r.updated_count)));
        let backup = PackTask::poll(&mut self.backup_busy_rx, &cur_game_dir, ui.ctx());
        for res in applied.into_iter().chain(backup) {
            self.installed_notice = Some(match res {
                Ok(msg) => (true, msg),
                Err(e) => (false, e),
            });
            self.update_plan = None;
            self.update_check_rx = None;
            self.health_rx = None;
            self.health_report = None;
            self.installed = None;
        }
        if let Some(prx) = &self.launch_progress_rx {
            while let Ok(msg) = prx.try_recv() {
                self.launch_status = Some(msg);
            }
        }
        if let Some(rx) = &self.launch_rx {
            if let Ok(res) = rx.try_recv() {
                match res {
                    Ok(v) => {
                        if let Some(path)=self.desk.launch_target.take(){self.settings.last_pack=path;}
                        let msg = v["message"].as_str().unwrap_or("Launcher aberto!").to_string();
                        let provisioned = v["provisioned"].as_bool() == Some(true);
                        let loader_fixed = v["loaderFixed"].as_bool() == Some(true);
                        self.installed_notice = Some((true, msg));
                        if provisioned || loader_fixed {
                            self.detection = None;
                        }
                    }
                    Err(e) => self.installed_notice = Some((false, e)),
                }
                self.launch_rx = None;
                self.launch_progress_rx = None;
                self.launch_status = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
        if let Some(rx) = &self.delete_pack_rx {
            if let Ok(res) = rx.try_recv() {
                match res {
                    Ok(v) => {
                        let msg = v["message"].as_str().unwrap_or("Modpack excluído com sucesso!").to_string();
                        self.installed_notice = Some((true, msg));
                        self.profile_idx = 0;
                        self.installed_custom_dir.clear();
                        self.detection = None;
                        self.installed = None;
                        self.ram_cached = None;
                        self.health_report = None;
                        self.update_plan = None;
                        self.ex.profile_changed();
                    }
                    Err(e) => self.installed_notice = Some((false, e)),
                }
                self.delete_pack_rx = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
        if let Some(prx) = &self.import_pack_progress_rx {
            while let Ok(msg) = prx.try_recv() {
                self.import_pack_status = Some(msg);
            }
        }
        if let Some(rx) = &self.import_pack_rx {
            let result=match rx.try_recv(){
                Ok(res)=>Some(res),
                Err(std::sync::mpsc::TryRecvError::Disconnected)=>Some(Err("A preparação do modpack foi interrompida.".into())),
                Err(std::sync::mpsc::TryRecvError::Empty)=>None,
            };
            if let Some(res) = result {
                match res {
                    Ok((v,fresh)) => {
                        let msg = if let Some(m) = v["message"].as_str() {
                            m.to_string()
                        } else {
                            let name = v["name"].as_str().unwrap_or("Modpack");
                            let files = v["filesInstalled"].as_u64().unwrap_or(0);
                            let ram_note = v["ramAllocatedGb"]
                                .as_u64()
                                .map(|g| format!(" · RAM ajustada para {g} GB"))
                                .unwrap_or_default();
                            format!("Pronto! \"{name}\" importado ({files} arquivo(s){ram_note}). Clique em ▶ Jogar para abrir!")
                        };
                        let new_gd = v["gameDir"].as_str().unwrap_or("").to_string();
                        self.installed_notice = Some((true, msg));
                        if !new_gd.is_empty() {
                            let target = new_gd.trim_end_matches(['/', '\\']).to_lowercase().replace('\\', "/");
                            if let Some(idx) = fresh.profiles.iter().position(|pr| {
                                pr.game_dir
                                    .as_deref()
                                    .map(|g| g.trim_end_matches(['/', '\\']).to_lowercase().replace('\\', "/") == target)
                                    .unwrap_or(false)
                            }) {
                                self.profile_idx = idx;
                                self.settings.last_pack=new_gd;
                            }
                        }
                        self.detection = Some(fresh);
                        self.invalidate_pack_checks();
                        self.installed_tab=InstalledTab::Mods;
                        self.installed = None;
                        self.ram_cached = None;
                        self.ex.profile_changed();
                    }
                    Err(e) => self.installed_notice = Some((false, e)),
                }
                self.import_pack_rx = None;
                self.import_pack_progress_rx = None;
                self.import_pack_status = None;
                ui.ctx().request_repaint();
                return;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
            }
        }

        let is_real_profile = self.profile_idx + 1 < options.len();
        let cur_is_isolated = self
            .detection
            .as_ref()
            .and_then(|d| d.profiles.get(self.profile_idx))
            .map(|pr| pr.isolated)
            .unwrap_or(is_real_profile);

        let pack_name = self
            .detection
            .as_ref()
            .and_then(|d| d.profiles.get(self.profile_idx))
            .map(shell::instance_name)
            .unwrap_or_else(|| {
                std::path::Path::new(&cur_game_dir)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| options[self.profile_idx].0.clone())
            });
        let mods_count = self.installed.as_ref().map(|c| c.mods.len()).unwrap_or(0);
        let pack_info = if !cur_game_dir.is_empty() {
            Some(pack_chat::PackInfo {
                name: pack_name.clone(),
                game_dir: cur_game_dir.clone(),
                mods_dir: mods_dir.clone(),
                mc: cur_mc.clone(),
                loader: cur_loader.clone(),
                mods: mods_count,
            })
        } else {
            None
        };
        self.shell.pack.current = pack_info.clone();

        let avail_w = ui.available_width();
        let pack_chat_shown = pack_info.is_some() && self.pack_chat_is_open(avail_w);
        let pack_has_msgs = pack_info
            .as_ref()
            .and_then(|pk| self.pack_chat_index(&pk.game_dir))
            .map(|i| !self.chats[i].items.is_empty())
            .unwrap_or(false);
        if let Some(pk) = pack_info.as_ref().filter(|_| pack_chat_shown) {
            let max_w = (avail_w - 310.0).clamp(290.0, 560.0);
            let def_w = (avail_w * 0.45).clamp(320.0, 390.0).min(max_w);
            egui::SidePanel::right("pack_chat")
                .resizable(true)
                .default_width(def_w)
                .width_range(290.0..=max_w)
                .show_separator_line(false)
                .frame(
                    egui::Frame::new()
                        .fill(p.bar)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(14)
                        .outer_margin(egui::Margin { left: 16, right: 0, top: 8, bottom: 8 })
                        .inner_margin(egui::Margin::same(0)),
                )
                .show_inside(ui, |ui| self.pack_chat_panel(ui, &p, pk));
        }

        let ic = installed_page::InstalledCtx {
            p,
            options: &options,
            profiles_count,
            pack_name,
            cur_game_dir: cur_game_dir.clone(),
            mods_dir: mods_dir.clone(),
            sh_dir: sh_dir.clone(),
            rp_dir: rp_dir.clone(),
            cur_mc: cur_mc.clone(),
            cur_loader: cur_loader.clone(),
            is_real_profile,
            cur_is_isolated,
            has_pack_info: pack_info.is_some(),
            pack_chat_shown,
            pack_has_msgs,
        };
        let outcome = egui::CentralPanel::default()
            .frame(egui::Frame::new())
            .show_inside(ui, |ui| self.installed_central_ui(ui, ic))
            .inner;
        let ask_ai_health = outcome.ask_ai_health;
        let start_libfix = outcome.start_libfix;
        let ask_ai_inspect = outcome.ask_ai_inspect;
        let ask_ai_crash = outcome.ask_ai_crash;
        let ask_ai_new_pack = outcome.ask_ai_new_pack;
        if let Some(msg) = outcome.ask_ai_prompt {
            if let Some(pk) = pack_info.as_ref() {
                self.shell.pack.open = Some(true);
                self.send_about_pack(msg, pk);
            } else {
                self.view = View::Chat;
                self.send(msg);
            }
        }
        self.remove_dialog(ui.ctx(), &p);
        self.restore_dialog(ui.ctx(), &p);
        self.purge_dialog(ui.ctx(), &p);
        self.delete_pack_dialog(ui.ctx(), &p);
        if start_libfix && self.libfix_rx.is_none() {
            let gd = std::path::PathBuf::from(&cur_game_dir);
            let mc = cur_mc.clone();
            let ld = cur_loader.clone();
            let (tx, rx) = channel();
            let repaint = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(crate::libfix::complete_pack(&gd, mc.as_deref(), ld.as_deref(), &|_| {}));
                repaint.request_repaint();
            });
            self.libfix_rx = Some(PackTask::new(&cur_game_dir, rx));
            self.libfix_msg = None;
        }
        if let Some(msg) = ask_ai_health {
            if let Some(pk) = pack_info.as_ref() {
                self.shell.pack.open = Some(true);
                self.send_about_pack(msg, pk);
            } else {
                self.view = View::Chat;
                self.send(msg);
            }
        } else if let Some(dir) = ask_ai_inspect {
            let prompt = format!("Mostre fotos e me diga o que tem no meu modpack instalado em {dir}");
            if let Some(pk) = pack_info.as_ref() {
                self.shell.pack.open = Some(true);
                self.send_about_pack(prompt, pk);
            } else {
                self.view = View::Chat;
                self.send(prompt);
            }
        } else if let Some(dir) = ask_ai_crash {
            let prompt = format!("Leia o último crash report e log do meu modpack em {dir}, me explique o motivo do erro e me ajude a corrigir.");
            if let Some(pk) = pack_info.as_ref() {
                self.shell.pack.open = Some(true);
                self.send_about_pack(prompt, pk);
            } else {
                self.view = View::Chat;
                self.send(prompt);
            }
        } else if ask_ai_new_pack {
            self.view = View::Chat;
            self.main_draft();
            self.input = "Quero montar um modpack novo para o meu Minecraft — me sugira algumas ideias legais!".into();
        }
    }
}
