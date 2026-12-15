//! Двойной прогон (`tools/replay`): исполняет записи `replay/*.txt` этим редактором и пишет
//! наблюдаемое и кадры. `PEPE_REPLAY=<каталог итогов>` - для сравнения `frame-diff`.

#[cfg(test)]
mod player {
    use std::{fs, path::Path, time::Duration};

    use pepe_replay::{Button as Finger, Entry, FONTS, Frame, Outcome, Place, Record, Step};
    use pepe_ui::keys::Mods;
    use winit::event::{MouseScrollDelta, TouchPhase};

    use crate::app::component::{Has, Screen};
    use crate::app::harness::{Button, Harness, Order, Part, Scene, fake::Replies};
    use crate::app::{App, ChromeEvent, Event};
    use crate::paint::{
        FontBase,
        drawn::{self, Kind},
    };
    use pepe_lib::keymap::pressed::press;

    /// Исполнение одной записи.
    struct Player {
        harness: Harness,
        /// Модификаторы шага `держать`.
        held: Mods,
        /// Точка указателя; `None` - в окне его ещё не было.
        at: Option<(f64, f64)>,
        size: (usize, usize),
        points: Vec<u32>,
    }

    /// Исполняет `record` в каталоге `place`, итог - в каталог `out`.
    fn play(name: &str, record: &Record, place: &Path, out: &Path) {
        let mut out = Outcome::new(out).expect("каталог итога");
        let mut player = Player::new(record, place);
        let mut seen = player.seen();
        seen.insert(0, ("шрифты".into(), fonts().1));
        out.step("начало", seen);
        for (number, (line, step)) in record.steps.iter().enumerate() {
            // Вывод виден только у упавшего теста.
            println!("{name}, шаг {}: {line}", number + 1);
            assert!(!player.harness.ended(), "окно закрыто, а шаги ещё есть");
            if let Step::Frame(name) = step {
                out.frame(name, &player.picture()).expect("кадр записан");
                continue;
            }
            player.step(step);
            out.step(line, player.seen());
        }
        out.finish().expect("итог записан");
    }

    /// Запасные шрифты прогона и их имена с размером файла.
    fn fonts() -> (FontBase, String) {
        let mut base = FontBase::new();
        let named = FONTS.map(|path| {
            let size = fs::metadata(path).map(|file| file.len());
            let size = size.unwrap_or_else(|error| panic!("шрифт записи {path}: {error}"));
            base.load_font_file(path).expect("шрифт прочитан");
            format!("{path} {size}")
        });

        (base, named.join(", "))
    }

    /// Часть редактора, которая падает на шаге `упал`.
    fn part(name: &str) -> Part {
        match name {
            "тексты" => Part::Texts,
            "вкладки" => Part::Panes,
            "история" => Part::History,
            "сеанс" => Part::Session,
            "закрытие" => Part::Guard,
            "раскладка" => Part::Layout,
            "статус" => Part::Notice,
            "разбор" => Part::Parse,
            "проверки" => Part::Diag,
            "подсказки" => Part::Hints,
            "переходы" => Part::Nav,
            "серверы" => Part::Servers,
            "git" => Part::Vcs,
            "настройки" => Part::Config,
            "окружение" => Part::Need,
            "экран настроек" => Part::Setup,
            "меню" => Part::Popup,
            "дерево" => Part::Files,
            "файлы" => Part::FileOps,
            "диск" => Part::Disk,
            "строка ввода" => Part::Prompt,
            "поиск" => Part::Search,
            "просмотр" => Part::Viewers,
            "чаты" => Part::Talk,
            "буфер" => Part::Board,
            "указатель" => Part::Mouse,
            "клавиши" => Part::Keymap,
            _ => panic!("нет части `{name}`"),
        }
    }

    fn mods(names: &str) -> Mods {
        (Mods::NAMES.iter())
            .filter(|(_, name)| names.split('+').any(|known| known == *name))
            .fold(Mods::NONE, |all, (one, _)| all.with(*one))
    }

