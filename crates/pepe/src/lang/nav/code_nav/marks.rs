//! Знаки у методов классов вкладки по иерархии типов от сервера: метод реализует метод
//! интерфейса, переопределяет метод ближайшего предка, его переопределяют наследники. Один
//! знак на строку, подсказка называет все смыслы, щелчок ведёт ко всем местам.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use lsp_types::SymbolKind;
use pepe_core::Cursor;

use super::hierarchy::{DEPTH, Hierarchy, Step, Type, TypeKey};
use crate::editor::texts::msg::Held;
use crate::lang::syntax::follow::{self, moved_line};
use crate::text::Phrase;

/// Знак у метода с родителем или наследниками: строка и имя метода, куда ведёт щелчок -
/// методы родителей (`up`) или наследников.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MethodMark {
    pub(crate) line: usize,
    pub(crate) name: String,
    pub(crate) up: bool,
    pub(crate) targets: Vec<(PathBuf, Cursor)>,
}

/// Знаки у методов текста файла вкладки.
#[derive(Debug, Default)]
pub(crate) struct Marks {
    /// Знаки у методов с родителем или наследниками, по порядку строк.
    pub(crate) method_marks: Vec<MethodMark>,
    /// Вид этих знаков для отрисовки: считается вместе с ними, а не на каждом кадре.
    pub(crate) method_signs: Arc<Vec<crate::paint::MethodSign>>,
    /// Номер текста, к которому относятся строки знаков; `None` - текста ещё не было.
    at: Option<u64>,
}

impl Marks {
    /// Знаки едут вслед за правками копии `held`: знак, начало строки которого заменено,
    /// снимается.
    pub(crate) fn follow(&mut self, held: &Held) {
        let moves = follow::since(&mut self.at, held);
        if moves.is_empty() {
            return;
        }
        let line = |line| moved_line(line, &moves);
        self.method_marks
            .retain_mut(|mark| line(mark.line).map(|at| mark.line = at).is_some());
        let signs = self.method_signs.iter().filter_map(|sign| {
            let line = line(sign.line)?;

            Some(crate::paint::MethodSign {
                line,
                ..sign.clone()
            })
        });
        let mut signs: Vec<_> = signs.collect();
        signs.dedup_by_key(|sign| sign.line);
        self.method_signs = Arc::new(signs);
    }

    /// Знаки сняты; `true` - были.
    pub(crate) fn forget(&mut self) -> bool {
        let had = !self.method_signs.is_empty();
        (self.method_marks, self.method_signs) = Default::default();

        had
    }
}

/// Смысл знака у метода: куда ведёт и что о нём сказать.
struct Meaning {
    up: bool,
    inherited: bool,
    targets: Vec<(PathBuf, Cursor)>,
    tip: String,
}

impl Hierarchy {
    /// Метод `method` ближайшего предка от класса-родителя `parent`: у него, иначе у его
    /// родителя-класса и так далее; файл, место метода и имя предка.
    fn climb(
        &self,
        parent: &TypeKey,
        method: &str,
        steps: &mut Vec<Step>,
    ) -> Option<(PathBuf, Cursor, &str)> {
        let mut key = parent;
        for _ in 0..DEPTH {
            let known = self.type_of(key, steps)?;
            if let Some(at) = known.method(method) {
                return Some((key.0.clone(), at, known.name.as_str()));
            }
            let base =
                (self.linked(key, false, steps).iter()).find(|base| !self.interface(base))?;
            // Родитель в том же файле: его методы не отличить от методов класса.
            if base.0 == key.0 {
                return None;
            }
            key = base;
        }

        None
    }

    /// Наследники класса `key` на всю глубину, кроме наследников в его же файле (их методы не
    /// отличить от методов класса) и, из файла проекта `root`, в чужих библиотеках.
    fn heirs(&self, key: &TypeKey, root: &Path, steps: &mut Vec<Step>) -> Vec<TypeKey> {
        let mut found: Vec<TypeKey> = Vec::new();
        let mut next = vec![key.clone()];
        for _ in 0..DEPTH {
            let mut deeper = Vec::new();
            for known in &next {
                for heir in self.linked(known, true, steps) {
                    if heir != key && !found.contains(heir) {
                        found.push(heir.clone());
                        deeper.push(heir.clone());
                    }
                }
            }
            if deeper.is_empty() {
                break;
            }
            next = deeper;
        }
        let library = |heir: &Path| {
            !pepe_core::is_outside_project(&key.0, root)
                && pepe_core::is_outside_project(heir, root)
        };
        found.retain(|heir| heir.0 != key.0 && !library(&heir.0));

        found
    }

