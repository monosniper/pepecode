//! Строка статуса: сообщение, знак работы, сведения о показанном тексте, рисунок.

use std::{fs, sync::Arc, time::Duration};

use pepe_lib::infra::guard::NOTICE;
use pepe_ui::{
    draw::base::{Canvas, Job, Painter, STATUS as HEIGHT_OF, Status, Tone, size},
    draw::{Area, TextDecorations},
    text::{Text as Label, t},
    theme::Theme,
};

use super::{
    drawing::{line, same},
    harness::{HEIGHT, Harness, WIDTH, both, window},
    probes::WitnessMsg,
};
use crate::{
    config::{msg::ConfigMsg, view::Language},
    exec::{
        At, Part,
        input::Cursor,
        place_of,
        view::{ActivityView, Point, Sign, WindowView, Working},
    },
    guard::view::Quitting,
    list::UNLIT,
    panes::view::Shown,
    status::{msg::StatusMsg, view::STATUS},
    texts::msg::{Cause, How, TextsMsg},
};

/// Кадр знака.
const SPIN: Duration = Duration::from_millis(120);

/// Нарисованные тексты строки слева направо.
fn shown(h: &Harness) -> Vec<String> {
    let list = h.exec.drawn(&STATUS).next().expect("строка нарисована");
    let mut texts = list.texts();
    texts.sort_by(|one, other| one.left.total_cmp(&other.left));

    let texts = texts.iter().filter(|it| !it.text.is_empty());

    texts.map(|it| it.text.to_owned()).collect()
}

/// Горящие знаки наших работ.
fn signs(h: &Harness) -> Vec<Sign> {
    let working = h.see::<Working>(&()).unwrap().iter();

    working.map(|(sign, _)| *sign).collect()
}

fn show(h: &mut Harness, text: &str) {
    h.exec.send(StatusMsg::Show(text.into()));
    assert_eq!(h.notice(), Some((text, Tone::Plain)));
}

/// Середина нарисованного текста `text`.
fn middle(h: &Harness, text: &str) -> Point {
    let list = h.exec.drawn(&STATUS).next().unwrap();
    let texts = list.texts();
    let found = texts.iter().find(|it| it.text == text).expect(text);

    Point {
        x: f64::from(found.left + found.width / 2.0),
        y: HEIGHT - 10.0,
    }
}

#[test]
fn sign_goes_out_at_every_end_of_the_work() {
    both(&[("a.txt", "раз\n"), ("b.txt", "два\n")], |h| {
        h.ask_open("a.txt", false);
        assert_eq!(signs(h), [Sign::Opening]);
        assert_eq!(shown(h), ["Открытие"]);
        h.work();
        assert_eq!(signs(h), [], "ответ");
        assert!(!shown(h).contains(&"Открытие".into()));

        h.ask_open("b.txt", false);
        let taken = h.start();
        assert_eq!(signs(h), [Sign::Opening], "чтение идёт");
        h.close("b.txt");
        assert_eq!(signs(h), [], "отмена");
        h.finish(taken);
        assert_eq!(h.text("b.txt"), "<закрыт>");

        h.key("§");
        h.key("Ctrl+S");
        assert_eq!(signs(h), [Sign::Saving]);
        h.settle();
        assert_eq!(signs(h), [], "поток упал");
        assert_eq!(h.notice(), Some((NOTICE, Tone::Error)));
        h.key("Ctrl+Z");

        h.ask_open("b.txt", false);
        h.panic_at(Part::Texts, At::On, 0);
        h.key("Down");
        h.assert_fell();
        assert_eq!(signs(h), [], "хозяин сброшен");
    });
}

/// Чтение файлов закрываемого проекта никому не нужно.
#[test]
fn sign_of_the_former_project_goes_out() {
    both(&[("a.txt", "раз\n")], |h| {
        h.ask_open("a.txt", false);
        let root = h.path("другой");
        fs::create_dir_all(&root).unwrap();
        h.exec.project(root);
        assert_eq!(signs(h), [Sign::Listing], "каталог нового");
        h.settle();
        assert_eq!(h.text("a.txt"), "<закрыт>");
    });
}

#[test]
fn colours_hover_and_checks_light_nothing() {
    both(&[("a.rs", "let имя = 1;\n")], |h| {
        h.open("a.rs", false);
        h.key("x");
        assert_eq!(signs(h), [], "разбор, серверу - правка");
        h.point("a.rs", 0, 1);
        assert_eq!(signs(h), [], "подсказка");
        h.work();
        assert_eq!(signs(h), [], "ответ сервера держится");
        h.watched(&["a.rs"]);
        while h.exec.arrive() {}
        assert_eq!(signs(h), [], "сверка с диском");
    });
}

