use crate::i18n::tr;
use crate::{
    datapacks,
    storage::profile::{self, Player},
};
use egui::Ui;
use std::path::Path;

pub(super) fn memory(ui: &mut Ui) {
    ui.collapsing(tr("Memória global da IA", "Global AI memory"), |ui| {
        ui.label(
            "Estas preferências vão para a IA em todos os chats. As do modpack têm prioridade.",
        );
        let id = ui.id().with("player");
        let mut state = ui.data_mut(|d| d.get_temp::<(Player, String, String)>(id));
        if state.is_none() {
            match profile::load() {
                Ok(m) => {
                    let mods = m.favorite_mods.join(", ");
                    state = Some((m, mods, String::new()))
                }
                Err(e) => {
                    ui.label(e);
                    return;
                }
            }
        }
        let (mut m, mut mods, mut status) = state.unwrap();
        egui::Grid::new("global_preferences").show(ui, |ui| {
            for (label, field) in [
                (tr("Loader preferido", "Preferred loader"), &mut m.preferred_loader),
                (tr("Versão do Minecraft", "Minecraft version"), &mut m.preferred_mc_version),
                (tr("Mods favoritos (separe por vírgulas)", "Favorite mods (comma-separated)"), &mut mods),
                (tr("Estilo de jogo e regras", "Play style and rules"), &mut m.playstyle_and_rules),
                ("Hardware", &mut m.hardware_notes),
            ] {
                ui.label(label);
                ui.text_edit_singleline(field);
                ui.end_row();
            }
        });
        let mut keep = true;
        ui.horizontal_wrapped(|ui| {
            let save = ui.button(tr("Salvar preferências", "Save preferences")).clicked();
            let clear = ui.button(tr("Limpar memória global", "Clear global memory")).clicked();
            if save || clear {
                if clear {
                    m = Player::default();
                    mods.clear()
                }
                m.favorite_mods = mods
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect();
                status = match profile::tool(Some(&serde_json::json!(m))) {
                    Ok(_) => tr("Memória atualizada.", "Memory updated.").into(),
                    Err(e) => e,
                };
            }
            if ui.button(tr("Recarregar", "Reload")).clicked() {
                keep = false
            }
            ui.label(&status);
        });
        ui.data_mut(|d| {
            if keep {
                d.insert_temp(id, (m, mods, status))
            } else {
                d.remove::<(Player, String, String)>(id)
            }
        });
    });
}
#[derive(Default)]
pub(super) struct DataPanel {
    open: bool,
    packs: Vec<String>,
    scripts: Vec<String>,
    notice: String,
    selected: String,
    content: String,
}
impl DataPanel {
    pub(super) fn show(&mut self, ui: &mut Ui, root: &Path) -> bool {
        let mut refresh = false;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.open, false, tr("Arquivos de configuração", "Configuration files"));
            refresh = ui
                .selectable_value(&mut self.open, true, "Datapacks & KubeJS")
                .clicked();
            if self.open && ui.button(tr("Atualizar", "Refresh")).clicked() {
                refresh = true
            }
        });
        if !self.open {
            return false;
        }
        if refresh {
            self.packs = datapacks::list(root);
            self.scripts = datapacks::scripts(root);
            self.selected.clear();
            self.content.clear()
        }
        ui.label(
            "Peça ao Chat do modpack para instalar datapacks, ajustar receitas ou mudar o saque.",
        );
        ui.label(&self.notice);
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.strong("Datapacks");
            if self.packs.is_empty() {
                ui.label(tr("Nenhum datapack encontrado.", "No datapacks found."));
            }
            let mut toggle = None;
            for path in &self.packs {
                ui.horizontal(|ui| {
                    let lower = path.to_lowercase();
                    if root.join(path).is_file()
                        && ui
                            .button(if lower.ends_with(".disabled") {
                                tr("Ativar", "Enable")
                            } else {
                                tr("Desativar", "Disable")
                            })
                            .clicked()
                    {
                        toggle = Some(path.clone())
                    }
                    ui.label(path);
                });
            }
            if let Some(rel) = toggle {
                self.notice = match datapacks::toggle(root, &rel) {
                    Ok(()) => tr("Datapack atualizado.", "Datapack updated.").into(),
                    Err(e) => e,
                };
                self.packs = datapacks::list(root);
            }
            ui.separator();
            ui.strong(tr("Scripts do KubeJS", "KubeJS scripts"));
            if self.scripts.is_empty() {
                ui.label(tr("Nenhum script encontrado.", "No scripts found."));
            }
            for path in &self.scripts {
                if ui.selectable_label(self.selected == *path, path).clicked() {
                    self.selected = path.clone();
                    self.content = datapacks::read(root, path).unwrap_or_else(|e| e);
                }
                if self.selected == *path {
                    ui.monospace(&self.content);
                }
            }
        });
        true
    }
}
