use super::*;

impl App {
    /// OpenBots-style floating model & provider picker popup:
    /// left icon rail (provider icons + `+`), right model search + radio list + bottom `Esforço` selector.
    /// Returns `true` when the user clicks `+` to open Settings.
    pub(super) fn draw_ai_picker_popup(&mut self, ctx: &egui::Context, p: &Palette, pill_rect: egui::Rect) -> bool {
        let mut go_settings = false;
        let mut close_now = ctx.input(|i| i.key_pressed(egui::Key::Escape));

        let rail_order: &[&str] = &["cli_claude", "cli_chatgpt", "cli_opencode", "cli_gemini"];
        if self.picker_provider.is_empty() {
            self.picker_provider = if crate::cli::cli_spec(&self.settings.provider).is_some() {
                self.settings.provider.clone()
            } else {
                "cli_gemini".into()
            };
        }

        let screen = ctx.screen_rect();
        // Keep the picker off the composer whenever one side has room for it.
        let below = screen.bottom() - pill_rect.bottom() - 18.0;
        let above = pill_rect.top() - screen.top() - 18.0;
        let (anchor, popup_offset, height) = if below.max(above) < 300.0 {
            (egui::Align2::CENTER_CENTER, Vec2::ZERO, screen.height() - 32.0)
        } else if below >= above {
            (
                egui::Align2::RIGHT_TOP,
                Vec2::new(pill_rect.right() - screen.right(), pill_rect.bottom() - screen.top() + 8.0),
                below,
            )
        } else {
            (
                egui::Align2::RIGHT_BOTTOM,
                Vec2::new(pill_rect.right() - screen.right(), pill_rect.top() - screen.bottom() - 8.0),
                above,
            )
        };
        let height = height.clamp(280.0, 400.0);
        let area_resp = egui::Area::new(egui::Id::new("ai_picker_popup"))
            .order(egui::Order::Foreground)
            .anchor(anchor, popup_offset)
            .show(ctx, |ui| {
                let frame = egui::Frame::new()
                    .fill(p.soft)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::same(0))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 8],
                        blur: 24,
                        spread: 0,
                        color: Color32::from_black_alpha(if self.settings.dark { 140 } else { 40 }),
                    });
                frame.show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;

                        // ---------- Left icon rail ----------
                        egui::Frame::new()
                            .inner_margin(egui::Margin::symmetric(6, 10))
                            .show(ui, |ui| {
                                ui.set_width(40.0);
                                ui.vertical_centered(|ui| {
                                    ui.spacing_mut().item_spacing.y = 6.0;
                                    for &pid in rail_order {
                                        let selected = self.picker_provider == pid;
                                        let st = self.cli_statuses.iter().find(|s| s.id == pid);
                                        let installed = st.map(|s| s.installed).unwrap_or(false);
                                        let logged = st.map(|s| s.logged_in).unwrap_or(false);
                                        let label = match pid {
                                            "cli_claude" => "Claude",
                                            "cli_chatgpt" => "ChatGPT",
                                            "cli_opencode" => "OpenCode",
                                            "cli_gemini" => "Gemini (Antigravity)",
                                            _ => pid,
                                        };
                                        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(36.0), egui::Sense::click());
                                        let painter = ui.painter();
                                        if selected {
                                            painter.rect(
                                                rect,
                                                CornerRadius::same(10),
                                                p.subtle,
                                                Stroke::new(1.0_f32, p.border),
                                                egui::StrokeKind::Inside,
                                            );
                                        } else if resp.hovered() {
                                            painter.rect_filled(rect, CornerRadius::same(10), p.subtle.gamma_multiply(0.65));
                                        }
                                        draw_cli_icon(painter, rect.center(), pid, p);
                                        if installed {
                                            let dot_col = if logged { p.accent } else { hex(0xd99a2b) };
                                            painter.circle_filled(
                                                egui::pos2(rect.max.x - 6.0, rect.max.y - 6.0),
                                                3.0,
                                                dot_col,
                                            );
                                        }
                                        let tip = match st {
                                            Some(s) if s.installed => format!("{label} — {}", s.account),
                                            Some(_) => format!("{label} — não instalado"),
                                            None => label.to_string(),
                                        };
                                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                                            self.picker_provider = pid.to_string();
                                            self.picker_search.clear();
                                            self.picker_show_legacy = false;
                                        }
                                    }

                                    {
                                        let selected = self.picker_provider == "__other";
                                        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(36.0), egui::Sense::click());
                                        let painter = ui.painter();
                                        if selected {
                                            painter.rect(
                                                rect,
                                                CornerRadius::same(10),
                                                p.subtle,
                                                Stroke::new(1.0_f32, p.border),
                                                egui::StrokeKind::Inside,
                                            );
                                        } else if resp.hovered() {
                                            painter.rect_filled(rect, CornerRadius::same(10), p.subtle.gamma_multiply(0.65));
                                        }
                                        painter.text(
                                            rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            "★",
                                            FontId::proportional(16.0),
                                            if selected { p.accent } else { p.muted },
                                        );
                                        if resp
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text(tr("Favoritos e chaves de API / IA local", "Favorites and API keys / Local AI"))
                                            .clicked()
                                        {
                                            self.picker_provider = "__other".into();
                                            self.picker_search.clear();
                                        }
                                    }

                                    // `+` button at bottom of rail -> opens Settings
                                    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(36.0), egui::Sense::click());
                                    let painter = ui.painter();
                                    if resp.hovered() {
                                        painter.rect_filled(rect, CornerRadius::same(10), p.subtle.gamma_multiply(0.7));
                                    }
                                    let c = rect.center();
                                    let st_col = if resp.hovered() { p.text } else { p.muted };
                                    painter.line_segment([c - Vec2::new(5.5, 0.0), c + Vec2::new(5.5, 0.0)], Stroke::new(1.6_f32, st_col));
                                    painter.line_segment([c - Vec2::new(0.0, 5.5), c + Vec2::new(0.0, 5.5)], Stroke::new(1.6_f32, st_col));
                                    if resp
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(tr("Conectar ou gerenciar provedores", "Connect or manage providers"))
                                        .clicked()
                                    {
                                        go_settings = true;
                                        close_now = true;
                                    }
                                });
                            });

                        // Hairline vertical divider between rail and panel
                        let div_h = height - 2.0;
                        let (div_rect, _) = ui.allocate_exact_size(Vec2::new(1.0, div_h), egui::Sense::hover());
                        ui.painter().line_segment(
                            [egui::pos2(div_rect.min.x, div_rect.min.y), egui::pos2(div_rect.min.x, div_rect.max.y)],
                            Stroke::new(1.0_f32, p.border),
                        );

                        // ---------- Right panel (Header + Search + Models + Effort footer) ----------
                        let panel_w = 310.0;
                        ui.vertical(|ui| {
                            ui.set_width(panel_w);
                            ui.spacing_mut().item_spacing.y = 0.0;

                            let pid = self.picker_provider.clone();
                            if pid == "__other" {
                                // Favorites & API / Local providers panel
                                egui::Frame::new()
                                    .inner_margin(egui::Margin::symmetric(14, 12))
                                    .show(ui, |ui| {
                                        ui.set_width(panel_w - 28.0);
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(tr("Favoritos e API", "Favorites and API")).strong().size(15.5));
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if ui.small_button("×").clicked() {
                                                    close_now = true;
                                                }
                                            });
                                        });
                                        ui.label(RichText::new(tr("Chaves de API, IA local e atalhos salvos", "API keys, local AI and saved shortcuts")).size(12.0).color(p.muted));
                                        ui.add_space(10.0);
                                        let cur_prov = self.settings.provider.clone();
                                        let cur_model = self.settings.current().model.trim().to_string();
                                        let favs = self.settings.favorites.clone();
                                        let ready_api = self.settings.ready_providers();
                                        let mut picked_fav: Option<storage::AiFavorite> = None;
                                        let mut picked_api: Option<String> = None;
                                        egui::ScrollArea::vertical().max_height(height - 90.0).show(ui, |ui| {
                                            if !favs.is_empty() {
                                                ui.label(RichText::new(tr("FAVORITOS", "FAVORITES")).size(10.5).color(p.muted));
                                                ui.add_space(4.0);
                                                for fav in &favs {
                                                    let active = fav.provider == cur_prov && fav.model == cur_model;
                                                    if draw_model_radio_row(ui, p, &fav.name, active) {
                                                        picked_fav = Some(fav.clone());
                                                    }
                                                }
                                                ui.add_space(8.0);
                                            }
                                            for id in ["ollama","lmstudio"]{
                                                close_now |= self.local_chips(ui,id);
                                                ui.add_space(6.0);
                                            }
                                            if !ready_api.is_empty() {
                                                ui.label(RichText::new(tr("API / IA LOCAL", "API / LOCAL AI")).size(10.5).color(p.muted));
                                                ui.add_space(4.0);
                                                for (apid, albl, amodel) in &ready_api {
                                                    let active = *apid == cur_prov;
                                                    let txt = format!("{albl} · {amodel}");
                                                    if draw_model_radio_row(ui, p, &txt, active) {
                                                        picked_api = Some(apid.clone());
                                                    }
                                                }
                                            }
                                        });
                                        if let Some(f) = picked_fav {
                                            self.settings.apply_favorite(&f);
                                            close_now = true;
                                        }
                                        if let Some(apid) = picked_api {
                                            self.settings.provider = apid;
                                            close_now = true;
                                        }
                                    });
                            } else {
                                // CLI provider panel (exact OpenBots layout)
                                let st = self.cli_statuses.iter().find(|s| s.id == pid).cloned();
                                let installed = st.as_ref().map(|s| s.installed).unwrap_or(true);
                                let title = match pid.as_str() {
                                    "cli_gemini" => "Gemini",
                                    "cli_claude" => "Claude",
                                    "cli_chatgpt" => "ChatGPT",
                                    "cli_opencode" => "OpenCode",
                                    _ => tr("IA", "AI"),
                                };
                                let subtitle = match &st {
                                    Some(s) if s.installed => {
                                        let ver = s.version.trim_start_matches('v');
                                        if ver.is_empty() {
                                            crate::cli::cli_runtime_name(&pid).to_string()
                                        } else {
                                            format!("{ver} ({})", crate::cli::cli_runtime_name(&pid))
                                        }
                                    }
                                    Some(_) => crate::i18n::fmt!("Não instalado ({})", "Not installed ({})", crate::cli::cli_runtime_name(&pid)),
                                    None => crate::cli::cli_runtime_name(&pid).to_string(),
                                };

                                // Top header + search + scrollable models
                                egui::Frame::new()
                                    .inner_margin(egui::Margin { left: 14, right: 14, top: 12, bottom: 8 })
                                    .show(ui, |ui| {
                                        ui.set_width(panel_w - 28.0);
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(title).strong().size(15.5));
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if ui.add(egui::Button::new(RichText::new("×").size(15.0).color(p.muted)).frame(false)).clicked() {
                                                    close_now = true;
                                                }
                                                let loading_models = self.cli_models_rx.is_some();
                                                if !loading_models && installed {
                                                    ui.add_space(8.0);
                                                    if ui
                                                        .add(egui::Button::new(RichText::new("⟳").size(13.5).color(p.muted)).frame(false))
                                                        .on_hover_text(tr("Recarregar modelos disponíveis", "Reload available models"))
                                                        .clicked()
                                                    {
                                                        self.cli_models_rx = Some(crate::cli::fetch_live_models_stream());
                                                    }
                                                }
                                                if !installed {
                                                    if ui.small_button(tr("Instalar", "Install")).clicked() {
                                                        self.cli_selected = pid.clone();
                                                        go_settings = true;
                                                        close_now = true;
                                                    }
                                                }
                                            });
                                        });
                                        ui.add_space(1.0);
                                        ui.label(RichText::new(subtitle).size(12.0).color(p.muted));
                                        ui.add_space(9.0);

                                        // Search input ("Buscar modelos")
                                        egui::Frame::new()
                                            .fill(p.subtle)
                                            .stroke(Stroke::new(1.0_f32, p.border))
                                            .corner_radius(CornerRadius::same(8))
                                            .inner_margin(egui::Margin::symmetric(10, 6))
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::TextEdit::singleline(&mut self.picker_search)
                                                        .frame(false)
                                                        .hint_text(RichText::new(tr("Buscar modelos…", "Search models…")).color(p.muted))
                                                        .desired_width(panel_w - 50.0),
                                                );
                                            });
                                        ui.add_space(8.0);

                                        // Live models list (no fake hardcoded placeholders)
                                        let catalog = self.cli_models_for(&pid);
                                        let loading_now = catalog.is_empty() && self.cli_models_rx.is_some() && installed;
                                        let q = self.picker_search.trim().to_lowercase();
                                        let active_prov = self.settings.provider == pid;
                                        let saved_model = self
                                            .settings
                                            .providers
                                            .get(&pid)
                                            .map(|c| c.model.trim().to_string())
                                            .unwrap_or_default();

                                        let matches_q = |m: &crate::cli::CliModelOption| -> bool {
                                            q.is_empty()
                                                || m.label.to_lowercase().contains(&q)
                                                || m.id.to_lowercase().contains(&q)
                                        };
                                        let primary: Vec<&crate::cli::CliModelOption> =
                                            catalog.iter().filter(|m| !m.legacy && matches_q(m)).collect();
                                        let legacy: Vec<&crate::cli::CliModelOption> =
                                            catalog.iter().filter(|m| m.legacy && matches_q(m)).collect();

                                        let mut chosen_model: Option<String> = None;
                                        let is_model_selected = |m: &crate::cli::CliModelOption| -> bool {
                                            if !active_prov {
                                                return false;
                                            }
                                            if saved_model == m.id {
                                                return true;
                                            }
                                            if m.effort_variants.iter().any(|(_, v)| v == &saved_model) {
                                                return true;
                                            }
                                            if saved_model.is_empty() && primary.first().map(|f| f.id == m.id).unwrap_or(false) {
                                                return true;
                                            }
                                            false
                                        };

                                        egui::ScrollArea::vertical()
                                            .id_salt(("picker_models_scroll", &pid))
                                            .max_height(height - 164.0)
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                ui.spacing_mut().item_spacing.y = 2.0;
                                                if loading_now {
                                                    ui.add_space(16.0);
                                                    ui.horizontal(|ui| {
                                                        ui.add(egui::Spinner::new().size(15.0).color(p.accent));
                                                        ui.add_space(6.0);
                                                        ui.label(RichText::new(tr("Carregando modelos disponíveis…", "Loading available models…")).size(13.0).color(p.muted));
                                                    });
                                                } else if !installed {
                                                    ui.add_space(10.0);
                                                    ui.label(
                                                        RichText::new(crate::i18n::fmt!("Instale o CLI de {title} nas Configurações para ver os modelos reais.", "Install the {title} CLI in Settings to see available models."))
                                                            .size(13.0)
                                                            .color(p.muted),
                                                    );
                                                } else if primary.is_empty() && legacy.is_empty() {
                                                    ui.add_space(6.0);
                                                    ui.label(
                                                        RichText::new(if q.is_empty() {
                                                            tr("Nenhum modelo retornado pelo CLI.", "The CLI returned no models.")
                                                        } else {
                                                            tr("Nenhum modelo encontrado para essa busca.", "No matching models.")
                                                        })
                                                        .size(13.0)
                                                        .color(p.muted),
                                                    );
                                                }
                                                for m in &primary {
                                                    if draw_model_radio_row(ui, p, &m.label, is_model_selected(m)) {
                                                        chosen_model = Some(m.id.clone());
                                                    }
                                                }
                                                if !legacy.is_empty() {
                                                    if !q.is_empty() {
                                                        for m in &legacy {
                                                            if draw_model_radio_row(ui, p, &m.label, is_model_selected(m)) {
                                                                chosen_model = Some(m.id.clone());
                                                            }
                                                        }
                                                    } else {
                                                        ui.add_space(4.0);
                                                        let (lrect, lresp) = ui.allocate_exact_size(
                                                            Vec2::new(ui.available_width(), 28.0),
                                                            egui::Sense::click(),
                                                        );
                                                        let lp = ui.painter();
                                                        if lresp.hovered() {
                                                            lp.rect_filled(lrect, CornerRadius::same(7), p.subtle.gamma_multiply(0.7));
                                                        }
                                                        let lbl = lp.layout_no_wrap(
                                                            tr("Modelos anteriores", "Older models").into(),
                                                            FontId::proportional(13.0),
                                                            p.muted,
                                                        );
                                                        let tx = lrect.min.x + 28.0;
                                                        lp.galley(egui::pos2(tx, lrect.center().y - lbl.size().y / 2.0), lbl.clone(), p.muted);
                                                        // Count pill
                                                        let cnt_txt = lp.layout_no_wrap(
                                                            legacy.len().to_string(),
                                                            FontId::proportional(11.0),
                                                            p.muted,
                                                        );
                                                        let pr = egui::Rect::from_min_size(
                                                            egui::pos2(tx + lbl.size().x + 8.0, lrect.center().y - 9.0),
                                                            Vec2::new((cnt_txt.size().x + 12.0).max(20.0), 18.0),
                                                        );
                                                        lp.rect_filled(pr, CornerRadius::same(9), p.subtle);
                                                        lp.galley(
                                                            egui::pos2(pr.center().x - cnt_txt.size().x / 2.0, pr.center().y - cnt_txt.size().y / 2.0),
                                                            cnt_txt,
                                                            p.muted,
                                                        );
                                                        // Painted chevron (v or ^) — crisp at every DPI, zero missing glyphs
                                                        let cc = egui::pos2(lrect.max.x - 14.0, lrect.center().y);
                                                        let cs = Stroke::new(1.5_f32, p.muted);
                                                        if self.picker_show_legacy {
                                                            lp.line_segment([cc + Vec2::new(-4.0, 2.0), cc + Vec2::new(0.0, -2.0)], cs);
                                                            lp.line_segment([cc + Vec2::new(0.0, -2.0), cc + Vec2::new(4.0, 2.0)], cs);
                                                        } else {
                                                            lp.line_segment([cc + Vec2::new(-4.0, -2.0), cc + Vec2::new(0.0, 2.0)], cs);
                                                            lp.line_segment([cc + Vec2::new(0.0, 2.0), cc + Vec2::new(4.0, -2.0)], cs);
                                                        }
                                                        if lresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                                            self.picker_show_legacy = !self.picker_show_legacy;
                                                        }
                                                        if self.picker_show_legacy {
                                                            for m in &legacy {
                                                                if draw_model_radio_row(ui, p, &m.label, is_model_selected(m)) {
                                                                    chosen_model = Some(m.id.clone());
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            });

                                        if let Some(mid) = chosen_model {
                                            self.settings.provider = pid.clone();
                                            self.cli_selected = pid.clone();
                                            self.settings.providers.entry(pid.clone()).or_default().model = mid;
                                        }
                                    });

                                // Hairline horizontal divider before Esforço footer
                                let (hrect, _) = ui.allocate_exact_size(Vec2::new(panel_w, 1.0), egui::Sense::hover());
                                ui.painter().line_segment(
                                    [egui::pos2(hrect.min.x, hrect.min.y), egui::pos2(hrect.max.x, hrect.min.y)],
                                    Stroke::new(1.0_f32, p.border),
                                );

                                // Bottom Effort bar ("Esforço" + per-model real supported effort options)
                                egui::Frame::new()
                                    .inner_margin(egui::Margin::symmetric(14, 9))
                                    .show(ui, |ui| {
                                        ui.set_width(panel_w - 28.0);
                                        let catalog_for_eff = self.cli_models_for(&pid);
                                        let entry = self.settings.providers.entry(pid.clone()).or_default();
                                        let active_opt = catalog_for_eff
                                            .iter()
                                            .find(|m| {
                                                m.id == entry.model.trim()
                                                    || m.effort_variants.iter().any(|(_, v)| v == entry.model.trim())
                                            })
                                            .or_else(|| catalog_for_eff.first());
                                        let eff_opts = crate::cli::model_effort_options(&pid, active_opt);
                                        let before_eff = entry.effort.clone();
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(tr("Esforço", "Effort")).size(13.0).color(p.muted));
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if eff_opts.is_empty() {
                                                    ui.label(RichText::new(tr("Não se aplica", "Not applicable")).size(12.5).color(p.muted));
                                                } else {
                                                    let cur_eff_lbl = eff_opts
                                                        .iter()
                                                        .find(|(k, _)| k == entry.effort.trim())
                                                        .map(|(_, v)| v.as_str())
                                                        .unwrap_or(tr("Padrão", "Default"));
                                                    egui::ComboBox::from_id_salt(("picker_effort", &pid))
                                                        .width(128.0)
                                                        .selected_text(RichText::new(cur_eff_lbl).strong().size(13.0))
                                                        .show_ui(ui, |ui| {
                                                            for (val, lbl) in &eff_opts {
                                                                ui.selectable_value(&mut entry.effort, val.clone(), lbl);
                                                            }
                                                        });
                                                }
                                            });
                                        });
                                        if before_eff != entry.effort && installed {
                                            self.settings.provider = pid.clone();
                                            self.cli_selected = pid.clone();
                                        }
                                    });
                            }
                        });
                    });
                });
            });

        // Close popup when clicking outside (unless a ComboBox dropdown inside it is currently open)
        let clicked_outside = ctx.input(|i| {
            if !i.pointer.primary_clicked() {
                return false;
            }
            if let Some(pos) = i.pointer.interact_pos() {
                !area_resp.response.rect.contains(pos) && !pill_rect.contains(pos)
            } else {
                false
            }
        });
        if clicked_outside && !ctx.memory(|m| m.any_popup_open()) {
            close_now = true;
        }
        if close_now {
            self.show_ai_switcher = false;
        }
        go_settings
    }
}