/// Из двух работ показана начатая раньше; одинаковые - один знак до конца последней.
#[test]
fn the_earliest_work_is_shown() {
    both(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        let of = |h: &Harness| shown(h)[1].clone();
        h.exec.send(WitnessMsg::Work(Sign::Searching, "первая"));
        h.wait(10);
        let busy = ActivityView {
            sign: Sign::Indexing,
            since: h.exec.now(),
            percent: Some(42),
        };
        h.exec.send(WitnessMsg::Busy(Some(busy)));
        h.wait(10);
        h.exec.send(WitnessMsg::Work(Sign::Copying, "вторая"));
        h.exec.send(WitnessMsg::Work(Sign::Searching, "третья"));
        assert_eq!(signs(h), [Sign::Searching, Sign::Copying]);
        assert_eq!(of(h), "Поиск");
        h.exec.send(WitnessMsg::Drop("первая"));
        assert_eq!(signs(h), [Sign::Copying, Sign::Searching]);
        assert_eq!(shown(h)[1..3], ["Индексация", "42%"]);
        h.exec.send(WitnessMsg::Busy(None));
        assert_eq!(of(h), "Копирование");
        h.exec.send(WitnessMsg::Drop("вторая"));
        assert_eq!(of(h), "Поиск");
        h.exec.send(WitnessMsg::Drop("третья"));
        assert_eq!(of(h), "UTF-8");
    });
}

#[test]
fn activity_of_a_fallen_owner_is_gone() {
    both(&[("a.txt", "раз\n")], |h| {
        let busy = ActivityView {
            sign: Sign::Indexing,
            since: h.exec.now(),
            percent: None,
        };
        h.exec.send(WitnessMsg::Busy(Some(busy)));
        assert_eq!(shown(h), ["Индексация"]);
        h.panic_at(Part::Witness, At::On, 0);
        h.key("Down");
        h.assert_fell();
        assert_eq!(shown(h), [NOTICE]);
    });
}

/// Знак вращается по своему времени и кадра на ход; с процентами и без работы кадров нет.
#[test]
fn sign_turns_by_a_frame_at_a_time() {
    both(&[("a.txt", "раз\n")], |h| {
        h.wait(3000);
        assert_eq!(h.exec.sleep_until(), None);
        h.exec.send(WitnessMsg::Work(Sign::Searching, "работа"));
        let (start, frames) = (h.exec.now(), h.exec.frames());
        assert_eq!(h.exec.sleep_until(), Some(start + SPIN));
        h.pass(SPIN);
        h.pass(SPIN);
        assert_eq!(h.exec.frames(), frames + 2);
        h.pass(SPIN / 2);
        assert_eq!(h.exec.frames(), frames + 2);
        // Работа сменилась без перерыва - вращение то же.
        h.exec.send(WitnessMsg::Work(Sign::Copying, "другая"));
        h.exec.send(WitnessMsg::Drop("работа"));
        assert_eq!(h.exec.sleep_until(), Some(start + SPIN * 3));
        h.exec.send(WitnessMsg::Drop("другая"));
        assert_eq!(h.exec.sleep_until(), None);

        let mut busy = ActivityView {
            sign: Sign::Indexing,
            since: h.exec.now(),
            percent: None,
        };
        h.exec.send(WitnessMsg::Busy(Some(busy)));
        let start = h.exec.now();
        assert_eq!(
            h.exec.sleep_until(),
            Some(start + SPIN),
            "вращение - заново"
        );
        busy.percent = Some(0);
        h.exec.send(WitnessMsg::Busy(Some(busy)));
        assert_eq!(h.exec.sleep_until(), None);
    });
}

