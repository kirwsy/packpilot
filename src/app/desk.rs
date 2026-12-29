//! Pack-specific workspace. One worker owns the selected target until it finishes.
use super::*;
use crate::packs::{self, Build, Change, Diagnosis, Hit, Notes, World};
use std::path::Path;
use std::collections::BTreeSet;

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) enum Tab { Explore, #[default] Diagnose, Memory, History, Worlds, Compare, Downloads }
use Tab::*;
#[derive(Default, Clone)]
pub(super) struct Target {
    pub name: String, pub root: PathBuf, pub mc: String, pub loader: String, pub lv: String,
}
impl Target {
    pub(super) fn from(pr: &minecraft::Profile) -> Self {
        Self { name: shell::instance_name(pr), root:Path::new(&pr.mods_dir).parent().unwrap_or(Path::new("")).into(),
            mc:pr.mc_version.clone().unwrap_or_default(),loader:pr.loader.clone(),lv:pr.loader_version.clone().unwrap_or_default() }
    }
    fn path(&self) -> String { self.root.to_string_lossy().into() }
}
enum Reply {
    Scan(Diagnosis), Hits(Vec<Hit>), Builds(Vec<Build>), Worlds(Vec<World>), Diff(Vec<String>),
    Done(String), Copy(PathBuf), Installed(String),
}
#[derive(Clone)]
enum Action {
    Install(Build), Mark, Revert(String, super::RestorePreview), Tune(usize), Undo(Change), Repair, Copy(PathBuf,BTreeSet<String>), World(PathBuf,bool),
    Update(Vec<crate::updater::ModUpdate>),
}
impl Action {
    fn label(&self) -> String {
        match self {
            Self::Install(b) => format!("Instalar {} em mods/. Um backup será criado antes da instalação.", b.file),
            Self::Mark => "Registrar os mods e configurações atuais como a última sessão que funcionou. Faça isso após jogar com sucesso.".into(),
            Self::Revert(..) => "Guardar o estado atual e restaurar os mods e configurações da sessão funcional. Mundos e versão do launcher ficam intactos.".into(),
            Self::Tune(i) => {
                let (name,v) = packs::PRESETS[*i];
                format!("{name} · options.txt\nRenderização {} chunks  ·  Simulação {}  ·  {} FPS\nGráficos {}  ·  Partículas {}. Feche o jogo antes de aplicar.",v[0],v[1],v[4],if v[2]==0 {"rápidos"}else{"detalhados"},["todas","reduzidas","mínimas"][v[3] as usize])
            }
            Self::Undo(c) => format!("Desfazer apenas esta alteração · {}",c.title),
            Self::Repair => "Salvar um backup e buscar as bibliotecas ausentes. O reparo pode atualizar o NeoForge do perfil.".into(),
            Self::Copy(p,set) => format!("Duplicar em {} sem mundos, contas ou logs. Desativar na cópia: {}.",p.display(), if set.is_empty(){"nenhum mod".into()}else{set.iter().cloned().collect::<Vec<_>>().join(", ")}),
            Self::World(w,restore) => format!("{} · {}. Feche o jogo antes de continuar.", if *restore {"Restaurar o último backup como um novo mundo"}else{"Salvar backup individual"},w.display()),
            Self::Update(list) => format!("Criar backup e atualizar {} mods\n{}",list.len(),list.iter().map(|u|format!("{} → {}",u.old_filename,u.new_filename)).collect::<Vec<_>>().join("\n")),
        }
    }
    fn run(self,t:Target) -> Result<Reply,String> {
        let root=&t.root;
        let msg = match self {
            Self::Install(b) => return packs::install(root,&b,&t.loader).map(Reply::Installed),
            Self::Mark => packs::mark(root,&t.loader,&format!("{} · {}",t.mc,t.lv))?,
            Self::Revert(id, _) => {
                if packs::load(root)?.good != id { return Err("A sessão salva mudou. Revise o backup novamente.".into()); }
                crate::backup::create_snapshot(root,"Antes de voltar à sessão funcional")?;
                crate::backup::restore_snapshot(root,&id)?;
                "Sessão restaurada. Confira a versão do loader antes de jogar.".into()
            }
            Self::Tune(i) => packs::tune(root,i)?,
            Self::Undo(c) => packs::undo(root,&c)?,
            Self::Repair => {
                crate::backup::create_snapshot(root,"Antes do reparo")?;
                let v=crate::libfix::complete_pack(root,Some(&t.mc),Some(&t.loader),&|_|{})?;
                let msg=format!("Reparo · {} instaladas, {} pendentes",v["installed"].as_array().map_or(0,Vec::len),v["stillMissing"].as_array().map_or(0,Vec::len));
                packs::note(root,msg.clone())?;
                msg
            }
            Self::Copy(parent,set) => return packs::duplicate(root,&parent,&t.mc,&t.loader,&t.lv,&set).map(Reply::Copy),
            Self::World(w,restore) => packs::backup_world(root,&w,restore)?,
            Self::Update(list) => {
                let res=crate::updater::apply_updates(root,&root.join("mods"),&list)?;
                format!("{} mods atualizados. Backup salvo.",res.updated_count)
            }
        };
        Ok(Reply::Done(msg))
    }
}

#[derive(Default)]
pub(super) struct Desk {
    target: Target, tab: Tab, notes: Notes, report: Option<Diagnosis>,
    working: Option<Receiver<Result<Reply,String>>>, status:String, failure:bool,
    search:String, cf:bool, hits:Vec<Hit>, versions:Vec<Build>, project:String,
    confirm:Option<Action>, retry:Option<Action>, copy:Option<PathBuf>, worlds:Option<Vec<World>>,
    differences: Option<Vec<String>>, pin_filter:String, log:Option<PathBuf>,
    trial:Option<(Target,Vec<String>,BTreeSet<String>,PathBuf)>,
    pub pick_folder:bool, pub play: Option<String>, pub dropped: Option<PathBuf>, pub import: Option<PathBuf>,
    pub history_query:String, pub rename:Option<(usize,String)>, pub history_pack:bool,
    queued_log:bool, split: Vec<String>, testing: Vec<String>, group: BTreeSet<String>,
    pub launch_target: Option<String>,
    pub ask_ai: Option<(Target, String, usize)>,
}
impl Desk {
    pub(super) fn review_catalog_mod(&mut self, target: Target, build: Build) {
        self.go(target, Explore, None);
        self.confirm = Some(Action::Install(build));
    }
    pub(super) fn is_busy(&self)->bool{self.working.is_some()}
    fn start(&mut self,label:&str, f:impl FnOnce()->Result<Reply,String>+Send+'static) {
        if self.working.is_some() { return; }
        self.failure=false;
        self.status=label.into();
        let (tx,rx)=channel();
        self.working=Some(rx);
        std::thread::spawn(move || { let _=tx.send(f()); });
    }
    fn check(&mut self) {
        self.report=None;
        let t=self.target.clone();
        let log=self.log.clone();
        self.start("Conferindo arquivos e dependências…",move||packs::diagnose(&t.root,&t.loader,log.as_deref()).map(Reply::Scan));
    }
    fn reload(&mut self) {
        match packs::load(&self.target.root) {
            Ok(n)=>self.notes=n,
            Err(e)=>{ self.failure=true; self.status=e; }
        }
    }
    fn switch(&mut self,tab:Tab) {
        self.tab=tab;
        self.confirm=None;
        if self.working.is_some() || !self.target.root.is_dir() {return;}
        match tab {
            Diagnose if self.report.is_none()=>self.check(),
            Worlds if self.worlds.is_none()=>{
                let root=self.target.root.clone();
                self.start("Medindo mundos…",move||packs::worlds(&root).map(Reply::Worlds));
            }
            History=>self.reload(),
            _=>()
        }
    }
    fn poll(&mut self,ctx:&egui::Context)->bool {
        let Some(rx)=&self.working else {return false};
        let result=match rx.try_recv() {
            Ok(r)=>r,
            Err(std::sync::mpsc::TryRecvError::Empty)=>{ctx.request_repaint_after(std::time::Duration::from_millis(120));return false;}
            Err(_)=>Err("Operação interrompida.".into()),
        };
        self.working=None;
        self.status.clear();
        self.failure=result.is_err();
        let mut refresh=false;
        match result {
            Err(e)=>self.status=e,
            Ok(Reply::Scan(d))=>self.report=Some(d),
            Ok(Reply::Hits(v))=>{if v.is_empty(){self.status="Nenhum resultado compatível.".into();} self.hits=v;}
            Ok(Reply::Builds(v))=>{if v.is_empty(){self.status="Sem versões compatíveis.".into();} self.versions=v;}
            Ok(Reply::Worlds(v))=>self.worlds=Some(v),
            Ok(Reply::Diff(v))=>self.differences=Some(v),
            Ok(Reply::Copy(p))=>{self.status=format!("Cópia pronta em {}",p.display());self.copy=Some(p);self.reload();}
            Ok(Reply::Done(s)|Reply::Installed(s))=>{
                self.status=s; self.retry=None;self.report=None;self.worlds=None;self.differences=None;
                self.reload();refresh=true;
            }
        }
        ctx.request_repaint();
        refresh
    }
    fn save(&mut self) {
        let edited=self.notes.clone();
        match packs::change(&self.target.root,|n|{
            n.goal=edited.goal;n.fixes=edited.fixes;n.preferences=edited.preferences;n.pins=edited.pins;
        }) {
            Ok(())=>{self.status="Memória salva neste pack.".into();self.failure=false;}
            Err(e)=>{self.status=e;self.failure=true;}
        }
    }
    fn go(&mut self,t:Target,tab:Tab,log:Option<PathBuf>) {
        if self.working.is_some(){return;}
        if self.copy.as_ref()==Some(&t.root) && !self.split.is_empty(){
            self.trial=Some((self.target.clone(),self.split.clone(),self.group.clone(),t.root.clone()));
        }
        if self.target.root!=t.root || self.target.mc!=t.mc || self.target.loader!=t.loader {
            self.hits.clear();self.versions.clear();self.project.clear();self.retry=None;self.differences=None;
            self.worlds=None;self.copy=None;self.split.clear();self.testing.clear();self.group.clear();
            self.notes=Notes::default();self.pin_filter.clear();
        }
        self.target=t;self.log=log;self.report=None;self.status.clear();self.failure=false;
        self.reload();self.switch(tab);
    }
    fn preview(&mut self,ui:&mut egui::Ui,p:&Palette){
        let Some(action)=self.confirm.clone() else{return};
        let mut cancel=false;
        let mut apply=false;
        egui::Window::new("Revisar alterações").id(egui::Id::new("pack_review")).collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER,Vec2::ZERO).default_width(455.0).show(ui.ctx(),|ui|{
                ui.strong(&self.target.name);
                ui.label(RichText::new(self.target.path()).small().color(p.muted));
                ui.separator();
                egui::ScrollArea::vertical().max_height(280.0).show(ui,|ui|{ui.label(action.label());});
                let ready = match &action { Action::Revert(_, preview) => preview.show(ui), _ => true };
                ui.add_space(8.0);
                ui.horizontal(|ui|{
                    cancel=ui.button("Cancelar").clicked();
                    apply=ui.add_enabled(ready, egui::Button::new(RichText::new("Confirmar").color(p.on_accent).strong()).fill(p.accent)).clicked();
                });
            });
        if cancel || apply { self.confirm=None; }
        if apply {
            let t=self.target.clone();
            self.retry=matches!(action,Action::Install(_)|Action::Update(_)).then(||action.clone());
            if self.retry.is_some(){self.tab=Downloads;}
            self.start("Aplicando alterações…",move||action.run(t));
        }
    }
    fn explore(&mut self,ui:&mut egui::Ui,p:&Palette){
        let t=self.target.clone();
        let mut find=false;
        ui.horizontal_wrapped(|ui|{
            let mr=ui.selectable_value(&mut self.cf,false,"Modrinth").changed();
            let cf=ui.selectable_value(&mut self.cf,true,"CurseForge").changed();
            if mr || cf {
                self.hits.clear();self.versions.clear();self.project.clear();
            }
            let r=ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Nome do mod").desired_width(220.0));
            find=ui.button("Pesquisar").clicked() || r.lost_focus() && ui.input(|i|i.key_pressed(egui::Key::Enter));
        });
        if find {
            self.versions.clear();self.hits.clear();self.project.clear();
            let (q,cf)=(self.search.clone(),self.cf);
            self.start("Procurando mods compatíveis…",move||packs::search(&q,cf,&t.mc,&t.loader).map(Reply::Hits));
            return;
        }
        ui.add_space(8.0);
        if self.hits.is_empty() && self.project.is_empty(){
            ui.label(RichText::new("A busca usa a versão do Minecraft e o loader do pack selecionado.").color(p.muted));
        }
        if !self.project.is_empty(){
            if ui.button("← Resultados").clicked(){self.project.clear();self.versions.clear();return;}
            ui.heading(&self.project);
            for b in &self.versions {
                card(ui,p,|ui|{
                    ui.strong(&b.file);
                    if b.cf.is_some(){ui.label("Dependências serão verificadas pelo JAR após o download.");}
                    else if !b.deps.is_empty() {ui.label(format!("Projetos exigidos · {}",b.deps.join(", ")));}
                    if ui.button("Revisar instalação").clicked(){ self.confirm=Some(Action::Install(b.clone())); }
                });
            }
            return;
        }
        let mut inspect=None;
        for hit in &self.hits {
            card(ui,p,|ui|{
                ui.strong(&hit.title);
                ui.label(RichText::new(&hit.description).color(p.secondary));
                if ui.button("Ver versões").clicked(){inspect=Some(hit.clone());}
            });
            ui.add_space(6.0);
        }
        if let Some(hit)=inspect{
            self.project=hit.title.clone();
            self.start("Consultando versões…",move||packs::builds(&hit,&t.mc,&t.loader).map(Reply::Builds));
        }
    }

    fn diagnostic(&mut self,ui:&mut egui::Ui,p:&Palette) {
        if let Some(log)=&self.log {
            ui.label(format!("Log local · {}",log.display()));
            if ui.small_button("Usar log do pack").clicked(){self.log=None;self.check();return;}
        }
        if ui.button("Verificar novamente").clicked(){self.check();return;}
        let Some(d)=&self.report else{return};
        card(ui,p,|ui|{
            let issues = d.health.issues.len();
            let warnings = d.health.warnings.len();
            ui.heading(format!("{} {}   ·   {issues} {}   ·   {warnings} {}", d.files.len(),
                if d.files.len() == 1 { "mod ativo" } else { "mods ativos" },
                if issues == 1 { "problema" } else { "problemas" },
                if warnings == 1 { "aviso" } else { "avisos" }));
            for x in &d.health.issues {ui.colored_label(p.danger,x);}
            for x in &d.health.warnings {ui.label(x);}
            if !d.unknown.is_empty(){ui.collapsing(format!("{} sem identificação",d.unknown.len()),|ui|{ui.label(d.unknown.join("\n"));});}
            if !d.hints.is_empty() {
                ui.separator();
                ui.strong("Causas prováveis · análise local");
                for hint in &d.hints {
                    ui.add_space(4.0);
                    ui.colored_label(p.accent, &hint.cause);
                    ui.label(hint.suggestion);
                }
            }
            let has_findings = !d.hints.is_empty() || !d.health.issues.is_empty()
                || !d.health.warnings.is_empty()
                || !d.suspects.is_empty()
                || !d.errors.is_empty();
            if !d.health.missing.is_empty() || has_findings {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if !d.health.missing.is_empty() && ui.button("Corrigir bibliotecas ausentes").clicked() {
                        self.confirm = Some(Action::Repair);
                    }
                    if has_findings {
                        let urgent = !d.hints.is_empty() || !d.health.issues.is_empty() || !d.errors.is_empty();
                        let btn = if urgent {
                            egui::Button::new(RichText::new("Resolver com a IA").color(p.on_accent).strong())
                                .fill(p.accent)
                                .corner_radius(8)
                        } else {
                            egui::Button::new(RichText::new("Pedir ajuda à IA").color(p.text))
                                .fill(p.subtle)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(8)
                        };
                        if ui
                            .add(btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Abre o Chat do pack com este diagnóstico pronto para a IA analisar e corrigir")
                            .clicked()
                        {
                            self.ask_ai = Some((self.target.clone(), diagnose_ai_prompt(&self.target, d), d.files.len()));
                        }
                    }
                });
            }
            if !d.suspects.is_empty(){ui.colored_label(p.accent,format!("Citados nos erros · {}",d.suspects.join(", ")));ui.small("São pistas, não uma causa comprovada.");}
            if !d.errors.is_empty(){ui.collapsing("Trechos do log",|ui|{ui.monospace(d.errors.join("\n"));});}
        });
        ui.add_space(10.0);
        card(ui,p,|ui|{
            ui.strong("Última sessão funcional");
            if self.notes.good.is_empty(){ui.label("Após abrir e testar o jogo, marque esta configuração para poder voltar a ela.");}
            else {
                ui.label(format!("{}   ·   {} diferenças nos mods ativos",self.notes.loader,d.changes.len()));
                if !d.changes.is_empty(){ui.collapsing("O que mudou",|ui|{ui.label(d.changes.join("\n"));});}
                if ui.button("Voltar à sessão funcional").clicked(){self.confirm=Some(Action::Revert(self.notes.good.clone(), super::RestorePreview::start(&self.target.root, &self.notes.good)));}
            }
            if ui.button("Marcar como funcionando").clicked(){self.confirm=Some(Action::Mark);}
        });
        ui.add_space(10.0);
        card(ui,p,|ui|{
            ui.strong("Isolar falha em cópias");
            ui.label("Teste uma cópia sem o grupo indicado. Informe o resultado para dividir os suspeitos. O original não muda.");
            if self.split.is_empty() && ui.button("Separar suspeitos").clicked(){
                self.split=if d.suspects.len()>1 {d.suspects.clone()}else{d.files.iter().map(|f|f.name.clone()).collect()};
                self.copy=None;
            }
            if !self.split.is_empty() {
                if self.copy.is_none() {
                    self.testing=self.split[..self.split.len().div_ceil(2)].to_vec();
                    self.group=packs::group(&d.files,&self.testing);
                    if self.split.len()>1 && self.split.iter().all(|f|self.group.contains(f)){
                        for seed in self.split.iter().rev(){
                            let alt=packs::group(&d.files,std::slice::from_ref(seed));
                            if self.split.iter().any(|f|!alt.contains(f)){self.group=alt;break;}
                        }
                    }
                }
                ui.label(format!("{} candidatos · {} desativados com dependentes",self.split.len(),self.group.len()));
                if self.split.len()==1 {ui.strong(format!("Candidato para conferir · {}",self.split[0]));}
                ui.collapsing("Ver grupo",|ui|{ui.label(self.group.iter().cloned().collect::<Vec<_>>().join("\n"));});
                #[cfg(any(windows,target_os="macos"))]
                if ui.button("Testar em uma cópia").clicked(){
                    if let Some(path)=rfd::FileDialog::new().set_title("Pasta onde criar o teste").pick_folder(){ self.confirm=Some(Action::Copy(path,self.group.clone())); }
                }
                if self.copy.is_some() && self.split.len()>1 && self.split.iter().all(|f|self.group.contains(f)){
                    ui.label("Estes mods dependem uns dos outros. Trate o grupo como um único candidato.");
                } else if self.copy.is_some() && self.split.len()>1 {
                    ui.horizontal_wrapped(|ui|{
                        if ui.button("Funcionou sem o grupo").clicked(){
                            self.split.retain(|n|self.group.contains(n));
                            self.copy=None;
                        }
                        if ui.button("Ainda falhou").clicked(){
                            self.split.retain(|n|!self.group.contains(n));
                            self.copy=None;
                        }
                    });
                }
                if ui.small_button("Encerrar teste").clicked(){self.split.clear();self.group.clear();}
            }
        });
    }
    fn memory(&mut self,ui:&mut egui::Ui,p:&Palette) {
        ui.label("Estas notas acompanham as mensagens enviadas à IA neste pack.");
        for (label,s) in [("Objetivo e estilo",&mut self.notes.goal),("Preferências",&mut self.notes.preferences),("Problemas e soluções",&mut self.notes.fixes)] {
            ui.strong(label);
            ui.add(egui::TextEdit::multiline(s).desired_rows(2).desired_width(f32::INFINITY).char_limit(1800));
        }
        ui.add_space(8.0);
        if ui.button("Salvar memória").clicked(){self.save();}
        ui.separator();
        ui.strong("Perfis de desempenho");
        ui.horizontal_wrapped(|ui|{for (i,(name,_)) in packs::PRESETS.iter().enumerate(){
            if ui.button(*name).clicked(){self.confirm=Some(Action::Tune(i));}
        }});
        ui.add_space(10.0);
        ui.strong("Versões fixadas");
        ui.label(RichText::new("Mantém o arquivo atual ao procurar atualizações.").color(p.secondary));
        ui.add(egui::TextEdit::singleline(&mut self.pin_filter).hint_text("Filtrar arquivos"));
        let mut changed=false;
        if let Some(d)=&self.report {
            let names:BTreeSet<_>=d.files.iter().map(|f|f.name.clone()).chain(self.notes.pins.clone()).collect();
            let q=self.pin_filter.to_lowercase();
            for name in names.into_iter().filter(|n|n.to_lowercase().contains(&q)) {
                let mut fixed=self.notes.pins.contains(&name);
                if ui.checkbox(&mut fixed,&name).changed(){
                    if fixed {self.notes.pins.insert(name);}else{self.notes.pins.remove(&name);}
                    changed=true;
                }
            }
        } else if ui.button("Carregar mods").clicked(){self.check();}
        if changed{self.save();}
    }
    fn body(&mut self,ui:&mut egui::Ui,p:&Palette) {
        match self.tab {
            Explore=>self.explore(ui,p),
            Diagnose=>self.diagnostic(ui,p),
            Memory=>self.memory(ui,p),
            History=>{
                if self.notes.events.is_empty(){ui.label("As próximas alterações feitas no Packpilot aparecerão aqui.");}
                for c in &self.notes.events{
                    ui.horizontal_wrapped(|ui|{
                        ui.small(crate::backup::format_age(c.at));
                        ui.label(&c.title);
                        if !c.new.is_empty() && ui.small_button("Desfazer").clicked(){self.confirm=Some(Action::Undo(c.clone()));}
                    });ui.separator();
                }
            }
            Worlds=>{
                if ui.button("Atualizar mundos").clicked(){self.worlds=None;self.switch(Worlds);}
                if let Some(list)=&self.worlds{
                    if list.is_empty(){ui.label("Não há mundos locais com level.dat neste pack.");}
                    for w in list{
                        card(ui,p,|ui|{
                            ui.strong(w.path.file_name().unwrap().to_string_lossy().as_ref());
                            ui.label(format!("{}  ·  Última gravação {}  ·  {} backups",format_size(w.size),crate::backup::format_age(w.last),w.backups));
                            ui.horizontal_wrapped(|ui|{
                                if ui.button("Criar backup").clicked(){self.confirm=Some(Action::World(w.path.clone(),false));}
                                if w.backups>0 && ui.button("Restaurar em cópia").clicked(){self.confirm=Some(Action::World(w.path.clone(),true));}
                            });
                        });
                    }
                }
            }
            Compare=>{
                ui.label("Compare os mods ativos por identificador, versão e SHA-256. O inventário exportado não inclui mundos nem caminhos pessoais.");
                #[cfg(any(windows,target_os="macos"))]
                ui.horizontal_wrapped(|ui|{
                    let t=self.target.clone();
                    if ui.button("Exportar inventário").clicked(){
                        if let Some(path)=rfd::FileDialog::new().set_file_name("mods.json").save_file(){
                            self.start("Gerando inventário…",move||{
                                let data=packs::inventory(&t.root,&t.loader)?;
                                storage::atomic_write(&path,&serde_json::to_vec_pretty(&data).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
                                Ok(Reply::Done("Inventário salvo.".into()))
                            });return;
                        }
                    }
                    let other=if ui.button("Comparar com pasta").clicked(){rfd::FileDialog::new().pick_folder()}
                    else if ui.button("Abrir inventário").clicked(){rfd::FileDialog::new().add_filter("Inventário",&["json"]).pick_file()}else{None};
                    if let Some(path)=other{
                        self.differences=None;
                        self.start("Comparando…",move||packs::compare(&t.root,&path,&t.loader).map(Reply::Diff));
                    }
                });
                if let Some(d)=&self.differences{ui.strong(format!("{} diferenças",d.len()));for s in d{ui.label(s);}}
            }
            Downloads=>{
                ui.strong("Downloads desta sessão");
                if let Some(a)=&self.retry {
                    ui.label(a.label());
                    if self.failure && ui.button("Tentar novamente").clicked(){self.confirm=Some(a.clone());}
                }
                let downloads=crate::http::transfers();
                if downloads.is_empty(){ui.label("Nenhuma transferência registrada ainda.");}
                for row in downloads {
                    ui.label(format!("{}  ·  {}  ·  {}/s  ·  {}",row.name,format_size(row.bytes),format_size(row.rate),row.state));
                    if row.total>0 {ui.add(egui::ProgressBar::new(row.bytes as f32/row.total as f32).show_percentage());}
                }
            }
        }
    }
}

