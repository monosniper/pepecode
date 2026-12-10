//! Знаки реализаций интерфейсов: вопросы серверу об интерфейсах классов файла, их методы и
//! знаки перехода у методов, которые их реализуют.

use crate::app::LangEvent;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::Cursor;

use super::InterfaceMethods;
use crate::lang::syntax::Language;
use crate::{
    app::{App, Event},
    lsp::language_servers::{Kind, Question, send},
};

impl App {
    /// Узнаёт у языкового сервера, где объявлены интерфейсы, названные классами файла `path`:
    /// по ним у методов, реализующих метод интерфейса, встаёт знак перехода к нему. Об
    /// интерфейсе спрашивается один раз; сервер, который не готов, спросят позже.
    pub(crate) fn resolve(&mut self, path: &Path) {
        self.lang.raise(path);
        self.redraw();
        let heirs = self
            .lang
            .text_facts
            .get(path)
            .map(|parsed| &parsed.implemented_methods);
        let (Some(index), Some(heirs)) = (self.tabs.index_of(path), heirs) else {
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
        let mut asked = Vec::new();
        for heir in heirs {
            let (line, column, interface) = (
                &heir.interface.line,
                &heir.interface.column,
                &heir.interface_name,
            );
            let key = (path.to_owned(), interface.clone());
            if self.lang.defs.interfaces.contains_key(&key) || asked.contains(interface) {
                continue;
            }
            asked.push(interface.clone());
            let at = Cursor {
                line: *line,
                column: *column,
            };
            let question = Question::at(editor, language, Kind::Parent(interface.clone()), at);
            send(service, question, Some(editor.buffer()));
        }
        for interface in asked {
            self.lang
                .defs
                .interfaces
                .insert((path.to_owned(), interface), None);
        }
    }

    /// Место интерфейса `interface`, названного в файле `file`: его методы читаются в фоне,
    /// итог приходит событием `InterfaceFound`.
    pub(crate) fn answered_interface(
        &mut self,
        file: PathBuf,
        interface: String,
        places: Vec<(PathBuf, usize, usize)>,
    ) {
        let Some((target, ..)) = places.into_iter().next() else {
            return;
        };
        if self.tabs.index_of(&file).is_none() {
            return;
        }
        // Файл интерфейса, уже разобранный для другого класса, с диска не читается.
        if let Some(methods) = self.lang.defs.declared.get(&target) {
            let parent = (target, Arc::clone(methods));

            return self.interface_found(file, interface, parent);
        }
        let proxy = self.proxy.clone();
        proxy.spawn(move || {
            let methods = Language::of(&target)
                .zip(crate::infra::util::read_regular(&target, crate::infra::util::WHOLE).ok())
                .map(|(language, text)| crate::lang::syntax::declared(language, &text));
            let parent = (target, Arc::new(methods.unwrap_or_default()));
            Event::Lang(LangEvent::InterfaceFound(file, interface, parent))
        });
    }

    /// Файлы `paths` изменились: методы, прочитанные из них как из файлов интерфейсов,
    /// забываются, а классы, ссылавшиеся на них, спрашивают о своих интерфейсах заново.
    pub(crate) fn forget_declared<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) {
        let stale: HashSet<&Path> = (paths.into_iter())
            .filter(|path| self.lang.defs.declared.remove(*path).is_some())
            .collect();
        if stale.is_empty() {
            return;
        }
        let mut files = HashSet::new();
        self.lang.defs.interfaces.retain(|(file, _), parent| {
            let gone =
                (parent.as_ref()).is_some_and(|(target, _)| stale.contains(target.as_path()));
            if gone {
                files.insert(file.clone());
            }

            !gone
        });
        for file in files {
            self.resolve(&file);
        }
    }

    /// Методы интерфейса `interface`, названного в файле `file`, прочитаны.
    pub(crate) fn interface_found(
        &mut self,
        file: PathBuf,
        interface: String,
        parent: InterfaceMethods,
    ) {
        (self.lang.defs.declared).insert(parent.0.clone(), Arc::clone(&parent.1));
        // Вкладку закрыли, пока файл интерфейса читался.
        if self.tabs.index_of(&file).is_none() {
            return;
        }
        self.lang
            .defs
            .interfaces
            .insert((file.clone(), interface), Some(parent));
        self.lang.raise(&file);
        self.redraw();
    }
}

impl crate::lang::Lang {
    /// Пересчитывает знаки перехода к методу интерфейса у методов файла `path` по тому, что
    /// известно об интерфейсах его классов.
    pub(crate) fn raise(&mut self, path: &Path) {
        let heirs = (self.text_facts.get(path))
            .map(|parsed| parsed.implemented_methods.as_slice())
            .unwrap_or_default();
        let ups = heirs.iter().filter_map(|heir| {
            let (line, method, interface) =
                (&heir.method.line, &heir.method_name, &heir.interface_name);
            let (target, methods) = self
                .defs
                .interfaces
                .get(&(path.to_owned(), interface.clone()))?
                .as_ref()?;
            let (_, row, column) = methods.iter().find(|(name, ..)| name == method)?;

            Some(crate::lang::text_analysis::InterfaceMark {
                line: *line,
                file: target.clone(),
                at: Cursor {
                    line: *row,
                    column: *column,
                },
            })
        });
        let ups: Vec<_> = ups.collect();
        let parsed = self.text_facts.entry(path.to_owned()).or_default();
        let mut lines: Vec<usize> = ups.iter().map(|up| up.line).collect();
        lines.sort_unstable();
        parsed.interface_mark_lines = std::sync::Arc::new(lines);
        parsed.interface_marks = ups;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interface_of_a_closed_tab_is_only_cached() {
        let (mut app, _events) = crate::app::tests::with_tab("open.php", "<?php\n");
        let closed = PathBuf::from("/p/closed.php");
        let parent = (PathBuf::from("/p/Contract.php"), Arc::new(Vec::new()));
        app.interface_found(closed.clone(), "Contract".into(), parent);
        assert!(
            app.lang
                .defs
                .declared
                .contains_key(Path::new("/p/Contract.php"))
        );
        assert!(app.lang.defs.interfaces.is_empty() && !app.lang.text_facts.contains_key(&closed));
    }

    #[test]
    fn changed_interface_file_takes_its_methods_away() {
        let (mut app, _events) = crate::app::tests::with_tab("class.php", "<?php\n");
        let file = app.tabs[0].buffer().path().to_owned();
        let place = |line| crate::lang::syntax::Place { line, column: 0 };
        app.lang
            .text_facts
            .entry(file.clone())
            .or_default()
            .implemented_methods = vec![crate::lang::syntax::ImplementedMethod {
            method: place(3),
            method_name: "run".into(),
            interface: place(1),
            interface_name: "Contract".into(),
        }];
        let contract = PathBuf::from("/p/Contract.php");
        let methods = Arc::new(vec![("run".to_owned(), 7, 4)]);
        app.interface_found(file.clone(), "Contract".into(), (contract.clone(), methods));
        assert_eq!(app.lang.text_facts[&file].interface_marks.len(), 1);
        app.forget_declared([Path::new("/p/Other.php")]);
        assert_eq!(app.lang.text_facts[&file].interface_marks.len(), 1);
        app.forget_declared([contract.as_path()]);
        assert!(
            app.lang.text_facts[&file].interface_marks.is_empty()
                && app.lang.defs.declared.is_empty()
        );
        assert!(app.lang.defs.interfaces.is_empty());
    }
}
