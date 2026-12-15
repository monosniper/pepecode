//! Тест-характеристика клавиатуры: что делает каждое нажатие в каждом состоянии окна.

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use pepe_core::{Command, Cursor, Entry};
    use pepe_ui::keys::{KeyName, Mods, Stroke};
    use serde_json::json;

    use crate::{
        app::{
            App,
            harness::{Harness, Order, Scene, fake::Replies},
            tests::deliver,
        },
        editor::texts::msg::ScrollAfter,
        files::disk::msg::{DiskCheck, DiskMsg},
        infra::{guard, util::TempDir},
        paint,
        search::{msg::SearchMsg, prompt::msg::Hit},
        session::msg::SessionMsg,
        viewers::{ViewKind, msg::ViewersMsg},
    };
    use pepe_lib::{
        keymap::pressed::{
            Pressed,
            press::{of, pressed},
        },
        viewers::archive::Listing,
    };

    /// Итоги нажатий: состояние, сочетание и то, что после него стало другим.
    const TODAY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/keymap/today.txt");

    /// Текст вкладки: три строки, курсор встаёт во вторую.
    const TEXT: &str = "alpha beta\nfoo bar foo\n    baz(1, 2);\n";

    /// Файлы проекта: каталог, тексты, картинка и архив.
    struct Fixture {
        dir: TempDir,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = TempDir::new("keys-today");
            std::fs::create_dir(dir.join("src")).unwrap();
            for (name, bytes) in [
                ("a.txt", TEXT.as_bytes()),
                ("b.txt", b"b\n".as_slice()),
                ("pic.png", b"png".as_slice()),
                ("arc.zip", b"zip".as_slice()),
            ] {
                std::fs::write(dir.join(name), bytes).unwrap();
            }

            Self { dir }
        }

        fn path(&self, name: &str) -> PathBuf {
            self.dir.join(name)
        }

        fn root(&self) -> &Path {
            &self.dir
        }
    }

    fn place(mut app: App, line: usize, column: usize) -> App {
        let cursor = Cursor { line, column };
        app.edit_shown(
            Command::Place {
                cursor,
                select: false,
            },
            ScrollAfter::Stay,
        );

        app
    }

    /// Нажатия по очереди, как с клавиатуры.
    fn typed(mut app: App, strokes: &[&str]) -> App {
        for stroke in strokes {
            deliver(&mut app, &pressed(stroke));
        }

        app
    }

    fn opened(mut app: App, fixture: &Fixture, name: &str) -> App {
        crate::app::tests::open_read(&mut app, ViewKind::read(&fixture.path(name), None).unwrap());

        app
    }

    /// Окно с вкладкой `a.txt`, курсор - во второй строке.
    fn editor(fixture: &Fixture) -> App {
        let (app, _events) = crate::app::tests::headless();

        place(opened(app, fixture, "a.txt"), 1, 4)
    }

    /// Окно с открытым проектом: дерево из каталога и двух файлов, вкладка `a.txt`.
    fn project(fixture: &Fixture) -> App {
        let (mut app, _events) = crate::app::tests::headless();
        app.send(crate::files::msg::FilesMsg::OpenProject(
            fixture.root().to_owned(),
        ));
        let entry = |name: &str, dir| Entry {
            name: name.into(),
            dir,
        };
        let entries = vec![
            entry("src", true),
            entry("a.txt", false),
            entry("b.txt", false),
        ];
        crate::app::tests::listed(&mut app, fixture.root(), entries);

        place(opened(app, fixture, "a.txt"), 1, 4)
    }

    fn recent(mut app: App) -> App {
        let recent = ["/r1", "/r2"].map(|root| (PathBuf::from(root), root[1..].to_owned()));
        app.project(SessionMsg::Recent(recent.into()));

        app
    }

    fn carets(fixture: &Fixture) -> App {
        let mut app = editor(fixture);
        app.edit_shown(Command::CaretLine(1), ScrollAfter::Stay);

        app
    }

    /// Вкладка `a.php` с текстом `TEXT` в проекте, подложной сервер PHP с ответами `replies`;
    /// курсор - на `column` во второй строке.
    fn php(replies: Replies, column: usize) -> Harness {
        let capabilities = json!({"capabilities": {
            "signatureHelpProvider": {"triggerCharacters": ["("]},
            "completionProvider": {},
        }});
        let mut scene = (Scene::new().project(&[("a.php", TEXT)]))
            .settings("server.php = intelephense --stdio\ninlay_hints = off\n")
            .server("php", replies.on("initialize", capabilities))
            .open("a.php")
            .pressed("Down");
        for _ in 0..column {
            scene = scene.pressed("Right");
        }

        scene.build(Order::Forward)
    }

    /// Подсказка параметров с двумя перегрузками у курсора: ответ сервера на Ctrl+P.
    fn overloads(_: &Fixture) -> Built {
        let signature = |label: &str| json!({"label": label});
        let help = json!({"signatures": [signature("baz(a)"), signature("baz(a, b)")]});
        let mut h = php(Replies::new().on("textDocument/signatureHelp", help), 4);
        h.key("Ctrl+P");
        h.replies();

        Built::Scene(Box::new(h))
    }

    /// Список дополнения "foo", "format" у набранного "fo": набор "r" и ответ сервера, затем
    /// Backspace и ответ на него - текст снова как в файле.
    fn completion(_: &Fixture) -> Built {
        let items = json!([{"label": "foo"}, {"label": "format"}]);
        let mut h = php(Replies::new().on("textDocument/completion", items), 2);
        h.key("R");
        h.replies();
        h.key("Backspace");
        h.replies();

        Built::Scene(Box::new(h))
    }

    fn find(fixture: &Fixture) -> App {
        let mut app = typed(editor(fixture), &["Ctrl+F", "F", "O", "O"]);
        let (_, revision, _) = app.shown_at().unwrap();
        // Поиск не запускался: ответ подкладывается под каждый номер, берёт текущий.
        for id in 0..8 {
            let found = vec![(1, 0, 3), (1, 8, 11)];
            app.send(SearchMsg::Found {
                id,
                revision,
                found,
            });
        }

        app
    }

    fn grep(fixture: &Fixture) -> App {
        typed(project(fixture), &["Ctrl+Shift+F", "F", "O", "O"])
    }

    fn file(fixture: &Fixture) -> App {
        let mut app = typed(project(fixture), &["Ctrl+Shift+N"]);
        let files = ["a.txt", "b.txt"].map(|name| fixture.path(name).display().to_string());
        // Номер ответа - как у поиска в файле.
        for id in 0..8 {
            let files = files.to_vec();
            app.send(SearchMsg::Ranked { id, files });
        }

        app
    }

    fn text_menu(fixture: &Fixture) -> App {
        let mut app = editor(fixture);
        crate::app::tests::right_click(&mut app, paint::Zone::Pane, paint::Target::Text);

        app
    }

    fn projects_menu(fixture: &Fixture) -> App {
        let mut app = recent(project(fixture));
        app.send(SessionMsg::ProjectMenu { at: (0.0, 0.0) });

        app
    }

    fn modal(fixture: &Fixture) -> App {
        let mut app = typed(editor(fixture), &["X"]);
        let paths = vec![fixture.path("a.txt")];
        app.send(crate::guard::msg::GuardMsg::Unsaved { paths });

        app
    }

    fn question(fixture: &Fixture) -> App {
        let mut app = typed(editor(fixture), &["X"]);
        app.send(DiskMsg::Checked {
            path: fixture.path("a.txt"),
            revision: 0,
            outcome: DiskCheck::Gone,
        });

        app
    }

    fn settings(fixture: &Fixture) -> App {
        let mut app = editor(fixture);
        app.send(crate::chrome::setup::msg::SetupMsg::Open(0));

        app
    }

    fn welcome(_: &Fixture) -> App {
        let (app, _events) = crate::app::tests::headless();

        recent(app)
    }

    fn tree(fixture: &Fixture) -> App {
        let mut app = project(fixture);
        app.send(crate::editor::panes::msg::PanesMsg::Focus(
            crate::editor::panes::msg::Keys::Tree,
        ));

        app
    }

    fn listing(fixture: &Fixture) -> App {
        let mut app = project(fixture);
        let hit = |name: &str| Hit::file(name.into(), fixture.path(name), None);
        let hits = vec![hit("a.txt"), hit("b.txt")];
        app.send(crate::chat::msg::TalkMsg::Chats(hits));

        app
    }

    fn picture(fixture: &Fixture) -> App {
        let (app, _events) = crate::app::tests::headless();
        let mut app = opened(app, fixture, "pic.png");
        let picture = pepe_ui::picture::Picture {
            width: 4,
            height: 4,
            pixels: vec![0; 16],
            frames: Vec::new(),
        };
        app.send(ViewersMsg::Decoded {
            path: fixture.path("pic.png"),
            picture: Ok(picture),
        });

        app
    }

    fn archive(fixture: &Fixture) -> App {
        let (app, _events) = crate::app::tests::headless();
        let mut app = opened(app, fixture, "arc.zip");
        let path = fixture.path("arc.zip");
        let entries = (0..40).map(|at| (format!("f{at}.txt"), "1 Б".to_owned()));
        let listing = Listing {
            entries: entries.collect(),
            count: 40,
            size: 40,
        };
        app.send(ViewersMsg::ArchiveListed {
            path,
            listing: Ok(listing),
            target: "arc".into(),
        });

        app
    }

    /// Окно состояния: старого пути или прогона обвязки с подложным сервером.
    enum Built {
        App(Box<App>),
        Scene(Box<Harness>),
    }

    impl Built {
        fn observed(&mut self) -> Vec<(&'static str, String)> {
            match self {
                Built::App(app) => app.observed(),
                Built::Scene(h) => h.observed(),
            }
        }

        fn press(&mut self, pressed: &Pressed) {
            match self {
                Built::App(app) => deliver(app, pressed),
                Built::Scene(h) => h.stroke(pressed),
            }
        }

        /// Потоки, запущенные с начала прогона обвязки (у старого пути их считает `guard::dry`).
        fn jobs(&self) -> Vec<String> {
            match self {
                Built::App(_) => Vec::new(),
                Built::Scene(h) => (h.jobs().into_iter())
                    .map(|job| job.name.to_owned())
                    .collect(),
            }
        }

        /// Каталог проекта в итогах - `<dir>`.
        fn root(&self, fixture: &Fixture) -> String {
            let root = match self {
                Built::App(_) => fixture.root().to_owned(),
                Built::Scene(h) => h.path("a.php").parent().expect("корень").to_owned(),
            };

            root.display().to_string()
        }
    }

    /// Строит окно в состоянии.
    type State = fn(&Fixture) -> Built;

    /// Состояния окна по порядку файла итогов.
    const STATES: [(&str, State); 17] = [
        ("редактор", |f| Built::App(Box::new(editor(f)))),
        ("курсоры", |f| Built::App(Box::new(carets(f)))),
        ("перегрузки", overloads),
        ("дополнение", completion),
        ("поиск в файле", |f| {
            Built::App(Box::new(find(f)))
        }),
        ("поиск по проекту", |f| {
            Built::App(Box::new(grep(f)))
        }),
        ("выбор файла", |f| Built::App(Box::new(file(f)))),
        ("меню текста", |f| {
            Built::App(Box::new(text_menu(f)))
        }),
        ("меню проектов", |f| {
            Built::App(Box::new(projects_menu(f)))
        }),
        ("окошко", |f| Built::App(Box::new(modal(f)))),
        ("вопрос о файле", |f| {
            Built::App(Box::new(question(f)))
        }),
        ("настройки", |f| Built::App(Box::new(settings(f)))),
        ("старт", |f| Built::App(Box::new(welcome(f)))),
        ("дерево", |f| Built::App(Box::new(tree(f)))),
        ("список найденного", |f| {
            Built::App(Box::new(listing(f)))
        }),
        ("картинка", |f| Built::App(Box::new(picture(f)))),
        ("архив", |f| Built::App(Box::new(archive(f)))),
    ];

    /// Что изменило нажатие `stroke` в состоянии `state`; пусто - ничего.
    fn outcome(fixture: &Fixture, state: State, stroke: Stroke) -> String {
        let mut built = state(fixture);
        guard::dry::taken();
        let before = built.observed();
        let started = built.jobs().len();
        let pressed = of(stroke);
        if guard::catch(|| built.press(&pressed)).is_none() {
            return "паника".into();
        }
        let after = built.observed();
        let mut changed: Vec<String> = (before.iter().zip(&after))
            .filter(|(was, now)| was != now)
            .map(|(_, (name, now))| format!("{name}: {now}"))
            .collect();
        let mut threads = guard::dry::taken();
        threads.extend(built.jobs().into_iter().skip(started));
        if !threads.is_empty() {
            changed.push(format!("потоки: {}", threads.join(", ")));
        }
        let dir = built.root(fixture);

        changed.join("; ").replace(&dir, "<dir>")
    }

    /// Все 16 наборов Ctrl, Alt, Shift, Super.
    fn every_mods() -> impl Iterator<Item = Mods> {
        (0..16).map(Mods)
    }

    /// Итоги одного состояния: строка на нажатие с итогом.
    fn state_lines(name: &str, state: State) -> Vec<String> {
        guard::dry::start();
        let fixture = Fixture::new();
        let mut lines = Vec::new();
        for key in KeyName::all() {
            for mods in every_mods() {
                let stroke = Stroke::new(mods, key);
                let outcome = outcome(&fixture, state, stroke);
                if !outcome.is_empty() {
                    lines.push(format!("{name} | {} | {outcome}", stroke.file_name()));
                }
            }
        }

        lines
    }

    /// Нынешнее поведение клавиш: состояния x клавиши x наборы модификаторов, итог - в
    /// `today.txt`. `PEPE_KEYS_TODAY=write` переписывает файл.
    #[test]
    fn keys_today() {
        let lines: Vec<String> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..3)
                .map(|worker| {
                    scope.spawn(move || {
                        let states = STATES.iter().skip(worker).step_by(3);
                        let lines = states.map(|(name, state)| (*name, state_lines(name, *state)));
                        lines.collect::<Vec<_>>()
                    })
                })
                .collect();
            let mut done: Vec<(&str, Vec<String>)> = (workers.into_iter())
                .flat_map(|worker| worker.join().unwrap())
                .collect();
            done.sort_by_key(|(name, _)| STATES.iter().position(|(state, _)| state == name));
            done.into_iter().flat_map(|(_, lines)| lines).collect()
        });
        let text = lines.join("\n") + "\n";
        if std::env::var("PEPE_KEYS_TODAY").as_deref() == Ok("write") {
            std::fs::write(TODAY, &text).unwrap();
        }
        let today = std::fs::read_to_string(TODAY).unwrap_or_default();
        let differ = (text.lines().zip(today.lines()))
            .find(|(now, was)| now != was)
            .map(|(now, was)| format!("сейчас: {now}\nв файле: {was}"));
        assert!(
            text == today,
            "итоги клавиш разошлись с today.txt ({} строк против {}):\n{}",
            text.lines().count(),
            today.lines().count(),
            differ.unwrap_or_else(|| "отличие в конце".into())
        );
    }
}