impl App {
    pub(super) fn open_catalog_project(&mut self,project:&crate::calendar::CalendarProject){
        self.desk_target(Explore);
        let d=&mut self.desk;
        if d.working.is_some() {return;}
        d.cf=project.is_curseforge_only();
        d.search=project.title.clone();
        d.project.clear();d.versions.clear();d.hits.clear();
        if let Some(id)=project.modrinth_id().or_else(||project.id.strip_prefix("cf:")){
            let t=d.target.clone();
            let hit=Hit{title:project.title.clone(),id:id.into(),description:project.description.clone(),cf:d.cf};
            d.hits.push(hit.clone());
            if !t.mc.is_empty() && !t.loader.is_empty(){
                d.project=hit.title.clone();
                d.start("Consultando versões…",move||packs::builds(&hit,&t.mc,&t.loader).map(Reply::Builds));
            }
        }
    }
    pub(super) fn desk_target(&mut self,tab:Tab) {
        self.ensure_detection();
        let profiles=&self.detection.as_ref().unwrap().profiles;
        let target=if self.view==View::Installed {
            self.shell.pack.current.as_ref().map(|pk|Target{
                name:pk.name.clone(),root:pk.game_dir.clone().into(),mc:pk.mc.clone().unwrap_or_default(),loader:pk.loader.clone().unwrap_or_default(),
                lv:profiles.get(self.profile_idx).and_then(|p|p.loader_version.clone()).unwrap_or_default()
            })
        }else{None}.or_else(||profiles.iter().find(|pr| Target::from(pr).path()==self.settings.last_pack)
            .or_else(||profiles.get(self.profile_idx)).or_else(||profiles.first()).map(Target::from));
        if let Some(t)=target {self.desk.go(t,tab,None);}
        self.view=View::Desk;
    }
    pub(super) fn desk_from_pack(&mut self,ic:&installed_page::InstalledCtx<'_>,tab:Tab) {
        let lv=self.detection.as_ref().and_then(|d|d.profiles.get(self.profile_idx)).and_then(|p|p.loader_version.clone()).unwrap_or_default();
        self.desk.go(Target{name:ic.pack_name.clone(),root:ic.cur_game_dir.clone().into(),mc:ic.cur_mc.clone().unwrap_or_default(),loader:ic.cur_loader.clone().unwrap_or_default(),lv},tab,None);
        self.view=View::Desk;
    }
    pub(super) fn review_updates(&mut self,ic:&installed_page::InstalledCtx<'_>,list:Vec<crate::updater::ModUpdate>){
        if self.desk.working.is_none(){
            self.desk_from_pack(ic,Downloads);
            self.desk.confirm=Some(Action::Update(list));
        }else{self.installed_notice=Some((false,"Aguarde a operação em andamento.".into()));}
    }
    pub(super) fn desk_poll(&mut self,ctx:&egui::Context) {
        if self.desk.poll(ctx){self.installed=None;self.invalidate_pack_checks();}
        if self.desk.queued_log && self.desk.working.is_none(){
            self.desk.queued_log=false; self.desk.tab=Diagnose;self.desk.check();
        }
        if self.view!=View::Desk{self.desk.confirm=None;}
        if let Some(file)=self.desk.dropped.clone(){
            let mut close=false;
            egui::Window::new("Arquivo recebido").collapsible(false).anchor(egui::Align2::CENTER_CENTER,Vec2::ZERO).show(ctx,|ui|{
                ui.label(file.display().to_string());
                ui.label("Importar como modpack ou enviar para análise no chat?");
                ui.horizontal(|ui|{
                    if ui.add_enabled(self.import_pack_rx.is_none(),egui::Button::new("Importar pack")).clicked(){
                        self.desk.import=Some(file.clone());self.view=View::Installed;close=true;
                    }
                    if ui.button("Anexar ao chat").clicked(){self.main_draft();self.attach_path(&file);self.view=View::Chat;close=true;}
                    close |= ui.button("Cancelar").clicked();
                });
            });
            if close{self.desk.dropped=None;}
        }
    }
    pub(super) fn route_drop(&mut self,file:&Path)->bool{
        let name=file.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        if name.ends_with(".mrpack")||name.ends_with(".zip"){self.desk.dropped=Some(file.into());return true;}
        if name.ends_with(".log")||name.starts_with("crash-")&&name.ends_with(".txt"){
            if self.desk.working.is_some(){self.desk.log=Some(file.into());self.desk.queued_log=true;self.view=View::Desk;return true;}
            if self.view==View::Desk && self.desk.target.root.is_dir(){
                self.desk.go(self.desk.target.clone(),Diagnose,Some(file.into()));
                return true;
            }
            if self.view==View::Installed {
                if let Some(pk)=self.shell.pack.current.clone(){
                    self.desk.go(Target{name:pk.name,root:pk.game_dir.into(),mc:pk.mc.unwrap_or_default(),loader:pk.loader.unwrap_or_default(),lv:String::new()},Diagnose,Some(file.into()));
                    self.view=View::Desk;return true;
                }
            }
            self.ensure_detection();
            let t=self.detection.as_ref().unwrap().profiles.iter().map(Target::from).find(|t|t.path()==self.settings.last_pack)
                .or_else(||self.detection.as_ref()?.profiles.first().map(Target::from)).unwrap_or_default();
            self.desk.go(t,Diagnose,Some(file.into()));self.view=View::Desk;return true;
        }
        false
    }

