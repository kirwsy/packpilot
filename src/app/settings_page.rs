use super::*;

impl App {
    pub(super) fn cli_models_for(&self, id: &str) -> Vec<crate::cli::CliModelOption> {
        self.cli_models_catalog.get(id).cloned().unwrap_or_default()
    }

    pub(super) fn cli_model_display_label(&self, provider_id: &str, model_id: &str) -> String {
        let m = model_id.trim();
        if let Some(list) = self.cli_models_catalog.get(provider_id) {
            if let Some(opt) = list.iter().find(|o| o.id == m || o.effort_variants.iter().any(|(_, v)| v == m)) {
                return opt.label.clone();
            }
        }
        if m.is_empty() {
            tr("Padrão da conta", "Account default").to_string()
        } else {
            m.to_string()
        }
    }

    pub(super) fn ai_ready_live(&self) -> bool {
        if self.settings.format() == storage::ApiFormat::Cli {
            return self
                .cli_statuses
                .iter()
                .find(|s| s.id == self.settings.provider)
                .map(|s| s.installed && s.logged_in)
                .unwrap_or(false);
        }
        self.settings.ai_ready()
    }

    pub(super) fn ai_probing_current(&self) -> bool {
        self.settings.format() == storage::ApiFormat::Cli
            && self.cli_probe_rx.is_some()
            && !self.cli_statuses.iter().any(|s| s.id == self.settings.provider)
    }

    pub(super) fn ai_needs_login(&self) -> bool {
        self.settings.format() == storage::ApiFormat::Cli
            && self
                .cli_statuses
                .iter()
                .find(|s| s.id == self.settings.provider)
                .is_some_and(|s| s.installed && !s.logged_in)
    }

    pub(super) fn trigger_cli_probe(&mut self) {
        self.cli_probe_rx = Some(crate::cli::probe_stream());
        self.cli_models_rx = Some(crate::cli::fetch_live_models_stream());
    }
}