#[test]
fn message_lives_until_the_next_act() {
    let text = "строка\n".repeat(100);
    both(&[("a.txt", &text)], |h| {
        h.open("a.txt", false);
        let area = h.text_area("a.txt");
        show(h, "сказано");
        h.point("a.txt", 2, 2);
        h.wait(60_000);
        h.change_on_disk("a.txt", "с диска\n");
        assert_eq!(h.notice().unwrap().0, "сказано");
        assert_eq!(shown(h)[1], "сказано");
        h.wheel(h.at(&area, 0, 0), 1.0);
        assert_eq!(h.notice().unwrap().0, "сказано", "колесо");

        let acts: [&dyn Fn(&mut Harness); 2] = [&|h| h.key("Down"), &|h| h.click(&area, 0, 0)];
        for act in acts {
            show(h, "сказано");
            act(h);
            assert_eq!(h.notice(), None);
        }
        // Сказанное самим действием остаётся.
        h.exec.send(StatusMsg::Done("готово".into()));
        assert_eq!(h.notice(), Some(("готово", Tone::Done)));
    });
}

/// Переход ставит курсор на место, не командой: строка статуса стоит, как у main (`Texts::aim`).
#[test]
fn jump_keeps_the_message() {
    both(
        &[("a.txt", "раз\nдва\n"), ("b.txt", "раз\nдва\n")],
        |h| {
            h.open("a.txt", false);
            show(h, "сказано");
            let (path, at) = (h.path("a.txt"), (1, 0).into());
            h.exec.send(TextsMsg::Go {
                path,
                at,
                cause: Cause::Quiet,
            });
            assert_eq!(h.notice(), Some(("сказано", Tone::Plain)));

            show(h, "сказано");
            h.ask_open("b.txt", false);
            h.settle();
            assert!(h.notice().is_some(), "открыт без места");
            let (path, how) = (h.path("a.txt"), How::default());
            h.exec.send(TextsMsg::Open {
                path,
                at: Some((1, 0).into()),
                how,
            });
            assert!(h.notice().is_some());
        },
    );
}

#[test]
fn unread_file_is_told_with_its_name() {
    both(&[("a.txt", "раз\n")], |h| {
        h.open("нет.txt", false);
        let path = h.path("нет.txt").display().to_string();
        let (text, tone) = h.notice().unwrap();
        assert!(text.starts_with(&format!("{path}: ")), "{text}");
        assert_eq!(tone, Tone::Error);

        h.open("упадёт.txt", false);
        let path = h.path("упадёт.txt").display().to_string();
        let (text, _) = h.notice().expect("поток чтения упал");
        assert!(text.contains(&path), "{text}");

        // Открытый файл на диске не прочесть: сказано один раз.
        h.open("a.txt", false);
        h.no_reads(true);
        h.change_on_disk("a.txt", "другое, подлиннее\n");
        let path = h.path("a.txt").display().to_string();
        let said = format!("{path}: не прочитан: нет прав");
        assert_eq!(h.notice(), Some((&*said, Tone::Error)));
        h.key("Down");
        h.watched(&["a.txt"]);
        h.settle();
        assert_eq!(h.notice(), None);
        h.no_reads(false);
    });
}

#[test]
fn refused_highlighting_is_told() {
    both(&[("a.rs", "let a = 1;\n")], |h| {
        h.no_grammar(Language::Rust);
        h.open("a.rs", false);
        assert_eq!(h.notice(), Some(("грамматики нет", Tone::Error)));
    });
}

/// В файле больше не текст: открытый текст остаётся, сказано один раз.
#[test]
fn file_that_is_no_longer_text_is_told() {
    both(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        fs::write(h.path("a.txt"), [0x00, 0xff, 0xfe, b'a']).unwrap();
        h.watched(&["a.txt"]);
        h.settle();
        let (text, tone) = h.notice().unwrap();
        assert!(
            text.contains(&h.path("a.txt").display().to_string()),
            "{text}"
        );
        assert_eq!((tone, h.text("a.txt")), (Tone::Plain, "раз\n".into()));
        h.key("Down");
        h.watched(&["a.txt"]);
        h.settle();
        assert_eq!((h.notice(), h.questions()), (None, 0));
        // Молча поверх чужого не пишется.
        h.key("x");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.questions(), 1);
        assert_eq!(fs::read(h.path("a.txt")).unwrap(), [0x00, 0xff, 0xfe, b'a']);
    });
}

/// "Взять с диска" не удалось: сказано, вопрос стоит.
#[test]
fn refused_take_is_told() {
    both(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        h.key("x");
        h.change_on_disk("a.txt", "с диска\n");
        h.no_reads(true);
        h.key("Enter");
        h.settle();
        let path = h.path("a.txt").display().to_string();
        assert_eq!(
            h.notice(),
            Some((&*format!("{path}: нет прав"), Tone::Error))
        );
        assert_eq!(h.questions(), 1);
        h.no_reads(false);
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.txt"), "с диска\n");
    });
}

