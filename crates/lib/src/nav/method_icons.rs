//! Значки у методов классов по иерархии типов от сервера. Значок стоит у метода, который реализует
//! метод интерфейса, переопределяет метод ближайшего предка или сам переопределён наследниками. На
//! строке один значок: подсказка перечисляет все эти связи, щелчок ведёт ко всем местам.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::TextPosition;
use pepe_ui::{
    draw::MethodIcon,
    project_files::is_outside_project,
    text::{Phrase, shown},
};

use super::hierarchy::{Hierarchy, HierarchyStep, MAX_DEPTH, Type, TypeKey};
use crate::lang::syntax::edit_tracking::moved_line;

/// Куда ведёт щелчок по значку метода `name` на строке `line`: к методам родителей (`to_parent`)
/// или наследников.
#[derive(Clone, Debug, PartialEq)]
pub struct MethodLinks {
    pub line: usize,
    pub name: String,
    pub to_parent: bool,
    pub targets: Vec<(PathBuf, TextPosition)>,
}

/// Связь метода с методами родителя или наследников: где они и что сказать о ней в подсказке.
struct MethodRelation {
    to_parent: bool,
    is_inherited: bool,
    targets: Vec<(PathBuf, TextPosition)>,
    tooltip: String,
}

impl Hierarchy {
    /// Ищет метод `method` у класса-родителя `parent`, затем у его родителя-класса и так далее.
    /// Возвращает файл и место метода и имя предка, у которого он нашёлся.
    fn find_inherited_method(
        &self,
        parent: &TypeKey,
        method: &str,
        steps: &mut BTreeSet<HierarchyStep>,
    ) -> Option<(PathBuf, TextPosition, &str)> {
        let mut key = parent;
        for _ in 0..MAX_DEPTH {
            let ancestor = self.type_of(key, steps)?;
            if let Some(position) = ancestor.method(method) {
                return Some((key.0.clone(), position, ancestor.name.as_str()));
            }
            let parent_class = (self.related_types(key, false, steps).iter())
                .find(|parent_class| !self.is_interface(parent_class))?;
            // Методы родителя из того же файла не отличить от методов самого класса.
            if parent_class.0 == key.0 {
                return None;
            }
            key = parent_class;
        }

        None
    }

    /// Наследники класса `key` на всю глубину. Без наследников в его же файле: их методы не
    /// отличить от методов класса. Если класс лежит в самом проекте `root`, то и без наследников в
    /// чужих библиотеках.
    fn all_subtypes(
        &self,
        key: &TypeKey,
        root: &Path,
        steps: &mut BTreeSet<HierarchyStep>,
    ) -> Vec<TypeKey> {
        let mut subtypes: Vec<TypeKey> = Vec::new();
        let mut visited_types = BTreeSet::from([key.clone()]);
        let mut current_level = vec![key.clone()];
        for _ in 0..MAX_DEPTH {
            let mut next_level = Vec::new();
            for type_key in &current_level {
                for subtype in self.related_types(type_key, true, steps) {
                    if visited_types.insert(subtype.clone()) {
                        subtypes.push(subtype.clone());
                        next_level.push(subtype.clone());
                    }
                }
            }
            if next_level.is_empty() {
                break;
            }
            current_level = next_level;
        }
        let is_library =
            |file: &Path| !is_outside_project(&key.0, root) && is_outside_project(file, root);
        subtypes.retain(|subtype| subtype.0 != key.0 && !is_library(&subtype.0));

        subtypes
    }

