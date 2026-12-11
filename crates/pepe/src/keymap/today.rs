//! Тест-характеристика клавиатуры: что делает каждое нажатие в каждом состоянии окна.

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use lsp_types::{SignatureHelp, SignatureInformation};
    use pepe_core::{Command, Cursor, Entry};
    use pepe_ui::keys::{KeyName, Mods, Stroke};

    use crate::{
        app::{App, tests::deliver},
        chrome::popup::menu::Menu,
        config::settings::Settings,
        editor::texts::msg::ScrollAfter,
        files::disk::msg::{DiskCheck, DiskMsg},
        infra::{guard, util::TempDir},
        keymap::pressed::press::{of, pressed},
        lang::hints::completion::{Completing, Item},
        paint,
        project::msg::SessionMsg,
        search::{msg::SearchMsg, prompt::msg::Hit},
        viewers::{
            ViewKind,
            msg::{Listing, ViewersMsg},
        },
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

    fn overloads(fixture: &Fixture) -> App {
        let mut app = editor(fixture);
        let signature = |label: &str| SignatureInformation {
            label: label.into(),
            documentation: None,
            parameters: None,
            active_parameter: None,
        };
        let help = SignatureHelp {
            signatures: vec![signature("baz(a)"), signature("baz(a, b)")],
            active_signature: None,
            active_parameter: None,
        };
        let (file, _, at) = app.shown_at().unwrap();
        app.parts.hints.show_signature(file, at, Some(help));

        app
    }

    fn completion(fixture: &Fixture) -> App {
        let mut app = place(editor(fixture), 1, 2);
        let item = |label: &str| Item {
            label: label.into(),
            hint: String::new(),
            filter: label.into(),
            text: label.into(),
            caret: None,
            from: None,
            keyword: false,
            phrase: false,
            kind: None,
            edits: Vec::new(),
        };
        let completing = Completing {
            file: fixture.path("a.txt"),
            line: 1,
            start: 0,
            items: vec![item("foo"), item("format")],
            typed: "fo".into(),
        };
        let theme = Settings::default().theme;
        let menu = Menu::completion((0.0, 0.0), completing, &theme);
        crate::app::tests::open_list(&mut app, menu);

        app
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
        app.open_setup(0);

        app
    }

    fn welcome(_: &Fixture) -> App {
        let (app, _events) = crate::app::tests::headless();

        recent(app)
    }

    fn tree(fixture: &Fixture) -> App {
        let mut app = project(fixture);
        app.focus(true);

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

    /// Строит окно в состоянии.
    type State = fn(&Fixture) -> App;

    /// Состояния окна по порядку файла итогов.
    const STATES: [(&str, State); 17] = [
        ("редактор", editor),
        ("курсоры", carets),
        ("перегрузки", overloads),
        ("дополнение", completion),
        ("поиск в файле", find),
        ("поиск по проекту", grep),
        ("выбор файла", file),
        ("меню текста", text_menu),
        ("меню проектов", projects_menu),
        ("окошко", modal),
        ("вопрос о файле", question),
        ("настройки", settings),
        ("старт", welcome),
        ("дерево", tree),
        ("список найденного", listing),
        ("картинка", picture),
        ("архив", archive),
    ];

    /// Что изменило нажатие `stroke` в состоянии `state`; пусто - ничего.
    fn outcome(fixture: &Fixture, state: State, stroke: Stroke) -> String {
        let mut app = state(fixture);
        guard::dry::taken();
        let before = app.observed();
        let pressed = of(stroke);
        if guard::catch(|| deliver(&mut app, &pressed)).is_none() {
            return "паника".into();
        }
        let after = app.observed();
        let mut changed: Vec<String> = (before.iter().zip(&after))
            .filter(|(was, now)| was != now)
            .map(|(_, (name, now))| format!("{name}: {now}"))
            .collect();
        let threads = guard::dry::taken();
        if !threads.is_empty() {
            changed.push(format!("потоки: {}", threads.join(", ")));
        }
        let dir = fixture.root().display().to_string();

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