#[test]
fn refused_save_is_told_until_a_save_succeeds() {
    both(&[("a.txt", "раз\n"), ("b.txt", "два\n")], |h| {
        for name in ["a.txt", "b.txt"] {
            h.open(name, false);
            h.key("x");
        }
        h.no_writes(true);
        h.key("Ctrl+S");
        h.settle();
        let path = h.path("b.txt").display().to_string();
        let one = format!("не удалось сохранить {path}: нет прав");
        assert_eq!(h.notice(), Some((&*one, Tone::Error)));
        h.key("Down");
        assert_eq!(
            h.notice(),
            Some((&*one, Tone::Error)),
            "действие не снимает"
        );
        show(h, "сказано");
        h.key("Down");
        assert_eq!(h.notice(), Some((&*one, Tone::Error)));

        let paths = vec![h.path("a.txt"), h.path("b.txt")];
        let over = false;
        h.exec.send(TextsMsg::Save { paths, over });
        h.settle();
        let many = h.notice().unwrap().0;
        assert!(
            many.ends_with(": нет прав; не записано файлов: 2"),
            "{many}"
        );

        h.panic_at(Part::Status, At::On, 0);
        h.key("Down");
        h.assert_fell();
        h.key("Down");
        assert_eq!(
            h.notice().map(|it| it.1),
            Some(Tone::Error),
            "и сбой строки"
        );

        h.no_writes(false);
        h.key("Ctrl+S");
        assert!(h.notice().is_some(), "запись ещё идёт");
        h.settle();
        assert_eq!(h.notice(), None);
    });
}

#[test]
fn file_changed_outside_is_not_overwritten_and_told() {
    both(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        h.key("x");
        h.rewrite("a.txt", "чужое, подлиннее\n");
        h.key("Ctrl+S");
        h.settle();
        let (text, tone) = h.notice().unwrap();
        assert!(
            text.starts_with(&h.path("a.txt").display().to_string()),
            "{text}"
        );
        assert_eq!((tone, h.questions()), (Tone::Error, 1));
        assert_eq!(h.on_disk("a.txt"), "чужое, подлиннее\n");
    });
}

#[test]
fn closing_that_waits_for_a_save_is_told_over_everything() {
    both(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        h.key("x");
        h.key("Ctrl+S");
        show(h, "сказано");
        h.exec.close_requested();
        assert!(h.see::<Quitting>(&()).is_some());
        assert_eq!(
            h.notice(),
            Some(("окно закроется, когда файлы запишутся", Tone::Plain))
        );
        h.key("Down");
        assert_eq!(h.notice(), None);
        h.settle();
        assert!(!h.exec.closed(), "действие отменило закрытие");
    });
}

/// Нажатие мышью и колесо отменяют отложенное закрытие окна, как и клавиша.
#[test]
fn press_or_wheel_cancels_the_closing_that_waits() {
    for wheel in [false, true] {
        both(&[("a.txt", "раз\n")], |h| {
            h.open("a.txt", false);
            h.key("x");
            h.key("Ctrl+S");
            h.exec.close_requested();
            assert!(h.see::<Quitting>(&()).is_some());
            let at = h.at(&h.text_area("a.txt"), 0, 1);
            match wheel {
                true => h.wheel(at, 1.0),
                false => h.press(at, crate::exec::input::Button::Left),
            }
            h.settle();
            assert!(!h.exec.closed(), "колесо: {wheel}");
        });
    }
}

/// Сбой компонента или кода вне их: сообщение, нажатие по нему открывает журнал.
#[test]
fn failure_leads_to_the_journal() {
    both(
        &[("a.txt", "раз\n"), ("pepe.log", "журнал\n")],
        |h| {
            h.open("a.txt", false);
            h.exec.send(StatusMsg::Journal(h.path("pepe.log")));
            for part in [Part::Search, Part::Status] {
                h.panic_at(part, At::On, 0);
                h.key("Down");
                h.assert_fell();
                assert_eq!(h.notice(), Some((NOTICE, Tone::Error)), "{part:?}");
                h.wait(20_000);
            }
            h.key("Down");
            assert_eq!(h.notice(), None);
            h.exec.stumbled();
            h.exec.sleep_until();
            assert_eq!(h.notice(), Some((NOTICE, Tone::Error)));

            let path = middle(h, "a.txt");
            h.exec.pointer(path);
            assert_eq!(h.exec.cursor(), Cursor::Default);
            let at = middle(h, NOTICE);
            h.exec.pointer(at);
            assert_eq!(h.exec.cursor(), Cursor::Pointer);
            h.press(at, crate::exec::input::Button::Left);
            h.settle();
            let shown = h.see::<Shown>(&()).unwrap();
            assert_eq!(shown.active(), Some(&h.path("pepe.log")));
            assert_eq!(h.focus(), h.text_area("pepe.log"));

            // Прочие сообщения не нажимаются.
            show(h, "сказано");
            h.exec.pointer(middle(h, "сказано"));
            assert_eq!(h.exec.cursor(), Cursor::Default);
        },
    );
}

