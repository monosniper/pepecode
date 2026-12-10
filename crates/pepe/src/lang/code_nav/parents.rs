//! Родители классов: вопросы серверу о родителях (интерфейсах и классах из `extends`)
//! и наследниках классов файла и о родителях вверх по цепочке классов, чтение того, что
//! объявлено в их файлах.

use crate::app::LangEvent;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::Cursor;

use super::{Declared, Outline};
use crate::lang::syntax::Language;
use crate::{
    app::{App, Event},
    lsp::language_servers::{Kind, Question, send},
};

/// Что объявлено в файле `path` на диске; вызывать не из UI-потока.
pub(super) fn read_declared(path: &Path) -> Outline {
    let outline = Language::of(path)
        .zip(crate::infra::util::read_regular(path, crate::infra::util::WHOLE).ok())
        .map(|(language, text)| crate::lang::syntax::declared(language, &text));

    Arc::new(outline.unwrap_or_default())
}

impl App {
    /// Узнаёт у языкового сервера, где объявлены родители классов файла `path` (интерфейсы
    /// и классы из `extends`), их родители вверх по цепочке, пока метод не найдётся, и
    /// наследники классов файла: по ним у методов встают знаки перехода. О родителе и
    /// наследниках спрашивается один раз; сервер, который не готов, спросят позже.
    pub(crate) fn resolve(&mut self, path: &Path) {
        self.lang.raise(path);
        self.redraw();
        let (Some(index), Some(parsed)) =
            (self.tabs.index_of(path), self.lang.text_facts.get(path))
        else {
            return;
        };
        let Some(language) = self.language(index) else {
            return;
        };
        let editor = &self.tabs[index];
        let Some(service) = self.lsp.ready(language, true) else {
            return;
        };
        if !editor.buffer().is_supported() {
            return;
        }
        let defs = &self.lang.defs;
        let place = |at: crate::lang::syntax::Place| Cursor {
            line: at.line,
            column: at.column,
        };
        let mut parents: Vec<((PathBuf, String), Question)> = Vec::new();
        for heir in &parsed.implemented_methods {
            let key = (path.to_owned(), heir.interface_name.clone());
            if defs.parents.contains_key(&key) || parents.iter().any(|(known, _)| *known == key) {
                continue;
            }
            let kind = Kind::Parent(heir.interface_name.clone());
            parents.push((
                key,
                Question::at(editor, language, kind, place(heir.interface)),
            ));
        }
        for (file, name, at) in self.lang.missing_links(path) {
            let key = (file.clone(), name.clone());
            if parents.iter().any(|(known, _)| *known == key) {
                continue;
            }
            let language = Language::of(&file).unwrap_or(language);
            parents.push((
                key,
                Question::on_disk(file, language, Kind::Parent(name), at),
            ));
        }
        let mut heirs: Vec<((PathBuf, String), Question)> = Vec::new();
        for class in &parsed.classes {
            let key = (path.to_owned(), class.name.clone());
            if defs.heirs.contains_key(&key) || heirs.iter().any(|(known, _)| *known == key) {
                continue;
            }
            let kind = Kind::Heirs(class.name.clone());
            heirs.push((key, Question::at(editor, language, kind, place(class.at))));
        }
        let (parents, asked): (Vec<_>, Vec<_>) = parents.into_iter().unzip();
        let (heirs, asked_heirs): (Vec<_>, Vec<_>) = heirs.into_iter().unzip();
        for question in asked.into_iter().chain(asked_heirs) {
            send(service, question, Some(editor.buffer()));
        }
        for key in parents {
            self.lang.defs.parents.insert(key, None);
        }
        for key in heirs {
            self.lang.defs.heirs.insert(key, None);
        }
    }

    /// Место родителя `name`, названного в файле `file`: что объявлено в его файле, читается
    /// в фоне, итог приходит событием `ParentFound`.
    pub(crate) fn answered_parent(
        &mut self,
        file: PathBuf,
        name: String,
        places: Vec<(PathBuf, usize, usize)>,
    ) {
        let Some((target, ..)) = places.into_iter().next() else {
            return;
        };
        if !self.asks_parents(&file) {
            return;
        }
        // Файл родителя, уже разобранный для другого класса, с диска не читается.
        if let Some(outline) = self.lang.defs.declared.get(&target) {
            let parent = (target, Arc::clone(outline));

            return self.parent_found(file, name, parent);
        }
        let proxy = self.proxy.clone();
        proxy.spawn(move || {
            let parent = (target.clone(), read_declared(&target));
            Event::Lang(LangEvent::ParentFound(file, name, parent))
        });
    }

