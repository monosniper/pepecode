//! Иерархия типов от языкового сервера ради знаков у методов: типы файлов с методами
//! (`textDocument/documentSymbol`), родители и наследники классов (`prepareTypeHierarchy`,
//! `typeHierarchy/supertypes`, `typeHierarchy/subtypes`). Сервер без `typeHierarchyProvider`
//! не спрашивается: знаков нет.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

use lsp_types::{
    SymbolKind, TypeHierarchyItem,
    request::{
        DocumentSymbolRequest, TypeHierarchyPrepare, TypeHierarchySubtypes, TypeHierarchySupertypes,
    },
};
use pepe_core::Cursor;
use serde_json::Value;

use crate::app::Fx;
use crate::lang::nav::msg::Type;
use crate::lsp::{
    self,
    language_servers::Servers,
    msg::{Kind, Question, ServersMsg},
};

/// Глубже стольких звеньев иерархия не проходится: защита от петли.
pub(crate) const DEPTH: usize = 32;

/// Тип в ответе сервера: файл и место имени (строка и позиция в единицах UTF-16).
pub(crate) type TypeKey = (PathBuf, Cursor);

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
pub(crate) fn want(steps: &mut Vec<Step>, step: Step) {
    if !steps.contains(&step) {
        steps.push(step);
    }
}

/// Что известно об иерархии типов; `None` - вопрос задан, ответа ещё нет.
#[derive(Debug, Default)]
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

