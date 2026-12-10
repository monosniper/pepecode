//! Иерархия типов от языкового сервера ради знаков у методов: типы файлов с методами
//! (`textDocument/documentSymbol`), родители и наследники классов (`prepareTypeHierarchy`,
//! `typeHierarchy/supertypes`, `typeHierarchy/subtypes`). Сервер без `typeHierarchyProvider`
//! не спрашивается: знаков нет.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

use lsp_types::{
    DocumentSymbol, DocumentSymbolParams, DocumentSymbolResponse, PartialResultParams, Position,
    SymbolKind, TextDocumentIdentifier, TextDocumentPositionParams, TypeHierarchyItem,
    TypeHierarchyPrepareParams, TypeHierarchySubtypesParams, TypeHierarchySupertypesParams,
    WorkDoneProgressParams,
    request::{
        DocumentSymbolRequest, TypeHierarchyPrepare, TypeHierarchySubtypes, TypeHierarchySupertypes,
    },
};
use pepe_core::Cursor;
use serde_json::Value;

use crate::{
    app::App,
    lsp::{
        self,
        language_servers::{PendingRequest, Service},
    },
};

/// Глубже стольких звеньев иерархия не проходится: защита от петли.
pub(super) const DEPTH: usize = 32;

/// Тип в ответе сервера: файл и место имени (строка и позиция в единицах UTF-16).
pub(crate) type TypeKey = (PathBuf, Cursor);

/// Виды частей структуры файла: типы с методами и методы.
const TYPES: [SymbolKind; 2] = [SymbolKind::CLASS, SymbolKind::INTERFACE];
const METHODS: [SymbolKind; 3] = [
    SymbolKind::METHOD,
    SymbolKind::CONSTRUCTOR,
    SymbolKind::FUNCTION,
];

/// Тип файла из структуры от сервера: имя, вид, место от начала до конца, место имени и методы
/// с местами имён. Места - в единицах UTF-16.
#[derive(Debug, PartialEq)]
pub(crate) struct Type {
    pub(crate) name: String,
    pub(crate) kind: SymbolKind,
    pub(crate) range: (Cursor, Cursor),
    pub(crate) at: Cursor,
    pub(crate) methods: Vec<(String, Cursor)>,
}

impl Type {
    /// Место имени метода `name`.
    pub(super) fn method(&self, name: &str) -> Option<Cursor> {
        let (_, at) = self.methods.iter().find(|(known, _)| known == name)?;

        Some(*at)
    }
}

/// Типы с методами из ответа `result` на `documentSymbol`. Плоский список (`SymbolInformation`)
/// не подчиняет методы типам: из него типов нет.
pub(crate) fn types(result: Option<&DocumentSymbolResponse>) -> Vec<Type> {
    let mut found = Vec::new();
    if let Some(DocumentSymbolResponse::Nested(tree)) = result {
        collect(tree, &mut found);
    }

    found
}