/// Draws a crisp OpenBots-style model radio row (checked circle with painted checkmark or empty ring + label).
fn draw_model_radio_row(ui: &mut egui::Ui, p: &Palette, label: &str, selected: bool) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), egui::Sense::click());
    let painter = ui.painter();
    if resp.hovered() {
        painter.rect_filled(rect, CornerRadius::same(7), p.subtle.gamma_multiply(0.8));
    }
    let cc = egui::pos2(rect.min.x + 12.0, rect.center().y);
    if selected {
        painter.circle_filled(cc, 7.5, p.accent);
        let s = Stroke::new(1.8_f32, p.on_accent);
        painter.line_segment([cc + Vec2::new(-3.2, 0.2), cc + Vec2::new(-0.8, 2.8)], s);
        painter.line_segment([cc + Vec2::new(-0.8, 2.8), cc + Vec2::new(3.6, -2.6)], s);
    } else {
        painter.circle_stroke(cc, 7.2, Stroke::new(1.2_f32, p.muted.gamma_multiply(0.65)));
    }
    let max_text_w = (rect.width() - 34.0).max(80.0);
    let color = if selected { p.accent } else { p.text };
    let galley = clipped(ui, label, 13.8, color, max_text_w, 1, false);
    let ty = rect.center().y - galley.size().y / 2.0;
    painter.galley(egui::pos2(rect.min.x + 28.0, ty), galley, color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