impl crate::lang::nav::Nav {
    /// Ответ `result` сервера на вопрос `step` об иерархии (C14 шаг 5); ошибка - пустой ответ.
    pub(in crate::lang::nav) fn hierarchy_answered(&mut self, step: Step, result: Value) {
        let known = &mut self.defs.hierarchy;
        match step {
            Step::Outline(file) => {
                let answer = lsp::parse::<DocumentSymbolRequest>(result).flatten();
                known.files.insert(file, Some(Type::all(answer.as_ref())));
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
    }

    /// Структура текста `revision` файла `file` от сервера (C14 шаг 1): копии нет или она
    /// новее - отброшена; иначе о родителях и наследниках его классов спросят заново.
    pub(in crate::lang::nav) fn outlined(
        &mut self,
        file: PathBuf,
        revision: u64,
        found: Vec<Type>,
        fx: &mut Fx<Self>,
    ) {
        if !(self.docs.get(&file)).is_some_and(|held| held.doc.revision <= revision) {
            return;
        }
        let known = &mut self.defs.hierarchy;
        known.forget_file(&file);
        known.files.insert(file.clone(), Some(found));
        self.resolve(&file, fx);
    }

    /// Знаки у методов текста `path` по тому, что известно об иерархии, и вопросы серверу о
    /// недостающем (C14 шаги 2, 3): язык есть и текст поддержан - по вопросу на шаг с правом
    /// второго ответа (свежий после ответа из кэша); сервер, не готовый к иерархии, отказывает -
    /// шаг спросят снова.
    fn resolve(&mut self, path: &Path, fx: &mut Fx<Self>) {
        if !self.docs.contains_key(path) {
            return;
        }
        let root = self.root.clone().unwrap_or_else(|| Path::new("").into());
        let steps = self.raise(path, &root);
        fx.redraw();
        let Some(held) = self.docs.get(path) else {
            return;
        };
        let Some(language) = held.doc.parsed_as().filter(|_| held.doc.supported) else {
            return;
        };
        let text = held.doc.snapshot.clone();
        for (step, item) in self.defs.hierarchy.asked(steps) {
            let item = item.and_then(|item| serde_json::to_value(item).ok());
            let kind = Kind::Hierarchy(step.clone(), item.unwrap_or_default());
            let question =
                Question::of(text.clone(), language, kind, Cursor { line: 0, column: 0 });
            let (ticket, asker) = fx.ask::<Servers>();
            let (second, fresh) = fx.ask::<Servers>();
            fx.to(ServersMsg::Ask {
                question: Box::new(question),
                scan: true,
                asker,
                fresh: Some(fresh),
            });
            let asked = |fresh| crate::lang::nav::Asked::Step(step.clone(), fresh);
            self.asked.wait(ticket, asked(false));
            self.asked.wait(second, asked(true));
        }
    }

    /// Знаки у методов всех текстов заново (C14 шаги 4, 5, 7).
    pub(in crate::lang::nav) fn resolve_all(&mut self, fx: &mut Fx<Self>) {
        let mut open: Vec<PathBuf> = self.docs.keys().cloned().collect();
        open.sort();
        open.iter().for_each(|path| self.resolve(path, fx));
    }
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

    /// Вопросы `steps` отмечены заданными; у вопросов о родителях и наследниках - элемент
    /// иерархии типа, без известного элемента вопрос пропускается.
    pub(super) fn asked(&mut self, steps: Vec<Step>) -> Vec<(Step, Option<TypeHierarchyItem>)> {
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
    pub(in crate::lang::nav) fn unask(&mut self, step: &Step) {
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::App;
    use crate::app::{Event, LspEvent};
    use crate::lang::nav::msg::NavMsg;
    use crate::lsp::language_servers::{PendingRequest, ServerCapabilities};
    use serde_json::json;
    use std::sync::mpsc::Receiver;

    fn nav(app: &App) -> &crate::lang::nav::Nav {
        crate::app::component::Has::part(&app.parts)
    }

    /// Тип подставного сервера: файл от корня проекта, имя, строка объявления, интерфейс ли,
    /// методы со строками, имена родителей и прямых наследников. Тип объявлен на своей строке с
    /// символа 6 и тянется на 30 строк, метод - с символа 4 своей строки.
    pub(crate) struct Fake {
        pub(crate) file: &'static str,
        pub(crate) name: &'static str,
        pub(crate) line: usize,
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

        let line = fake.line;

        json!({"name": fake.name, "kind": kind(fake), "uri": uri.as_str(),
            "range": range(line, 0, line + 29), "selectionRange": range(line, 6, line)})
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

                let line = fake.line;

                json!({"name": fake.name, "kind": kind(fake), "range": range(line, 0, line + 29),
                    "selectionRange": range(line, 6, line), "children": methods})
            })
            .collect();

        Value::Array(symbols)
    }

    /// Ответ подставного сервера с типами `types` проекта `root` на вопрос `step`.
    fn answer(root: &Path, types: &[Fake], step: &Step) -> Value {
        let named = |key: &TypeKey| {
            (types.iter()).find(|fake| root.join(fake.file) == key.0 && key.1.line == fake.line)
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
            let service = app.parts.lsp.service(command).unwrap();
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
        text_tab("<?php\n", abilities)
    }

    /// Вкладка `C.php` с текстом `text`, как у `tab`.
    fn text_tab(
        text: &str,
        abilities: ServerCapabilities,
    ) -> (App, Receiver<Event>, lsp::Program, PathBuf) {
        let (mut app, events) = crate::app::tests::with_tab("C.php", text);
        let root = app.parts.texts[&app.parts.panes[0]]
            .buffer()
            .path()
            .parent()
            .unwrap()
            .to_owned();
        app.parts.files.open_project(root.clone());
        let command = crate::lsp::language_servers::tests::serving(&mut app, abilities);
        crate::app::tests::opened(&mut app, 0);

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
            line: 1,
            interface: false,
            methods: &[("run", 3), ("stop", 4), ("own", 5)],
            supers: &["B", "I"],
            subs: &["D", "F"],
        },
        Fake {
            file: "B.php",
            name: "B",
            line: 1,
            interface: false,
            methods: &[("stop", 5)],
            supers: &["A"],
            subs: &[],
        },
        Fake {
            file: "A.php",
            name: "A",
            line: 1,
            interface: false,
            methods: &[("run", 6)],
            supers: &[],
            subs: &[],
        },
        Fake {
            file: "I.php",
            name: "I",
            line: 1,
            interface: true,
            methods: &[("stop", 2), ("run", 3)],
            supers: &[],
            subs: &[],
        },
        Fake {
            file: "D.php",
            name: "D",
            line: 1,
            interface: false,
            methods: &[("own", 3), ("run", 4)],
            supers: &["C"],
            subs: &["E"],
        },
        Fake {
            file: "E.php",
            name: "E",
            line: 1,
            interface: false,
            methods: &[("run", 2)],
            supers: &["D"],
            subs: &[],
        },
        Fake {
            file: "F.php",
            name: "F",
            line: 1,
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
        let facts = &nav(&app).marks[&file];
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
    fn method_signs_below_an_inserted_line_follow_their_text() {
        let text = "<?php\nclass C extends B implements I\n{\n    function run() {}\n    \
                    function stop() {}\n    function own() {}\n}\n";
        let (mut app, events, command, root) = text_tab(text, abilities());
        let file = root.join("C.php");
        serve((&mut app, &events), &command, &root, TYPES);
        crate::app::tests::insert_line(&mut app);
        let decor = app.decor(crate::app::tests::tab(&app, 0));
        let signs: Vec<usize> = decor.method_signs.iter().map(|sign| sign.line).collect();
        assert_eq!(signs, vec![4, 5, 6]);
        assert_eq!(nav(&app).marks[&file].method_marks[0].line, 4);
    }

    #[test]
    fn interface_only_sign_stays_green() {
        let types = &[
            Fake {
                file: "C.php",
                name: "C",
                line: 1,
                interface: false,
                methods: &[("run", 3)],
                supers: &["I"],
                subs: &[],
            },
            Fake {
                file: "I.php",
                name: "I",
                line: 1,
                interface: true,
                methods: &[("run", 2)],
                supers: &[],
                subs: &[],
            },
        ];
        let (mut app, events, command, root) = tab(abilities());
        serve((&mut app, &events), &command, &root, types);
        let sign = &nav(&app).marks[&root.join("C.php")].method_signs[0];
        assert!(sign.up && !sign.inherited);
        assert_eq!(*sign.tip, *"Реализует I::run");
    }

    #[test]
    fn heirs_in_libraries_and_in_the_same_file_are_left_out() {
        let types = &[
            Fake {
                file: "C.php",
                name: "C",
                line: 1,
                interface: false,
                methods: &[("run", 3)],
                supers: &[],
                subs: &["L", "D", "Z"],
            },
            Fake {
                file: "vendor/x/L.php",
                name: "L",
                line: 1,
                interface: false,
                methods: &[("run", 2)],
                supers: &["C"],
                subs: &[],
            },
            Fake {
                file: "D.php",
                name: "D",
                line: 1,
                interface: false,
                methods: &[("run", 2)],
                supers: &["C"],
                subs: &[],
            },
            // Наследник в файле самого класса, ниже него.
            Fake {
                file: "C.php",
                name: "Z",
                line: 40,
                interface: false,
                methods: &[("run", 42)],
                supers: &["C"],
                subs: &[],
            },
        ];
        let (mut app, events, command, root) = tab(abilities());
        let file = root.join("C.php");
        serve((&mut app, &events), &command, &root, types);
        let facts = &nav(&app).marks[&file];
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
        let service = app.parts.lsp.service(&command).unwrap();
        assert!(nav(&app).defs.hierarchy.items.is_empty() && service.asked.is_empty());
        assert!(nav(&app).marks[&root.join("C.php")].method_signs.is_empty());
    }

    #[test]
    fn click_on_a_sign_goes_to_the_only_method_and_on_several_lists_them() {
        let (mut app, events, command, root) = tab(abilities());
        let file = root.join("C.php");
        serve((&mut app, &events), &command, &root, TYPES);
        std::fs::create_dir_all(&root).unwrap();
        let d = root.join("D.php");
        std::fs::write(&d, "<?php\nclass D\n{\n    function own() {}\n}\n").unwrap();
        let buffer = pepe_core::Buffer::open(&d).unwrap();
        crate::app::tests::add_tab(&mut app, pepe_core::Editor::new(buffer));
        crate::app::tests::switch(&mut app, 0);
        // `own` переопределён только в `D`: переход к нему.
        app.send(NavMsg::MarkClick { line: 5, at: None });
        assert_eq!(app.parts.panes.shown(), Some(d.as_path()));
        assert_eq!(app.parts.texts.shown().unwrap().cursor(), at(3));
        crate::app::tests::switch(&mut app, 0);
        crate::app::harness::window(crate::app::component::Screen {
            width: 1000,
            height: 700,
            factor: 1.0,
            maximized: false,
        });
        // `run` - у предка, интерфейса и двух наследников: список мест.
        app.send(NavMsg::MarkClick {
            line: 3,
            at: Some((10.0, 10.0)),
        });
        let menu = app.parts.popup.menu().expect("список мест");
        assert_eq!(menu.all.len(), 4);
        assert_eq!(
            menu.places,
            Some((
                crate::lsp::language_servers::Places::Definition,
                "run".into()
            ))
        );
        assert_eq!(nav(&app).marks[&file].method_marks[0].targets.len(), 4);
    }

    #[test]
    fn changed_parent_file_on_disk_is_asked_again() {
        let (mut app, events, command, root) = tab(abilities());
        let file = root.join("C.php");
        serve((&mut app, &events), &command, &root, TYPES);
        // Файл изменился на диске: событие слежки `Disk`, факт `DiskChanged` всем.
        let changed_on_disk = |path: PathBuf| crate::files::disk::msg::DiskMsg::Changes {
            changes: vec![crate::platform::Change {
                path,
                presence: false,
            }],
            lost: false,
        };
        app.send(changed_on_disk(root.join("Other.php")));
        assert!(!nav(&app).defs.hierarchy.items.is_empty());
        let mut changed: Vec<Fake> = Vec::new();
        for fake in TYPES {
            let methods: &'static [(&str, usize)] = match fake.name {
                "B" => &[("stop", 5), ("run", 9)],
                _ => fake.methods,
            };
            changed.push(Fake { methods, ..*fake });
        }
        app.send(changed_on_disk(root.join("B.php")));
        serve((&mut app, &events), &command, &root, &changed);
        let targets = &nav(&app).marks[&file].method_marks[0].targets;
        assert_eq!(targets[0], (root.join("B.php"), at(9)));
        let sign = &nav(&app).marks[&file].method_signs[0];
        assert!(sign.tip.starts_with("Переопределяет B::run;"));
    }
}
