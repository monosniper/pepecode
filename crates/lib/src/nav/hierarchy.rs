//! Собирает из ответов языкового сервера иерархию типов, по которой ставятся значки у методов.
//! О типах файла и их методах спрашивает `textDocument/documentSymbol`, о родителях и наследниках -
//! `prepareTypeHierarchy`, `typeHierarchy/supertypes` и `typeHierarchy/subtypes`.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

use lsp_types::{DocumentSymbol, DocumentSymbolResponse, SymbolKind, TypeHierarchyItem};
use pepe_core::TextPosition;

use crate::lsp;

/// Глубже стольких звеньев иерархия не проходится, чтобы не зациклиться на петле.
pub const MAX_DEPTH: usize = 32;

/// Тип в ответе сервера: файл и место имени (строка и позиция в единицах UTF-16).
pub type TypeKey = (PathBuf, TextPosition);

/// Вопрос серверу об иерархии типов.
#[derive(Clone, Debug, PartialEq)]
pub enum HierarchyStep {
    /// Типы файла с методами.
    Outline(PathBuf),
    /// Элемент иерархии класса вкладки по месту его имени.
    Prepare(PathBuf, TextPosition),
    /// Родители типа.
    Supers(TypeKey),
    /// Прямые наследники типа.
    Subs(TypeKey),
}

/// Добавляет вопрос `step` в `steps`, если его там нет.
pub fn add_step(steps: &mut Vec<HierarchyStep>, step: HierarchyStep) {
    if !steps.contains(&step) {
        steps.push(step);
    }
}

/// Известное об иерархии типов. Значение `None` - вопрос задан, ответа ещё нет.
#[derive(Debug, Default)]
pub struct Hierarchy {
    /// Типы файлов. О вкладках их даёт ответ о структуре для хлебных крошек, об остальных файлах
    /// задаётся отдельный вопрос.
    pub files: HashMap<PathBuf, Option<Vec<Type>>>,
    /// Элементы иерархии, которые прислал сервер: о классах вкладок спрашивают по месту имени из
    /// структуры, родители и наследники приходят в ответах о них.
    pub items: BTreeMap<TypeKey, Option<TypeHierarchyItem>>,
    pub supertypes: BTreeMap<TypeKey, Option<Vec<TypeKey>>>,
    pub subtypes: BTreeMap<TypeKey, Option<Vec<TypeKey>>>,
}

/// Тип файла из структуры от сервера. `class` - это класс, иначе интерфейс; `range` - весь тип
/// в тексте, `at` - место его имени, `methods` - имена методов и их места. Места - в единицах
/// UTF-16.
#[derive(Debug, PartialEq)]
pub struct Type {
    pub name: String,
    pub class: bool,
    pub range: (TextPosition, TextPosition),
    pub at: TextPosition,
    pub methods: Vec<(String, TextPosition)>,
}

/// Виды частей структуры файла, которые считаются типами с методами.
const TYPES: [SymbolKind; 2] = [SymbolKind::CLASS, SymbolKind::INTERFACE];
/// Виды частей структуры файла, которые считаются методами.
const METHODS: [SymbolKind; 3] = [
    SymbolKind::METHOD,
    SymbolKind::CONSTRUCTOR,
    SymbolKind::FUNCTION,
];

impl Type {
    /// Типы с методами из ответа `response` на `documentSymbol`. В плоском списке
    /// (`SymbolInformation`) не видно, чей метод, поэтому из него типы не берутся.
    pub fn all(response: Option<&DocumentSymbolResponse>) -> Vec<Type> {
        let mut types = Vec::new();
        if let Some(DocumentSymbolResponse::Nested(tree)) = response {
            collect_types(tree, &mut types);
        }

        types
    }

    /// Место имени метода `name`.
    pub fn method(&self, name: &str) -> Option<TextPosition> {
        let (_, position) = self
            .methods
            .iter()
            .find(|(method_name, _)| method_name == name)?;

        Some(*position)
    }
}