fn collect(symbols: &[DocumentSymbol], found: &mut Vec<Type>) {
    for symbol in symbols {
        let children = symbol.children.as_deref().unwrap_or_default();
        if TYPES.contains(&symbol.kind) {
            let methods = (children.iter())
                .filter(|child| METHODS.contains(&child.kind))
                .map(|method| (bare(&method.name), lsp::point(method.selection_range.start)));
            found.push(Type {
                name: symbol.name.clone(),
                kind: symbol.kind,
                range: (lsp::point(symbol.range.start), lsp::point(symbol.range.end)),
                at: lsp::point(symbol.selection_range.start),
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

/// Вопрос серверу об иерархии типов.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Step {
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
pub(super) fn want(steps: &mut Vec<Step>, step: Step) {
    if !steps.contains(&step) {
        steps.push(step);
    }
}

/// Что известно об иерархии типов; `None` - вопрос задан, ответа ещё нет.
#[derive(Default)]
pub(crate) struct Hierarchy {
    /// Типы файлов: у вкладок - из ответа о структуре для хлебных крошек, у остальных - свой
    /// вопрос.
    pub(crate) files: HashMap<PathBuf, Option<Vec<Type>>>,
    /// Элементы сервера: классов вкладок - по месту имени из структуры, родителей и
    /// наследников - из ответов о них.
    pub(crate) items: BTreeMap<TypeKey, Option<TypeHierarchyItem>>,
    pub(crate) supers: BTreeMap<TypeKey, Option<Vec<TypeKey>>>,
    pub(crate) subs: BTreeMap<TypeKey, Option<Vec<TypeKey>>>,
}

impl Hierarchy {
    /// Наследники (`down`) или родители типа `key`; не известны - в `steps` встаёт вопрос.
    pub(super) fn linked(&self, key: &TypeKey, down: bool, steps: &mut Vec<Step>) -> &[TypeKey] {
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
    pub(super) fn type_of(&self, key: &TypeKey, steps: &mut Vec<Step>) -> Option<&Type> {
        let Some(types) = self.files.get(&key.0) else {
            want(steps, Step::Outline(key.0.clone()));
            return None;
        };

        (types.as_ref()?.iter().rev())
            .find(|known| known.range.0 <= key.1 && key.1 <= known.range.1)
    }

    /// Тип `key` - интерфейс.
    pub(super) fn interface(&self, key: &TypeKey) -> bool {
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

    /// Задаёт серверу `service` вопросы `steps` и отмечает их заданными.
    pub(super) fn ask(&mut self, service: &mut Service, steps: Vec<Step>) {
        for step in steps {
            let work = WorkDoneProgressParams::default();
            let partial = PartialResultParams::default();
            let server = &mut service.server;
            let id = match &step {
                Step::Outline(file) => {
                    self.files.insert(file.clone(), None);
                    server.request::<DocumentSymbolRequest>(DocumentSymbolParams {
                        text_document: document(file),
                        work_done_progress_params: work,
                        partial_result_params: partial,
                    })
                }
                Step::Prepare(file, at) => {
                    self.items.insert((file.clone(), *at), None);
                    let position = Position::new(at.line as u32, at.column as u32);
                    server.request::<TypeHierarchyPrepare>(TypeHierarchyPrepareParams {
                        text_document_position_params: TextDocumentPositionParams::new(
                            document(file),
                            position,
                        ),
                        work_done_progress_params: work,
                    })
                }
                Step::Supers(key) | Step::Subs(key) => {
                    let Some(Some(item)) = self.items.get(key).cloned() else {
                        continue;
                    };
                    match step {
                        Step::Supers(_) => {
                            self.supers.insert(key.clone(), None);
                            server.request::<TypeHierarchySupertypes>(
                                TypeHierarchySupertypesParams {
                                    item,
                                    work_done_progress_params: work,
                                    partial_result_params: partial,
                                },
                            )
                        }
                        _ => {
                            self.subs.insert(key.clone(), None);
                            server.request::<TypeHierarchySubtypes>(TypeHierarchySubtypesParams {
                                item,
                                work_done_progress_params: work,
                                partial_result_params: partial,
                            })
                        }
                    }
                }
            };
            service.asked.insert(id, PendingRequest::Hierarchy(step));
        }
    }

    /// Вопросы без ответа забываются: их зададут снова.
    pub(crate) fn forget_unanswered(&mut self) {
        self.files.retain(|_, known| known.is_some());
        self.items.retain(|_, known| known.is_some());
        self.supers.retain(|_, known| known.is_some());
        self.subs.retain(|_, known| known.is_some());
    }

    /// Всё известное о типах файла `file` забывается.
    pub(crate) fn forget_file(&mut self, file: &Path) {
        self.files.remove(file);
        self.items.retain(|(known, _), _| known != file);
        self.supers.retain(|(known, _), _| known != file);
        self.subs.retain(|(known, _), _| known != file);
    }
}

fn document(file: &Path) -> TextDocumentIdentifier {
    TextDocumentIdentifier::new(lsp::uri(file))
}

impl App {
    /// Ответ `result` сервера на вопрос `step` об иерархии; ошибка - пустой ответ. Знаки всех
    /// вкладок пересчитываются, недостающее спрашивается.
    pub(crate) fn answered_hierarchy(&mut self, step: Step, result: Value) {
        let known = &mut self.lang.defs.hierarchy;
        match step {
            Step::Outline(file) => {
                let answer = lsp::parse::<DocumentSymbolRequest>(result).flatten();
                known.files.insert(file, Some(types(answer.as_ref())));
            }
            Step::Prepare(file, at) => {
                let answer = lsp::parse::<TypeHierarchyPrepare>(result).flatten();
                let key = (file, at);
                match answer.and_then(|items| items.into_iter().next()) {
                    Some(item) => {
                        known.items.insert(key, Some(item));
                    }
                    // Для сервера здесь не тип: ни родителей, ни наследников.
                    None => {
                        known.supers.insert(key.clone(), Some(Vec::new()));
                        known.subs.insert(key, Some(Vec::new()));
                    }
                }
            }
            Step::Supers(key) => {
                let answer = lsp::parse::<TypeHierarchySupertypes>(result).flatten();
                let linked = known.remember(answer);
                known.supers.insert(key, Some(linked));
            }
            Step::Subs(key) => {
                let answer = lsp::parse::<TypeHierarchySubtypes>(result).flatten();
                let linked = known.remember(answer);
                known.subs.insert(key, Some(linked));
            }
        }
        self.resolve_tabs();
    }

    /// Структура текста вкладки `file` от сервера: о родителях и наследниках её классов
    /// спрашивается заново.
    pub(crate) fn tab_outlined(&mut self, file: PathBuf, found: Vec<Type>) {
        let known = &mut self.lang.defs.hierarchy;
        known.forget_file(&file);
        known.files.insert(file.clone(), Some(found));
        self.resolve(&file);
    }

    /// Пересчитывает знаки у методов вкладки `path` по тому, что известно об иерархии, и
    /// спрашивает готовый сервер о недостающем.
    pub(crate) fn resolve(&mut self, path: &Path) {
        let Some(index) = self.tabs.index_of(path) else {
            return;
        };
        let root = self.files.tree().root().to_owned();
        let steps = self.lang.raise(path, &root);
        self.redraw();
        let Some(language) = self.language(index) else {
            return;
        };
        if !self.tabs[index].buffer().is_supported() {
            return;
        }
        let service = self.lsp.ready(language, true);
        if let Some(service) = service.filter(|service| service.abilities.hierarchy) {
            self.lang.defs.hierarchy.ask(service, steps);
        }
    }

    /// Знаки у методов всех вкладок пересчитываются.
    pub(crate) fn resolve_tabs(&mut self) {
        let open: Vec<PathBuf> = (self.tabs.iter())
            .map(|editor| editor.buffer().path().to_owned())
            .collect();
        open.iter().for_each(|path| self.resolve(path));
    }

    /// Файлы `paths` изменились на диске: их типы и вся иерархия забываются, вкладки
    /// спрашивают заново. Типы вкладок - из их текста, о нём спросят после перечитывания.
    pub(crate) fn forget_hierarchy<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) {
        let known = &mut self.lang.defs.hierarchy;
        let tabs = &self.tabs;
        let stale = (paths.into_iter())
            .filter(|path| tabs.index_of(path).is_none())
            .filter(|path| known.files.remove(*path).is_some())
            .count();
        if stale == 0 {
            return;
        }
        known.items.clear();
        known.supers.clear();
        known.subs.clear();
        self.resolve_tabs();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::{Event, LspEvent};
    use crate::lsp::language_servers::ServerCapabilities;
    use serde_json::json;
    use std::sync::mpsc::Receiver;

    /// Тип подставного сервера: файл от корня проекта, имя, интерфейс ли, методы со строками,
    /// имена родителей и прямых наследников. Тип объявлен на строке 1 с символа 6 и тянется
    /// до строки 30, метод - с символа 4 своей строки.
    pub(crate) struct Fake {
        pub(crate) file: &'static str,
        pub(crate) name: &'static str,
        pub(crate) interface: bool,
        pub(crate) methods: &'static [(&'static str, usize)],
        pub(crate) supers: &'static [&'static str],
        pub(crate) subs: &'static [&'static str],
    }

    fn range(line: usize, column: usize, last: usize) -> Value {
        json!({"start": {"line": line, "character": column},
            "end": {"line": last, "character": column + 1}})
    }

    fn kind(fake: &Fake) -> u32 {
        match fake.interface {
            true => 11,
            false => 5,
        }
    }

    /// Элемент иерархии типа `name`.
    fn item(root: &Path, types: &[Fake], name: &str) -> Value {
        let fake = types.iter().find(|fake| fake.name == name).unwrap();
        let uri = lsp::uri(&root.join(fake.file));

        json!({"name": fake.name, "kind": kind(fake), "uri": uri.as_str(),
            "range": range(1, 0, 30), "selectionRange": range(1, 6, 1)})
    }

    /// Структура файла `file`: его типы с методами.
    fn outline(root: &Path, types: &[Fake], file: &Path) -> Value {
        let own = types.iter().filter(|fake| root.join(fake.file) == file);
        let symbols: Vec<Value> = own
            .map(|fake| {
                let methods: Vec<Value> = (fake.methods.iter())
                    .map(|&(name, line)| {
                        json!({"name": format!("{name}()"), "kind": 6,
                            "range": range(line, 4, line), "selectionRange": range(line, 4, line)})
                    })
                    .collect();

                json!({"name": fake.name, "kind": kind(fake), "range": range(1, 0, 30),
                    "selectionRange": range(1, 6, 1), "children": methods})
            })
            .collect();

        Value::Array(symbols)
    }

    /// Ответ подставного сервера с типами `types` проекта `root` на вопрос `step`.
    fn answer(root: &Path, types: &[Fake], step: &Step) -> Value {
        let named = |key: &TypeKey| {
            (types.iter()).find(|fake| root.join(fake.file) == key.0 && key.1.line == 1)
        };
        let items = |names: &[&str]| {
            Value::Array(names.iter().map(|name| item(root, types, name)).collect())
        };
        match step {
            Step::Outline(file) => outline(root, types, file),
            Step::Prepare(file, at) => match named(&(file.clone(), *at)) {
                Some(fake) => items(&[fake.name]),
                None => Value::Null,
            },
            Step::Supers(key) => named(key).map_or(Value::Null, |fake| items(fake.supers)),
            Step::Subs(key) => named(key).map_or(Value::Null, |fake| items(fake.subs)),
        }
    }

    /// Отвечает за сервер `command` на вопросы о структуре и иерархии, пока они задаются;
    /// ответы из кэша приходят событиями `events`.
    pub(crate) fn serve(
        (app, events): (&mut App, &Receiver<Event>),
        command: &lsp::Program,
        root: &Path,
        types: &[Fake],
    ) {
        for _ in 0..1000 {
            for event in events.try_iter() {
                if let Event::Lsp(LspEvent::Reply(id, message)) = event {
                    app.server_replied(id, message);
                }
            }
            let service = app.lsp.service(command).unwrap();
            let asked = (service.asked.iter()).find_map(|(id, asked)| match asked {
                PendingRequest::Hierarchy(step) => Some((*id, answer(root, types, step))),
                PendingRequest::Symbols(file, _) => Some((*id, outline(root, types, file))),
                _ => None,
            });
            let Some((id, result)) = asked else {
                return;
            };
            let server = service.server.id;
            app.server_replied(server, json!({"id": id, "result": result}));
        }
        panic!("вопросы не кончаются");
    }

    /// Вкладка `C.php` в проекте - её каталоге - и готовый сервер PHP с возможностями
    /// `abilities`, которому вкладка уже сообщена.
    fn tab(abilities: ServerCapabilities) -> (App, Receiver<Event>, lsp::Program, PathBuf) {
        let (mut app, events) = crate::app::tests::with_tab("C.php", "<?php\n");
        let root = app.tabs[0].buffer().path().parent().unwrap().to_owned();
        app.files.open_project(root.clone());
        let command = crate::lsp::language_servers::tests::serving(&mut app, abilities);
        app.sync_server(0);

        (app, events, command, root)
    }

    pub(crate) fn abilities() -> ServerCapabilities {
        ServerCapabilities {
            symbols: true,
            hierarchy: true,
            ..ServerCapabilities::default()
        }
    }

    /// `C extends B implements I`, `B extends A`; наследники `C` - `D` (у него свой `E`) и `F`.
    const TYPES: &[Fake] = &[
        Fake {
            file: "C.php",
            name: "C",
            interface: false,
            methods: &[("run", 3), ("stop", 4), ("own", 5)],
            supers: &["B", "I"],
            subs: &["D", "F"],
        },
        Fake {
            file: "B.php",
            name: "B",
            interface: false,
            methods: &[("stop", 5)],
            supers: &["A"],
            subs: &[],
        },
        Fake {
            file: "A.php",
            name: "A",
            interface: false,
            methods: &[("run", 6)],
            supers: &[],
            subs: &[],
        },
        Fake {
            file: "I.php",
            name: "I",
            interface: true,
            methods: &[("stop", 2), ("run", 3)],
            supers: &[],
            subs: &[],
        },
        Fake {
            file: "D.php",
            name: "D",
            interface: false,
            methods: &[("own", 3), ("run", 4)],
            supers: &["C"],
            subs: &["E"],
        },
        Fake {
            file: "E.php",
            name: "E",
            interface: false,
            methods: &[("run", 2)],
            supers: &["D"],
            subs: &[],
        },
        Fake {
            file: "F.php",
            name: "F",
            interface: false,
            methods: &[("other", 2)],
            supers: &["C"],
            subs: &[],
        },
    ];

    fn at(line: usize) -> Cursor {
        Cursor { line, column: 4 }
    }

    #[test]
    fn signs_come_from_the_type_hierarchy_of_the_server() {
        let (mut app, events, command, root) = tab(abilities());
        let file = root.join("C.php");
        serve((&mut app, &events), &command, &root, TYPES);
        let facts = &app.lang.text_facts[&file];
        let signs: Vec<_> = (facts.method_signs.iter())
            .map(|sign| (sign.line, sign.up, sign.inherited, sign.tip.to_string()))
            .collect();
        let run = "Переопределяет A::run; Реализует I::run; Переопределён в 2 классах";
        let stop = "Переопределяет B::stop; Реализует I::stop";
        let own = crate::text::Phrase::OverriddenIn(1).to_string();
        assert_eq!(
            signs,
            [
                (3, true, true, run.to_owned()),
                (4, true, true, stop.to_owned()),
                (5, false, true, own),
            ]
        );
        let targets = |line: usize| facts.method_marks[line].targets.clone();
        let place = |name: &str, line| (root.join(name), at(line));
        assert_eq!(
            targets(0),
            [
                place("A.php", 6),
                place("I.php", 3),
                place("D.php", 4),
                place("E.php", 2)
            ]
        );
        assert_eq!(targets(1), [place("B.php", 5), place("I.php", 2)]);
        assert_eq!(targets(2), [place("D.php", 3)]);
    }

    #[test]
    fn interface_only_sign_stays_green() {
        let types = &[
            Fake {
                file: "C.php",
                name: "C",
                interface: false,
                methods: &[("run", 3)],
                supers: &["I"],
                subs: &[],
            },
            Fake {
                file: "I.php",
                name: "I",
                interface: true,
                methods: &[("run", 2)],
                supers: &[],
                subs: &[],
            },
        ];
        let (mut app, events, command, root) = tab(abilities());
        serve((&mut app, &events), &command, &root, types);
        let sign = &app.lang.text_facts[&root.join("C.php")].method_signs[0];
        assert!(sign.up && !sign.inherited);
        assert_eq!(*sign.tip, *"Реализует I::run");
    }

    #[test]
    fn heirs_in_libraries_and_in_the_same_file_are_left_out() {
        let types = &[
            Fake {
                file: "C.php",
                name: "C",
                interface: false,
                methods: &[("run", 3)],
                supers: &[],
                subs: &["L", "D"],
            },
            Fake {
                file: "vendor/x/L.php",
                name: "L",
                interface: false,
                methods: &[("run", 2)],
                supers: &["C"],
                subs: &[],
            },
            Fake {
                file: "D.php",
                name: "D",
                interface: false,
                methods: &[("run", 2)],
                supers: &["C"],
                subs: &[],
            },
        ];
        let (mut app, events, command, root) = tab(abilities());
        let file = root.join("C.php");
        serve((&mut app, &events), &command, &root, types);
        // Наследник в файле самого класса, ниже него.
        let key = (file.clone(), Cursor { line: 1, column: 6 });
        let mut subs = app.lang.defs.hierarchy.subs[&key].clone().unwrap();
        subs.push((
            file.clone(),
            Cursor {
                line: 20,
                column: 6,
            },
        ));
        app.lang.defs.hierarchy.subs.insert(key, Some(subs));
        app.resolve(&file);
        let facts = &app.lang.text_facts[&file];
        assert_eq!(facts.method_marks[0].targets, [(root.join("D.php"), at(2))]);
    }

    #[test]
    fn server_without_type_hierarchy_is_not_asked_and_gives_no_signs() {
        let bare = ServerCapabilities {
            symbols: true,
            ..ServerCapabilities::default()
        };
        let (mut app, events, command, root) = tab(bare);
        serve((&mut app, &events), &command, &root, TYPES);
        let service = app.lsp.service(&command).unwrap();
        assert!(app.lang.defs.hierarchy.items.is_empty() && service.asked.is_empty());
        assert!(
            app.lang.text_facts[&root.join("C.php")]
                .method_signs
                .is_empty()
        );
    }

    #[test]
    fn click_on_an_override_goes_to_the_ancestor_method_and_on_heirs_lists_them() {
        let (mut app, events, command, root) = tab(abilities());
        let file = root.join("C.php");
        serve((&mut app, &events), &command, &root, TYPES);
        std::fs::create_dir_all(&root).unwrap();
        let b = root.join("B.php");
        std::fs::write(&b, "<?php\nclass B\n{\n\n\n    function stop() {}\n}\n").unwrap();
        let buffer = pepe_core::Buffer::open(&b).unwrap();
        app.tabs.push(pepe_core::Editor::new(buffer));
        let mut mark = app.lang.text_facts[&file].method_marks[1].clone();
        mark.targets.truncate(1);
        app.go_to_marked(mark, None);
        assert_eq!(app.tabs.shown_path(), Some(b.as_path()));
        assert_eq!(app.tabs.shown().unwrap().cursor(), at(5));
        app.switch_tab(0);
        app.split.screen = Some(crate::editor::layout::Screen {
            width: 1000,
            height: 700,
            factor: 1.0,
            maximized: false,
        });
        let mark = app.lang.text_facts[&file].method_marks[2].clone();
        let mut heirs = mark.clone();
        heirs.targets.push((root.join("E.php"), at(2)));
        app.go_to_marked(heirs, Some((10.0, 10.0)));
        let menu = app.chrome.menu().expect("список наследников");
        let crate::chrome::menu::Kind::Places { places, method, .. } = &menu.kind else {
            panic!("не список мест");
        };
        assert_eq!(places.len(), 2);
        assert_eq!(
            *method,
            crate::lsp::language_servers::Places::Implementation
        );
    }

    #[test]
    fn changed_parent_file_on_disk_is_asked_again() {
        let (mut app, events, command, root) = tab(abilities());
        let file = root.join("C.php");
        serve((&mut app, &events), &command, &root, TYPES);
        app.forget_hierarchy([root.join("Other.php").as_path()]);
        assert!(!app.lang.defs.hierarchy.items.is_empty());
        let mut changed: Vec<Fake> = Vec::new();
        for fake in TYPES {
            let methods: &'static [(&str, usize)] = match fake.name {
                "B" => &[("stop", 5), ("run", 9)],
                _ => fake.methods,
            };
            changed.push(Fake { methods, ..*fake });
        }
        app.forget_hierarchy([root.join("B.php").as_path()]);
        serve((&mut app, &events), &command, &root, &changed);
        let targets = &app.lang.text_facts[&file].method_marks[0].targets;
        assert_eq!(targets[0], (root.join("B.php"), at(9)));
        let sign = &app.lang.text_facts[&file].method_signs[0];
        assert!(sign.tip.starts_with("Переопределяет B::run;"));
    }
}