    fn button(finger: Finger) -> Button {
        match finger {
            Finger::Left => Button::Left,
            Finger::Right => Button::Right,
            Finger::Middle => Button::Middle,
            Finger::Back => Button::Back,
            Finger::Forward => Button::Forward,
        }
    }

    impl Player {
        fn new(record: &Record, place: &Path) -> Player {
            let files: Vec<(&str, &str)> = (record.files.iter())
                .map(|(path, text)| (path.as_str(), text.as_str()))
                .collect();
            let mut scene = (Scene::new().place(place).project(&files))
                .settings(&record.settings)
                .session(&record.session)
                .screen(Screen {
                    width: record.width,
                    height: record.height,
                    factor: record.scale,
                    maximized: false,
                });
            if record.git {
                scene = scene.git();
            }
            if let Some(programs) = &record.programs {
                let programs: Vec<&str> = programs.iter().map(String::as_str).collect();
                scene = scene.tools(&programs);
            }
            if let Some(text) = &record.clipboard {
                scene = scene.clipboard(text);
            }
            for server in &record.servers {
                let replies = server
                    .replies
                    .iter()
                    .fold(Replies::new(), |all, (on, reply)| {
                        let reply = serde_json::from_str(reply).expect("ответ сервера - JSON");
                        all.on(on.clone().leak(), reply)
                    });
                scene = scene.server(&server.language, replies);
            }
            let mut player = Player {
                harness: scene.build(Order::Forward),
                held: Mods::NONE,
                at: None,
                size: (record.width as usize, record.height as usize),
                points: Vec::new(),
            };
            let fonts = Event::Chrome(ChromeEvent::Fonts(fonts().0));
            player.event(|app| app.on_user_event(fonts));
            player.focus(true);
            player.harness.run_all();
            player.harness.replies();
            player.harness.run_all();
            player.draw();

            player
        }

        /// Событие окна и кадр после него.
        fn event(&mut self, work: impl FnOnce(&mut App)) {
            self.harness.quiet(work);
            self.draw();
        }

        /// Кадр, как на просьбу окна: отрисовка, место под указателем, вид указателя.
        fn draw(&mut self) {
            let points = &mut self.points;
            if !self.harness.ended() {
                self.harness.quiet(|app| {
                    app.draw_to(points).expect("кадр");
                    app.point();
                    app.update_cursor_icon();
                });
            }
        }

        fn focus(&mut self, focused: bool) {
            self.event(|app| {
                app.command(|parts| &mut parts.blink, |blink, _| blink.focus(focused));
                app.focused(focused);
            });
        }

        fn hold(&mut self, mods: Mods) {
            self.event(|app| {
                app.modifiers(mods);
                app.tell_pointer(false);
            });
        }

        /// Событие `work` с зажатыми `mods`: до него они нажаты, после - отпущены.
        fn held(&mut self, mods: Mods, work: impl FnOnce(&mut App)) {
            let (held, all) = (self.held, self.held.with(mods));
            if all != held {
                self.hold(all);
            }
            self.event(work);
            if all != held && !self.harness.ended() {
                self.hold(held);
            }
        }

        fn key(&mut self, stroke: &str, russian: bool) {
            let mut pressed = match russian {
                true => press::pressed_ru(stroke),
                false => press::pressed(stroke),
            };
            pressed.mods = pressed.mods.with(self.held);
            self.held(pressed.mods, |app| app.key(&pressed));
        }

        fn go(&mut self, at: (f64, f64)) {
            if self.at.replace(at) != Some(at) {
                self.event(|app| app.pointer(at));
            }
        }

