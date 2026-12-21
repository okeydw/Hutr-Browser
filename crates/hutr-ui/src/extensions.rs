use super::*;
use hutr_fingerprint::extensions::Library;
use std::collections::BTreeSet;

mod batch;

#[derive(Default)]
pub(super) struct Panel {
    batch: Option<batch::Selection>,
    loaded: Option<Result<Library>>,
    path: String,
    profile: Option<Uuid>,
    remove: Option<usize>,
    error: Option<String>,
}

impl Panel {
    pub fn select_profiles(&mut self, data: &Path, ids: &BTreeSet<Uuid>) {
        self.batch = Some(batch::Selection::new(data, ids));
    }

    pub fn show_batch(&mut self, ctx: &Context, p: Palette, state: &Value, manager: &Manager, busy: bool) {
        if let Some(batch) = &mut self.batch {
            if batch.show(ctx, p, state, manager, busy) {
                self.batch = None;
            }
        }
    }

    pub fn reload(&mut self) {
        self.loaded = None;
        self.remove = None;
        self.error = None;
    }

    pub fn sync(&mut self, data: &Path) {
        let current = Library::load(data);
        if matches!((&self.loaded, &current), (Some(Ok(previous)), Ok(next)) if previous == next) {
            return;
        }
        self.loaded = Some(current);
        self.remove = None;
    }

    pub fn show(&mut self, ui: &mut Ui, p: Palette, state: &Value, data: &Path) {
        let library = match self.loaded.get_or_insert_with(|| Library::load(data)) {
            Ok(value) => value,
            Err(error) => {
                ui.colored_label(p.red, error.to_string());
                return;
            }
        };
        let config = &state["config"];
        let profiles = views::entries(&config["profiles"]);
        if self
            .profile
            .is_none_or(|key| !profiles.iter().any(|(id, _)| *id == key))
        {
            self.profile = profiles.first().map(|(key, _)| *key);
        }
        let mut next = None;
        let dropped = ui.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()));
        if let Some(path) = dropped {
            self.path = path.to_string_lossy().into_owned();
        }
        ScrollArea::vertical().id_salt("extension-list").show(ui,|ui|{
            controls::caption(ui,"Папка с расширениями, manifest.json или архив .zip / .crx");
            ui.horizontal(|ui|{
                if ui.neon_button("Папка / manifest").clicked(){
                    if let Some(path)=super::file_dialog::pick_file("Манифест расширения", "Manifest", &["json"]){
                        self.path=path.to_string_lossy().into_owned();
                    }
                }
                if ui.neon_button("Импорт .zip/.crx").clicked(){
                    if let Some(path)=super::file_dialog::pick_file("Архив расширения", "Extension", &["zip", "crx"]){
                        match library.with_archive_import(data, &path){
                            Ok(copy)=>{next=Some(copy); self.error=None;}
                            Err(error)=>self.error=Some(format!("{error:#}")),
                        }
                    }
                }
                let width=(ui.available_width()-115.).max(100.);
                ui.add(controls::Field::new(TextEdit::singleline(&mut self.path).desired_width(width)
                    .hint_text(theme::hint(p,"Перетащите папку, .zip/.crx или путь"))));
                if action(ui,"Добавить",p).clicked(){
                    let target = Path::new(self.path.trim().trim_matches('"'));
                    let is_archive = target
                        .extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("zip") || e.eq_ignore_ascii_case("crx"));
                    let res = if is_archive {
                        library.with_archive_import(data, target)
                    } else {
                        library.with_import(target)
                    };
                    match res{
                        Ok(copy)=>{next=Some(copy); self.error=None;}
                        Err(error)=>self.error=Some(format!("{error:#}")),
                    }
                }
            });
            ui.colored_label(p.muted,"Hutr ищет Manifest V3 в папке и её прямых подпапках. Файлы остаются на месте. При запуске профиля загружается код из выбранных папок. Включайте только проверенные расширения.");
            ui.separator();
            controls::caption(ui,"Включить для профиля");
            let label=|id:Uuid|format!("{}  ·  {}",views::name(&config["profiles"][id.to_string()]),&id.to_string()[..8]);
            controls::select("extension-profile").width(ui.available_width())
                .selected_text(self.profile.map(label).unwrap_or_else(||"Создайте профиль".into())).show_ui(ui,|ui|{
                    for (id,_) in &profiles {
                        controls::option(ui,&mut self.profile,Some(*id),label(*id));
                    }
                });
            if self.profile.is_some_and(|id|state["sessions"][id.to_string()].is_object()){
                ui.colored_label(p.accent,"Профиль открыт. Перезапустите его, чтобы применить выбор.");
            }
            if let Some(message)=&self.error {ui.colored_label(p.red,message);}
            if library.0.is_empty(){ui.label("Добавьте расширение и отметьте его для нужного профиля.");}
            for (i,item) in library.0.iter().enumerate(){
                ui.push_id(i,|ui|{
                    p.card().inner_margin(14).show(ui,|ui|{
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui|{
                            let mut checked=self.profile.is_some_and(|id|item.profiles.contains(&id));
                            let title=format!("{}   ·   {}",item.name,item.version);
                            ui.allocate_ui(vec2((ui.available_width()-64.).max(90.),35.),|ui|{
                                if ui.add_enabled_ui(self.profile.is_some(),|ui|controls::check(ui,&mut checked,title)).inner.changed(){
                                    if let Some(id)=self.profile {
                                        let mut copy=library.clone();
                                        if checked {
                                            if let Err(e)=item.check(){self.error=Some(e.to_string());return;}
                                            copy.0[i].profiles.insert(id);
                                        } else {copy.0[i].profiles.remove(&id);}
                                        next=Some(copy);
                                    }
                                }
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                                if icons::button(ui,p,icons::Icon::Remove).on_hover_text("Убрать из библиотеки").clicked(){self.remove=Some(i);}
                            });
                        });
                        let access = if item.access.is_empty() {"Разрешения не запрошены".into()}else{format!("Разрешения · {}",item.access.iter().cloned().collect::<Vec<_>>().join(", "))};
                        ui.label(access);
                        ui.horizontal(|ui|{
                            let key = item.id().to_string();
                            if ui.neon_link(RichText::new(&key[..8]).monospace().size(13.))
                                .on_hover_text(format!("Скопировать ID для SDK · {key}")).clicked() {
                                ui.ctx().copy_text(key);
                            }
                            let path=item.path.display().to_string();
                            ui.add(Label::new(RichText::new(&path).color(p.muted)).truncate()).on_hover_text(path);
                        });
                        if self.remove==Some(i){
                            ui.label("Убрать расширение из всех профилей? Файлы останутся на диске.");
                            ui.horizontal(|ui|{
                                if ui.neon_button("Убрать").clicked(){
                                    let mut copy=library.clone();
                                    copy.0.remove(i);
                                    next=Some(copy);
                                }
                                if ui.neon_button("Отмена").clicked(){self.remove=None;}
                            });
                        }
                    });
                });
            }
        });
        if let Some(value) = next {
            match value.replace(data, library) {
                Ok(()) => {
                    if value.0.len() > library.0.len() {
                        self.path.clear();
                    }
                    *library = value;
                    self.remove = None;
                    self.error = None;
                }
                Err(error) => self.error = Some(error.to_string()),
            }
        }
    }
}
