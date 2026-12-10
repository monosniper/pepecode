//! Знаки у методов по тому, что известно о родителях и наследниках классов файла: метод
//! реализует метод интерфейса, переопределяет метод ближайшего предка, его переопределяют
//! наследники. Один знак на строку, подсказка называет все смыслы, щелчок ведёт ко всем местам.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::Cursor;

use crate::lang::syntax::Place;
use crate::lang::text_analysis::MethodMark;
use crate::text::Phrase;
use crate::{app::App, lsp::language_servers::Places};

/// Глубже стольких родителей цепочка классов не проходится: защита от петли в `extends`.
const DEPTH: usize = 32;

/// Где по цепочке классов вверх нашёлся метод.
#[derive(Debug, PartialEq)]
enum Climb {
    /// В файле ближайшего предка с ним: файл, место метода и имя предка.
    Found(PathBuf, Cursor, String),
    /// Звено цепочки не известно: о родителе с этим именем, названном в этом файле на этом
    /// месте, надо спросить сервер.
    Ask(PathBuf, String, Place),
    /// Ответа ещё нет, или у цепочки нет метода.
    None,
}

/// Место имени метода `name` в файле, где объявлено `outline`.
fn method_at(outline: &crate::lang::syntax::Outline, name: &str) -> Option<Cursor> {
    let (_, line, column) = outline.methods.iter().find(|(known, ..)| known == name)?;

    Some(Cursor {
        line: *line,
        column: *column,
    })
}

/// Смысл знака у метода: куда ведёт и что о нём сказать.
struct Meaning {
    up: bool,
    inherited: bool,
    targets: Vec<(PathBuf, Cursor)>,
    tip: String,
}

impl crate::lang::Lang {
    /// Метод `method` ближайшего предка класса, родитель которого `parent` назван в файле
    /// `file`: у класса-родителя, иначе у его родителя и так далее.
    fn climb(&self, file: &Path, parent: &str, method: &str) -> Climb {
        let mut key = (file.to_owned(), parent.to_owned());
        let mut named_at = None;
        for _ in 0..DEPTH {
            let Some(known) = self.defs.parents.get(&key) else {
                return named_at.map_or(Climb::None, |at| Climb::Ask(key.0, key.1, at));
            };
            let Some((target, outline)) = known else {
                return Climb::None;
            };
            // Родитель в том же файле: его методы не отличить от методов класса.
            if *target == key.0 {
                return Climb::None;
            }
            if let Some(at) = method_at(outline, method) {
                return Climb::Found(target.clone(), at, key.1);
            }
            let Some((base, at)) = &outline.base else {
                return Climb::None;
            };
            named_at = Some(*at);
            key = (target.clone(), base.clone());
        }

        Climb::None
    }

    /// Звенья цепочек классов файла `path`, о которых надо спросить сервер: файл, имя
    /// родителя и место имени.
    pub(crate) fn missing_links(&self, path: &Path) -> Vec<(PathBuf, String, Place)> {
        let heirs =
            (self.text_facts.get(path)).map_or(&[][..], |parsed| &parsed.implemented_methods);
        let mut found = Vec::new();
        for heir in heirs.iter().filter(|heir| heir.extends) {
            let climb = self.climb(path, &heir.interface_name, &heir.method_name);
            if let Climb::Ask(file, name, at) = climb
                && !found
                    .iter()
                    .any(|(known, named, _)| *known == file && *named == name)
            {
                found.push((file, name, at));
            }
        }

        found
    }

