//! Pack-specific workspace. One worker owns the selected target until it finishes.
use super::*;
use crate::packs::{self, Build, Change, Diagnosis, Notes, World};
use std::path::Path;
use std::collections::BTreeSet;

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) enum Tab { #[default] Diagnose, Memory, History, Worlds, Compare, Downloads }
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
    WorldSaved(String,Vec<World>), Shared(String,String), Scan(Diagnosis), Worlds(Vec<World>), Diff(packs::PackDiff),
    Done(String), Copy(PathBuf), Installed(String,Vec<String>),
}
#[derive(Clone)]
enum Action {
    Install(Build), Mark, Revert(String, super::RestorePreview), Tune(usize), Undo(Change), Repair,
    Copy(PathBuf,BTreeSet<String>), World(PathBuf,bool),
    Update(Vec<crate::updater::ModUpdate>),
}
impl Action {
    fn label(&self) -> String {
        match self {
            Self::Install(b) => crate::i18n::fmt!("Instalar {} em {}/. Um backup será criado antes da instalação.{}", "Install {} in {}/. A backup will be created before installation.{}", b.file,b.folder,
                if b.folder=="mods" {tr(" As dependências obrigatórias serão verificadas. Use o reparo em Diagnóstico para resolver pendências.", " Required dependencies will be checked. Use Diagnostics to fix missing ones.")}else{""}),
            Self::Mark => tr("Registrar os mods e configurações atuais como a última sessão que funcionou. Faça isso após jogar com sucesso.", "Save the current mods and settings as the last working session after testing the game.").into(),
            Self::Revert(..) => tr("Guardar o estado atual e restaurar os mods e configurações da sessão funcional. Mundos e versão do launcher ficam intactos.", "Back up the current state and restore the last working mods and settings. Worlds and launcher version stay unchanged.").into(),
            Self::Tune(i) => {
                let (name,v) = packs::PRESETS[*i];
                format!("{name} · options.txt\nRenderização {} chunks  ·  Simulação {}  ·  {} FPS\nGráficos {}  ·  Partículas {}. Feche o jogo antes de aplicar.",v[0],v[1],v[4],if v[2]==0 {"rápidos"}else{"detalhados"},["todas","reduzidas","mínimas"][v[3] as usize])
            }
            Self::Undo(c) => crate::i18n::fmt!("Desfazer apenas esta alteração · {}", "Undo this change only · {}",c.title),
            Self::Repair => tr("Salvar um backup e buscar as bibliotecas ausentes. O reparo pode atualizar o NeoForge do perfil.", "Back up this profile and find missing libraries. This may update NeoForge.").into(),
            Self::Copy(p,set) => crate::i18n::fmt!("Duplicar em {} sem mundos, contas ou logs. Desativar na cópia: {}.", "Duplicate in {} without worlds, accounts or logs. Disable in the copy: {}.",p.display(), if set.is_empty(){tr("nenhum mod", "no mods").into()}else{set.iter().cloned().collect::<Vec<_>>().join(", ")}),
            Self::World(w,restore) => crate::i18n::fmt!("{} · {}. Feche o jogo antes de continuar.", "{} · {}. Close the game before continuing.", if *restore {tr("Restaurar o último backup como um novo mundo", "Restore the last backup as a new world")}else{tr("Salvar backup individual", "Save individual backup")},w.display()),
            Self::Update(list) => crate::i18n::fmt!("Criar backup e atualizar {} mods\n{}", "Back up and update {} mods\n{}",list.len(),list.iter().map(|u|format!("{} → {}",u.old_filename,u.new_filename)).collect::<Vec<_>>().join("\n")),
        }
    }
    fn run(self,t:Target) -> Result<Reply,String> {
        let root=&t.root;
        let msg = match self {
            Self::Install(b) => return packs::install(root,&b,&t.loader).map(|(msg,deps)|Reply::Installed(msg,deps)),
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
                let msg=crate::i18n::fmt!("Reparo · {} instaladas, {} pendentes", "Repair · {} installed, {} pending",v["installed"].as_array().map_or(0,Vec::len),v["stillMissing"].as_array().map_or(0,Vec::len));
                packs::note(root,msg.clone())?;
                msg
            }
            Self::Copy(parent,set) => return packs::duplicate(root,&parent,&t.mc,&t.loader,&t.lv,&set).map(Reply::Copy),
            Self::World(w,restore) => {
                let notice=packs::backup_world(root,&w,restore)?;
                return Ok(Reply::WorldSaved(notice,packs::worlds(root)?));
            }
            Self::Update(list) => {
                let res=crate::updater::apply_updates(root,&root.join("mods"),&list)?;
                crate::i18n::fmt!("{} mods atualizados. Backup salvo.", "{} mods updated. Backup saved.",res.updated_count)
            }
        };
        Ok(Reply::Done(msg))
    }
}