    fn select_target(&mut self,t:&Target) {
        self.ensure_detection();
        let profiles=&self.detection.as_ref().unwrap().profiles;
        self.profile_idx=profiles.iter().position(|p|Target::from(p).root==t.root).unwrap_or_else(||{
            self.installed_custom_dir=t.path();profiles.len()
        });
        self.invalidate_pack_checks();self.installed=None;self.installed_notice=None;
        self.installed_tab=InstalledTab::Mods;self.view=View::Installed;
    }
    pub(super) fn continue_pack(&mut self,ui:&mut egui::Ui,p:&Palette) {
        self.ensure_detection();
        let last=self.detection.as_ref().unwrap().profiles.iter().map(Target::from).find(|t|t.path()==self.settings.last_pack);
        #[cfg(any(windows,target_os="macos"))]
        if last.is_none() {
            ui.horizontal_wrapped(|ui|{
                if ui.button("Importar pack").clicked(){
                    if let Some(file)=rfd::FileDialog::new().add_filter("Modpacks",&["mrpack","zip"]).pick_file(){
                        self.desk.dropped=Some(file);
                    }
                }
                if ui.button("Localizar instalação").clicked(){self.desk.pick_folder=true;self.view=View::Installed;}
                if ui.button("Adicionar mods").clicked(){self.desk_target(Explore);}
            });
            ui.add_space(10.0);
        }
        if let Some(t)=last {
            card(ui,p,|ui|{
                ui.horizontal_wrapped(|ui|{
                    ui.strong(format!("Continuar · {}",t.name));
                    if ui.button("Jogar").clicked(){self.desk.go(t.clone(),Diagnose,None);self.view=View::Desk;}
                    if ui.button("+ Adicionar mods").clicked(){self.desk.go(t.clone(),Explore,None);self.view=View::Desk;}
                    if ui.button("Diagnosticar").clicked(){self.desk.go(t.clone(),Diagnose,None);self.view=View::Desk;}
                });
            });
            ui.add_space(10.0);
        }
    }
    pub(super) fn desk_view(&mut self,ui:&mut egui::Ui) {
        self.ensure_detection();
        let targets:Vec<_>=self.detection.as_ref().unwrap().profiles.iter().map(Target::from).collect();
        if self.desk.target.root.as_os_str().is_empty() && !targets.is_empty(){
            self.desk.go(targets[0].clone(),self.desk.tab,self.desk.log.clone());
        }
        let p=self.pal();
        let mut d=std::mem::take(&mut self.desk);
        let t=d.target.clone();
        let busy=d.working.is_some();
        let mut open=None;
        let mut launch=false;
        egui::ScrollArea::vertical().id_salt(("desk",d.tab as u8)).show(ui,|ui|{
            ui.set_max_width(ui.available_width().min(1060.0));
            ui.spacing_mut().item_spacing=Vec2::new(8.0,8.0);
            ui.add_space(15.0);
            if d.trial.is_some() && !busy && ui.button("← Informar o resultado do teste").clicked(){
                let (parent,candidates,disabled,path)=d.trial.take().unwrap();
                d.go(parent,Diagnose,None);
                d.split=candidates;d.group=disabled;d.copy=Some(path);
                return;
            }
            ui.horizontal_wrapped(|ui|{
                ui.label(RichText::new("Gerenciar modpack").size(24.0).strong());
                if ui.button("Meus modpacks").clicked(){open=Some(t.clone());}
            });
            ui.add_space(8.0);
            ui.add_enabled_ui(!busy && d.confirm.is_none(),|ui|{
                egui::ComboBox::from_id_salt("desk_pack").selected_text(if t.name.is_empty(){"Selecione um modpack"}else{&t.name}).width(ui.available_width().min(460.0)).show_ui(ui,|ui|{
                    for entry in targets {
                        if ui.selectable_label(entry.root==t.root,format!("{}  ·  {}",entry.name,entry.path())).clicked(){
                            d.go(entry,d.tab,d.log.clone());
                        }
                    }
                });
            });
            ui.label(RichText::new(format!("{}  ·  {}  ·  {}",d.target.mc,d.target.loader,d.target.path())).size(12.0).color(p.muted));
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui|{
                for (tab,label) in [(Explore,"Adicionar mods"),(Diagnose,"Diagnóstico"),(Memory,"Memória e ajustes"),(History,"Alterações"),(Worlds,"Mundos"),(Compare,"Comparar"),(Downloads,"Downloads")]{
                    if ui.add_enabled(d.confirm.is_none()&&(!busy||tab==Downloads),egui::Button::new(label).selected(d.tab==tab)).clicked(){d.switch(tab);}
                }
            });
            ui.separator();
            if !d.status.is_empty(){ui.horizontal_wrapped(|ui|{
                if busy {ui.spinner();}
                ui.colored_label(if d.failure{p.danger}else{p.accent},&d.status);
            });}
            if d.target.root.as_os_str().is_empty() && d.tab!=Downloads{
                ui.label("Escolha um pack acima ou abra uma pasta em Meus modpacks.");return;
            }
            if t.root!=d.target.root {return;}
            if busy && d.tab==Diagnose{
                card(ui,&p,|ui|{
                    ui.strong("Verificação antes de jogar");
                    ui.label("Lendo os mods ativos, procurando bibliotecas ausentes e conferindo os registros de erro.");
                    ui.small("Pode navegar para outra página enquanto o diagnóstico termina.");
                });
                return;
            }
            ui.add_enabled_ui(!busy && d.confirm.is_none(),|ui|{
                if d.tab==Diagnose{
                    ui.horizontal_wrapped(|ui|{
                        if let Some(report)=&d.report {
                            let text=if report.health.issues.is_empty(){"Jogar"}else{"Jogar mesmo assim"};
                            if ui.add_enabled(self.launch_rx.is_none(),egui::Button::new(RichText::new(text).color(p.on_accent)).fill(p.accent)).clicked(){launch=true;}
                        }
                        #[cfg(any(windows,target_os="macos"))]
                        if ui.button("Duplicar modpack").clicked(){
                            if let Some(parent)=rfd::FileDialog::new().set_title("Onde criar a cópia?").pick_folder(){d.confirm=Some(Action::Copy(parent,BTreeSet::new()));}
                        }
                        if let Some(path)=&d.copy {
                            if ui.button("Abrir cópia").clicked(){open=Some(Target{root:path.clone(),name:"Cópia".into(),..t.clone()});}
                        }
                    });
                }
                ui.add_space(8.0);
                if !busy || d.tab==Downloads {d.body(ui,&p);}
            });
            ui.add_space(24.0);
        });
        d.preview(ui,&p);
        let ask_ai = d.ask_ai.take();
        if launch {d.play=Some(t.path());open=Some(t);}
        if let Some(target)=open{self.select_target(&target);}
        self.desk=d;
        if let Some((target, prompt, mods_count)) = ask_ai {
            self.select_target(&target);
            self.shell.pack.open = Some(true);
            let pack = pack_chat::PackInfo {
                name: target.name.clone(),
                game_dir: target.path(),
                mods_dir: target.root.join("mods").to_string_lossy().into(),
                mc: (!target.mc.is_empty()).then(|| target.mc.clone()),
                loader: (!target.loader.is_empty()).then(|| target.loader.clone()),
                mods: mods_count,
            };
            self.shell.pack.current = Some(pack.clone());
            if self.ai_ready_live() && self.running.is_none() {
                self.send_about_pack(prompt, &pack);
            } else {
                self.pack_draft(&pack);
                self.input = prompt;
            }
        }
    }
}

