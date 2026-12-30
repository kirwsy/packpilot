use crate::{
    datapacks,
    storage::profile::{self, Player},
};
use egui::Ui;
use std::path::Path;

pub(super) fn memory(ui: &mut Ui) {
    ui.collapsing("Memória global da IA", |ui| {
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
                ("Loader preferido", &mut m.preferred_loader),
                ("Versão do Minecraft", &mut m.preferred_mc_version),
                ("Mods favoritos (separe por vírgulas)", &mut mods),
                ("Estilo de jogo e regras", &mut m.playstyle_and_rules),
                ("Hardware", &mut m.hardware_notes),
            ] {
                ui.label(label);
                ui.text_edit_singleline(field);
                ui.end_row();
            }
        });
        let mut keep = true;
        ui.horizontal_wrapped(|ui| {
            let save = ui.button("Salvar preferências").clicked();
            let clear = ui.button("Limpar memória global").clicked();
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
                    Ok(_) => "Memória atualizada.".into(),
                    Err(e) => e,
                };
            }
            if ui.button("Recarregar").clicked() {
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
            ui.selectable_value(&mut self.open, false, "Arquivos de configuração");
            refresh = ui
                .selectable_value(&mut self.open, true, "Datapacks & KubeJS")
                .clicked();
            if self.open && ui.button("Atualizar").clicked() {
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
                ui.label("Nenhum datapack encontrado.");
            }
            let mut toggle = None;
            for path in &self.packs {
                ui.horizontal(|ui| {
                    let lower = path.to_lowercase();
                    if root.join(path).is_file()
                        && ui
                            .button(if lower.ends_with(".disabled") {
                                "Ativar"
                            } else {
                                "Desativar"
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
                    Ok(()) => "Datapack atualizado.".into(),
                    Err(e) => e,
                };
                self.packs = datapacks::list(root);
            }
            ui.separator();
            ui.strong("Scripts do KubeJS");
            if self.scripts.is_empty() {
                ui.label("Nenhum script encontrado.");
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