#[derive(Default)]
pub(super) struct Desk {
    target: Target, tab: Tab, notes: Notes, report: Option<Diagnosis>,
    working: Option<Receiver<Result<Reply,String>>>, status:String, failure:bool,
    share_save:Option<String>, host_save:Option<(String,String)>, zip_folder:Option<String>,
    missing:Vec<String>,
    confirm:Option<Action>, retry:Option<Action>, copy:Option<PathBuf>, worlds:Option<Vec<World>>,
    differences: Option<packs::PackDiff>, sync:Option<packs::PackDiff>, compare_path:String, pin_filter:String, log:Option<PathBuf>,
    trial:Option<(Target,Vec<String>,BTreeSet<String>,PathBuf)>,
    pub pick_folder:bool, pub play: Option<String>, pub dropped: Option<PathBuf>, pub import: Option<PathBuf>,
    pub history_query:String, pub rename:Option<(usize,String)>, pub history_pack:bool,
    queued_log:bool, split: Vec<String>, testing: Vec<String>, group: BTreeSet<String>,
    pub launch_target: Option<String>,
    pub ask_ai: Option<(Target, String, usize)>,
    pub check_updates_for: Option<PathBuf>,
    inspect_owner: Option<String>,
    needs_recovery: bool,
}
impl Desk {
    pub(super) fn refresh_recovered(&mut self, root: &Path) {
        if root == self.target.root {
            self.needs_recovery = false;
            self.confirm = None;
            self.retry = None;
            self.tab = Diagnose;
            self.check();
        }
    }
    pub(super) fn review_catalog_file(&mut self, target: Target, build: Build) {
        self.go(target, Downloads, None);
        self.confirm = Some(Action::Install(build));
    }
    pub(super) fn invalidate(&mut self){ self.differences=None; self.report=None; if !self.target.root.as_os_str().is_empty(){ self.reload(); } }
    pub(super) fn is_busy(&self)->bool{self.working.is_some()}
    fn start(&mut self,label:&str, f:impl FnOnce()->Result<Reply,String>+Send+'static) {
        if self.working.is_some() { return; }
        self.failure=false;
        self.status=label.into();
        let (tx,rx)=channel();
        self.working=Some(rx);
        let language = crate::i18n::ui_language();
        std::thread::spawn(move || {
            crate::i18n::set_ui(language);
            let _ = tx.send(f());
        });
    }
    fn check(&mut self) {
        self.report=None;
        let t=self.target.clone();
        let log=self.log.clone();
        self.start(tr("Conferindo arquivos e dependências…", "Checking files and dependencies…"),move||packs::diagnose(&t.root,&t.loader,log.as_deref()).map(Reply::Scan));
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
                self.start(tr("Medindo mundos…", "Measuring worlds…"),move||packs::worlds(&root).map(Reply::Worlds));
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
            Err(_)=>Err(tr("Operação interrompida.", "Operation interrupted.").into()),
        };
        self.working=None;
        self.status.clear();
        self.failure=result.is_err();
        let mut refresh=false;
        match result {
            Err(e)=>self.status=e,
            Ok(Reply::WorldSaved(msg,list))=>{self.status=msg;self.worlds=Some(list);}
            Ok(Reply::Shared(file,folder))=>{self.status=crate::i18n::fmt!("ZIP pronto em {file}", "ZIP saved to {file}");self.zip_folder=Some(folder);}
            Ok(Reply::Scan(d))=>self.report=Some(d),
            Ok(Reply::Worlds(v))=>self.worlds=Some(v),
            Ok(Reply::Diff(v))=>self.differences=Some(v),
            Ok(Reply::Copy(p))=>{self.status=crate::i18n::fmt!("Cópia pronta em {}", "Copy saved to {}",p.display());self.copy=Some(p);self.reload();}
            Ok(Reply::Installed(s,deps))=>{
                self.status=s; self.missing=deps; self.retry=None;self.report=None;self.differences=None;
                self.reload();refresh=true;
            }
            Ok(Reply::Done(s))=>{
                self.missing.clear();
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
            Ok(())=>{self.status=tr("Memória salva neste pack.", "Memory saved for this pack.").into();self.failure=false;}
            Err(e)=>{self.status=e;self.failure=true;}
        }
    }
    pub(super) fn dismiss(&mut self) -> bool { self.confirm.take().is_some() || self.dropped.take().is_some() }
    pub(super) fn go(&mut self,t:Target,tab:Tab,log:Option<PathBuf>) {
        if self.working.is_some(){return;}
        self.needs_recovery = !t.root.as_os_str().is_empty() && crate::backup::interrupted(&t.root);
        if self.copy.as_ref()==Some(&t.root) && !self.split.is_empty(){
            self.trial=Some((self.target.clone(),self.split.clone(),self.group.clone(),t.root.clone()));
        }
        if self.target.root!=t.root || self.target.mc!=t.mc || self.target.loader!=t.loader {
            self.retry=None;self.differences=None;
            self.zip_folder=None;self.worlds=None;self.copy=None;self.split.clear();self.testing.clear();self.group.clear();
            self.notes=Notes::default();self.pin_filter.clear();
        }
        self.missing.clear();
        self.target=t;self.log=log;self.report=None;self.status.clear();self.failure=false;
        self.reload();self.switch(tab);
    }
    fn preview(&mut self,ui:&mut egui::Ui,p:&Palette){
        let Some(action)=self.confirm.clone() else{return};
        let mut cancel=false;
        let mut apply=false;
        egui::Window::new(tr("Revisar alterações", "Review changes")).id(egui::Id::new("pack_review")).collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER,Vec2::ZERO).default_width(455.0).show(ui.ctx(),|ui|{
                ui.strong(&self.target.name);
                ui.label(RichText::new(self.target.path()).small().color(p.muted));
                ui.separator();
                egui::ScrollArea::vertical().max_height(280.0).show(ui,|ui|{ui.label(action.label());});
                let ready = match &action { Action::Revert(_, preview) => preview.show(ui), _ => true };
                ui.add_space(8.0);
                ui.horizontal(|ui|{
                    cancel=ui.button(tr("Cancelar", "Cancel")).clicked();
                    apply=ui.add_enabled(ready, egui::Button::new(RichText::new(tr("Confirmar", "Confirm")).color(p.on_accent).strong()).fill(p.accent)).clicked();
                });
            });
        if cancel || apply { self.confirm=None; }
        if apply {
            let t=self.target.clone();
            if matches!(action,Action::Install(_)){self.missing.clear();}
            self.retry=matches!(action,Action::Install(_)|Action::Update(_)).then(||action.clone());
            if self.retry.is_some(){self.tab=Downloads;}
            self.start(tr("Aplicando alterações…", "Applying changes…"),move||action.run(t));
        }
    }
    fn diagnostic(&mut self,ui:&mut egui::Ui,p:&Palette) {
        if let Some(log)=&self.log {
            ui.label(crate::i18n::fmt!("Log local · {}", "Local log · {}",log.display()));
            if ui.small_button(tr("Usar log do pack", "Use pack log")).clicked(){self.log=None;self.check();return;}
        }
        if ui.button(tr("Verificar novamente", "Check again")).clicked(){self.check();return;}
        let Some(d)=&self.report else{return};
        card(ui,p,|ui|{
            let issues = d.health.issues.len();
            let warnings = d.health.warnings.len();
            ui.heading(format!("{} {}   ·   {issues} {}   ·   {warnings} {}", d.files.len(),
                if d.files.len() == 1 { tr("mod ativo", "active mod") } else { tr("mods ativos", "active mods") },
                if issues == 1 { tr("problema","issue") } else { tr("problemas","issues") },
                if warnings == 1 { tr("aviso","warning") } else { tr("avisos","warnings") }));
            for c in &d.health.version_conflicts {
                ui.separator();
                ui.colored_label(p.danger, crate::i18n::fmt!("Versão incompatível · {}", "Incompatible version · {}", c.dependency));
                ui.label(crate::i18n::fmt!("Instalada  {}     Exigida  {}", "Installed  {}     Required  {}", c.installed, c.required));
                ui.label(crate::i18n::fmt!("Exigida por {}", "Required by {}", c.owner));
                ui.small(tr("Confirmado pelos arquivos do modpack", "Confirmed by modpack metadata"));
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr("Verificar atualizações", "Check for updates")).clicked() {
                        self.check_updates_for = Some(self.target.root.clone());
                    }
                    if ui.button(tr("Ver mod que exige a biblioteca", "View dependent mod")).clicked() {
                        self.inspect_owner = Some(c.owner.clone());
                    }
                });
            }
            // The first entries are rendered above from structured version data.
            for x in d.health.issues.iter().skip(d.health.version_conflicts.len()) {
                ui.colored_label(p.danger, x);
            }
            for x in &d.health.warnings {ui.label(x);}
            if !d.unknown.is_empty(){ui.collapsing(crate::i18n::fmt!("{} sem identificação", "{} unidentified",d.unknown.len()),|ui|{ui.label(d.unknown.join("\n"));});}
            if !d.hints.is_empty() {
                ui.separator();
                ui.strong(tr("Causas prováveis · análise local", "Likely causes · local analysis"));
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
                    if !d.health.missing.is_empty() && ui.button(tr("Corrigir bibliotecas ausentes", "Fix missing libraries")).clicked() {
                        self.confirm = Some(Action::Repair);
                    }
                    if has_findings {
                        let urgent = !d.hints.is_empty() || !d.health.issues.is_empty() || !d.errors.is_empty();
                        let btn = if urgent {
                            egui::Button::new(RichText::new(tr("Resolver com a IA", "Fix with AI")).color(p.on_accent).strong())
                                .fill(p.accent)
                                .corner_radius(8)
                        } else {
                            egui::Button::new(RichText::new(tr("Pedir ajuda à IA", "Ask AI for help")).color(p.text))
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
            if !d.suspects.is_empty(){ui.colored_label(p.accent,crate::i18n::fmt!("Citados nos erros · {}", "Mentioned in errors · {}",d.suspects.join(", ")));ui.small(crate::i18n::tr("São pistas, não uma causa comprovada.", "These are clues. Further testing is needed to confirm the cause."));}
            if !d.errors.is_empty(){ui.collapsing(tr("Trechos do log", "Log excerpts"),|ui|{ui.monospace(d.errors.join("\n"));});}
        });
        ui.add_space(10.0);
        card(ui,p,|ui|{
            ui.strong(tr("Última sessão funcional", "Last working session"));
            if self.notes.good.is_empty(){ui.label(crate::i18n::tr("Após abrir e testar o jogo, marque esta configuração para poder voltar a ela.", "After testing the game, mark this setup as working so you can restore it later."));}
            else {
                ui.label(crate::i18n::fmt!("{}   ·   {} diferenças nos mods ativos", "{}   ·   {} changes in active mods",self.notes.loader,d.changes.len()));
                if !d.changes.is_empty(){ui.collapsing(tr("O que mudou", "What changed"),|ui|{ui.label(d.changes.join("\n"));});}
                if ui.button(tr("Voltar à sessão funcional", "Restore working session")).clicked(){self.confirm=Some(Action::Revert(self.notes.good.clone(), super::RestorePreview::start(&self.target.root, &self.notes.good)));}
            }
            if ui.button(tr("Marcar como funcionando", "Mark as working")).clicked(){self.confirm=Some(Action::Mark);}
        });
        ui.add_space(10.0);
        card(ui,p,|ui|{
            ui.strong(tr("Isolar falha em cópias", "Isolate issue in copies"));
            ui.label(crate::i18n::tr("Teste uma cópia sem o grupo indicado. Informe o resultado para dividir os suspeitos. O original não muda.", "Test a copy with the selected group disabled. Report the result to narrow down the suspects. Your original stays intact."));
            if self.split.is_empty() && ui.button(tr("Separar suspeitos", "Split suspects")).clicked(){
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
                ui.label(crate::i18n::fmt!("{} candidatos · {} desativados com dependentes", "{} candidates · {} disabled including dependents",self.split.len(),self.group.len()));
                if self.split.len()==1 {ui.strong(crate::i18n::fmt!("Candidato para conferir · {}", "Check this candidate · {}",self.split[0]));}
                ui.collapsing(tr("Ver grupo", "View group"),|ui|{ui.label(self.group.iter().cloned().collect::<Vec<_>>().join("\n"));});
                if ui.button(tr("Testar em uma cópia", "Test on a copy")).clicked(){
                    if let Some(path)=rfd::FileDialog::new().set_title(tr("Pasta onde criar o teste", "Test folder")).pick_folder(){ self.confirm=Some(Action::Copy(path,self.group.clone())); }
                }
                if self.copy.is_some() && self.split.len()>1 && self.split.iter().all(|f|self.group.contains(f)){
                    ui.label(crate::i18n::tr("Estes mods dependem uns dos outros. Trate o grupo como um único candidato.", "These mods depend on each other. Test them as a group."));
                } else if self.copy.is_some() && self.split.len()>1 {
                    ui.horizontal_wrapped(|ui|{
                        if ui.button(tr("Funcionou sem o grupo", "Worked without the group")).clicked(){
                            self.split.retain(|n|self.group.contains(n));
                            self.copy=None;
                        }
                        if ui.button(tr("Ainda falhou", "Still failed")).clicked(){
                            self.split.retain(|n|!self.group.contains(n));
                            self.copy=None;
                        }
                    });
                }
                if ui.small_button(tr("Encerrar teste", "End test")).clicked(){self.split.clear();self.group.clear();}
            }
        });
    }
    fn memory(&mut self,ui:&mut egui::Ui,p:&Palette) {
        ui.label(crate::i18n::tr("Estas notas acompanham as mensagens enviadas à IA neste pack.", "These notes are included in AI requests for this modpack."));
        for (label,s) in [(tr("Objetivo e estilo", "Goal and style"),&mut self.notes.goal),(tr("Preferências", "Preferences"),&mut self.notes.preferences),(tr("Problemas e soluções", "Issues and fixes"),&mut self.notes.fixes)] {
            ui.strong(label);
            ui.add(egui::TextEdit::multiline(s).desired_rows(2).desired_width(f32::INFINITY).char_limit(1800));
        }
        ui.add_space(8.0);
        if ui.button(tr("Salvar memória", "Save memory")).clicked(){self.save();}
        ui.separator();
        ui.strong(tr("Perfis de desempenho", "Performance profiles"));
        ui.horizontal_wrapped(|ui|{for (i,(name,_)) in packs::PRESETS.iter().enumerate(){
            if ui.button(*name).clicked(){self.confirm=Some(Action::Tune(i));}
        }});
        ui.add_space(10.0);
        ui.strong(tr("Versões fixadas", "Pinned versions"));
        ui.label(RichText::new(tr("Mantém o arquivo atual ao procurar atualizações.", "Keep the current file when checking for updates.")).color(p.secondary));
        ui.add(egui::TextEdit::singleline(&mut self.pin_filter).hint_text(tr("Filtrar arquivos", "Filter files")));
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
        } else if ui.button(tr("Carregar mods", "Load mods")).clicked(){self.check();}
        if changed{self.save();}
    }
    fn body(&mut self,ui:&mut egui::Ui,p:&Palette) {
        match self.tab {
            Diagnose=>self.diagnostic(ui,p),
            Memory=>self.memory(ui,p),
            History=>{
                if self.notes.events.is_empty(){
                    ui.label(tr("As próximas alterações feitas no Packpilot aparecerão aqui.", "Future changes made in Packpilot will appear here."));
                } else {
                    let total = self.notes.events.len();
                    let mut undo_event: Option<Change> = None;
                    egui::ScrollArea::vertical()
                        .id_salt("desk_history_rows")
                        .max_height(460.0)
                        .auto_shrink([false, false])
                        .show_rows(ui, 30.0, total, |ui, range| {
                            for c in &self.notes.events[range] {
                                ui.horizontal(|ui| {
                                    ui.small(crate::backup::format_age(c.at));
                                    ui.add(egui::Label::new(&c.title).truncate()).on_hover_text(&c.title);
                                    if !c.new.is_empty() && ui.small_button(tr("Desfazer", "Undo")).clicked() {
                                        undo_event = Some(c.clone());
                                    }
                                });
                                ui.separator();
                            }
                        });
                    if let Some(c) = undo_event {
                        self.confirm = Some(Action::Undo(c));
                    }
                }
            }
            Worlds=>{
                if ui.button(tr("Atualizar mundos", "Refresh worlds")).clicked(){self.worlds=None;self.switch(Worlds);}
                ui.small(crate::i18n::tr("Feche o mundo no Minecraft antes de copiar ou hospedar.", "Close the world in Minecraft before copying or hosting it."));
                if let Some(folder)=&self.zip_folder {
                    if ui.button(tr("Abrir pasta do ZIP", "Open ZIP folder")).clicked(){minecraft::open_folder(folder);}
                }
                if let Some(list)=&mut self.worlds{
                    if list.is_empty(){ui.label(crate::i18n::tr("Não há mundos locais com level.dat neste pack.", "No local worlds with level.dat were found in this pack."));}
                    for w in list{
                        ui.push_id(w.path.clone(), |ui| card(ui,p,|ui|{
                            ui.horizontal(|ui|{
                                if let Some(id)=w.texture(ui.ctx()){
                                    let image=ui.image((id,egui::vec2(64.,64.)));
                                    if let Some(path)=&w.icon{image.on_hover_text(path.display().to_string());}
                                }
                                ui.vertical(|ui|{
                                    ui.horizontal_wrapped(|ui|{
                                        ui.heading(&w.name);
                                        ui.colored_label(p.accent,&w.mode);
                                        if w.hardcore {ui.colored_label(p.danger,"Hardcore");}
                                    });
                                    ui.small(crate::i18n::fmt!("Pasta {}  ·  Minecraft {}  ·  {}", "Folder {}  ·  Minecraft {}  ·  {}",w.folder,w.version,format_size(w.size)));
                                    ui.label(crate::i18n::fmt!("Última partida {}  ·  {} backups", "Last played {}  ·  {} backups",crate::backup::format_age(w.last),w.backups));
                                });
                            });
                            if let Some(seed)=w.seed {ui.horizontal_wrapped(|ui|{
                                ui.monospace(format!("Seed  {seed}"));
                                if ui.button(tr("Copiar seed", "Copy seed")).clicked(){ui.ctx().copy_text(seed.to_string());self.status=tr("Seed copiada.", "Seed copied.").into();}
                            });}
                            ui.horizontal_wrapped(|ui|{
                                if ui.button(tr("Backup agora", "Back up now")).clicked(){self.confirm=Some(Action::World(w.path.clone(),false));}
                                if ui.add_enabled(w.backups>0,egui::Button::new(tr("Restaurar", "Restore"))).on_hover_text("Cria uma cópia do último backup").clicked(){self.confirm=Some(Action::World(w.path.clone(),true));}
                                if ui.button(tr("Mandar para amigos", "Send to friends")).clicked(){self.share_save=Some(w.folder.clone());}
                                if ui.button(tr("Hospedar como servidor", "Host as server")).clicked(){self.host_save=Some((w.folder.clone(),w.version.clone()));}
                            });
                        }));
                    }
                }
            }
            Compare=>{
                ui.label(crate::i18n::tr("Compare os mods ativos por identificador, versão e SHA-256. O inventário exportado não inclui mundos nem caminhos pessoais.", "Compare active mods by ID, version and SHA-256. The exported inventory excludes worlds and personal paths."));
                ui.horizontal_wrapped(|ui|{
                    let t=self.target.clone();
                    if ui.button(tr("Exportar inventário", "Export inventory")).clicked(){
                        if let Some(path)=rfd::FileDialog::new().set_file_name("mods.json").save_file(){
                            self.start(tr("Gerando inventário…", "Generating inventory…"),move||{
                                let data=packs::inventory(&t.root,&t.loader)?;
                                storage::atomic_write(&path,&serde_json::to_vec_pretty(&data).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
                                Ok(Reply::Done(tr("Inventário salvo.", "Inventory saved.").into()))
                            });return;
                        }
                    }
                    let other=if ui.button(tr("Comparar com pasta", "Compare with folder")).clicked(){rfd::FileDialog::new().pick_folder()}
                    else if ui.button(tr("Abrir inventário", "Open inventory")).clicked(){rfd::FileDialog::new().add_filter(tr("Inventário", "Inventory"),&["json"]).pick_file()}else{None};
                    if let Some(path)=other{
                        self.differences=None;
                        self.start(tr("Comparando…", "Comparing…"),move||packs::compare(&t.root,&path,&t.loader).map(Reply::Diff));
                    }
                });
                ui.horizontal_wrapped(|ui|{
                    ui.add(egui::TextEdit::singleline(&mut self.compare_path).hint_text(tr("Pasta do pack ou inventário JSON", "Pack folder or inventory JSON")));
                    if ui.button(tr("Comparar", "Compare")).clicked()&&!self.compare_path.trim().is_empty(){
                        let path=PathBuf::from(self.compare_path.trim());
                        let t=self.target.clone();
                        self.differences=None;
                        self.start(tr("Comparando…", "Comparing…"),move||packs::compare(&t.root,&path,&t.loader).map(Reply::Diff));
                    }
                });
                if let Some(d)=&self.differences{
                    let lines=d.lines();
                    ui.strong(crate::i18n::fmt!("{} diferenças", "{} differences",lines.len()));
                    if !d.missing_here.is_empty(){
                        if d.local.is_none(){ui.small(crate::i18n::tr("A consulta envia ao Modrinth apenas os hashes dos mods faltantes.", "Only the hashes of missing mods are sent to Modrinth."));}
                        if ui.button(tr("Sincronizar faltantes", "Sync missing mods")).clicked(){self.sync=Some(d.clone())}
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("desk_compare_rows")
                        .max_height(400.0)
                        .auto_shrink([false, false])
                        .show_rows(ui, 20.0, lines.len(), |ui, range| {
                            for s in &lines[range] {
                                ui.add(egui::Label::new(s).truncate()).on_hover_text(s);
                            }
                        });
                }
            }
            Downloads=>{
                if !self.missing.is_empty() {
                    ui.label(crate::i18n::fmt!("Bibliotecas obrigatórias ausentes · {}", "Missing required libraries · {}",self.missing.join(", ")));
                    if ui.button(tr("Corrigir bibliotecas ausentes", "Fix missing libraries")).clicked(){self.confirm=Some(Action::Repair);}
                    ui.separator();
                }
                ui.strong(tr("Downloads desta sessão", "Session downloads"));
                if let Some(a)=&self.retry {
                    ui.label(a.label());
                    if self.failure && ui.button(tr("Tentar novamente", "Try again")).clicked(){self.confirm=Some(a.clone());}
                }
                let downloads=crate::http::transfers();
                if downloads.is_empty(){ui.label(crate::i18n::tr("Nenhuma transferência registrada ainda.", "No transfers yet."));}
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
        let target=self.active_target();
        self.open_catalog(target,project.title.clone(),project.is_curseforge_only());
        self.catalog.calendar_kind(project.kind_pt());
    }
    pub(super) fn open_catalog(&mut self,target:Option<Target>,text:String,cf:bool) {
        self.catalog=super::catalog::Catalog::targeted(target,text,cf);
        self.view=View::Catalog;
    }
    // Unlike normal navigation, exporting must never select the first pack implicitly.
    pub(super) fn support_target(&mut self) -> Option<PathBuf> {
        self.ensure_detection();
        if self.view == View::Desk && !self.desk.target.root.as_os_str().is_empty() {
            return Some(self.desk.target.root.clone());
        }
        if let Some(pack) = &self.shell.pack.current {
            return Some(PathBuf::from(&pack.game_dir));
        }
        self.detection
            .as_ref()?
            .profiles
            .iter()
            .map(Target::from)
            .find(|t| !self.settings.last_pack.is_empty() && t.path() == self.settings.last_pack)
            .map(|t| t.root)
    }

    pub(super) fn active_target(&mut self)->Option<Target>{
        self.ensure_detection();
        let profiles=&self.detection.as_ref().unwrap().profiles;
        if self.view==View::Installed {
            self.shell.pack.current.as_ref().map(|pk|Target{
                name:pk.name.clone(),root:pk.game_dir.clone().into(),mc:pk.mc.clone().unwrap_or_default(),loader:pk.loader.clone().unwrap_or_default(),
                lv:profiles.get(self.profile_idx).and_then(|p|p.loader_version.clone()).unwrap_or_default()
            })
        }else{None}.or_else(||profiles.iter().find(|pr| Target::from(pr).path()==self.settings.last_pack)
            .or_else(||profiles.get(self.profile_idx)).or_else(||profiles.first()).map(Target::from))
    }
    pub(super) fn desk_target(&mut self,tab:Tab) {
        let target=self.active_target();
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
            egui::Window::new(tr("Arquivo recebido", "File received")).collapsible(false).anchor(egui::Align2::CENTER_CENTER,Vec2::ZERO).show(ctx,|ui|{
                ui.label(file.display().to_string());
                ui.label(crate::i18n::tr("Importar como modpack ou enviar para análise no chat?", "Import this modpack or attach it to the chat for analysis?"));
                ui.horizontal(|ui|{
                    if ui.add_enabled(self.import_pack_rx.is_none(),egui::Button::new(tr("Importar pack", "Import pack"))).clicked(){
                        self.desk.import=Some(file.clone());self.view=View::Installed;close=true;
                    }
                    if ui.button(tr("Anexar ao chat", "Attach to chat")).clicked(){self.main_draft();self.attach_path(&file);self.view=View::Chat;close=true;}
                    close |= ui.button(tr("Cancelar", "Cancel")).clicked();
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
        if last.is_none() {
            ui.horizontal_wrapped(|ui|{
                if ui.button(tr("Importar pack", "Import pack")).clicked(){
                    if let Some(file)=rfd::FileDialog::new().add_filter("Modpacks",&["mrpack","zip"]).pick_file(){
                        self.desk.dropped=Some(file);
                    }
                }
                if ui.button(tr("Localizar instalação", "Locate installation")).clicked(){self.desk.pick_folder=true;self.view=View::Installed;}
                if ui.button(tr("Adicionar mods", "Add mods")).clicked(){let t=self.active_target(); self.open_catalog(t,String::new(),false);}
            });
            ui.add_space(10.0);
        }
        if let Some(t)=last {
            card(ui,p,|ui|{
                ui.horizontal_wrapped(|ui|{
                    ui.strong(crate::i18n::fmt!("Continuar · {}", "Continue · {}",t.name));
                    if ui.button(tr("Jogar", "Play")).clicked(){self.desk.go(t.clone(),Diagnose,None);self.view=View::Desk;}
                    if ui.button(tr("+ Adicionar mods", "+ Add mods")).clicked(){self.open_catalog(Some(t.clone()),String::new(),false);}
                    if ui.button(tr("Diagnosticar", "Diagnose")).clicked(){self.desk.go(t.clone(),Diagnose,None);self.view=View::Desk;}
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
        self.ensure_pack_icons(ui.ctx());
        let mut d=std::mem::take(&mut self.desk);
        let t=d.target.clone();
        let busy=d.working.is_some();
        let mut open=None;
        let mut launch=false;
        egui::ScrollArea::vertical().id_salt(("desk",d.tab as u8)).show(ui,|ui|{
            ui.set_max_width(ui.available_width().min(1060.0));
            ui.spacing_mut().item_spacing=Vec2::new(8.0,8.0);
            ui.add_space(15.0);
            if d.trial.is_some() && !busy && ui.button(tr("← Informar o resultado do teste", "← Report test result")).clicked(){
                let (parent,candidates,disabled,path)=d.trial.take().unwrap();
                d.go(parent,Diagnose,None);
                d.split=candidates;d.group=disabled;d.copy=Some(path);
                return;
            }
            let ready=!busy && !d.needs_recovery && d.confirm.is_none() && !t.root.as_os_str().is_empty();
            let tex=self.detection.as_ref().and_then(|det|det.profiles.iter().find(|pr|Target::from(pr).root==t.root))
                .and_then(|pr|self.pack_icons.get(&Self::pack_icon_key(pr))).and_then(Option::as_ref).cloned();
            let pill=|label:&str,active:bool|egui::Button::new(RichText::new(label).size(13.0)
                .color(if active{p.accent}else{p.secondary})).fill(if active{p.accent_bg}else{p.subtle})
                .corner_radius(14).min_size(Vec2::new(0.0,29.0));
            card(ui,&p,|ui|{
                ui.horizontal(|ui|{
                    let (icon,_)=ui.allocate_exact_size(Vec2::splat(46.0),egui::Sense::hover());
                    shell::draw_pack_icon(ui,icon,&t.name,&t.loader,tex.as_ref(),10,&p);
                    ui.vertical(|ui|{
                        ui.add_enabled_ui(!busy && d.confirm.is_none(),|ui|{
                            egui::ComboBox::from_id_salt("desk_pack").width(ui.available_width().min(460.0)).truncate()
                                .selected_text(RichText::new(if t.name.is_empty(){tr("Selecione um modpack", "Select a modpack")}else{&t.name}).strong().size(18.0)).show_ui(ui,|ui|{
                                for entry in targets {
                                    if ui.selectable_label(entry.root==t.root,format!("{} · {}",entry.name,entry.path())).clicked(){
                                        d.go(entry,d.tab,d.log.clone());
                                    }
                                }
                            });
                        });
                        let line=format!("Minecraft {}  ·  {}  ·  {}",t.mc,shell::loader_name(&t.loader),t.path());
                        ui.add(egui::Label::new(RichText::new(&line).size(12.5).color(p.muted)).truncate()).on_hover_text(line);
                    });
                });
                ui.horizontal_wrapped(|ui|{
                    if ui.add(pill(tr("Meus modpacks", "My modpacks"),false)).clicked(){open=Some(t.clone());}
                    let play=if d.report.as_ref().is_some_and(|r|!r.health.issues.is_empty()){tr("Jogar mesmo assim", "Play anyway")}else{tr("Jogar", "Play")};
                    if ui.add_enabled(ready && self.launch_rx.is_none(),pill(play,true)).clicked(){launch=true;}
                    if ui.add_enabled(ready,pill(tr("Duplicar modpack", "Duplicate modpack"),false)).clicked(){
                        if let Some(parent)=rfd::FileDialog::new().set_title(tr("Onde criar a cópia?", "Where should the copy go?")).pick_folder(){d.confirm=Some(Action::Copy(parent,BTreeSet::new()));}
                    }
                    if let Some(path)=&d.copy {
                        if ui.button(tr("Abrir cópia", "Open copy")).clicked(){open=Some(Target{root:path.clone(),name:tr("Cópia", "Copy").into(),..t.clone()});}
                    }
                    if ui.add_enabled(ready,pill(tr("+ Adicionar mods", "+ Add mods"),true)).clicked(){self.open_catalog(Some(t.clone()),String::new(),false);}
                });
            });
            egui::Frame::new().fill(p.soft).corner_radius(12).inner_margin(6).show(ui,|ui|{
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui|{
                    for (tab,label) in [(Diagnose,tr("Diagnóstico", "Diagnostics")),(Memory,tr("Memória e ajustes", "Memory and settings")),(History,tr("Alterações", "Changes")),(Worlds,tr("Mundos", "Worlds")),(Compare,tr("Comparar", "Compare")),(Downloads,"Downloads")]{
                        if ui.add_enabled(d.confirm.is_none()&&(!busy||tab==Downloads),pill(label,d.tab==tab)).clicked(){d.switch(tab);}
                    }
                });
            });
            if !d.status.is_empty(){ui.horizontal_wrapped(|ui|{
                if busy {ui.spinner();}
                ui.colored_label(if d.failure{p.danger}else{p.accent},&d.status);
            });}
            if d.target.root.as_os_str().is_empty() && d.tab!=Downloads{
                ui.label(crate::i18n::tr("Escolha um pack acima ou abra uma pasta em Meus modpacks.", "Choose a pack above or open a folder in My modpacks."));return;
            }
            if t.root!=d.target.root {return;}
            if d.needs_recovery {
                ui.colored_label(p.danger, tr("Uma operação foi interrompida neste perfil.", "An operation was interrupted in this profile."));
                if ui.button(tr("Revisar recuperação","Review recovery")).clicked(){
                    self.request_recovery(&t.root);
                }
                return;
            }
            if d.tab==Diagnose {self.support_button(ui);}
            if busy && d.tab==Diagnose{
                card(ui,&p,|ui|{
                    ui.strong(tr("Verificação antes de jogar", "Pre-launch check"));
                    ui.label(tr("Lendo os mods ativos, procurando bibliotecas ausentes e conferindo os registros de erro.", "Checking active mods, missing libraries and error logs."));
                    ui.small(tr("Pode navegar para outra página enquanto o diagnóstico termina.", "You can switch pages while diagnostics run."));
                });
                return;
            }
            ui.add_enabled_ui(!busy && d.confirm.is_none(),|ui|{
                ui.spacing_mut().interact_size.y=27.0;
                ui.visuals_mut().widgets.inactive.corner_radius=egui::CornerRadius::same(8);
                if d.tab==Diagnose {d.body(ui,&p);} else {card(ui,&p,|ui|d.body(ui,&p));}
            });
            ui.add_space(24.0);
        });
        if let Some(world)=d.share_save.take(){
            let env=minecraft::resolve_env(&self.prefs());
            let root=d.target.path();
            d.zip_folder=None;
            d.start(tr("Preparando o ZIP do mundo…", "Preparing world ZIP…"),move||{
                let v=crate::share::share_world(&env,&serde_json::json!({"source_dir":root,"world":world}),&|_|{})?;
                Ok(Reply::Shared(v["file"].as_str().unwrap_or_default().into(),v["folder"].as_str().unwrap_or_default().into()))
            });
        }
        if let Some((world,version))=d.host_save.take(){
            let mc=if d.target.mc.is_empty() && version!="Versão desconhecida"{version}else{d.target.mc.clone()};
            self.host_world(d.target.path(),world,mc,d.target.loader.clone());
        }
        if let Some(diff)=d.sync.take(){self.kits.sync(d.target.clone(),diff);}
        d.preview(ui,&p);
        let ask_ai = d.ask_ai.take();
        if d.check_updates_for.is_some() || d.inspect_owner.is_some() {
            open = Some(t.clone());
            self.installed_filter = d.inspect_owner.take().unwrap_or_default();
            self.installed_state_filter = ModStateFilter::All;
        }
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
    fn diagnostic_renders_the_confirmed_dependency_in_both_languages() {
        let ctx = egui::Context::default();
        let mut desk = Desk::default();
        let mut health = crate::health::HealthReport::default();
        let conflict = crate::health::VersionConflict {
            owner: "CameraOverhaul-neoforge.jar".into(), dependency: "cloth_config".into(),
            required: ">=16.0.0".into(), installed: "15.0.140".into()
        };
        health.issues.push(conflict.message());
        health.version_conflicts.push(conflict);
        desk.report = Some(Diagnosis {
            hints: packs::analyze_crash("", &health), health, files: vec![], changes: vec![],
            suspects: vec![], errors: vec![], unknown: vec![]
        });
        for (lang, button, wrong) in [(Lang::PtBr,"Verificar atualizações","loader pode estar"),
                                       (Lang::En,"Check for updates","loader may be")] {
            crate::i18n::set_ui(lang);
            let out = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(600.,720.))),
                ..Default::default()
            }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| desk.diagnostic(ui,&Palette::for_settings(true,false)));
            });
            let labels = out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text()),
                _ => None,
            }).collect::<Vec<_>>().join("\n");
            for expected in [button,"15.0.140",">=16.0.0","cloth_config","CameraOverhaul-neoforge.jar"] {
                assert!(labels.contains(expected), "{expected} absent from {labels}");
            }
            assert!(!labels.contains(wrong));
            assert_eq!(labels.matches("cloth_config").count(),1);
        }
        crate::i18n::set_ui(Lang::PtBr);
    }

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
