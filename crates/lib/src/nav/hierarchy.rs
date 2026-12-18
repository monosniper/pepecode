//! Иерархия типов от языкового сервера ради знаков у методов: типы файлов с методами
//! (`textDocument/documentSymbol`), родители и наследники классов (`prepareTypeHierarchy`,
//! `typeHierarchy/supertypes`, `typeHierarchy/subtypes`).

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

use lsp_types::{DocumentSymbol, DocumentSymbolResponse, SymbolKind, TypeHierarchyItem};
use pepe_core::Cursor;

use crate::lsp;

/// Глубже стольких звеньев иерархия не проходится: защита от петли.
pub const DEPTH: usize = 32;

/// Тип в ответе сервера: файл и место имени (строка и позиция в единицах UTF-16).
pub type TypeKey = (PathBuf, Cursor);

/// Вопрос серверу об иерархии типов.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Типы файла с методами.
    Outline(PathBuf),
    /// Элемент иерархии класса вкладки по месту его имени.
    Prepare(PathBuf, Cursor),
    /// Родители типа.
    Supers(TypeKey),
    /// Прямые наследники типа.
    Subs(TypeKey),
}

/// Добавляет вопрос `step` в `steps`, если его там нет.
pub fn want(steps: &mut Vec<Step>, step: Step) {
    if !steps.contains(&step) {
        steps.push(step);
    }
}

/// Что известно об иерархии типов; `None` - вопрос задан, ответа ещё нет.
#[derive(Debug, Default)]
pub struct Hierarchy {
    /// Типы файлов: у вкладок - из ответа о структуре для хлебных крошек, у остальных - свой
    /// вопрос.
    pub files: HashMap<PathBuf, Option<Vec<Type>>>,
    /// Элементы сервера: классов вкладок - по месту имени из структуры, родителей и
    /// наследников - из ответов о них.
    pub items: BTreeMap<TypeKey, Option<TypeHierarchyItem>>,
    pub supers: BTreeMap<TypeKey, Option<Vec<TypeKey>>>,
    pub subs: BTreeMap<TypeKey, Option<Vec<TypeKey>>>,
}

/// Тип файла из структуры от сервера: имя, класс ли (иначе интерфейс), место от начала до конца,
/// место имени и методы с местами имён. Места - в единицах UTF-16.
#[derive(Debug, PartialEq)]
pub struct Type {
    pub name: String,
    pub class: bool,
    pub range: (Cursor, Cursor),
    pub at: Cursor,
    pub methods: Vec<(String, Cursor)>,
}

/// Виды частей структуры файла: типы с методами и методы.
const TYPES: [SymbolKind; 2] = [SymbolKind::CLASS, SymbolKind::INTERFACE];
const METHODS: [SymbolKind; 3] = [
    SymbolKind::METHOD,
    SymbolKind::CONSTRUCTOR,
    SymbolKind::FUNCTION,
];

impl Type {
    /// Типы с методами из ответа `result` на `documentSymbol`. Плоский список
    /// (`SymbolInformation`) не подчиняет методы типам: из него типов нет.
    pub fn all(result: Option<&DocumentSymbolResponse>) -> Vec<Type> {
        let mut found = Vec::new();
        if let Some(DocumentSymbolResponse::Nested(tree)) = result {
            collect(tree, &mut found);
        }

        found
    }

    /// Место имени метода `name`.
    pub fn method(&self, name: &str) -> Option<Cursor> {
        let (_, at) = self.methods.iter().find(|(known, _)| known == name)?;

        Some(*at)
    }
}

fn collect(symbols: &[DocumentSymbol], found: &mut Vec<Type>) {
    for symbol in symbols {
        let children = symbol.children.as_deref().unwrap_or_default();
        if TYPES.contains(&symbol.kind) {
            let methods = (children.iter())
                .filter(|child| METHODS.contains(&child.kind))
                .map(|method| {
                    (
                        bare(&method.name),
                        crate::lsp::point(method.selection_range.start),
                    )
                });
            found.push(Type {
                name: symbol.name.clone(),
                class: symbol.kind == SymbolKind::CLASS,
                range: (
                    crate::lsp::point(symbol.range.start),
                    crate::lsp::point(symbol.range.end),
                ),
                at: crate::lsp::point(symbol.selection_range.start),
                methods: methods.collect(),
            });
        }
        collect(children, found);
    }
}

/// Имя метода без списка параметров: часть серверов называет метод `run(x)`.
fn bare(name: &str) -> String {
    name.split('(').next().unwrap_or_default().trim().to_owned()
}

/// Ответ сервера о шаге иерархии: типы файла или элементы иерархии.
#[derive(Debug)]
pub enum Said {
    Outline(Vec<Type>),
    Items(Option<Vec<TypeHierarchyItem>>),
}

impl Hierarchy {
    /// Ответ `said` на вопрос `step`; ошибка - пустой ответ.
    pub fn answered(&mut self, step: Step, said: Said) {
        match (step, said) {
            (Step::Outline(file), Said::Outline(types)) => {
                self.files.insert(file, Some(types));
            }
            (Step::Prepare(file, at), Said::Items(answer)) => {
                let key = (file, at);
                match answer.and_then(|items| items.into_iter().next()) {
                    Some(item) => {
                        self.items.insert(key, Some(item));
                    }
                    // Для сервера здесь не тип: ни родителей, ни наследников.
                    None => {
                        self.supers.insert(key.clone(), Some(Vec::new()));
                        self.subs.insert(key, Some(Vec::new()));
                    }
                }
            }
            (Step::Supers(key), Said::Items(answer)) => {
                let linked = self.remember(answer);
                self.supers.insert(key, Some(linked));
            }
            (Step::Subs(key), Said::Items(answer)) => {
                let linked = self.remember(answer);
                self.subs.insert(key, Some(linked));
            }
            _ => {}
        }
    }