    /// Пересчитывает знаки у методов файла `path` по тому, что известно о родителях
    /// и наследниках его классов.
    pub(crate) fn raise(&mut self, path: &Path) {
        let Some(parsed) = self.text_facts.get(path) else {
            return;
        };
        // Строка метода: имя и смыслы знака.
        let mut lines: BTreeMap<usize, (String, Vec<Meaning>)> = BTreeMap::new();
        let mut add = |at: Place, name: &str, meaning: Meaning| {
            let (_, meanings) = lines
                .entry(at.line)
                .or_insert_with(|| (name.to_owned(), Vec::new()));
            meanings.push(meaning);
        };
        for heir in &parsed.implemented_methods {
            let (method, parent) = (&heir.method_name, &heir.interface_name);
            let (file, at, owner) = match heir.extends {
                true => match self.climb(path, parent, method) {
                    Climb::Found(file, at, owner) => (file, at, owner),
                    _ => continue,
                },
                false => {
                    let key = (path.to_owned(), parent.clone());
                    let Some(Some((target, outline))) = self.defs.parents.get(&key) else {
                        continue;
                    };
                    let Some(at) = method_at(outline, method) else {
                        continue;
                    };

                    (target.clone(), at, parent.clone())
                }
            };
            let (owner, method) = (owner.as_str(), method.as_str());
            let tip = match heir.extends {
                true => Phrase::Overrides { owner, method },
                false => Phrase::Implements { owner, method },
            };
            let meaning = Meaning {
                up: true,
                inherited: heir.extends,
                targets: vec![(file, at)],
                tip: tip.to_string(),
            };
            add(heir.method, method, meaning);
        }
        for class in &parsed.classes {
            let Some(Some(heirs)) = self.defs.heirs.get(&(path.to_owned(), class.name.clone()))
            else {
                continue;
            };
            for (method, at) in &class.methods {
                let overriding = (heirs.iter()).filter_map(|(heir, outline)| {
                    Some((heir.clone(), method_at(outline, method)?))
                });
                let targets: Vec<_> = overriding.collect();
                if targets.is_empty() {
                    continue;
                }
                let tip = Phrase::OverriddenIn(targets.len()).to_string();
                let meaning = Meaning {
                    up: false,
                    inherited: true,
                    targets,
                    tip,
                };
                add(*at, method, meaning);
            }
        }
        let (mut marks, mut signs) = (Vec::new(), Vec::new());
        for (line, (name, meanings)) in lines {
            let up = meanings.iter().any(|meaning| meaning.up);
            let mut targets: Vec<_> = (meanings.iter())
                .flat_map(|meaning| meaning.targets.iter().cloned())
                .collect();
            targets.dedup();
            let mut tips: Vec<&str> = meanings
                .iter()
                .map(|meaning| meaning.tip.as_str())
                .collect();
            tips.dedup();
            signs.push(crate::paint::MethodSign {
                line,
                up,
                inherited: meanings.iter().any(|meaning| meaning.inherited),
                tip: Arc::from(tips.join("; ")),
            });
            marks.push(MethodMark {
                line,
                name,
                up,
                targets,
            });
        }
        let parsed = self.text_facts.entry(path.to_owned()).or_default();
        parsed.method_marks = marks;
        parsed.method_signs = Arc::new(signs);
    }
}