        fn step(&mut self, step: &Step) {
            match step {
                Step::Key { stroke, russian } => self.key(stroke, *russian),
                Step::Type(text) => {
                    for sign in text.chars() {
                        match sign {
                            '\n' => self.key("Enter", false),
                            '\t' => self.key("Tab", false),
                            sign => {
                                let pressed = press::text(&sign.to_string());
                                self.event(|app| app.key(&pressed));
                            }
                        }
                    }
                }
                Step::Hold(names) => {
                    self.held = mods(names);
                    self.hold(self.held);
                }
                Step::Move(at) => self.go(*at),
                Step::Press {
                    at,
                    button: finger,
                    mods: names,
                } => {
                    self.go(*at);
                    self.held(mods(names), |app| app.press(*at, button(*finger)));
                }
                Step::Release { at, button: finger } => {
                    self.go(*at);
                    self.event(|app| app.release(*at, button(*finger)));
                }
                Step::Click {
                    at,
                    button: finger,
                    mods: names,
                    times,
                } => {
                    self.go(*at);
                    for _ in 0..*times {
                        self.held(mods(names), |app| app.press(*at, button(*finger)));
                        if !self.harness.ended() {
                            self.event(|app| app.release(*at, button(*finger)));
                        }
                    }
                }
                Step::Wheel {
                    at,
                    across,
                    along,
                    mods: names,
                } => {
                    self.go(*at);
                    let delta = MouseScrollDelta::LineDelta(*across, *along);
                    self.held(mods(names), |app| app.roll(delta, TouchPhase::Moved));
                }
                Step::Touch {
                    at,
                    by,
                    mods: names,
                } => {
                    self.go(*at);
                    let delta = MouseScrollDelta::PixelDelta(by.unwrap_or_default().into());
                    let phase = match by {
                        Some(_) => TouchPhase::Moved,
                        None => TouchPhase::Ended,
                    };
                    self.held(mods(names), |app| app.roll(delta, phase));
                }
                Step::Time(millis) => {
                    self.harness.advance(Duration::from_millis(*millis));
                    self.draw();
                }
                Step::Work(None) => {
                    self.harness.run_all();
                    self.draw();
                }
                Step::Work(Some(name)) => {
                    let part = self.waiting(name);
                    self.harness.run(part, name);
                    self.draw();
                }
                Step::Lost(name) => {
                    let part = self.waiting(name);
                    self.harness.lose(part, name);
                    self.draw();
                }
                Step::Replies => {
                    self.harness.replies();
                    self.draw();
                }
                Step::Said(message) => {
                    let message = serde_json::from_str(message).expect("сообщение сервера - JSON");
                    self.harness.say(message);
                    self.draw();
                }
                Step::Write { path, text } => {
                    let file = self.harness.path(path);
                    let appeared = !file.exists();
                    fs::create_dir_all(file.parent().expect("каталог")).expect("каталог");
                    fs::write(file, text).expect("файл записан");
                    self.changed(&[(path, appeared)]);
                }
                Step::Remove(path) => {
                    let file = self.harness.path(path);
                    let removed = match file.is_dir() {
                        true => fs::remove_dir_all(file),
                        false => fs::remove_file(file),
                    };
                    removed.expect("удалено");
                    self.changed(&[(path, true)]);
                }
                Step::Rename(from, to) => {
                    fs::rename(self.harness.path(from), self.harness.path(to)).expect("перенесено");
                    self.changed(&[(from, true), (to, true)]);
                }
                Step::Focus(focused) => self.focus(*focused),
                Step::Close => self.event(App::close_window),
                Step::Fall(name) => {
                    self.harness.fall(part(name));
                    self.draw();
                }
                Step::Frame(_) => unreachable!("кадр берёт `play`"),
            }
        }

        /// Слежка за диском сообщила о переменах.
        fn changed(&mut self, paths: &[(&str, bool)]) {
            self.harness.disk(paths, false);
            self.draw();
        }

        /// Чья первая ждущая работа `name`.
        fn waiting(&self, name: &str) -> Part {
            let jobs = self.harness.jobs();
            let job = jobs.iter().find(|job| job.name == name);
            let names: Vec<_> = jobs.iter().map(|job| job.name).collect();

            job.unwrap_or_else(|| panic!("нет работы `{name}`: {names:?}"))
                .part
        }