impl App {
    pub(super) fn appearance_controls(&mut self, ui: &mut egui::Ui, p: &Palette) {
        ui.label(RichText::new("Idioma / Language").strong().size(17.0));
        ui.horizontal_wrapped(|ui| {
            for (pref, name) in [("", "Automático / Auto"), ("pt-BR", "Português (Brasil)"), ("en", "English")] {
                ui.radio_value(&mut self.settings.language, pref.to_owned(), name);
            }
        });
        ui.add_space(10.0);
        ui.label(RichText::new(tr("Aparência", "Appearance")).strong().size(17.0));
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut self.settings.dark, true, tr("Escuro", "Dark"));
            ui.radio_value(&mut self.settings.dark, false, tr("Claro", "Light"));
            ui.add_space(10.0);
            ui.checkbox(
                &mut self.settings.high_contrast,
                tr("Alto contraste (WCAG AAA)", "High contrast (WCAG AAA)"),
            );
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("Escala da interface", "Interface scale")).size(13.5).color(p.secondary));
            let cur_scale = self.settings.clamped_ui_scale_pct();
            for pct in [90u16, 100, 110, 120, 125] {
                if ui.selectable_label(cur_scale == pct, format!("{pct}%")).clicked() {
                    self.settings.ui_scale_pct = pct;
                }
            }
            ui.label(RichText::new("Ctrl + / Ctrl - / Ctrl 0").size(11.5).color(p.muted));
        });
    }

    pub(super) fn support_button(&mut self, ui: &mut egui::Ui) {
        if ui
            .button(tr(
                "Exportar pacote de suporte (.zip)",
                "Export support bundle (.zip)",
            ))
            .clicked()
        {
            self.ex.support_open = true;
        }
    }

    pub(super) fn support_dialog(&mut self, ctx: &egui::Context) {
        if !self.ex.support_open {
            return;
        }
        egui::Modal::new("support_bundle".into()).show(ctx,|ui|{
            ui.set_width((ctx.screen_rect().width()-64.).clamp(190.,450.));
            ui.heading(tr("Pacote de suporte","Support bundle"));
            ui.label(tr("Inclui versão, sistema, preferências, cache, contagens de mods e perfis, histórico de rede e trechos sanitizados dos logs do app e do pack selecionado.",
                "Includes version, system, preferences, cache, mod and profile counts, network history and sanitized excerpts from app and selected pack logs."));
            ui.label(tr("Exclui conversas, anexos, mundos, saves, credenciais, chaves, cookies e tokens. Revise o ZIP antes de compartilhar. Nada é enviado automaticamente.",
                "Excludes chats, attachments, worlds, saves, credentials, keys, cookies and tokens. Review the ZIP before sharing. Nothing is uploaded automatically."));
            if !self.ex.support_result.is_empty(){ui.label(&self.ex.support_result);}
            ui.horizontal_wrapped(|ui|{
                if ui.button(tr("Salvar ZIP…","Save ZIP…")).clicked(){
                    if let Some(dest)=rfd::FileDialog::new().add_filter("ZIP",&["zip"])
                        .set_file_name(format!("packpilot-support-v{}.zip",env!("CARGO_PKG_VERSION"))).save_file(){
                        let active=self.support_target();
                        let profiles=&self.detection.as_ref().unwrap().profiles;
                        self.ex.support_result=match crate::support::export_support_bundle(&self.settings,profiles,active.as_deref(),&dest){
                            Ok(())=>tr("Pacote salvo.","Bundle saved.").into(),
                            Err(e)=>format!("{} {e}",tr("Falha ao exportar.","Export failed.")),
                        };
                    }
                }
                if ui.button(tr("Fechar","Close")).clicked(){self.ex.support_open=false;self.ex.support_result.clear();}
            });
        });
    }

    // ---------- settings ----------

    pub(super) fn settings_view(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        egui::ScrollArea::vertical().id_salt("settings_scroll").auto_shrink([false, false]).show(ui, |ui| {
            let width = ui.available_width().min(1100.0);
            let pad = ((ui.available_width() - width) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.add_space(12.0);
                    ui.heading(RichText::new(tr("Configurações", "Settings")).strong());
                    card(ui,&p,|ui|{
                        self.update_controls(ui,true);
                        ui.separator();
                        ui.strong(tr("Suporte e diagnóstico","Support and diagnostics"));
                        self.support_button(ui);
                    });
                    card(ui, &p, |ui| {
                        if ui.button(tr("Reabrir guia inicial", "Reopen setup guide")).clicked() {
                            self.guide.reopen();
                        }
                        self.appearance_controls(ui, &p);
                    });
                    ui.add_space(6.0);
                    card(ui, &p, |ui| {
                        ui.label(RichText::new(tr("Cache e desempenho", "Cache & performance")).strong().size(17.0));
                        ui.label(
                            RichText::new(tr(
                                "Metadados de .jar e ícones ficam em cache local para acelerar packs grandes. Configurações, conversas e backups nunca são apagados.",
                                "Cached .jar metadata and icons speed up large modpacks. Settings, chats, and backups are never deleted.",
                            ))
                            .size(12.5)
                            .color(p.muted),
                        );
                        ui.add_space(6.0);
                        let cache_id = ui.id().with("disk_cache_panel");
                        let (mut stats, mut msg) = ui
                            .data_mut(|d| d.get_temp::<(storage::cache::CacheStats, String)>(cache_id))
                            .unwrap_or_else(|| (storage::cache::inspect(), String::new()));
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{}: {} ({} {})",
                                    tr("Uso atual", "Current usage"),
                                    format_size(stats.total_bytes),
                                    stats.file_count,
                                    if stats.file_count == 1 { tr("arquivo", "file") } else { tr("arquivos", "files") }
                                ))
                                .strong()
                                .size(13.0),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "· {} {} · {} {} · {} {}",
                                    tr("Ícones", "Icons"),
                                    format_size(stats.icons_bytes),
                                    tr("Metadados JAR", "JAR metadata"),
                                    format_size(stats.jar_cache_bytes),
                                    tr("Outros", "Other"),
                                    format_size(stats.other_bytes)
                                ))
                                .size(12.0)
                                .color(p.muted),
                            );
                        });
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(tr("Limite de cache (LRU)", "Cache limit (LRU)")).size(13.0).color(p.secondary));
                            let cur_lim = self.settings.clamped_cache_limit_mb();
                            for mb in [64u32, 128, 256, 512, 1024] {
                                let lbl = if mb >= 1024 { "1 GB".to_string() } else { format!("{mb} MB") };
                                if ui.selectable_label(cur_lim == mb, lbl).clicked() {
                                    self.settings.cache_limit_mb = mb;
                                }
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(tr("Aplicar limite agora", "Apply limit now")).clicked() {
                                match storage::cache::enforce_limit(self.settings.clamped_cache_limit_mb()) {
                                    Ok(res) => {
                                        stats = storage::cache::inspect();
                                        msg = if res.removed_files == 0 {
                                            tr("O cache já está dentro do limite.", "Cache is already within the limit.").into()
                                        } else {
                                            format!(
                                                "{} ({} {})",
                                                tr("Cache reduzido", "Cache trimmed"),
                                                format_size(res.freed_bytes),
                                                tr("liberados", "freed")
                                            )
                                        };
                                    }
                                    Err(e) => msg = e,
                                }
                            }
                            if ui.button(tr("Limpar cache", "Clear cache")).clicked() {
                                match storage::cache::clear() {
                                    Ok(res) => {
                                        stats = storage::cache::inspect();
                                        msg = format!(
                                            "{} ({} {})",
                                            tr("Cache limpo", "Cache cleared"),
                                            format_size(res.freed_bytes),
                                            tr("liberados", "freed")
                                        );
                                    }
                                    Err(e) => msg = e,
                                }
                            }
                            if ui.button(tr("Atualizar", "Refresh")).clicked() {
                                stats = storage::cache::inspect();
                                msg.clear();
                            }
                            if !msg.is_empty() {
                                ui.label(RichText::new(&msg).size(12.0).color(p.accent));
                            }
                        });
                        ui.data_mut(|d| d.insert_temp(cache_id, (stats, msg)));
                    });
                    preferences::memory(ui);
                    ui.add_space(6.0);
                    card(ui, &p, |ui| {
                        ui.label(RichText::new(tr("Sua IA", "Your AI")).strong().size(17.0));
                        ui.label(
                            RichText::new(
                                tr("Escolha um provedor instalado no computador, uma chave de API ou um modelo local.", "Choose an installed provider, an API key or a local model."),
                            )
                            .color(p.muted),
                        );
                        ui.add_space(8.0);
                        // Segmented switcher: CLI (default, OpenBots-style) vs API Key / Local AI
                        egui::Frame::new()
                            .fill(p.bg)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(egui::Margin::same(4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let cli_active = !self.settings_api_tab;
                                    let b1 = egui::Button::new(
                                        RichText::new(tr("Provedores via CLI", "CLI providers"))
                                            .size(13.5)
                                            .strong()
                                            .color(if cli_active { p.on_accent } else { p.text }),
                                    )
                                    .fill(if cli_active { p.accent } else { Color32::TRANSPARENT })
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(7));
                                    if ui.add(b1).clicked() {
                                        self.settings_api_tab = false;
                                    }
                                    let api_active = self.settings_api_tab;
                                    let b2 = egui::Button::new(
                                        RichText::new(tr("Chave de API / IA local", "API key / Local AI"))
                                            .size(13.5)
                                            .strong()
                                            .color(if api_active { p.on_accent } else { p.text }),
                                    )
                                    .fill(if api_active { p.accent } else { Color32::TRANSPARENT })
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(7));
                                    if ui.add(b2).clicked() {
                                        self.settings_api_tab = true;
                                    }
                                });
                            });
                        ui.add_space(12.0);

                        if !self.settings_api_tab {
                            self.settings_cli_tab(ui, &p);
                        } else {
                            self.settings_api_key_tab(ui, &p);
                        }

                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.label(RichText::new(tr("Favoritos (troca rápida na conversa)", "Favorites (quick switch in chat)")).strong().size(14.5));
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut self.fav_name_input).hint_text(tr("apelido (ex.: Forte p/ missões, Rápido local)", "nickname (e.g. Quest writer, Fast local)")).desired_width(270.0));
                            if ui.add_enabled(self.ai_ready_live(), egui::Button::new(tr("★  Salvar IA atual como favorito", "★  Save current AI as favorite"))).clicked() {
                                let c = self.settings.current();
                                let model_label = if c.model.trim().is_empty() { tr("Padrão", "Default") } else { c.model.trim() };
                                let label = if self.fav_name_input.trim().is_empty() {
                                    format!("{} · {}", storage::preset(&self.settings.provider).label, model_label)
                                } else {
                                    self.fav_name_input.trim().to_string()
                                };
                                let fav = storage::AiFavorite { name: label, provider: self.settings.provider.clone(), model: c.model.trim().to_string() };
                                if !self.settings.favorites.contains(&fav) {
                                    self.settings.favorites.push(fav);
                                }
                                self.fav_name_input.clear();
                            }
                        });
                        let mut apply_fav: Option<storage::AiFavorite> = None;
                        let mut del_fav: Option<usize> = None;
                        for (i, fav) in self.settings.favorites.iter().enumerate() {
                            ui.horizontal(|ui| {
                                let m = if fav.model.is_empty() { tr("Padrão", "Default") } else { &fav.model };
                                ui.label(RichText::new(format!("★ {} — {} ({})", fav.name, storage::preset(&fav.provider).label, m)).size(13.0));
                                if ui.small_button(tr("Usar", "Use")).clicked() {
                                    apply_fav = Some(fav.clone());
                                }
                                if ui.small_button("✖").clicked() {
                                    del_fav = Some(i);
                                }
                            });
                        }
                        if let Some(f) = apply_fav {
                            self.settings.apply_favorite(&f);
                            if storage::preset(&f.provider).format == storage::ApiFormat::Cli {
                                self.cli_selected = f.provider;
                            }
                        }
                        if let Some(i) = del_fav {
                            self.settings.favorites.remove(i);
                        }
                    });
                    ui.add_space(12.0);
                    card(ui, &p, |ui| {
                        ui.label(RichText::new("Minecraft").strong().size(17.0));
                        egui::Grid::new("mc_grid").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
                            ui.label("Launcher");
                            let txt = match self.settings.launcher.as_str() {
                                "official" => tr("Launcher oficial", "Official launcher"),
                                "prism" => "Prism Launcher",
                                _ => tr("Automático", "Automatic"),
                            };
                            egui::ComboBox::from_id_salt("launcher").selected_text(txt).show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.settings.launcher, "auto".to_string(), tr("Automático", "Automatic"));
                                ui.selectable_value(&mut self.settings.launcher, "official".to_string(), tr("Launcher oficial", "Official launcher"));
                                ui.selectable_value(&mut self.settings.launcher, "prism".to_string(), "Prism Launcher");
                            });
                            ui.end_row();
                            ui.label(tr("Pasta .minecraft", ".minecraft folder"));
                            ui.add(egui::TextEdit::singleline(&mut self.settings.minecraft_dir).hint_text(minecraft::default_official_dir().to_string_lossy()).desired_width(420.0));
                            ui.end_row();
                            ui.label(tr("Pasta do Prism", "Prism folder"));
                            ui.add(egui::TextEdit::singleline(&mut self.settings.prism_dir).hint_text(minecraft::default_prism_dir().to_string_lossy()).desired_width(420.0));
                            ui.end_row();
                        });
                        let found = minecraft::detect_minecraft_path(&minecraft::resolve_env(&self.prefs()));
                        let ok = found["exists"].as_bool() == Some(true);
                        ui.label(
                            RichText::new(if ok {
                                crate::i18n::fmt!("Usando: {} ({})", "Using: {} ({})", found["minecraftDir"].as_str().unwrap_or(""), found["launcher"].as_str().unwrap_or(""))
                            } else {
                                "Não encontrei o Minecraft nessa pasta. Abra o launcher e jogue uma vez, ou escolha a pasta acima.".to_string()
                            })
                            .size(12.5)
                            .color(if ok { p.muted } else { p.danger }),
                        );
                    });
                    ui.add_space(12.0);
                    ui.add_space(24.0);
                });
            });
        });
    }

    fn settings_cli_tab(&mut self, ui: &mut egui::Ui, p: &Palette) {
        // Header row: "Conectados" + refresh
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Conectados", "Connected")).strong().size(15.5));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let probing = self.cli_probe_rx.is_some();
                if ui.add_enabled(!probing, egui::Button::new(tr("⟳  Verificar", "⟳  Check"))).clicked() {
                    self.trigger_cli_probe();
                }
                if probing {
                    ui.add(egui::Spinner::new().size(14.0).color(p.accent));
                }
            });
        });
        ui.add_space(6.0);

        // Search input (OpenBots-style, crisp border so it stands out)
        let search_w = ui.available_width();
        egui::Frame::new()
            .fill(p.bg)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.cli_search)
                        .frame(false)
                        .hint_text(RichText::new(tr("Buscar provedor…", "Search providers…")).color(p.muted))
                        .desired_width((search_w - 24.0).max(160.0)),
                );
            });
        ui.add_space(6.0);

        // Connected providers list card
        let query = self.cli_search.trim().to_lowercase();
        let matching: Vec<&'static crate::cli::CliProviderSpec> = crate::cli::CLI_PROVIDERS
            .iter()
            .filter(|spec| {
                query.is_empty()
                    || spec.label.to_lowercase().contains(&query)
                    || spec.binary.to_lowercase().contains(&query)
                    || spec.subtitle_help.to_lowercase().contains(&query)
            })
            .collect();

        egui::Frame::new()
            .fill(p.bg)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(egui::Margin::same(4))
            .show(ui, |ui| {
                if matching.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(tr("Nenhum provedor encontrado para essa busca.", "No matching providers.")).color(p.muted));
                    ui.add_space(8.0);
                }
                for (idx, spec) in matching.iter().enumerate() {
                    let st = self.cli_statuses.iter().find(|s| s.id == spec.id);
                    let installed = st.map(|s| s.installed).unwrap_or(false);
                    let logged = st.map(|s| s.logged_in).unwrap_or(false);
                    let subtitle = match st {
                        Some(s) => s.account.clone(),
                        None => tr("Verificando neste computador…", "Checking this computer…").into(),
                    };
                    let is_selected = self.cli_selected == spec.id;
                    let is_active = self.settings.provider == spec.id;

                    let row_w = ui.available_width();
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 42.0), egui::Sense::click());
                    let painter = ui.painter();
                    let fill = if is_selected {
                        p.accent_bg
                    } else if resp.hovered() {
                        p.subtle
                    } else {
                        Color32::TRANSPARENT
                    };
                    if fill != Color32::TRANSPARENT {
                        painter.rect_filled(rect, CornerRadius::same(8), fill);
                    }
                    if is_selected {
                        painter.rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0_f32, p.accent.gamma_multiply(0.55)), egui::StrokeKind::Inside);
                    }

                    // Left neutral geometric icon inside soft badge
                    let badge = egui::Rect::from_center_size(egui::pos2(rect.min.x + 24.0, rect.center().y), Vec2::splat(28.0));
                    painter.rect_filled(badge, CornerRadius::same(7), p.subtle);
                    draw_cli_icon(painter, badge.center(), spec.id, p);

                    // Provider title + active pill
                    let tx = rect.min.x + 46.0;
                    let title_galley = painter.layout_no_wrap(spec.label.to_string(), FontId::proportional(13.5), p.text);
                    let title_pos = egui::pos2(tx, rect.min.y + 5.0);
                    shell::bold(painter, title_pos, title_galley.clone(), p.text);

                    if is_active {
                        let tag = painter.layout_no_wrap(tr("Em uso", "In use").into(), medium_font(ui.ctx(), 11.0), p.on_accent);
                        let tr = egui::Rect::from_min_size(
                            egui::pos2(title_pos.x + title_galley.size().x + 8.0, rect.min.y + 5.0),
                            Vec2::new(tag.size().x + 12.0, 16.0),
                        );
                        painter.rect_filled(tr, CornerRadius::same(8), p.accent);
                        painter.galley(egui::pos2(tr.min.x + 6.0, tr.center().y - tag.size().y / 2.0), tag, p.on_accent);
                    }

                    // Subtitle (email or availability)
                    let sub_max_w = (rect.width() - 98.0).max(120.0);
                    let sub_galley = clipped(ui, &subtitle, 11.5, p.muted, sub_max_w, 1, false);
                    painter.galley(egui::pos2(tx, rect.min.y + 23.0), sub_galley, p.muted);

                    // Right status dot + chevron
                    let dot_color = if st.is_none() {
                        p.muted
                    } else if installed && logged {
                        p.accent
                    } else if installed {
                        Color32::from_rgb(218, 165, 52)
                    } else {
                        p.muted.gamma_multiply(0.5)
                    };
                    painter.circle_filled(egui::pos2(rect.max.x - 32.0, rect.center().y), 4.0, dot_color);
                    painter.text(
                        egui::pos2(rect.max.x - 16.0, rect.center().y),
                        egui::Align2::CENTER_CENTER,
                        "›",
                        FontId::proportional(18.0),
                        p.muted,
                    );

                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.cli_selected = spec.id.to_string();
                        self.status = None;
                    }

                    if idx + 1 < matching.len() {
                        let y = rect.max.y + 1.0;
                        painter.line_segment([egui::pos2(rect.min.x + 56.0, y), egui::pos2(rect.max.x - 10.0, y)], Stroke::new(1.0_f32, p.border));
                    }
                }
            });

        ui.add_space(8.0);

        // Selected CLI detail + Runtime card
        let sel_id = self.cli_selected.clone();
        if let Some(spec) = crate::cli::cli_spec(&sel_id) {
            let st = self.cli_statuses.iter().find(|s| s.id == spec.id).cloned();
            let installed = st.as_ref().map(|s| s.installed).unwrap_or(false);
            let logged = st.as_ref().map(|s| s.logged_in).unwrap_or(false);
            let version_str = st.as_ref().map(|s| s.version.clone()).unwrap_or_default();
            let is_active = self.settings.provider == spec.id;

            // Detail panel
            egui::Frame::new()
                .fill(p.bg)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(11))
                .inner_margin(egui::Margin::same(11))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(spec.label).strong().size(15.0));
                        egui::Frame::new()
                            .fill(p.subtle)
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(7, 2))
                            .show(ui, |ui| {
                                ui.label(RichText::new(format!("CLI: {}", spec.binary)).size(11.0).color(p.muted));
                            });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if is_active {
                                egui::Frame::new()
                                    .fill(p.accent_bg)
                                    .stroke(Stroke::new(1.0_f32, p.accent))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(egui::Margin::symmetric(9, 3))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(tr("✔  Em uso nas conversas", "✔  Used in chats")).size(12.0).strong().color(p.accent));
                                    });
                            } else {
                                let use_btn = egui::Button::new(RichText::new(tr("Usar nas conversas", "Use in chats")).color(p.on_accent).strong())
                                    .fill(p.accent);
                                if ui.add_enabled(installed, use_btn).on_disabled_hover_text(tr("Instale o CLI abaixo antes de usar.", "Install the CLI below first.")).clicked() {
                                    self.settings.provider = spec.id.to_string();
                                    self.status = Some((true, crate::i18n::fmt!("Agora as conversas usam {} (via CLI).", "Chats now use {} (via CLI).", spec.label)));
                                }
                            }
                        });
                    });
                    ui.add_space(6.0);

                    // Compact Model + Effort single-row controls (shows real model display names like "Opus 5.5")
                    let live_models = self.cli_models_for(spec.id);
                    let entry = self
                        .settings
                        .providers
                        .entry(spec.id.to_string())
                        .or_default();
                    let active_opt = live_models
                        .iter()
                        .find(|m| m.id == entry.model.trim() || m.effort_variants.iter().any(|(_, v)| v == entry.model.trim()))
                        .or_else(|| live_models.first());
                    let cur_label = active_opt
                        .filter(|_| !entry.model.trim().is_empty())
                        .map(|m| m.label.clone())
                        .unwrap_or_else(|| {
                            if entry.model.trim().is_empty() {
                                active_opt.map(|m| m.label.clone()).unwrap_or_else(|| tr("Padrão da conta", "Account default").to_string())
                            } else {
                                entry.model.clone()
                            }
                        });
                    hrow(ui, |ui| {
                        ui.label(RichText::new(tr("Modelo", "Model")).size(13.0).color(p.muted));
                        egui::ComboBox::from_id_salt(("cli_model", spec.id))
                            .width(195.0)
                            .selected_text(cur_label)
                            .show_ui(ui, |ui| {
                                for m in &live_models {
                                    ui.selectable_value(&mut entry.model, m.id.clone(), &m.label);
                                }
                            });
                        ui.add_space(8.0);
                        ui.label(RichText::new(tr("Esforço", "Effort")).size(13.0).color(p.muted));
                        let eff_opts = crate::cli::model_effort_options(spec.id, active_opt);
                        if eff_opts.is_empty() {
                            ui.label(RichText::new(tr("Não se aplica", "Not applicable")).size(12.5).color(p.muted));
                        } else {
                            let eff_cur = eff_opts
                                .iter()
                                .find(|(k, _)| k == entry.effort.trim())
                                .map(|(_, v)| v.as_str())
                                .unwrap_or(tr("Padrão", "Default"));
                            egui::ComboBox::from_id_salt(("cli_effort", spec.id))
                                .width(126.0)
                                .selected_text(eff_cur)
                                .show_ui(ui, |ui| {
                                    for (val, lbl) in &eff_opts {
                                        ui.selectable_value(&mut entry.effort, val.clone(), lbl);
                                    }
                                });
                        }
                    });
                    ui.add_space(8.0);

                    // Connect / Test actions
                    let busy = self.test_rx.is_some() || self.cli_update_rx.is_some();
                    ui.horizontal(|ui| {
                        let login_label = if logged { tr("Trocar conta / entrar de novo", "Switch account / sign in again") } else { tr("Conectar conta", "Connect account") };
                        if ui
                            .add_enabled(installed, egui::Button::new(login_label))
                            .on_disabled_hover_text(tr("Instale o CLI primeiro usando o botão no Runtime abaixo.", "Install the CLI using the button under Runtime first."))
                            .clicked()
                        {
                            match crate::cli::launch_login(spec.id) {
                                Ok(()) => {
                                    self.status = Some((
                                        true,
                                        format!("Abri o login do {}. Conclua no navegador e depois clique em Reiniciar abaixo.", spec.label),
                                    ));
                                }
                                Err(e) => self.status = Some((false, e)),
                            }
                        }

                        let test_btn = egui::Button::new(RichText::new(tr("Testar conexão", "Test connection")).color(p.on_accent)).fill(p.accent);
                        if ui.add_enabled(installed && !busy, test_btn).clicked() {
                            let saved = self.settings.providers.get(spec.id);
                            let cfg = AiConfig {
                                format: storage::ApiFormat::Cli,
                                base_url: String::new(),
                                api_key: String::new(),
                                model: saved.map(|c| c.model.clone()).unwrap_or_default(),
                                effort: saved.map(|c| c.effort.clone()).unwrap_or_default(),
                                max_tokens: self.settings.max_tokens,
                                cli_id: spec.id.to_string(),
                            };
                            let (tx, rx) = channel();
                            std::thread::spawn(move || {
                                let r = ai::chat(&cfg, "Reply with the single word OK.", &[crate::agent::Msg::User("Say OK.".into())], &[])
                                    .map(|r| r.text);
                                let _ = tx.send(r);
                            });
                            self.test_rx = Some(rx);
                            self.status = Some((true, crate::i18n::fmt!("Testando {}…", "Testing {}…", spec.label)));
                        }
                        if busy {
                            ui.add(egui::Spinner::new().size(16.0).color(p.accent));
                        }
                    });

                    if let Some((ok, msg)) = &self.status {
                        ui.add_space(6.0);
                        ui.label(RichText::new(msg).size(13.0).color(if *ok { p.accent } else { p.danger }));
                    }
                });

            ui.add_space(12.0);

            // Runtime card (OpenBots-style: Version + Check updates + Restart check)
            ui.label(RichText::new("Runtime").strong().size(15.0));
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(p.bg)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    // Row 1: Version + Buscar atualizações / Instalar CLI
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(tr("Versão", "Version")).strong().size(13.5));
                            let ver_txt = if st.is_none() {
                                tr("Verificando…", "Checking…").to_string()
                            } else if installed {
                                if version_str.is_empty() {
                                    tr("Instalado neste computador", "Installed on this computer").to_string()
                                } else {
                                    format!("{version_str}  ·  {}", spec.npm_pkg)
                                }
                            } else {
                                crate::i18n::fmt!("Não instalado  ·  pacote {}", "Not installed  ·  package {}", spec.npm_pkg)
                            };
                            ui.label(RichText::new(ver_txt).size(12.5).color(p.muted));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let updating = self.cli_update_rx.is_some();
                            let btn_txt = if installed { tr("Buscar atualizações", "Check for updates") } else { tr("Instalar CLI", "Install CLI") };
                            let btn = if installed {
                                egui::Button::new(btn_txt)
                            } else {
                                egui::Button::new(RichText::new(btn_txt).color(p.on_accent)).fill(p.accent)
                            };
                            if ui.add_enabled(!updating, btn).clicked() {
                                let id_owned = spec.id.to_string();
                                let label_owned = spec.label.to_string();
                                let (tx, rx) = channel();
                                std::thread::spawn(move || {
                                    let _ = tx.send(crate::cli::install_or_update(&id_owned));
                                });
                                self.cli_update_rx = Some(rx);
                                self.status = Some((true, format!("Instalando/atualizando {label_owned}… isso pode levar alguns segundos.")));
                            }
                        });
                    });

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(6.0);

                    // Row 2: Reiniciar (re-check installed CLIs and account sessions)
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(tr("Reiniciar", "Restart")).strong().size(13.5));
                            ui.label(RichText::new(tr("Recarrega a versão e o login dos provedores instalados", "Refresh version and login for installed providers")).size(12.5).color(p.muted));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let probing = self.cli_probe_rx.is_some();
                            if ui.add_enabled(!probing, egui::Button::new(tr("Reiniciar", "Restart"))).clicked() {
                                self.trigger_cli_probe();
                                self.status = Some((true, tr("Recarregando status dos provedores CLI…", "Refreshing CLI provider status…").into()));
                            }
                        });
                    });
                });
        }
    }

    fn settings_api_key_tab(&mut self, ui: &mut egui::Ui, p: &Palette) {
        #[cfg(all(unix, not(target_os="macos")))]
        ui.small(if self.settings_error.is_some() {
            "Não foi possível salvar. As alterações ficam só nesta sessão. Confira o secret-tool e desbloqueie o cofre do sistema."
        } else {
            "Suas chaves ficam no cofre do Linux (Secret Service). Sem acesso ao cofre, as novas chaves só valem nesta sessão."
        });
        if storage::preset(&self.settings.provider).format == storage::ApiFormat::Cli {
            ui.label(
                RichText::new(format!(
                    "Você está usando {} (via CLI) no momento. Se preferir usar uma chave de API ou uma IA local (Ollama, LM Studio, OpenRouter, etc.), escolha um serviço abaixo:",
                    storage::preset(&self.settings.provider).label
                ))
                .size(13.0)
                .color(p.muted),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for pr in PRESETS.iter().filter(|pr| pr.format != storage::ApiFormat::Cli) {
                    if ui.button(pr.label).clicked() {
                        self.settings.provider = pr.id.to_string();
                        self.models.clear();
                        self.status = None;
                    }
                }
            });
            return;
        }

        let mut editing_url = false;
        egui::Grid::new("ai_grid").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
            ui.label(tr("Serviço", "Service"));
            let before = self.settings.provider.clone();
            egui::ComboBox::from_id_salt("provider")
                .width(330.0)
                .selected_text(storage::preset(&self.settings.provider).label)
                .show_ui(ui, |ui| {
                    for pr in PRESETS.iter().filter(|pr| pr.format != storage::ApiFormat::Cli) {
                        ui.selectable_value(&mut self.settings.provider, pr.id.to_string(), pr.label);
                    }
                });
            if before != self.settings.provider {
                self.models.clear();
                self.status = None;
            }
            ui.end_row();
            let preset = storage::preset(&self.settings.provider);
            ui.label("");
            ui.label(RichText::new(preset.key_help).size(12.0).color(p.muted));
            ui.end_row();
            let show_key = self.show_key;
            let cfg = self.settings.current_mut();
            ui.label(tr("Endereço", "Address"));
            editing_url = ui.add(egui::TextEdit::singleline(&mut cfg.base_url).desired_width(420.0)).has_focus();
            ui.end_row();
            ui.label(tr("Chave da API", "API key"));
            ui.horizontal(|ui| {
                let hint = if preset.needs_key { tr("cole a sua chave aqui", "paste your key here") } else { tr("não precisa (deixe vazio)", "optional (leave blank)") };
                ui.add(egui::TextEdit::singleline(&mut cfg.api_key).password(!show_key).hint_text(hint).desired_width(330.0));
                if ui.small_button(if show_key { "esconder" } else { "mostrar" }).clicked() {
                    self.show_key = !show_key;
                }
            });
            ui.end_row();
            let cfg = self.settings.current_mut();
            ui.label(tr("Modelo", "Model"));
            ui.add(egui::TextEdit::singleline(&mut cfg.model).hint_text(preset.model_hint).desired_width(330.0));
            ui.end_row();
            if !matches!(self.settings.provider.as_str(),"ollama"|"lmstudio") && !self.models.is_empty() {
                ui.label("");
                let cfg = self.settings.current_mut();
                egui::ComboBox::from_id_salt("models").width(330.0).height(360.0).selected_text(tr("Escolher da lista…", "Choose from list…")).show_ui(ui, |ui| {
                    for m in &self.models {
                        if ui.selectable_label(cfg.model == *m, m).clicked() {
                            cfg.model = m.clone();
                        }
                    }
                });
                ui.end_row();
            }
            if self.settings.provider == "custom" {
                ui.label(tr("Formato", "Format"));
                let cfg = self.settings.current_mut();
                ui.checkbox(&mut cfg.anthropic_format, tr("Usa a API da Anthropic (Messages) em vez da OpenAI", "Use the Anthropic Messages API instead of OpenAI"));
                ui.end_row();
            }
            ui.label(tr("Tokens por resposta", "Tokens per response"));
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut self.settings.max_tokens).range(1024..=128000).speed(256));
                ui.label(RichText::new(tr("(usado no Claude; o original usa 16384)", "(Claude defaults to 16384)")).size(12.0).color(p.muted));
            });
            ui.end_row();
        });
        let local=match self.settings.provider.as_str(){"ollama"=>Some("ollama"),"lmstudio"=>Some("lmstudio"),_=>None};
        if let Some(id) = local.filter(|_| !editing_url) { self.local_chips(ui, id); }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let busy = self.models_rx.is_some() || self.test_rx.is_some();
            if local.is_none() && ui.add_enabled(!busy, egui::Button::new(tr("Carregar modelos", "Load models"))).clicked() {
                let cfg = self.ai_config();
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let _ = tx.send(ai::list_models(&cfg));
                });
                self.models_rx = Some(rx);
                self.status = Some((true, tr("Buscando os modelos…", "Fetching models…").into()));
            }
            let test = egui::Button::new(RichText::new(tr("Testar conexão", "Test connection")).color(p.on_accent)).fill(p.accent);
            if ui.add_enabled(!busy && self.settings.ai_ready(), test).clicked() {
                let cfg = self.ai_config();
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let r = ai::chat(&cfg, "Reply with the single word OK.", &[crate::agent::Msg::User("Say OK.".into())], &[]).map(|r| r.text);
                    let _ = tx.send(r);
                });
                self.test_rx = Some(rx);
                self.status = Some((true, tr("Testando…", "Testing…").into()));
            }
            if busy {
                ui.add(egui::Spinner::new().color(p.accent));
            }
        });
        if let Some((ok, msg)) = &self.status {
            ui.add_space(4.0);
            ui.label(RichText::new(msg).color(if *ok { p.accent } else { p.danger }));
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Dica: para instalar mods a IA precisa saber usar ferramentas (tool calling). Modelos fortes recomendados: GPT, Claude Sonnet/Opus, Gemini Pro, DeepSeek. Em IA local, prefira Qwen 3 ou Llama 3.1+ com 14B ou mais.",
            )
            .size(12.0)
            .color(p.muted),
        );
    }
}