/// Действия не сделать: причина - в строке.
#[test]
fn refusal_is_told_in_the_line() {
    both(&[("a.txt", "раз\n"), ("b.txt", "два\n")], |h| {
        h.open("a.txt", false);
        h.ask_open("b.txt", true);
        h.key("x");
        let why = t(Label::EditWhileOpening);
        assert_eq!(h.notice(), Some((why, Tone::Plain)));
    });
}

/// Кодировка нажимается: подложка и рука, пока указатель на ней.
#[test]
fn encoding_is_lit_under_the_pointer() {
    both(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        let drawn = |h: &Harness| format!("{:?}", h.exec.drawn(&STATUS).next().unwrap());
        let rest = drawn(h);
        let at = middle(h, "UTF-8");
        h.exec.pointer(at);
        assert_eq!(h.exec.cursor(), Cursor::Pointer);
        assert_ne!(drawn(h), rest);
        h.exec.pointer(Point { x: at.x, y: 200.0 });
        assert_eq!(drawn(h), rest);
    });
}

#[test]
fn line_tells_about_the_shown_text() {
    let file = "\tтаб\r\nшир漢字окий\r\n    три\r\n";
    both(&[("a.rs", file), ("b.txt", "b\n")], |h| {
        assert!(shown(h).is_empty(), "ничего не показано");
        fs::create_dir_all(h.path("один/два")).unwrap();
        fs::rename(h.path("a.rs"), h.path("один/два/a.rs")).unwrap();
        let name = "один/два/a.rs";
        h.greeting(None);
        h.open(name, false);
        let path = "один / два / a.rs";
        assert_eq!(shown(h), [path, "Rust", "UTF-8", "CRLF · Таб", "1:1"]);
        h.key("Right");
        h.key("Right");
        assert_eq!(
            shown(h)[3..],
            ["CRLF · Таб", "1:6"],
            "таб - до своей ячейки"
        );
        h.exec.send(TextsMsg::Go {
            path: h.path(name),
            at: (1, 5).into(),
            cause: Cause::Quiet,
        });
        assert_eq!(shown(h)[3..], ["CRLF · 4", "2:8"], "широкий знак - две");

        let ready = |h: &mut Harness| {
            h.servers_ready();
            while h.exec.arrive() {}
            assert_eq!(shown(h)[1], "Rust · rust");
        };
        ready(h);
        h.exec.send(ConfigMsg::Flip(Language::Rust));
        assert_eq!(shown(h)[1], "UTF-8", "язык выключен");
        h.exec.send(ConfigMsg::Flip(Language::Rust));
        assert_eq!(shown(h)[1], "Rust", "новый сервер ещё не готов");
        ready(h);
        h.servers_die();
        h.settle();
        let notice = h.notice().map(|(text, _)| text.to_owned());
        assert!(notice.unwrap().contains("Ctrl+B"));
        h.key("Right");
        assert_eq!(shown(h)[1], "Rust");

        let decor = TextDecorations {
            problems: Arc::new(vec![(0, 0, 1, true), (1, 0, 1, false), (2, 0, 1, false)]),
            ..TextDecorations::default()
        };
        let path = h.path(name);
        h.exec.send(WitnessMsg::Decor(path, Box::new(decor)));
        assert_eq!(shown(h)[1..4], ["1", "2", "Rust"]);
        h.open("b.txt", false);
        assert_eq!(shown(h), ["b.txt", "UTF-8", "LF · 4", "1:1"]);
    });
}

#[test]
fn line_counts_carets_and_the_selected() {
    both(&[("a.txt", "имя имя\nимя\n")], |h| {
        h.open("a.txt", false);
        h.key("Alt+j");
        assert_eq!(shown(h)[1], "выделено: 3");
        h.key("Ctrl+F");
        h.work();
        assert_eq!(shown(h)[1], "UTF-8", "при строке ввода - нет");
        h.key("Esc");
        assert_eq!(shown(h)[1], "выделено: 3");
        h.key("Alt+j");
        h.key("Alt+j");
        assert_eq!(shown(h)[1], "3 курсора");
    });
}