fn collect_types(symbols: &[DocumentSymbol], types: &mut Vec<Type>) {
    for symbol in symbols {
        let children = symbol.children.as_deref().unwrap_or_default();
        if TYPES.contains(&symbol.kind) {
            let methods = (children.iter())
                .filter(|child| METHODS.contains(&child.kind))
                .map(|method| {
                    (
                        without_parameters(&method.name),
                        crate::lsp::utf16_position(method.selection_range.start),
                    )
                });
            types.push(Type {
                name: symbol.name.clone(),
                class: symbol.kind == SymbolKind::CLASS,
                range: (
                    crate::lsp::utf16_position(symbol.range.start),
                    crate::lsp::utf16_position(symbol.range.end),
                ),
                at: crate::lsp::utf16_position(symbol.selection_range.start),
                methods: methods.collect(),
            });
        }
        collect_types(children, types);
    }
}

/// Имя метода без списка параметров: часть серверов называет метод `run(x)`.
fn without_parameters(name: &str) -> String {
    name.split('(').next().unwrap_or_default().trim().to_owned()
}

#[derive(Debug)]
pub enum HierarchyAnswer {
    Outline(Vec<Type>),
    Items(Option<Vec<TypeHierarchyItem>>),
}

impl Hierarchy {
    /// Записывает ответ `answer` на вопрос `step`; ошибка сервера приходит пустым ответом.
    pub fn record_answer(&mut self, step: HierarchyStep, answer: HierarchyAnswer) {
        match (step, answer) {
            (HierarchyStep::Outline(file), HierarchyAnswer::Outline(types)) => {
                self.files.insert(file, Some(types));
            }
            (HierarchyStep::Prepare(file, position), HierarchyAnswer::Items(items)) => {
                let key = (file, position);
                match items.and_then(|items| items.into_iter().next()) {
                    Some(item) => {
                        self.items.insert(key, Some(item));
                    }
                    // Сервер не видит здесь типа: ни родителей, ни наследников у него нет.
                    None => {
                        self.supertypes.insert(key.clone(), Some(Vec::new()));
                        self.subtypes.insert(key, Some(Vec::new()));
                    }
                }
            }
            (HierarchyStep::Supers(key), HierarchyAnswer::Items(items)) => {
                let type_keys = self.store_items(items);
                self.supertypes.insert(key, Some(type_keys));
            }
            (HierarchyStep::Subs(key), HierarchyAnswer::Items(items)) => {
                let type_keys = self.store_items(items);
                self.subtypes.insert(key, Some(type_keys));
            }
            _ => {}
        }
    }

    /// Наследники (`to_subtypes`) или родители типа `key`. Если они не известны, в `steps`
    /// добавляется вопрос о них.
    pub fn related_types(
        &self,
        key: &TypeKey,
        to_subtypes: bool,
        steps: &mut Vec<HierarchyStep>,
    ) -> &[TypeKey] {
        let links = match to_subtypes {
            true => &self.subtypes,
            false => &self.supertypes,
        };
        if let Some(type_keys) = links.get(key) {
            return type_keys.as_deref().unwrap_or_default();
        }
        match self.items.get(key) {
            None => add_step(steps, HierarchyStep::Prepare(key.0.clone(), key.1)),
            Some(None) => {}
            Some(Some(_)) if to_subtypes => add_step(steps, HierarchyStep::Subs(key.clone())),
            Some(Some(_)) => add_step(steps, HierarchyStep::Supers(key.clone())),
        }

        &[]
    }

    /// Тип `key` в структуре его файла: самый внутренний тип, в котором лежит место имени. Если
    /// структура не известна, в `steps` добавляется вопрос о ней.
    pub fn type_of(&self, key: &TypeKey, steps: &mut Vec<HierarchyStep>) -> Option<&Type> {
        let Some(types) = self.files.get(&key.0) else {
            add_step(steps, HierarchyStep::Outline(key.0.clone()));
            return None;
        };

        (types.as_ref()?.iter().rev())
            .find(|file_type| file_type.range.0 <= key.1 && key.1 <= file_type.range.1)
    }

    pub fn is_interface(&self, key: &TypeKey) -> bool {
        matches!(self.items.get(key), Some(Some(item)) if item.kind == SymbolKind::INTERFACE)
    }

