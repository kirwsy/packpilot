use super::*;

#[derive(PartialEq, Clone, Copy)]
pub(super) enum PortTab {
    Port,
    Share,
    Export,
    Server,
}

/// The "Portar" page's choices (porting, sharing a world, exporting .mrpack, building a server).
pub(super) struct PortForm {
    /// Index into the source list; the last entry is "another folder".
    pub(super) source: usize,
    pub(super) other: String,
    pub(super) target: String,
    pub(super) loader: String,
    pub(super) copy_config: bool,
    /// The folder the info below was read for.
    pub(super) scanned: String,
    pub(super) scanned_share: bool,
    pub(super) info: Option<Result<(String, String, String, usize), String>>,
    pub(super) worlds: Vec<(String, u64, bool)>,
    /// A game folder to pick when the page opens (from the Installed page).
    pub(super) preselect: Option<String>,
    pub(super) tab: PortTab,
    // "Mandar mundo para amigos"
    pub(super) share_world: String,
    pub(super) share_mods: bool,
    pub(super) share_rx: Option<Receiver<Result<serde_json::Value, String>>>,
    pub(super) share_result: Option<Result<serde_json::Value, String>>,
    // "Exportar modpack (.mrpack)"
    pub(super) export_name: String,
    pub(super) export_unmatched: bool,
    pub(super) export_options: bool,
    pub(super) export_rx: Option<Receiver<Result<serde_json::Value, String>>>,
    pub(super) export_result: Option<Result<serde_json::Value, String>>,
    // "Criar servidor"
    pub(super) server_name: String,
    pub(super) server_world: String,
    pub(super) server_ram_gb: u64,
    pub(super) server_eula: bool,
    pub(super) server_rx: Option<Receiver<Result<serde_json::Value, String>>>,
    pub(super) server_result: Option<Result<serde_json::Value, String>>,
}

impl Default for PortForm {
    fn default() -> Self {
        PortForm {
            tab: PortTab::Port,
            share_world: String::new(),
            share_mods: false,
            share_rx: None,
            share_result: None,
            export_name: String::new(),
            export_unmatched: true,
            export_options: false,
            export_rx: None,
            export_result: None,
            server_name: String::new(),
            server_world: String::new(),
            server_ram_gb: 4,
            server_eula: false,
            server_rx: None,
            server_result: None,
            preselect: None,
            source: 0,
            other: String::new(),
            target: String::new(),
            loader: String::new(),
            copy_config: true,
            scanned: String::new(),
            scanned_share: false,
            info: None,
            worlds: vec![],
        }
    }
}

impl App {
    // ---------- port a modpack ----------

    /// The packs the person can port (or share a world from): each detected profile's game folder
    /// (once per folder), plus the main Minecraft folder when sharing a world if it has saves.
    pub(super) fn port_sources(&mut self) -> Vec<(String, String)> {
        if self.detection.is_none() {
            self.detection = Some(minecraft::detect_profiles(&minecraft::resolve_env(&self.prefs())));
            self.installed = None;
        }
        let root = minecraft::detect_minecraft_path(&minecraft::resolve_env(&self.prefs()))["minecraftDir"].as_str().unwrap_or("").to_string();
        let mut out: Vec<(String, String)> = vec![];
        for pr in &self.detection.as_ref().unwrap().profiles {
            let dir = pr.game_dir.clone().unwrap_or_else(|| root.clone());
            let key = dir.to_lowercase().replace('\\', "/");
            if out.iter().any(|(_, d)| d.to_lowercase().replace('\\', "/") == key) {
                continue;
            }
            let label = if pr.game_dir.is_none() { format!("{} (pasta principal do Minecraft)", pr.title()) } else { pr.title() };
            out.push((label, dir));
        }
        if self.port.tab == PortTab::Share && !root.is_empty() && std::path::Path::new(&root).join("saves").is_dir() {
            let key = root.to_lowercase().replace('\\', "/");
            if !out.iter().any(|(_, d)| d.to_lowercase().replace('\\', "/") == key) {
                out.push((tr("Minecraft principal (pasta .minecraft)", "Main Minecraft installation (.minecraft folder)").into(), root));
            }
        }
        out
    }