    /// Наследники (`down`) или родители типа `key`; не известны - в `steps` встаёт вопрос.
    pub fn linked(&self, key: &TypeKey, down: bool, steps: &mut Vec<Step>) -> &[TypeKey] {
        let links = match down {
            true => &self.subs,
            false => &self.supers,
        };
        if let Some(known) = links.get(key) {
            return known.as_deref().unwrap_or_default();
        }
        match self.items.get(key) {
            None => want(steps, Step::Prepare(key.0.clone(), key.1)),
            Some(None) => {}
            Some(Some(_)) if down => want(steps, Step::Subs(key.clone())),
            Some(Some(_)) => want(steps, Step::Supers(key.clone())),
        }

        &[]
    }

    /// Тип `key` в структуре его файла: самый внутренний тип, в котором лежит место имени.
    /// Структура не известна - в `steps` встаёт вопрос.
    pub fn type_of(&self, key: &TypeKey, steps: &mut Vec<Step>) -> Option<&Type> {
        let Some(types) = self.files.get(&key.0) else {
            want(steps, Step::Outline(key.0.clone()));
            return None;
        };

        (types.as_ref()?.iter().rev())
            .find(|known| known.range.0 <= key.1 && key.1 <= known.range.1)
    }

    /// Тип `key` - интерфейс.
    pub fn interface(&self, key: &TypeKey) -> bool {
        matches!(self.items.get(key), Some(Some(item)) if item.kind == SymbolKind::INTERFACE)
    }

    /// Запоминает элементы `items` из ответа сервера и возвращает их ключи.
    fn remember(&mut self, items: Option<Vec<TypeHierarchyItem>>) -> Vec<TypeKey> {
        let keys = items.into_iter().flatten().filter_map(|item| {
            let key = (
                lsp::path(item.uri.as_str())?,
                lsp::point(item.selection_range.start),
            );
            self.items.insert(key.clone(), Some(item));

            Some(key)
        });

        keys.collect()
    }

    /// Вопросы `steps` отмечены заданными; у вопросов о родителях и наследниках - элемент
    /// иерархии типа, без известного элемента вопрос пропускается.
    pub fn asked(&mut self, steps: Vec<Step>) -> Vec<(Step, Option<TypeHierarchyItem>)> {
        let mut asks = Vec::new();
        for step in steps {
            let item = match &step {
                Step::Outline(file) => {
                    self.files.insert(file.clone(), None);
                    None
                }
                Step::Prepare(file, at) => {
                    self.items.insert((file.clone(), *at), None);
                    None
                }
                Step::Supers(key) | Step::Subs(key) => {
                    let Some(Some(item)) = self.items.get(key).cloned() else {
                        continue;
                    };
                    match step {
                        Step::Supers(_) => self.supers.insert(key.clone(), None),
                        _ => self.subs.insert(key.clone(), None),
                    };
                    Some(item)
                }
            };
            asks.push((step, item));
        }

        asks
    }

    /// Вопрос `step` без ответа забыт: его зададут снова.
    pub fn unask(&mut self, step: &Step) {
        match step {
            Step::Outline(file) => {
                if matches!(self.files.get(file), Some(None)) {
                    self.files.remove(file);
                }
            }
            Step::Prepare(file, at) => {
                let key = (file.clone(), *at);
                if matches!(self.items.get(&key), Some(None)) {
                    self.items.remove(&key);
                }
            }
            Step::Supers(key) => {
                if matches!(self.supers.get(key), Some(None)) {
                    self.supers.remove(key);
                }
            }
            Step::Subs(key) => {
                if matches!(self.subs.get(key), Some(None)) {
                    self.subs.remove(key);
                }
            }
        }
    }

    /// Вопросы без ответа забываются: их зададут снова.
    pub fn forget_unanswered(&mut self) {
        self.files.retain(|_, known| known.is_some());
        self.items.retain(|_, known| known.is_some());
        self.supers.retain(|_, known| known.is_some());
        self.subs.retain(|_, known| known.is_some());
    }

    /// Всё известное о типах файла `file` забывается.
    pub fn forget_file(&mut self, file: &Path) {
        self.files.remove(file);
        self.items.retain(|(known, _), _| known != file);
        self.supers.retain(|(known, _), _| known != file);
        self.subs.retain(|(known, _), _| known != file);
    }

    /// Файлы `paths` изменились на диске, `lost` - события потеряны и изменилось что угодно:
    /// типы файлов, которые не открыты (`open`), и вся иерархия забываются; `true` - было что.
    pub fn forget_changed(
        &mut self,
        paths: &[PathBuf],
        lost: bool,
        open: impl Fn(&Path) -> bool,
    ) -> bool {
        let known = self;
        let declared: Vec<PathBuf> = match lost {
            true => known.files.keys().cloned().collect(),
            false => paths.to_vec(),
        };
        let stale = (declared.iter())
            .filter(|path| !open(path))
            .filter(|path| known.files.remove(*path).is_some())
            .count();
        if stale == 0 {
            return false;
        }
        known.items.clear();
        known.supers.clear();
        known.subs.clear();

        true
    }
}