    /// Запоминает элементы `items` из ответа сервера и возвращает их ключи.
    fn store_items(&mut self, items: Option<Vec<TypeHierarchyItem>>) -> Vec<TypeKey> {
        let keys = items.into_iter().flatten().filter_map(|item| {
            let key = (
                lsp::path(item.uri.as_str())?,
                lsp::utf16_position(item.selection_range.start),
            );
            self.items.insert(key.clone(), Some(item));

            Some(key)
        });

        keys.collect()
    }

    /// Отмечает вопросы `steps` заданными. К вопросу о родителях или наследниках прилагается
    /// элемент иерархии типа; если он не известен, вопрос пропускается.
    pub fn mark_asked(
        &mut self,
        steps: Vec<HierarchyStep>,
    ) -> Vec<(HierarchyStep, Option<TypeHierarchyItem>)> {
        let mut questions = Vec::new();
        for step in steps {
            let item = match &step {
                HierarchyStep::Outline(file) => {
                    self.files.insert(file.clone(), None);
                    None
                }
                HierarchyStep::Prepare(file, position) => {
                    self.items.insert((file.clone(), *position), None);
                    None
                }
                HierarchyStep::Supers(key) | HierarchyStep::Subs(key) => {
                    let Some(Some(item)) = self.items.get(key).cloned() else {
                        continue;
                    };
                    match step {
                        HierarchyStep::Supers(_) => self.supertypes.insert(key.clone(), None),
                        _ => self.subtypes.insert(key.clone(), None),
                    };
                    Some(item)
                }
            };
            questions.push((step, item));
        }

        questions
    }

    /// Забывает вопрос `step`, если ответа на него нет: его зададут снова.
    pub fn forget_step(&mut self, step: &HierarchyStep) {
        match step {
            HierarchyStep::Outline(file) => {
                if matches!(self.files.get(file), Some(None)) {
                    self.files.remove(file);
                }
            }
            HierarchyStep::Prepare(file, position) => {
                let key = (file.clone(), *position);
                if matches!(self.items.get(&key), Some(None)) {
                    self.items.remove(&key);
                }
            }
            HierarchyStep::Supers(key) => {
                if matches!(self.supertypes.get(key), Some(None)) {
                    self.supertypes.remove(key);
                }
            }
            HierarchyStep::Subs(key) => {
                if matches!(self.subtypes.get(key), Some(None)) {
                    self.subtypes.remove(key);
                }
            }
        }
    }

    /// Забывает все вопросы без ответа: их зададут снова.
    pub fn forget_unanswered(&mut self) {
        self.files.retain(|_, answer| answer.is_some());
        self.items.retain(|_, answer| answer.is_some());
        self.supertypes.retain(|_, answer| answer.is_some());
        self.subtypes.retain(|_, answer| answer.is_some());
    }

    /// Забывает всё, что известно о типах файла `file`.
    pub fn forget_file(&mut self, file: &Path) {
        self.files.remove(file);
        self.items.retain(|(type_file, _), _| type_file != file);
        self.supertypes
            .retain(|(type_file, _), _| type_file != file);
        self.subtypes.retain(|(type_file, _), _| type_file != file);
    }

    /// Файлы `paths` изменились на диске; при `are_events_lost` события потеряны, и измениться
    /// могло что угодно. Забывает типы изменившихся файлов, кроме открытых (`is_open`), а если
    /// такие были - и всю иерархию. Возвращает, было ли что забыть.
    pub fn forget_changed(
        &mut self,
        paths: &[PathBuf],
        are_events_lost: bool,
        is_open: impl Fn(&Path) -> bool,
    ) -> bool {
        let hierarchy = self;
        let changed_files: Vec<PathBuf> = match are_events_lost {
            true => hierarchy.files.keys().cloned().collect(),
            false => paths.to_vec(),
        };
        let forgotten_count = (changed_files.iter())
            .filter(|path| !is_open(path))
            .filter(|path| hierarchy.files.remove(*path).is_some())
            .count();
        if forgotten_count == 0 {
            return false;
        }
        hierarchy.items.clear();
        hierarchy.supertypes.clear();
        hierarchy.subtypes.clear();

        true
    }
}