impl App {
    /// Щелчок по знаку у метода: одно место - переход к нему, несколько - список мест у точки
    /// `at`.
    pub(crate) fn go_to_marked(&mut self, mark: MethodMark, at: Option<(f64, f64)>) {
        match mark.targets.as_slice() {
            [] => {}
            [(file, place)] => self.go(file.clone(), Some(*place)),
            _ => {
                let method = match mark.up {
                    true => Places::Definition,
                    false => Places::Implementation,
                };
                // Список не обновляется ответом сервера: номера вопроса у него нет.
                self.choose_place(mark.targets, (method, mark.name, u64::MAX), at);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::syntax::{ClassMethods, ImplementedMethod, Outline};

    /// Вкладка `C.php` проекта во временной папке: класс `C` с методом `run` на строке 3,
    /// у класса - родитель `B` из `extends` и, если `interface`, интерфейс `I`.
    fn heir_tab(interface: bool) -> (crate::infra::util::TempDir, App, PathBuf) {
        let dir = crate::infra::util::TempDir::new("heirs");
        let file = dir.join("C.php");
        std::fs::write(&file, "<?php\n").unwrap();
        let (mut app, _events) = crate::app::tests::headless();
        app.tabs.push(pepe_core::Editor::new(
            pepe_core::Buffer::open(&file).unwrap(),
        ));
        app.files.open_project(dir.to_path_buf());
        let heir = |name: &str, extends| ImplementedMethod {
            method: Place {
                line: 3,
                column: 20,
            },
            method_name: "run".into(),
            interface: Place {
                line: 1,
                column: 16,
            },
            interface_name: name.into(),
            extends,
        };
        let facts = app.lang.text_facts.entry(file.clone()).or_default();
        facts.implemented_methods = vec![heir("B", true)];
        if interface {
            facts.implemented_methods.push(heir("I", false));
        }

        (dir, app, file)
    }

    fn outline(methods: &[(&str, usize)], base: Option<&str>) -> super::super::Outline {
        let methods = (methods.iter())
            .map(|&(name, line)| (name.to_owned(), line, 4))
            .collect();
        let base = base.map(|name| {
            (
                name.to_owned(),
                Place {
                    line: 1,
                    column: 16,
                },
            )
        });

        Arc::new(Outline { methods, base })
    }

    #[test]
    fn override_is_found_by_the_parsed_class_and_the_server_answer_at_the_nearest_ancestor() {
        let (_dir, mut app, file) = heir_tab(false);
        let dir = file.parent().unwrap().to_owned();
        let (b, a) = (dir.join("B.php"), dir.join("A.php"));
        // Родитель `B` без `run`: спросить надо о его родителе `A` из файла `B`.
        app.parent_found(
            file.clone(),
            "B".into(),
            (b.clone(), outline(&[("stop", 5)], Some("A"))),
        );
        assert!(app.lang.text_facts[&file].method_signs.is_empty());
        let link = (
            b.clone(),
            "A".to_owned(),
            Place {
                line: 1,
                column: 16,
            },
        );
        assert_eq!(app.lang.missing_links(&file), [link]);
        app.parent_found(
            b.clone(),
            "A".into(),
            (a.clone(), outline(&[("run", 6)], None)),
        );
        assert!(app.lang.missing_links(&file).is_empty());
        let facts = &app.lang.text_facts[&file];
        let sign = &facts.method_signs[0];
        assert_eq!((sign.line, sign.up, sign.inherited), (3, true, true));
        let tip = Phrase::Overrides {
            owner: "A",
            method: "run",
        };
        assert_eq!(&*sign.tip, tip.to_string());
        let at = Cursor { line: 6, column: 4 };
        assert_eq!(facts.method_marks[0].targets, [(a.clone(), at)]);
        // Метод появился у ближайшего предка - ведёт к нему.
        app.parent_found(
            file.clone(),
            "B".into(),
            (b.clone(), outline(&[("run", 9)], Some("A"))),
        );
        let facts = &app.lang.text_facts[&file];
        assert_eq!(facts.method_marks[0].targets[0].0, b);
        assert_eq!(*facts.method_signs[0].tip, *"Переопределяет B::run");
    }

    #[test]
    fn click_on_an_override_goes_to_the_ancestor_method() {
        let (_dir, mut app, file) = heir_tab(false);
        let b = file.with_file_name("B.php");
        std::fs::write(&b, "<?php\nclass B\n{\n    function run() {}\n}\n").unwrap();
        let buffer = pepe_core::Buffer::open(&b).unwrap();
        app.tabs.push(pepe_core::Editor::new(buffer));
        app.parent_found(
            file.clone(),
            "B".into(),
            (b.clone(), outline(&[("run", 3)], None)),
        );
        let mark = app.lang.text_facts[&file].method_marks[0].clone();
        app.go_to_marked(mark, None);
        assert_eq!(app.tabs.shown_path(), Some(b.as_path()));
        assert_eq!(
            app.tabs.shown().unwrap().cursor(),
            Cursor { line: 3, column: 4 }
        );
    }

    #[test]
    fn method_overridden_in_one_heir_leads_to_it_and_in_several_lists_them() {
        let (_dir, mut app, file) = heir_tab(false);
        app.lang.text_facts.get_mut(&file).unwrap().classes = vec![ClassMethods {
            name: "C".into(),
            at: Place { line: 1, column: 6 },
            methods: vec![(
                "run".into(),
                Place {
                    line: 3,
                    column: 20,
                },
            )],
        }];
        let d = file.with_file_name("D.php");
        std::fs::write(
            &d,
            "<?php\nclass D extends C\n{\n\n    function run() {}\n}\n",
        )
        .unwrap();
        app.tabs
            .push(pepe_core::Editor::new(pepe_core::Buffer::open(&d).unwrap()));
        let heirs = vec![(d.clone(), outline(&[("run", 4)], Some("C")))];
        app.heirs_found(file.clone(), "C".into(), heirs);
        let facts = &app.lang.text_facts[&file];
        let sign = &facts.method_signs[0];
        assert_eq!((sign.line, sign.up, sign.inherited), (3, false, true));
        assert_eq!(*sign.tip, Phrase::OverriddenIn(1).to_string());
        app.go_to_marked(facts.method_marks[0].clone(), None);
        assert_eq!(app.tabs.shown_path(), Some(d.as_path()));
        assert_eq!(
            app.tabs.shown().unwrap().cursor(),
            Cursor { line: 4, column: 4 }
        );
        app.switch_tab(0);
        let e = file.with_file_name("E.php");
        let heirs = vec![
            (d.clone(), outline(&[("run", 4)], Some("C"))),
            (e.clone(), outline(&[("run", 2)], Some("D"))),
            (
                file.with_file_name("F.php"),
                outline(&[("stop", 2)], Some("C")),
            ),
        ];
        app.heirs_found(file.clone(), "C".into(), heirs);
        // Список мест встаёт в окне.
        app.split.screen = Some(crate::editor::layout::Screen {
            width: 1000,
            height: 700,
            factor: 1.0,
            maximized: false,
        });
        let facts = &app.lang.text_facts[&file];
        assert_eq!(*facts.method_signs[0].tip, *"Переопределён в 2 классах");
        app.go_to_marked(facts.method_marks[0].clone(), Some((10.0, 10.0)));
        let menu = app.chrome.menu().expect("список наследников");
        let crate::chrome::menu::Kind::Places { places, method, .. } = &menu.kind else {
            panic!("не список мест");
        };
        let at = |line| Cursor { line, column: 4 };
        assert_eq!(*places, [(d, at(4)), (e, at(2))]);
        assert_eq!(*method, Places::Implementation);
    }

    #[test]
    fn heirs_in_libraries_are_left_out_from_a_project_file() {
        let (_dir, mut app, file) = heir_tab(false);
        let dir = file.parent().unwrap().to_owned();
        let (own, library) = (dir.join("D.php"), dir.join("vendor/x/L.php"));
        let known = outline(&[("run", 4)], Some("C"));
        app.lang
            .defs
            .declared
            .insert(own.clone(), Arc::clone(&known));
        let places = vec![(own.clone(), 1, 6), (library, 1, 6), (file.clone(), 9, 6)];
        app.answered_heirs(file.clone(), "C".into(), places);
        let key = (file, "C".to_owned());
        assert_eq!(app.lang.defs.heirs[&key], Some(vec![(own, known)]));
    }

    #[test]
    fn method_both_implementing_and_overriding_has_one_blue_sign_with_both_meanings() {
        let (_dir, mut app, file) = heir_tab(true);
        let (b, i) = (file.with_file_name("B.php"), file.with_file_name("I.php"));
        app.parent_found(
            file.clone(),
            "B".into(),
            (b.clone(), outline(&[("run", 3)], None)),
        );
        app.parent_found(
            file.clone(),
            "I".into(),
            (i.clone(), outline(&[("run", 2)], None)),
        );
        let facts = &app.lang.text_facts[&file];
        let sign = &facts.method_signs[0];
        assert!(sign.up && sign.inherited && facts.method_signs.len() == 1);
        assert_eq!(*sign.tip, *"Переопределяет B::run; Реализует I::run");
        let targets: Vec<_> = (facts.method_marks[0].targets.iter())
            .map(|(target, _)| target.clone())
            .collect();
        assert_eq!(targets, [b, i]);
    }

    #[test]
    fn interface_only_sign_stays_green() {
        let (_dir, mut app, file) = heir_tab(true);
        let i = file.with_file_name("I.php");
        app.parent_found(file.clone(), "I".into(), (i, outline(&[("run", 2)], None)));
        let sign = &app.lang.text_facts[&file].method_signs[0];
        assert!(sign.up && !sign.inherited);
        assert_eq!(*sign.tip, *"Реализует I::run");
    }
}