    /// Связи методов класса `class` из файла `path`: строка метода, его имя и связь.
    fn method_relations(
        &self,
        (path, class): (&Path, &Type),
        root: &Path,
        steps: &mut BTreeSet<HierarchyStep>,
    ) -> Vec<(usize, String, MethodRelation)> {
        let key = (path.to_owned(), class.at);
        let mut parents: Vec<&TypeKey> = (self.related_types(&key, false, steps).iter())
            .filter(|parent| parent.0 != path)
            .collect();
        parents.sort_by_key(|parent| self.is_interface(parent));
        let subtypes = self.all_subtypes(&key, root, steps);
        let subtypes: Vec<(&PathBuf, &Type)> = (subtypes.iter())
            .filter_map(|subtype_key| Some((&subtype_key.0, self.type_of(subtype_key, steps)?)))
            .collect();
        let mut relations = Vec::new();
        for (method, position) in &class.methods {
            for &parent in &parents {
                let is_interface = self.is_interface(parent);
                let parent_method = match is_interface {
                    true => (self.type_of(parent, steps)).and_then(|parent_type| {
                        Some((
                            parent.0.clone(),
                            parent_type.method(method)?,
                            parent_type.name.as_str(),
                        ))
                    }),
                    false => self.find_inherited_method(parent, method, steps),
                };
                let Some((file, method_position, owner)) = parent_method else {
                    continue;
                };
                let method = method.as_str();
                let tooltip = match is_interface {
                    true => Phrase::Implements {
                        owner: shown(owner),
                        method: shown(method),
                    },
                    false => Phrase::Overrides {
                        owner: shown(owner),
                        method: shown(method),
                    },
                };
                let relation = MethodRelation {
                    to_parent: true,
                    is_inherited: !is_interface,
                    targets: vec![(file, method_position)],
                    tooltip: tooltip.to_string(),
                };
                relations.push((position.line, method.to_owned(), relation));
            }
            let targets: Vec<_> = (subtypes.iter())
                .filter_map(|(file, subtype)| Some(((*file).clone(), subtype.method(method)?)))
                .collect();
            if targets.is_empty() {
                continue;
            }
            let relation = MethodRelation {
                to_parent: false,
                is_inherited: true,
                tooltip: Phrase::OverriddenIn(targets.len()).to_string(),
                targets,
            };
            relations.push((position.line, method.clone(), relation));
        }

        relations
    }

    /// Значки у методов классов файла `path` проекта `root`, которые задевают строки `lines`, по
    /// известному об иерархии и вопросы о том, чего ещё не хватает. На каждый класс нужно
    /// несколько вопросов, а в большом файле классов тысячи, поэтому весь файл не спрашивается.
    pub fn signs(
        &self,
        path: &Path,
        lines: &Range<usize>,
        root: &Path,
    ) -> (Vec<MethodLinks>, Vec<MethodIcon>, BTreeSet<HierarchyStep>) {
        let mut steps = BTreeSet::new();
        let mut relations_by_line: BTreeMap<usize, (String, Vec<MethodRelation>)> = BTreeMap::new();
        // Ограничение: строки методов вкладки - из последнего ответа о структуре; значок,
        // пересчитанный между правкой и следующим ответом, может встать на прежнюю строку до
        // этого ответа.
        let types = match self.files.get(path) {
            Some(Some(types)) => types.as_slice(),
            _ => &[],
        };
        let is_near =
            |class: &&Type| class.range.0.line < lines.end && lines.start <= class.range.1.line;
        for class in types.iter().filter(|class| class.class).filter(is_near) {
            for (line, name, relation) in self.method_relations((path, class), root, &mut steps) {
                let (_, relations) = relations_by_line
                    .entry(line)
                    .or_insert_with(|| (name, Vec::new()));
                relations.push(relation);
            }
        }
        let (mut links, mut method_icons) = (Vec::new(), Vec::new());
        for (line, (name, relations)) in relations_by_line {
            let has_parent = relations.iter().any(|relation| relation.to_parent);
            let mut targets: Vec<_> = (relations.iter())
                .flat_map(|relation| relation.targets.iter().cloned())
                .collect();
            targets.dedup();
            let mut tooltips: Vec<&str> = relations
                .iter()
                .map(|relation| relation.tooltip.as_str())
                .collect();
            tooltips.dedup();
            method_icons.push(MethodIcon {
                line,
                to_parent: has_parent,
                is_inherited: relations.iter().any(|relation| relation.is_inherited),
                tooltip: Arc::from(tooltips.join("; ")),
            });
            links.push(MethodLinks {
                line,
                name,
                to_parent: has_parent,
                targets,
            });
        }

        (links, method_icons, steps)
    }
}

/// Сдвигает вслед за правками `edits` связи `links` и их значки `method_icons`; снимает те, у
/// которых правка заменила начало строки.
pub fn shift(
    links: &mut Vec<MethodLinks>,
    method_icons: &mut Arc<Vec<MethodIcon>>,
    edits: &[pepe_core::TextChange],
) {
    let new_line = |line| moved_line(line, edits);
    links.retain_mut(|link| new_line(link.line).map(|line| link.line = line).is_some());
    let shifted_icons = method_icons.iter().filter_map(|icon| {
        let new_line = new_line(icon.line)?;

        Some(MethodIcon {
            line: new_line,
            ..icon.clone()
        })
    });
    let mut shifted_icons: Vec<_> = shifted_icons.collect();
    shifted_icons.dedup_by_key(|icon| icon.line);
    *method_icons = Arc::new(shifted_icons);
}