    /// Смыслы знаков у методов класса `class` файла `path`: строка метода, его имя и смысл.
    fn meanings(
        &self,
        (path, class): (&Path, &Type),
        root: &Path,
        steps: &mut Vec<Step>,
    ) -> Vec<(usize, String, Meaning)> {
        let key = (path.to_owned(), class.at);
        let mut parents: Vec<&TypeKey> = (self.linked(&key, false, steps).iter())
            .filter(|parent| parent.0 != path)
            .collect();
        parents.sort_by_key(|parent| self.interface(parent));
        let heirs = self.heirs(&key, root, steps);
        let heirs: Vec<(&PathBuf, &Type)> = (heirs.iter())
            .filter_map(|heir| Some((&heir.0, self.type_of(heir, steps)?)))
            .collect();
        let mut found = Vec::new();
        for (method, at) in &class.methods {
            for &parent in &parents {
                let interface = self.interface(parent);
                let reached = match interface {
                    true => (self.type_of(parent, steps)).and_then(|known| {
                        Some((parent.0.clone(), known.method(method)?, known.name.as_str()))
                    }),
                    false => self.climb(parent, method, steps),
                };
                let Some((file, place, owner)) = reached else {
                    continue;
                };
                let method = method.as_str();
                let tip = match interface {
                    true => Phrase::Implements { owner, method },
                    false => Phrase::Overrides { owner, method },
                };
                let meaning = Meaning {
                    up: true,
                    inherited: !interface,
                    targets: vec![(file, place)],
                    tip: tip.to_string(),
                };
                found.push((at.line, method.to_owned(), meaning));
            }
            let targets: Vec<_> = (heirs.iter())
                .filter_map(|(heir, known)| Some(((*heir).clone(), known.method(method)?)))
                .collect();
            if targets.is_empty() {
                continue;
            }
            let meaning = Meaning {
                up: false,
                inherited: true,
                tip: Phrase::OverriddenIn(targets.len()).to_string(),
                targets,
            };
            found.push((at.line, method.clone(), meaning));
        }

        found
    }
}

impl crate::lang::nav::Nav {
    /// Пересчитывает знаки у методов классов файла вкладки `path` (проект - `root`) по тому,
    /// что известно об иерархии; возвращает вопросы о недостающем.
    pub(crate) fn raise(&mut self, path: &Path, root: &Path) -> Vec<Step> {
        let known = &self.defs.hierarchy;
        let mut steps = Vec::new();
        // Строка метода: имя и смыслы знака.
        let mut lines: BTreeMap<usize, (String, Vec<Meaning>)> = BTreeMap::new();
        // ponytail: строки методов вкладки - из последнего ответа о структуре; знак, пересчитанный
        // между правкой и следующим ответом, может встать на прежнюю строку до этого ответа.
        let types = match known.files.get(path) {
            Some(Some(types)) => types.as_slice(),
            _ => &[],
        };
        for class in types.iter().filter(|class| class.kind == SymbolKind::CLASS) {
            for (line, name, meaning) in known.meanings((path, class), root, &mut steps) {
                let (_, meanings) = lines.entry(line).or_insert_with(|| (name, Vec::new()));
                meanings.push(meaning);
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
        let parsed = self.marks.entry(path.to_owned()).or_default();
        parsed.method_marks = marks;
        parsed.method_signs = Arc::new(signs);

        steps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn method_marks_below_an_inserted_line_follow_their_text() {
        let source = "<?php\ninterface A\n{\n    function a();\n}\n";
        let (mut app, _events) = crate::app::tests::with_tab("marks.php", source);
        crate::app::tests::opened(&mut app, 0);
        let path = crate::app::tests::tab(&app, 0).buffer().path().to_owned();
        let marks = app.parts.nav.marks.entry(path.clone()).or_default();
        marks.method_marks = vec![MethodMark {
            line: 3,
            name: "a".into(),
            up: true,
            targets: vec![(path.clone(), Cursor { line: 0, column: 0 })],
        }];
        marks.method_signs = Arc::new(vec![crate::paint::MethodSign {
            line: 3,
            up: true,
            inherited: false,
            tip: "".into(),
        }]);
        crate::app::tests::insert_line(&mut app);

        let decor = app.decor(crate::app::tests::tab(&app, 0));
        let signs: Vec<usize> = decor.method_signs.iter().map(|sign| sign.line).collect();
        assert_eq!(signs, vec![4]);
        assert_eq!(app.parts.nav.marks[&path].method_marks[0].line, 4);
    }
}