    pub(super) fn port_view(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        let sources = self.port_sources();
        if let Some(pre) = self.port.preselect.take() {
            let key = pre.to_lowercase().replace('\\', "/");
            match sources.iter().position(|(_, d)| d.to_lowercase().replace('\\', "/") == key) {
                Some(i) => self.port.source = i,
                None => {
                    self.port.source = sources.len();
                    self.port.other = pre;
                }
            }
        }
        if self.port.source > sources.len() {
            self.port.source = 0;
        }
        let chosen_dir = if self.port.source < sources.len() { sources[self.port.source].1.clone() } else { self.port.other.trim().to_string() };
        let allow_vanilla = self.port.tab == PortTab::Share;
        if chosen_dir != self.port.scanned || self.port.scanned_share != allow_vanilla {
            self.port.scanned = chosen_dir.clone();
            self.port.scanned_share = allow_vanilla;
            self.port.share_result = None;
            self.port.export_result = None;
            self.port.server_result = None;
            self.port.worlds.clear();
            self.port.info = if chosen_dir.is_empty() {
                None
            } else {
                Some(match crate::port::local_info(&minecraft::resolve_env(&self.prefs()), &chosen_dir, !allow_vanilla) {
                    Ok((src, mods, worlds)) => {
                        self.port.export_name = src.name.clone();
                        self.port.server_name = src.name.clone();
                        self.port.worlds = worlds.into_iter().map(|(n, b)| (n, b, true)).collect();
                        Ok((src.name, src.loader.unwrap_or_default(), src.mc.unwrap_or_default(), mods))
                    }
                    Err(e) => Err(e),
                })
            };
        }
        let mut go = false;
        egui::ScrollArea::vertical().id_salt("port_scroll").auto_shrink([false, false]).show(ui, |ui| {
            let width = ui.available_width().min(1180.0);
            let pad = ((ui.available_width() - width) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.add_space(20.0);
                    ui.horizontal(|ui| {
                        let title = match self.port.tab {
                            PortTab::Port => tr("Portar modpack", "Migrate modpack"),
                            PortTab::Share => tr("Mandar mundo", "Share world"),
                            PortTab::Export => tr("Exportar modpack", "Export modpack"),
                            PortTab::Server => tr("Criar servidor", "Create server"),
                        };
                        ui.heading(RichText::new(title).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            egui::Frame::new().fill(p.soft).stroke(Stroke::new(1.0_f32, p.border)).corner_radius(18).inner_margin(egui::Margin::same(3)).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    // right_to_left places items right-to-left, so list rightmost first.
                                    for (label, tab) in [
                                        (tr("Criar servidor", "Create server"), PortTab::Server),
                                        (tr("Exportar pack", "Export pack"), PortTab::Export),
                                        (tr("Mandar mundo", "Share world"), PortTab::Share),
                                        (tr("Portar versão", "Migrate version"), PortTab::Port),
                                    ] {
                                        let sel = self.port.tab == tab;
                                        let b = egui::Button::new(RichText::new(label).size(13.0).color(if sel { p.accent } else { p.secondary }))
                                            .fill(if sel { p.accent_bg } else { Color32::TRANSPARENT })
                                            .stroke(Stroke::NONE)
                                            .corner_radius(15)
                                            .min_size(Vec2::new(0.0, 28.0));
                                        if ui.add(b).clicked() {
                                            self.port.tab = tab;
                                        }
                                    }
                                });
                            });
                        });
                    });
                    let intro = match self.port.tab {
                        PortTab::Port => "Leve um modpack que você já tem, com os seus mundos, para uma versão mais nova do Minecraft. A IA confere cada mod no Modrinth, monta um perfil novo e copia os mundos — o pack e os mundos originais ficam intactos.",
                        PortTab::Share => "Escolha o modpack e o mundo: o app cria um arquivo para mandar para os seus amigos, com um tutorial dentro dizendo onde colocar o mundo e como jogar junto. Cada um fica com o seu personagem, mesmo quando o amigo for o host.",
                        PortTab::Export => "Transforme o seu modpack completo (mods, shaders, texturas, configurações e missões) em um único arquivo .mrpack para seus amigos importarem com um clique no Packpilot, Prism ou Modrinth App.",
                        PortTab::Server => "Monte uma pasta de servidor pronta a partir do seu modpack: remove automaticamente mods só visuais do cliente, inclui configurações e missões, pode levar um mundo com personagens separados e gera o script para ligar.",
                    };
                    ui.label(RichText::new(intro).color(p.muted));
                    ui.add_space(10.0);
                    card(ui, &p, |ui| {
                        ui.label(RichText::new(if self.port.tab == PortTab::Share { "1. De qual modpack ou Minecraft?" } else { tr("1. Qual modpack?", "1. Which modpack?") }).strong().size(16.0));
                        ui.add_space(2.0);
                        let current = if self.port.source < sources.len() { sources[self.port.source].0.clone() } else { tr("Outra pasta…", "Other folder…").to_string() };
                        egui::ComboBox::from_id_salt("port_src").width(ui.available_width()).selected_text(current).show_ui(ui, |ui| {
                            for (i, (label, _)) in sources.iter().enumerate() {
                                ui.selectable_value(&mut self.port.source, i, label);
                            }
                            ui.selectable_value(&mut self.port.source, sources.len(), tr("Outra pasta… (CurseForge, outro launcher, backup)", "Other folder… (CurseForge, another launcher, backup)"));
                        });
                        if self.port.source == sources.len() {
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut self.port.other).hint_text(tr("cole a pasta do modpack (a que tem mods e saves)", "paste the modpack folder (containing mods and saves)")).desired_width(width - 190.0));
                                if ui.button(tr("Escolher pasta…", "Choose folder…")).clicked() {
                                    if let Some(d) = rfd::FileDialog::new().set_title(tr("Escolha a pasta do modpack", "Choose modpack folder")).pick_folder() {
                                        self.port.other = d.to_string_lossy().to_string();
                                    }
                                }
                            });
                        }
                        match &self.port.info {
                            Some(Ok((name, loader, mc, mods))) => {
                                let summary = if *mods == 0 && loader.is_empty() {
                                    let w = self.port.worlds.len();
                                    format!("{name} · {w} mundo(s) salvo(s)")
                                } else {
                                    let mut parts = vec![name.clone()];
                                    match (loader.is_empty(), mc.is_empty()) {
                                        (false, false) => parts.push(format!("{} {mc}", loader_label(loader))),
                                        (false, true) => parts.push(loader_label(loader).to_string()),
                                        (true, false) => parts.push(mc.clone()),
                                        (true, true) => {}
                                    }
                                    parts.push(format!("{mods} mod(s)"));
                                    if matches!(self.port.tab, PortTab::Share | PortTab::Server) {
                                        parts.push(format!("{} mundo(s)", self.port.worlds.len()));
                                    }
                                    parts.join(" · ")
                                };
                                ui.label(RichText::new(summary).color(p.accent));
                            }
                            Some(Err(e)) => {
                                ui.label(RichText::new(e).color(p.danger).size(12.5));
                            }
                            None if sources.is_empty() => {
                                ui.label(RichText::new("Nenhum modpack encontrado no seu launcher. Escolha a pasta dele em \"Outra pasta…\".").color(p.muted).size(12.5));
                            }
                            None => {}
                        }
                    });
                    ui.add_space(10.0);
                    match self.port.tab {
                        PortTab::Share => {
                            self.share_card(ui, &p, &chosen_dir);
                            ui.add_space(24.0);
                            return;
                        }
                        PortTab::Export => {
                            self.export_card(ui, &p, &chosen_dir);
                            ui.add_space(24.0);
                            return;
                        }
                        PortTab::Server => {
                            self.server_card(ui, &p, &chosen_dir);
                            ui.add_space(24.0);
                            return;
                        }
                        PortTab::Port => {}
                    }
                    card(ui, &p, |ui| {
                        ui.label(RichText::new(tr("2. Para qual versão?", "2. Which version?")).strong().size(16.0));
                        hrow(ui, |ui| {
                            ui.label("Minecraft");
                            let t = if self.port.target.is_empty() { tr("escolha…", "choose…").to_string() } else { self.port.target.clone() };
                            egui::ComboBox::from_id_salt("port_ver").width(150.0).height(360.0).selected_text(t).show_ui(ui, |ui| {
                                for v in &self.versions {
                                    ui.selectable_value(&mut self.port.target, v.clone(), v);
                                }
                            });
                            ui.add_space(12.0);
                            ui.label("Loader");
                            let lt = if self.port.loader.is_empty() { tr("O mesmo do pack", "Same as pack") } else { loader_label(&self.port.loader) };
                            egui::ComboBox::from_id_salt("port_loader").width(150.0).selected_text(lt).show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.port.loader, String::new(), tr("O mesmo do pack", "Same as pack"));
                                for id in ["fabric", "forge", "neoforge"] {
                                    ui.selectable_value(&mut self.port.loader, id.to_string(), loader_label(id));
                                }
                            });
                        });
                        if let Some(Ok((_, _, mc, _))) = &self.port.info {
                            if !mc.is_empty() && !self.port.target.is_empty() && version_older(&self.port.target, mc) {
                                ui.label(RichText::new(format!("{} é mais antiga que a {mc} do pack: mundos não voltam de versão.", self.port.target)).color(p.danger).size(12.5));
                            }
                        }
                    });
                    ui.add_space(10.0);
                    card(ui, &p, |ui| {
                        ui.label(RichText::new(tr("3. Quais mundos levar?", "3. Which worlds should be included?")).strong().size(16.0));
                        if self.port.worlds.is_empty() {
                            ui.label(RichText::new("Esse pack não tem mundos salvos (ou a pasta ainda não foi escolhida).").color(p.muted).size(12.5));
                        }
                        for (name, bytes, on) in self.port.worlds.iter_mut() {
                            ui.horizontal(|ui| {
                                ui.checkbox(on, name.as_str());
                                ui.label(RichText::new(format_size(*bytes)).size(12.0).color(p.muted));
                            });
                        }
                        ui.add_space(4.0);
                        ui.checkbox(&mut self.port.copy_config, tr("Levar as configurações dos mods também", "Include mod settings"));
                        ui.label(RichText::new("Os mundos são copiados. Ao abrir a cópia na versão nova, o Minecraft atualiza o mundo; blocos e itens de mods que não tiverem versão nova somem dessa cópia.").size(12.0).color(p.muted));
                    });
                    ui.add_space(14.0);
                    let ready = matches!(self.port.info, Some(Ok(_))) && !self.port.target.is_empty() && self.running.is_none();
                    ui.horizontal(|ui| {
                        let b = egui::Button::new(RichText::new(tr("Conferir e portar", "Review and migrate")).color(p.on_accent).strong()).fill(p.accent).min_size(Vec2::new(180.0, 36.0)).corner_radius(18);
                        if ui.add_enabled(ready, b).clicked() {
                            go = true;
                        }
                        if !ready {
                            let why = if self.running.is_some() { "Espere a conversa atual terminar." } else { tr("Escolha o modpack e a versão nova.", "Choose a modpack and the new version.") };
                            ui.label(RichText::new(why).size(12.5).color(p.muted));
                        } else {
                            ui.label(RichText::new(tr("A IA mostra o que dá pra portar e pede o seu OK antes de instalar.", "AI will show what can be migrated and ask for approval before installing.")).size(12.5).color(p.muted));
                        }
                    });
                    ui.add_space(24.0);
                });
            });
        });
        if go {
            let Some(Ok((name, _, _, _))) = &self.port.info else { return };
            let worlds: Vec<String> = self.port.worlds.iter().filter(|w| w.2).map(|w| format!("\"{}\"", w.0)).collect();
            let worlds_text = if self.port.worlds.is_empty() {
                tr("Esse pack não tem mundos.", "This pack has no worlds.").to_string()
            } else if worlds.is_empty() {
                tr("Não leve nenhum mundo.", "Skip all worlds.").to_string()
            } else {
                format!("Leve estes mundos: {}.", worlds.join(", "))
            };
            let loader = if self.port.loader.is_empty() { String::new() } else { format!(" com {}", loader_label(&self.port.loader)) };
            let config = if self.port.copy_config { "Leve as configurações dos mods." } else { "Não leve as configurações dos mods." };
            let msg = format!(
                "Quero portar meu modpack \"{name}\" para o Minecraft {}{loader}, incluindo os mundos. Pasta do modpack: {}\n{worlds_text} {config}\nConfira primeiro o que dá pra portar e me diga antes de fazer.",
                self.port.target, self.port.scanned
            );
            // A port gets a fresh conversation of its own.
            if !self.chats[self.current].items.is_empty() {
                self.chats.insert(0, Chat::new());
                self.current = 0;
            }
            self.view = View::Chat;
            self.send(msg);
        }
    }

    /// "Mandar mundo para amigos": a .zip of one world with a guide, characters kept apart.
    fn share_card(&mut self, ui: &mut egui::Ui, p: &Palette, source_dir: &str) {
        if let Some(rx) = &self.port.share_rx {
            if let Ok(r) = rx.try_recv() {
                self.port.share_result = Some(r);
                self.port.share_rx = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
        let names: Vec<String> = self.port.worlds.iter().map(|w| w.0.clone()).collect();
        if !names.contains(&self.port.share_world) {
            self.port.share_world = names.first().cloned().unwrap_or_default();
        }
        let has_mods = matches!(&self.port.info, Some(Ok((_, _, _, m))) if *m > 0);
        card(ui, p, |ui| {
            ui.label(RichText::new(tr("2. Qual mundo?", "2. Which world?")).strong().size(16.0));
            ui.add_space(2.0);
            if names.is_empty() {
                ui.label(RichText::new("Escolha acima um modpack ou pasta do Minecraft que tenha mundos salvos.").color(p.muted).size(12.5));
                return;
            }
            let prev_world = self.port.share_world.clone();
            hrow(ui, |ui| {
                ui.label(tr("Mundo", "World"));
                egui::ComboBox::from_id_salt("share_world").width(260.0).selected_text(self.port.share_world.clone()).show_ui(ui, |ui| {
                    for n in &names {
                        ui.selectable_value(&mut self.port.share_world, n.clone(), n);
                    }
                });
            });
            if self.port.share_world != prev_world {
                self.port.share_result = None;
            }
            if has_mods {
                ui.checkbox(&mut self.port.share_mods, "Mandar os mods do pack junto (para quem ainda não tem o pack)");
            }
            ui.label(RichText::new("O arquivo vai para a sua pasta Downloads. Dentro dele: o mundo e o \"COMO USAR - LEIA PRIMEIRO.txt\" (onde colocar o mundo, versão e mods certos, como abrir para LAN ou pela internet). Na cópia, o seu personagem fica guardado na sua conta: quem hospedar joga com o próprio personagem e você recebe o seu ao entrar. O mundo original não muda.").size(12.0).color(p.muted));
            ui.add_space(4.0);
            let busy = self.port.share_rx.is_some();
            ui.horizontal(|ui| {
                let b = egui::Button::new(RichText::new(tr("Criar arquivo para mandar", "Create file to share")).color(p.on_accent).strong()).fill(p.accent).min_size(Vec2::new(200.0, 34.0)).corner_radius(17);
                if ui.add_enabled(!busy && !self.port.share_world.is_empty(), b).clicked() {
                    let env = minecraft::resolve_env(&self.prefs());
                    let args = serde_json::json!({"source_dir": source_dir, "world": self.port.share_world, "include_mods": has_mods && self.port.share_mods});
                    let (tx, rx) = channel();
                    std::thread::spawn(move || {
                        let _ = tx.send(crate::share::share_world(&env, &args, &|_| {}));
                    });
                    self.port.share_rx = Some(rx);
                    self.port.share_result = None;
                }
                if busy {
                    ui.add(egui::Spinner::new().color(p.accent));
                    ui.label(RichText::new("Copiando o mundo… (mundos grandes levam um tempinho)").size(12.5).color(p.muted));
                }
            });
            match &self.port.share_result {
                Some(Ok(v)) => {
                    let file = v["file"].as_str().unwrap_or("");
                    let short = std::path::Path::new(file).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                    ui.label(RichText::new(format!("Pronto! \"{short}\" ({} MB) está na pasta Downloads. Mande esse arquivo para o seu amigo: o tutorial está dentro dele.", v["sizeMb"])).color(p.accent));
                    if v["charactersSeparated"].as_bool() == Some(true) {
                        let who = v["ownerName"].as_str().map(|n| format!("O personagem de {n}")).unwrap_or_else(|| "O seu personagem".into());
                        let others = v["otherPlayersPreserved"].as_u64().unwrap_or(0);
                        let extra = if others > 0 { format!(" Os dados de outros {others} jogador(es) já salvos no mundo também ficaram separados.") } else { String::new() };
                        ui.label(RichText::new(format!("{who} foi guardado separado: quem hospedar fica com o próprio personagem, e você recebe o seu de volta ao entrar.{extra}")).size(12.5).color(p.muted));
                    }
                    if ui.button(tr("📂  Abrir pasta", "📂  Open folder")).clicked() {
                        minecraft::open_folder(v["folder"].as_str().unwrap_or(""));
                    }
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e).color(p.danger));
                }
                None => {}
            }
        });
    }

    /// "Exportar modpack (.mrpack)": package mods, shaders, resource packs, configs and quests.
    fn export_card(&mut self, ui: &mut egui::Ui, p: &Palette, source_dir: &str) {
        if let Some(rx) = &self.port.export_rx {
            if let Ok(r) = rx.try_recv() {
                self.port.export_result = Some(r);
                self.port.export_rx = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
        let ok_src = matches!(self.port.info, Some(Ok(_)));
        card(ui, p, |ui| {
            ui.label(RichText::new(tr("2. Opções do arquivo .mrpack", "2. .mrpack options")).strong().size(16.0));
            ui.add_space(4.0);
            if !ok_src {
                ui.label(RichText::new("Escolha acima a pasta de um modpack válido.").color(p.muted).size(12.5));
                return;
            }
            ui.horizontal(|ui| {
                ui.label(tr("Nome do pack", "Pack name"));
                ui.add(egui::TextEdit::singleline(&mut self.port.export_name).hint_text(tr("ex.: Meu Modpack", "e.g. My Modpack")).desired_width(280.0));
            });
            ui.checkbox(&mut self.port.export_unmatched, "Incluir mods que não estão no Modrinth direto dentro do arquivo");
            ui.checkbox(&mut self.port.export_options, "Incluir também minhas configurações de vídeo e teclas (options.txt)");
            ui.label(RichText::new("Todas as configurações de mods (pasta config) e missões criadas entram automaticamente no .mrpack. O arquivo é salvo na pasta Downloads.").size(12.0).color(p.muted));
            ui.add_space(6.0);
            let busy = self.port.export_rx.is_some();
            ui.horizontal(|ui| {
                let b = egui::Button::new(RichText::new(tr("Exportar modpack (.mrpack)", "Export modpack (.mrpack)")).color(p.on_accent).strong()).fill(p.accent).min_size(Vec2::new(220.0, 34.0)).corner_radius(17);
                if ui.add_enabled(!busy, b).clicked() {
                    let env = minecraft::resolve_env(&self.prefs());
                    let args = serde_json::json!({
                        "source_dir": source_dir,
                        "pack_name": self.port.export_name,
                        "include_unmatched": self.port.export_unmatched,
                        "include_options": self.port.export_options,
                    });
                    let (tx, rx) = channel();
                    std::thread::spawn(move || {
                        let _ = tx.send(crate::export::export_mrpack(&env, &args, &|_| {}));
                    });
                    self.port.export_rx = Some(rx);
                    self.port.export_result = None;
                }
                if busy {
                    ui.add(egui::Spinner::new().color(p.accent));
                    ui.label(RichText::new(tr("Empacotando o modpack…", "Packaging modpack…")).size(12.5).color(p.muted));
                }
            });
            match &self.port.export_result {
                Some(Ok(v)) => {
                    let file = v["file"].as_str().unwrap_or("");
                    let short = std::path::Path::new(file).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                    ui.label(RichText::new(format!("Pronto! \"{short}\" ({} MB) foi salvo em Downloads ({} mods via Modrinth, {} arquivos incluídos).", v["sizeMb"], v["modrinthFiles"], v["overridesCount"])).color(p.accent));
                    if ui.button(tr("📂  Abrir pasta", "📂  Open folder")).clicked() {
                        minecraft::open_folder(v["folder"].as_str().unwrap_or(""));
                    }
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e).color(p.danger));
                }
                None => {}
            }
        });
    }

    /// "Criar servidor": build a ready-to-run dedicated server folder filtering client-only mods.
    fn server_card(&mut self, ui: &mut egui::Ui, p: &Palette, source_dir: &str) {
        if let Some(rx) = &self.port.server_rx {
            if let Ok(r) = rx.try_recv() {
                self.port.server_result = Some(r);
                self.port.server_rx = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
        let ok_src = matches!(self.port.info, Some(Ok(_)));
        let worlds: Vec<String> = self.port.worlds.iter().map(|w| w.0.clone()).collect();
        if !self.port.server_world.is_empty() && !worlds.contains(&self.port.server_world) {
            self.port.server_world.clear();
        }
        card(ui, p, |ui| {
            ui.label(RichText::new(tr("2. Configurar o servidor", "2. Configure server")).strong().size(16.0));
            ui.add_space(4.0);
            if !ok_src {
                ui.label(RichText::new("Escolha acima a pasta de um modpack válido.").color(p.muted).size(12.5));
                return;
            }
            egui::Grid::new("server_grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label(tr("Nome do servidor", "Server name"));
                ui.add(egui::TextEdit::singleline(&mut self.port.server_name).hint_text(tr("ex.: Meu Servidor", "e.g. My Server")).desired_width(260.0));
                ui.end_row();
                ui.label(tr("Levar um mundo", "Include a world"));
                let w_lbl = if self.port.server_world.is_empty() { tr("Nenhum (gerar mundo novo)", "None (generate a new world)").to_string() } else { self.port.server_world.clone() };
                egui::ComboBox::from_id_salt("srv_world").width(260.0).selected_text(w_lbl).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.port.server_world, String::new(), tr("Nenhum (gerar mundo novo)", "None (generate a new world)"));
                    for w in &worlds {
                        ui.selectable_value(&mut self.port.server_world, w.clone(), w);
                    }
                });
                ui.end_row();
                ui.label(tr("Memória RAM", "RAM"));
                ui.horizontal(|ui| {
                    ui.add(egui::Slider::new(&mut self.port.server_ram_gb, 2..=16).suffix(" GB"));
                    ui.label(RichText::new("(4 a 6 GB é ótimo para a maioria dos packs)").size(12.0).color(p.muted));
                });
                ui.end_row();
            });
            ui.add_space(4.0);
            ui.checkbox(&mut self.port.server_eula, "Concordo com o EULA do Minecraft (já deixar eula=true pronto para ligar)");
            ui.label(RichText::new("Mods só visuais/do cliente (Sodium, Iris, minimapas, HUDs) são removidos automaticamente da pasta do servidor. Se levar um mundo, seu personagem já vai separado na sua conta.").size(12.0).color(p.muted));
            ui.label(RichText::new("Esta pasta é para mandar a uma hospedagem. Para ligar o servidor neste computador (ou num Mac só de servidor), use a página Servidor.").size(12.0).color(p.muted));
            ui.add_space(6.0);
            let busy = self.port.server_rx.is_some();
            ui.horizontal(|ui| {
                let b = egui::Button::new(RichText::new(tr("Criar pasta do servidor", "Create server folder")).color(p.on_accent).strong()).fill(p.accent).min_size(Vec2::new(210.0, 34.0)).corner_radius(17);
                if ui.add_enabled(!busy, b).clicked() {
                    let env = minecraft::resolve_env(&self.prefs());
                    let args = serde_json::json!({
                        "source_dir": source_dir,
                        "pack_name": self.port.server_name,
                        "world": self.port.server_world,
                        "ram_gb": self.port.server_ram_gb,
                        "accept_eula": self.port.server_eula,
                    });
                    let (tx, rx) = channel();
                    std::thread::spawn(move || {
                        let _ = tx.send(crate::server::create_server_pack(&env, &args, &|_| {}));
                    });
                    self.port.server_rx = Some(rx);
                    self.port.server_result = None;
                }
                if busy {
                    ui.add(egui::Spinner::new().color(p.accent));
                    ui.label(RichText::new("Montando servidor e filtrando mods do cliente…").size(12.5).color(p.muted));
                }
            });
            match &self.port.server_result {
                Some(Ok(v)) => {
                    let skipped = v["skippedClientMods"].as_array().map(|a| a.len()).unwrap_or(0);
                    ui.label(RichText::new(format!("Servidor pronto em Downloads! {} mod(s) no servidor ({} mod(s) só visuais removidos). Abra \"iniciar-servidor.bat\" e leia o tutorial dentro da pasta.", v["includedModsCount"], skipped)).color(p.accent));
                    if ui.button(tr("📂  Abrir pasta do servidor", "📂  Open server folder")).clicked() {
                        minecraft::open_folder(v["folder"].as_str().unwrap_or(""));
                    }
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e).color(p.danger));
                }
                None => {}
            }
        });
    }
}