pub(super) fn diagnose_ai_prompt(t: &Target, d: &Diagnosis) -> String {
    let mut out = format!(
        "Analise e corrija o diagnóstico do modpack \"{}\"",
        if t.name.is_empty() { "atual" } else { &t.name }
    );
    let mut meta = Vec::new();
    if !t.mc.is_empty() { meta.push(format!("Minecraft {}", t.mc)); }
    if !t.loader.is_empty() { meta.push(t.loader.clone()); }
    if !meta.is_empty() {
        out.push_str(&format!(" ({})", meta.join(" · ")));
    }
    out.push_str(".\n");
    for hint in &d.hints {
        out.push_str(&format!("Hipótese local: {}. {}\n", hint.cause, hint.suggestion));
    }
    if !d.health.issues.is_empty() {
        out.push_str("\nProblemas encontrados:\n");
        for item in d.health.issues.iter().take(15) {
            out.push_str(&format!("- {item}\n"));
        }
    }
    if !d.health.warnings.is_empty() {
        out.push_str("\nAvisos:\n");
        for item in d.health.warnings.iter().take(8) {
            out.push_str(&format!("- {item}\n"));
        }
    }
    if !d.suspects.is_empty() {
        out.push_str(&format!("\nMods citados nos erros: {}\n", d.suspects.join(", ")));
    }
    if !d.changes.is_empty() {
        out.push_str("\nMudanças desde a última sessão funcional:\n");
        for ch in d.changes.iter().take(10) {
            out.push_str(&format!("- {ch}\n"));
        }
    }
    if !d.errors.is_empty() {
        out.push_str("\nTrechos recentes do log:\n");
        for line in d.errors.iter().take(10) {
            out.push_str(&format!("  {line}\n"));
        }
    }
    out.push_str("\nCorrija os problemas sem apagar mundos nem mods fixados; se precisar trocar ou atualizar alguma biblioteca, prefira completar/atualizar em vez de remover mods do pack.");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnose_prompt_summarizes_issues_suspects_changes_and_logs() {
        let target = Target {
            name: "MC3 - Zouzs Edition".into(),
            root: PathBuf::from("E:/packs/mc3"),
            mc: "1.21.1".into(),
            loader: "neoforge".into(),
            lv: "21.1.248".into(),
        };
        let mut health = crate::health::HealthReport::default();
        health.issues.push("CameraOverhaul requer cloth_config >=16.0.0".into());
        health.warnings.push("Shader sem Oculus".into());
        let diag = Diagnosis {
            hints: packs::analyze_crash("ZipException", &health),
            health,
            files: vec![],
            changes: vec!["Só aqui · cameraoverhaul.jar".into()],
            suspects: vec!["cameraoverhaul.jar".into()],
            errors: vec!["Caused by: Missing dependency cloth_config".into()],
            unknown: vec![],
        };
        let prompt = diagnose_ai_prompt(&target, &diag);
        assert!(prompt.contains("corrompido"));
        assert!(prompt.contains("MC3 - Zouzs Edition"));
        assert!(prompt.contains("1.21.1"));
        assert!(prompt.contains("neoforge"));
        assert!(prompt.contains("cloth_config >=16.0.0"));
        assert!(prompt.contains("Shader sem Oculus"));
        assert!(prompt.contains("cameraoverhaul.jar"));
        assert!(prompt.contains("Missing dependency cloth_config"));
    }
}