/// У файла не с текстом - только путь.
#[test]
fn line_of_a_file_without_text_is_its_path() {
    both(&[], |h| {
        fs::write(h.path("a.bin"), [0x00, 0xff, 0xfe, b'a']).unwrap();
        h.open("a.bin", false);
        assert_eq!(shown(h), ["a.bin"]);
    });
}

/// Строка со всем сразу - точка в точку с `Painter`.
#[test]
fn line_is_drawn_as_before() {
    for (scale, theme) in [(1.0, "dark"), (1.5, "light"), (2.0, "dark")] {
        for (tone, percent) in [
            (Tone::Plain, None),
            (Tone::Error, Some(42)),
            (Tone::Done, Some(100)),
        ] {
            both(&[("a.rs", "имя\n")], |h| {
                let theme = Theme::named(theme).unwrap();
                h.configure(|settings| settings.theme = theme);
                h.exec.window(WindowView {
                    scale,
                    ..window(2.0 * WIDTH, HEIGHT)
                });
                h.open("a.rs", false);
                h.servers_ready();
                while h.exec.arrive() {}
                let problems = Arc::new(vec![(0, 0, 1, true), (0, 1, 2, false)]);
                let decor = TextDecorations {
                    problems,
                    ..TextDecorations::default()
                };
                let path = h.path("a.rs");
                h.exec.send(WitnessMsg::Decor(path, Box::new(decor)));
                let busy = ActivityView {
                    sign: Sign::Chatting,
                    since: h.exec.now(),
                    percent,
                };
                h.exec.send(WitnessMsg::Busy(Some(busy)));
                h.pass(SPIN * 5);
                h.exec.send(match tone {
                    Tone::Plain => StatusMsg::Show("сказано".into()),
                    Tone::Error => StatusMsg::Fail("сказано".into()),
                    Tone::Done => StatusMsg::Done("сказано".into()),
                });

                let place = place_of(&h.exec, &STATUS).unwrap().area();
                let (width, scale) = (2 * WIDTH as usize, scale as f32);
                assert_eq!(place.height, size(HEIGHT_OF, scale));
                let mut points = vec![0; width * HEIGHT as usize];
                h.exec.raster(&mut points, (width, HEIGHT as usize));
                let ours = &points[place.top * width..];
                let items = ["Rust · rust", "UTF-8", "LF · 4"].map(String::from);
                let status = Status {
                    path: "a.rs",
                    problems: (1, 1),
                    notice: Some(("сказано", tone)),
                    job: Some(Job {
                        label: "Claude",
                        percent,
                        turn: 5,
                    }),
                    encoding: Some(1),
                    served: true,
                    ..line(&items, "1:1")
                };
                let mut theirs = vec![0; width * place.height];
                let area = Area { top: 0, ..place };
                let mut painter = Painter::new();
                painter.set_theme(theme);
                let mut canvas = Canvas::new(&mut theirs, width, area);
                painter.status(&mut canvas, scale, &status);
                same(ours, &theirs, &format!("{tone:?} {scale}"));
            });
        }
    }
}

/// Каждый знак зажигает работа или ждёт своей задачи.
#[test]
fn every_sign_is_lit_or_awaited() {
    let lit = [
        Sign::Opening,
        Sign::Listing,
        Sign::Moving,
        Sign::Copying,
        Sign::Saving,
        Sign::SavingSettings,
        Sign::Searching,
        Sign::Replacing,
        Sign::Defining,
        Sign::Providing,
        Sign::Indexing,
        Sign::Referencing,
        Sign::CheckingEnvironment,
        Sign::Installing,
        Sign::ReadingVideoFrame,
        Sign::Branching,
        Sign::Viewing,
        Sign::Switching,
        Sign::Choosing,
        Sign::Connecting,
        Sign::Chatting,
    ];
    let awaited = UNLIT.iter().flat_map(|(_, signs)| signs.iter().copied());
    let mut known: Vec<String> = lit
        .into_iter()
        .chain(awaited)
        .map(|sign| format!("{sign:?}"))
        .collect();
    known.sort();
    known.dedup();
    assert_eq!(known.len(), 21);
}