        /// Кадр с подсветкой места, которое под указателем нашлось по карте прошлого.
        fn picture(&mut self) -> Frame {
            self.draw();
            let list = drawn::list().into_iter().map(|drawn| {
                let place = drawn.place;
                Entry {
                    what: match drawn.kind {
                        Kind::Rect => "прямоугольник".into(),
                        Kind::Text {
                            text,
                            family,
                            weight,
                        } => format!("текст {text:?} {family} {weight}"),
                        Kind::Icon(icon) => format!("значок {icon:?}"),
                        Kind::Picture => "картинка".into(),
                        Kind::ColorGlyph => "цветной знак".into(),
                    },
                    place: [place.left, place.top, place.right, place.bottom],
                    color: drawn.color,
                }
            });

            Frame {
                width: self.size.0,
                height: self.size.1,
                points: self.points.clone(),
                list: list.collect(),
            }
        }

        /// Наблюдаемое: имена полей - те же, что у `keys_today`, тексты, курсоры и файлы - по одному
        /// полю на файл.
        fn seen(&mut self) -> Vec<(String, String)> {
            let root = self.harness.path("");
            let mut seen = self.harness.active(|app| windows(app, &root));
            seen.push(("окно".into(), self.harness.asked().join(", ")));
            let jobs = self.harness.jobs();
            let names: Vec<&str> = jobs.iter().map(|job| job.name).collect();
            seen.push(("работы".into(), names.join(", ")));
            files(&root, &root, &mut seen);
            let places = self.harness.places();
            for (_, value) in &mut seen {
                for (path, name) in &places {
                    *value = value.replace(path.as_str(), name);
                }
            }

            seen
        }
    }

    /// Видимое в окне `app`; пути - от корня `root`.
    fn windows(app: &App, root: &Path) -> Vec<(String, String)> {
        let short = |path: &Path| {
            path.strip_prefix(root)
                .unwrap_or(path)
                .display()
                .to_string()
        };
        let panes: &crate::editor::Panes = app.parts.part();
        let texts: &crate::editor::Texts = app.parts.part();
        let sides = panes.sides();
        let pane = |right: bool| {
            let tabs = sides.span(right, panes.len()).filter_map(|index| {
                let mut name = short(panes.get(index)?);
                let dirty = texts
                    .get(panes.get(index)?)
                    .is_some_and(|text| text.is_dirty());
                for (on, sign) in [
                    (dirty, "+"),
                    (index == panes.active(), "*"),
                    (sides.shown_other() == Some(index), "'"),
                ] {
                    name += if on { sign } else { "" };
                }
                Some(name)
            });
            tabs.collect::<Vec<_>>().join(" ")
        };
        let mut seen = vec![("вкладки".to_owned(), pane(false))];
        if sides.cut.is_some() {
            seen.push(("вкладки справа".into(), pane(true)));
        }
        for editor in texts.ordered(panes.tabs()) {
            let (buffer, name) = (editor.buffer(), short(editor.buffer().path()));
            let lines: Vec<_> = (0..buffer.line_count())
                .map(|line| buffer.line(line, 0..buffer.line_len(line)))
                .collect();
            seen.push((format!("текст {name}"), format!("{:?}", lines.join("\n"))));
            let at = |cursor: pepe_core::Cursor| format!("{}:{}", cursor.line, cursor.column);
            let carets = editor.carets().map(|(from, to)| match from == to {
                true => at(from),
                false => format!("{}-{}", at(from), at(to)),
            });
            let carets = carets.collect::<Vec<_>>().join(" ");
            seen.push((format!("курсоры {name}"), carets));
        }
        let own = ["вкладки", "текст", "курсоры"];
        let today = app.observed().into_iter();
        seen.extend(
            (today.filter(|(name, _)| !own.contains(name)))
                .map(|(name, value)| (name.to_owned(), value)),
        );
        let mouse: &crate::editor::pointer::Mouse = app.parts.part();
        let board: &crate::editor::board::Board = app.parts.part();
        seen.push((
            "буфер".into(),
            format!("{:?}", board.text().unwrap_or_default()),
        ));
        seen.push(("указатель".into(), mouse.icon().name().into()));

        seen
    }