    /// Файлы `paths` изменились: прочитанное из них как из файлов родителей и наследников
    /// забывается, а вкладки, которые на них ссылались, спрашивают заново.
    pub(crate) fn forget_declared<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) {
        let stale: HashSet<&Path> = (paths.into_iter())
            .filter(|path| self.lang.defs.declared.remove(*path).is_some())
            .collect();
        if stale.is_empty() {
            return;
        }
        let mut files = HashSet::new();
        // Ссылка из файла родителя на его родителя тоже устарела: родитель мог смениться.
        self.lang.defs.parents.retain(|(file, _), parent| {
            let gone = stale.contains(file.as_path())
                || (parent.as_ref()).is_some_and(|(target, _)| stale.contains(target.as_path()));
            if gone {
                files.insert(file.clone());
            }

            !gone
        });
        self.lang.defs.heirs.retain(|(file, _), heirs| {
            let gone = (heirs.iter().flatten()).any(|(heir, _)| stale.contains(heir.as_path()));
            if gone {
                files.insert(file.clone());
            }

            !gone
        });
        // Ссылка не из вкладки - из цепочки классов: её вкладка не известна.
        let every = files.iter().any(|file| self.tabs.index_of(file).is_none());
        let tabs: Vec<PathBuf> = (self.lang.text_facts.keys())
            .filter(|tab| every || files.contains(*tab))
            .cloned()
            .collect();
        for file in tabs {
            self.resolve(&file);
        }
    }

    /// Что объявлено в файле родителя `name`, названного в файле `file`, прочитано.
    pub(crate) fn parent_found(&mut self, file: PathBuf, name: String, parent: Declared) {
        (self.lang.defs.declared).insert(parent.0.clone(), Arc::clone(&parent.1));
        // Вкладку закрыли, пока файл родителя читался.
        if !self.asks_parents(&file) {
            return;
        }
        let tab = self.tabs.index_of(&file).is_some();
        (self.lang.defs.parents).insert((file.clone(), name), Some(parent));
        // Родитель родителя нужен вкладкам, чья цепочка классов идёт через файл `file`.
        let tabs = match tab {
            true => vec![file],
            false => self.lang.text_facts.keys().cloned().collect(),
        };
        for tab in tabs {
            self.resolve(&tab);
        }
    }

    /// Спрашивают ли о родителях из файла `file`: он открыт во вкладке или это файл
    /// родителя, у которого спросили его родителя.
    fn asks_parents(&self, file: &Path) -> bool {
        self.tabs.index_of(file).is_some() || self.lang.defs.declared.contains_key(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::syntax::{ImplementedMethod, Outline, Place};

    #[test]
    fn parent_of_a_closed_tab_is_only_cached() {
        let (mut app, _events) = crate::app::tests::with_tab("open.php", "<?php\n");
        let closed = PathBuf::from("/p/closed.php");
        let parent = (PathBuf::from("/p/Contract.php"), Arc::default());
        app.parent_found(closed.clone(), "Contract".into(), parent);
        let declared = &app.lang.defs.declared;
        assert!(declared.contains_key(Path::new("/p/Contract.php")));
        assert!(app.lang.defs.parents.is_empty() && !app.lang.text_facts.contains_key(&closed));
    }

    #[test]
    fn changed_parent_file_takes_its_methods_away() {
        let (mut app, _events) = crate::app::tests::with_tab("class.php", "<?php\n");
        let file = app.tabs[0].buffer().path().to_owned();
        let place = |line| Place { line, column: 0 };
        let heir = |name: &str, extends| ImplementedMethod {
            method: place(3),
            method_name: "run".into(),
            interface: place(1),
            interface_name: name.into(),
            extends,
        };
        let facts = app.lang.text_facts.entry(file.clone()).or_default();
        facts.implemented_methods = vec![heir("Contract", false), heir("B", true)];
        let contract = PathBuf::from("/p/Contract.php");
        let outline =
            |methods: Vec<(String, usize, usize)>, base| Arc::new(Outline { methods, base });
        let run = || vec![("run".to_owned(), 7, 4)];
        app.parent_found(
            file.clone(),
            "Contract".into(),
            (contract.clone(), outline(run(), None)),
        );
        // Класс-родитель без метода: его родитель - звено цепочки из его файла.
        let b = PathBuf::from("/p/B.php");
        let base = Some(("A".to_owned(), place(1)));
        app.parent_found(
            file.clone(),
            "B".into(),
            (b.clone(), outline(Vec::new(), base)),
        );
        let a = PathBuf::from("/p/A.php");
        app.parent_found(b.clone(), "A".into(), (a.clone(), outline(run(), None)));
        let marks = |app: &App| app.lang.text_facts[&file].method_marks[0].targets.len();
        assert_eq!(marks(&app), 2);
        app.forget_declared([Path::new("/p/Other.php")]);
        assert_eq!(marks(&app), 2);
        app.forget_declared([b.as_path()]);
        // Звено из файла `B` устарело вместе с ним: метод `A` больше не найти.
        assert_eq!(marks(&app), 1);
        assert!(!(app.lang.defs.parents.keys()).any(|(file, _)| *file == b));
        app.forget_declared([contract.as_path()]);
        assert!(app.lang.text_facts[&file].method_marks.is_empty());
        assert!(app.lang.defs.parents.is_empty());
    }
}
