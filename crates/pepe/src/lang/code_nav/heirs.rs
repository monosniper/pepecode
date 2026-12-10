//! Наследники классов файла: ответ сервера о них без библиотек и чтение того, что объявлено
//! в их файлах, - по нему у переопределённых методов встают знаки.

use crate::app::LangEvent;
use std::{path::PathBuf, sync::Arc};

use super::{Declared, own_places, parents::read_declared};
use crate::app::{App, Event};

impl App {
    /// Наследники класса `class` файла `file` от сервера: места в чужих библиотеках
    /// отсеиваются, что объявлено в их файлах, читается в фоне; итог приходит событием
    /// `HeirsFound`. Наследник в том же файле не считается: его методы не отличить от
    /// методов самого класса.
    pub(crate) fn answered_heirs(
        &mut self,
        file: PathBuf,
        class: String,
        places: Vec<(PathBuf, usize, usize)>,
    ) {
        if self.tabs.index_of(&file).is_none() {
            return;
        }
        let (places, _) = own_places(places, &file, self.files.tree().root());
        let mut files: Vec<PathBuf> = (places.into_iter())
            .map(|(heir, ..)| heir)
            .filter(|heir| *heir != file)
            .collect();
        files.sort_unstable();
        files.dedup();
        let declared = &self.lang.defs.declared;
        let mut known: Vec<Declared> = (files.iter())
            .filter_map(|heir| Some((heir.clone(), Arc::clone(declared.get(heir)?))))
            .collect();
        files.retain(|heir| !declared.contains_key(heir));
        if files.is_empty() {
            return self.heirs_found(file, class, known);
        }
        let proxy = self.proxy.clone();
        proxy.spawn(move || {
            known.extend(files.into_iter().map(|heir| {
                let outline = read_declared(&heir);

                (heir, outline)
            }));
            known.sort_unstable_by(|one, other| one.0.cmp(&other.0));
            Event::Lang(LangEvent::HeirsFound(file, class, known))
        });
    }

    /// Что объявлено в файлах наследников класса `class` файла `file`, прочитано.
    pub(crate) fn heirs_found(&mut self, file: PathBuf, class: String, heirs: Vec<Declared>) {
        for (heir, outline) in &heirs {
            (self.lang.defs.declared).insert(heir.clone(), Arc::clone(outline));
        }
        // Вкладку закрыли, пока файлы наследников читались.
        if self.tabs.index_of(&file).is_none() {
            return;
        }
        self.lang
            .defs
            .heirs
            .insert((file.clone(), class), Some(heirs));
        self.lang.raise(&file);
        self.redraw();
    }
}
