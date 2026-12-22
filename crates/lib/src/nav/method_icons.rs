//! Значки у методов классов по иерархии типов от сервера: метод реализует метод интерфейса,
//! переопределяет метод ближайшего предка, его переопределяют наследники. Один значок на строку,
//! подсказка называет все смыслы, щелчок ведёт ко всем местам.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::TextPosition;
use pepe_ui::{draw::MethodIcon, text::Phrase};

use super::hierarchy::{DEPTH, Hierarchy, HierarchyStep, Type, TypeKey};
use crate::lang::syntax::edit_tracking::moved_line;

/// Значок у метода с родителем или наследниками: строка и имя метода, куда ведёт щелчок -
/// методы родителей (`up`) или наследников.
#[derive(Clone, Debug, PartialEq)]
pub struct MethodLinks {
    pub line: usize,
    pub name: String,
    pub up: bool,
    pub targets: Vec<(PathBuf, TextPosition)>,
}

/// Смысл значка у метода: куда ведёт и что о нём сказать.
struct MethodRelation {
    up: bool,
    inherited: bool,
    targets: Vec<(PathBuf, TextPosition)>,
    tooltip: String,
}

impl Hierarchy {
    /// Метод `method` ближайшего предка от класса-родителя `parent`: у него, иначе у его
    /// родителя-класса и так далее; файл, место метода и имя предка.
    fn find_inherited_method(
        &self,
        parent: &TypeKey,
        method: &str,
        steps: &mut Vec<HierarchyStep>,
    ) -> Option<(PathBuf, TextPosition, &str)> {
        let mut key = parent;
        for _ in 0..DEPTH {
            let known = self.type_of(key, steps)?;
            if let Some(at) = known.method(method) {
                return Some((key.0.clone(), at, known.name.as_str()));
            }
            let base = (self.related_types(key, false, steps).iter())
                .find(|base| !self.interface(base))?;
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
    fn all_subtypes(
        &self,
        key: &TypeKey,
        root: &Path,
        steps: &mut Vec<HierarchyStep>,
    ) -> Vec<TypeKey> {
        let mut found: Vec<TypeKey> = Vec::new();
        let mut next = vec![key.clone()];
        for _ in 0..DEPTH {
            let mut deeper = Vec::new();
            for known in &next {
                for heir in self.related_types(known, true, steps) {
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

    /// Смыслы значков у методов класса `class` файла `path`: строка метода, его имя и смысл.
    fn meanings(
        &self,
        (path, class): (&Path, &Type),
        root: &Path,
        steps: &mut Vec<HierarchyStep>,
    ) -> Vec<(usize, String, MethodRelation)> {
        let key = (path.to_owned(), class.at);
        let mut parents: Vec<&TypeKey> = (self.related_types(&key, false, steps).iter())
            .filter(|parent| parent.0 != path)
            .collect();
        parents.sort_by_key(|parent| self.interface(parent));
        let heirs = self.all_subtypes(&key, root, steps);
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
                    false => self.find_inherited_method(parent, method, steps),
                };
                let Some((file, place, owner)) = reached else {
                    continue;
                };
                let method = method.as_str();
                let tip = match interface {
                    true => Phrase::Implements { owner, method },
                    false => Phrase::Overrides { owner, method },
                };
                let meaning = MethodRelation {
                    up: true,
                    inherited: !interface,
                    targets: vec![(file, place)],
                    tooltip: tip.to_string(),
                };
                found.push((at.line, method.to_owned(), meaning));
            }
            let targets: Vec<_> = (heirs.iter())
                .filter_map(|(heir, known)| Some(((*heir).clone(), known.method(method)?)))
                .collect();
            if targets.is_empty() {
                continue;
            }
            let meaning = MethodRelation {
                up: false,
                inherited: true,
                tooltip: Phrase::OverriddenIn(targets.len()).to_string(),
                targets,
            };
            found.push((at.line, method.clone(), meaning));
        }

        found
    }

    /// Значки у методов классов файла `path` (проект - `root`) по тому, что известно об иерархии,
    /// и вопросы о недостающем.
    pub fn signs(
        &self,
        path: &Path,
        root: &Path,
    ) -> (Vec<MethodLinks>, Vec<MethodIcon>, Vec<HierarchyStep>) {
        let known = self;
        let mut steps = Vec::new();
        // Строка метода: имя и смыслы значка.
        let mut lines: BTreeMap<usize, (String, Vec<MethodRelation>)> = BTreeMap::new();
        // Ограничение: строки методов вкладки - из последнего ответа о структуре; значок,
        // пересчитанный между правкой и следующим ответом, может встать на прежнюю строку до
        // этого ответа.
        let types = match known.files.get(path) {
            Some(Some(types)) => types.as_slice(),
            _ => &[],
        };
        for class in types.iter().filter(|class| class.class) {
            for (line, name, meaning) in known.meanings((path, class), root, &mut steps) {
                let (_, meanings) = lines.entry(line).or_insert_with(|| (name, Vec::new()));
                meanings.push(meaning);
            }
        }
        let (mut marks, mut method_icons) = (Vec::new(), Vec::new());
        for (line, (name, meanings)) in lines {
            let up = meanings.iter().any(|meaning| meaning.up);
            let mut targets: Vec<_> = (meanings.iter())
                .flat_map(|meaning| meaning.targets.iter().cloned())
                .collect();
            targets.dedup();
            let mut tips: Vec<&str> = meanings
                .iter()
                .map(|meaning| meaning.tooltip.as_str())
                .collect();
            tips.dedup();
            method_icons.push(MethodIcon {
                line,
                to_parent: up,
                inherited: meanings.iter().any(|meaning| meaning.inherited),
                tooltip: Arc::from(tips.join("; ")),
            });
            marks.push(MethodLinks {
                line,
                name,
                up,
                targets,
            });
        }

        (marks, method_icons, steps)
    }
}

/// Значки `marks` и их вид `method_icons` сдвигаются вслед за правками `edits`: значок, начало строки
/// которого заменено, снимается.
pub fn shift(
    marks: &mut Vec<MethodLinks>,
    method_icons: &mut Arc<Vec<MethodIcon>>,
    edits: &[pepe_core::TextChange],
) {
    let line = |line| moved_line(line, edits);
    marks.retain_mut(|mark| line(mark.line).map(|at| mark.line = at).is_some());
    let shifted = method_icons.iter().filter_map(|icon| {
        let line = line(icon.line)?;

        Some(MethodIcon {
            line,
            ..icon.clone()
        })
    });
    let mut shifted: Vec<_> = shifted.collect();
    shifted.dedup_by_key(|icon| icon.line);
    *method_icons = Arc::new(shifted);
}