    /// Файлы каталога `dir` с текстом, по порядку имён; внутренности git - мимо.
    fn files(root: &Path, dir: &Path, seen: &mut Vec<(String, String)>) {
        let mut paths: Vec<_> = (fs::read_dir(dir).expect("каталог проекта"))
            .map(|entry| entry.expect("файл проекта").path())
            .filter(|path| !path.ends_with(".git"))
            .collect();
        paths.sort();
        for path in paths {
            let name = path.strip_prefix(root).expect("файл проекта").display();
            if path.is_dir() {
                seen.push((format!("каталог {name}"), "есть".into()));
                files(root, &path, seen);
            } else {
                let text = fs::read(&path).expect("файл проекта");
                let text = format!("{:?}", String::from_utf8_lossy(&text));
                seen.push((format!("файл {name}"), text));
            }
        }
    }

    /// Исполняет все записи в месте прогонов `place`, итоги - в каталог `out`.
    fn play_all(place: &str, out: &Path) {
        let place = Place::take(place);
        for (name, record) in pepe_replay::read(&pepe_replay::records()).expect("записи прочитаны")
        {
            let _ = fs::remove_dir_all(&place.dir);
            play(&name, &record, &place.dir, &out.join(&name));
        }
    }

    /// Итоги записей для сравнения; без `PEPE_REPLAY` - пропускается.
    #[test]
    fn replay() {
        if let Some(out) = std::env::var_os("PEPE_REPLAY") {
            play_all(Place::COMMON, Path::new(&out));
        }
    }

    /// Размер кода у редактора соседнего теста не меняет кадры этого.
    #[test]
    fn code_size_is_not_shared_with_neighbours() {
        let usual = crate::paint::line_height(1.0);
        let neighbour = crate::infra::guard::spawn("соседний тест", || {
            crate::paint::Painter::new().set_code_zoom(2.0);
            crate::paint::line_height(1.0)
        });
        assert_eq!(neighbour.join().expect("сосед"), 2 * usual);
        assert_eq!(crate::paint::line_height(1.0), usual);
    }

    /// Два прогона подряд и прогон в другом каталоге дают одни и те же байты.
    #[test]
    fn replay_is_the_same_twice_and_elsewhere() {
        let out = crate::infra::util::TempDir::new("replay");
        let places = [
            ("первый", Place::COMMON),
            ("второй", Place::COMMON),
            ("другой каталог", "pepe-replay-in-a-longer-place"),
        ];
        for (name, place) in places {
            play_all(place, &out.join(name));
        }
        let bytes = |name: &str| {
            let mut all = Vec::new();
            let mut dirs = vec![out.join(name)];
            while let Some(dir) = dirs.pop() {
                for entry in fs::read_dir(dir).expect("каталог итогов") {
                    let path = entry.expect("итог").path();
                    if path.is_dir() {
                        dirs.push(path);
                    } else {
                        let short = path.strip_prefix(out.join(name)).expect("итог").to_owned();
                        all.push((short, fs::read(&path).expect("итог")));
                    }
                }
            }
            all.sort();
            all
        };
        let first = bytes("первый");
        assert!(!first.is_empty(), "записей нет");
        let frame = Frame::read(&out.join("первый/меню"), "выбор").expect("кадр прочитан");
        assert!(frame.points.len() == 900 * 500 && frame.list.len() > 20);
        for (name, _) in &places[1..] {
            if first != bytes(name) {
                let told = pepe_replay::compare(&out.join("первый"), &out.join(name), &[]);
                let told = told.expect("итоги прочитаны").lines.join("\n");
                panic!("{name} прогон разошёлся с первым:\n{told}");
            }
        }
    }
}
