//! Строка статуса: сообщение, значок работы, сведения о показанном тексте, рисунок.

use std::{fs, sync::Arc};

use pepe_lib::infra::panics::NOTICE;
use pepe_ui::{
    draw::{TextDecorations, parts::Tone},
    text::{UiText, t},
};

use super::{
    harness::{HEIGHT, Harness, in_both_orders},
    probes::ObserverProbeMsg,
};
use crate::{
    config::{msg::ConfigMsg, view::Language},
    disk::msg::Overwrite,
    exec::{
        ComponentCall, ComponentId, PANIC_WINDOW,
        input::CursorIcon,
        view::{ActivityView, Point, WorkIndicator, WorkIndicators},
    },
    panes::view::ShownFiles,
    registry::UNUSED_INDICATORS,
    status::{
        msg::StatusMsg,
        view::{SPINNER_INTERVAL, STATUS_AREA},
    },
    texts::msg::{JumpCause, OpenParams, TextsMsg},
    unsaved_changes::view::ExitPending,
};

/// Нарисованные тексты строки слева направо.
fn shown(h: &Harness) -> Vec<String> {
    let list = h
        .exec
        .drawn(&STATUS_AREA)
        .next()
        .expect("строка нарисована");
    let mut texts = list.texts();
    texts.sort_by(|one, other| one.left.total_cmp(&other.left));

    let texts = texts.iter().filter(|it| !it.text.is_empty());

    texts.map(|it| it.text.to_owned()).collect()
}

/// Показанные значки наших работ.
fn signs(h: &Harness) -> Vec<WorkIndicator> {
    let working = h.see::<WorkIndicators>(&()).unwrap().iter();

    working.map(|(indicator, _)| *indicator).collect()
}

fn show(h: &mut Harness, text: &str) {
    h.exec.send(StatusMsg::Show(text.into()));
    assert_eq!(h.notice(), Some((text, Tone::Plain)));
}

/// Середина нарисованного текста `text`.
fn middle(h: &Harness, text: &str) -> Point {
    let list = h.exec.drawn(&STATUS_AREA).next().unwrap();
    let texts = list.texts();
    let found = texts.iter().find(|it| it.text == text).expect(text);

    Point {
        x: f64::from(found.left + found.width / 2.0),
        y: HEIGHT - 10.0,
    }
}

#[test]
fn sign_goes_out_at_every_end_of_the_work() {
    in_both_orders(&[("a.txt", "раз\n"), ("b.txt", "два\n")], |h| {
        h.ask_open("a.txt", false);
        assert_eq!(signs(h), [WorkIndicator::Opening]);
        assert_eq!(shown(h), ["Открытие"]);
        h.work();
        assert_eq!(signs(h), [], "ответ");
        assert!(!shown(h).contains(&"Открытие".into()));

        h.ask_open("b.txt", false);
        let taken = h.run_works();
        assert_eq!(signs(h), [WorkIndicator::Opening], "чтение идёт");
        h.close("b.txt");
        assert_eq!(signs(h), [], "отмена");
        h.finish(taken);
        assert_eq!(h.text("b.txt"), "<закрыт>");

        h.key("§");
        h.key("Ctrl+S");
        assert_eq!(signs(h), [WorkIndicator::Saving]);
        h.settle();
        assert_eq!(signs(h), [], "поток упал");
        assert_eq!(h.notice(), Some((NOTICE, Tone::Error)));
        h.key("Ctrl+Z");

        h.ask_open("b.txt", false);
        h.panic_at(ComponentId::Texts, ComponentCall::OnEvent, 0);
        h.key("Down");
        h.assert_panicked();
        assert_eq!(signs(h), [], "хозяин сброшен");
    });
}

/// Чтение файлов закрываемого проекта никому не нужно.
#[test]
fn sign_of_the_former_project_goes_out() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        h.ask_open("a.txt", false);
        let root = h.path("другой");
        fs::create_dir_all(&root).unwrap();
        h.exec.set_project(root);
        assert_eq!(signs(h), [WorkIndicator::Listing], "каталог нового");
        h.settle();
        assert_eq!(h.text("a.txt"), "<закрыт>");
    });
}

#[test]
fn colours_hover_and_checks_light_nothing() {
    in_both_orders(&[("a.rs", "let имя = 1;\n")], |h| {
        h.open("a.rs", false);
        h.key("x");
        assert_eq!(signs(h), [], "разбор, серверу - правка");
        h.point("a.rs", 0, 1);
        assert_eq!(signs(h), [], "подсказка");
        h.work();
        assert_eq!(signs(h), [], "ответ сервера держится");
        h.watched(&["a.rs"]);
        while h.exec.receive_background() {}
        assert_eq!(signs(h), [], "сверка с диском");
    });
}

/// Из двух работ показана начатая раньше; одинаковые - один значок до конца последней.
#[test]
fn the_earliest_work_is_shown() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        let of = |h: &Harness| shown(h)[1].clone();
        h.exec.send(ObserverProbeMsg::StartWork(
            WorkIndicator::Searching,
            "первая",
        ));
        h.wait(10);
        let busy = ActivityView {
            indicator: WorkIndicator::ScanningProject,
            since: h.exec.now(),
            percent: Some(42),
        };
        h.exec.send(ObserverProbeMsg::ShowActivity(Some(busy)));
        h.wait(10);
        h.exec.send(ObserverProbeMsg::StartWork(
            WorkIndicator::Copying,
            "вторая",
        ));
        h.exec.send(ObserverProbeMsg::StartWork(
            WorkIndicator::Searching,
            "третья",
        ));
        assert_eq!(signs(h), [WorkIndicator::Searching, WorkIndicator::Copying]);
        assert_eq!(of(h), "Поиск");
        h.exec.send(ObserverProbeMsg::CancelWork("первая"));
        assert_eq!(signs(h), [WorkIndicator::Copying, WorkIndicator::Searching]);
        assert_eq!(shown(h)[1..3], ["Индексация", "42%"]);
        h.exec.send(ObserverProbeMsg::ShowActivity(None));
        assert_eq!(of(h), "Копирование");
        h.exec.send(ObserverProbeMsg::CancelWork("вторая"));
        assert_eq!(of(h), "Поиск");
        h.exec.send(ObserverProbeMsg::CancelWork("третья"));
        assert_eq!(of(h), "UTF-8");
    });
}

#[test]
fn activity_of_a_panicked_owner_is_cleared() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        let busy = ActivityView {
            indicator: WorkIndicator::ScanningProject,
            since: h.exec.now(),
            percent: None,
        };
        h.exec.send(ObserverProbeMsg::ShowActivity(Some(busy)));
        assert_eq!(shown(h), ["Индексация"]);
        h.panic_at(ComponentId::ObserverProbe, ComponentCall::OnEvent, 0);
        h.key("Down");
        h.assert_panicked();
        assert_eq!(shown(h), [NOTICE]);
    });
}

/// Значок вращается по своему времени и кадра на ход; с процентами и без работы кадров нет.
#[test]
fn sign_turns_by_a_frame_at_a_time() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        h.wait(3000);
        assert_eq!(h.exec.sleep_until(), None);
        h.exec.send(ObserverProbeMsg::StartWork(
            WorkIndicator::Searching,
            "работа",
        ));
        let (start, frames) = (h.exec.now(), h.exec.frame_count());
        assert_eq!(h.exec.sleep_until(), Some(start + SPINNER_INTERVAL));
        h.advance_and_wake(SPINNER_INTERVAL);
        h.advance_and_wake(SPINNER_INTERVAL);
        assert_eq!(h.exec.frame_count(), frames + 2);
        h.advance_and_wake(SPINNER_INTERVAL / 2);
        assert_eq!(h.exec.frame_count(), frames + 2);
        // Работа сменилась без перерыва - вращение то же.
        h.exec.send(ObserverProbeMsg::StartWork(
            WorkIndicator::Copying,
            "другая",
        ));
        h.exec.send(ObserverProbeMsg::CancelWork("работа"));
        assert_eq!(h.exec.sleep_until(), Some(start + SPINNER_INTERVAL * 3));
        h.exec.send(ObserverProbeMsg::CancelWork("другая"));
        assert_eq!(h.exec.sleep_until(), None);

        let mut busy = ActivityView {
            indicator: WorkIndicator::ScanningProject,
            since: h.exec.now(),
            percent: None,
        };
        h.exec.send(ObserverProbeMsg::ShowActivity(Some(busy)));
        let start = h.exec.now();
        assert_eq!(
            h.exec.sleep_until(),
            Some(start + SPINNER_INTERVAL),
            "вращение - заново"
        );
        busy.percent = Some(0);
        h.exec.send(ObserverProbeMsg::ShowActivity(Some(busy)));
        assert_eq!(h.exec.sleep_until(), None);
    });
}

#[test]
fn message_lives_until_the_next_act() {
    let text = "строка\n".repeat(100);
    in_both_orders(&[("a.txt", &text)], |h| {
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

/// Переход ставит курсор на место, не командой: строка статуса стоит.
#[test]
fn jump_keeps_the_message() {
    in_both_orders(
        &[("a.txt", "раз\nдва\n"), ("b.txt", "раз\nдва\n")],
        |h| {
            h.open("a.txt", false);
            show(h, "сказано");
            let (path, at) = (h.path("a.txt"), (1, 0).into());
            h.exec.send(TextsMsg::MoveCaret {
                path,
                at,
                cause: JumpCause::NoHistory,
            });
            assert_eq!(h.notice(), Some(("сказано", Tone::Plain)));

            show(h, "сказано");
            h.ask_open("b.txt", false);
            h.settle();
            assert!(h.notice().is_some(), "открыт без места");
            let (path, how) = (h.path("a.txt"), OpenParams::default());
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
fn unread_file_is_reported_with_its_name() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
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
fn refused_highlighting_is_reported() {
    in_both_orders(&[("a.rs", "let a = 1;\n")], |h| {
        h.no_grammar(Language::Rust);
        h.open("a.rs", false);
        assert_eq!(h.notice(), Some(("грамматики нет", Tone::Error)));
    });
}

/// В файле больше не текст: открытый текст остаётся, сказано один раз.
#[test]
fn file_that_is_no_longer_text_is_reported() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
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
        // Молча поверх изменения снаружи не пишется.
        h.key("x");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.questions(), 1);
        assert_eq!(fs::read(h.path("a.txt")).unwrap(), [0x00, 0xff, 0xfe, b'a']);
    });
}

/// "Взять с диска" не удалось: сказано, вопрос стоит.
#[test]
fn refused_take_is_reported() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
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
fn refused_save_is_reported_until_a_save_succeeds() {
    in_both_orders(&[("a.txt", "раз\n"), ("b.txt", "два\n")], |h| {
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
        h.exec.send(TextsMsg::Save {
            paths,
            overwrite: Overwrite::default(),
        });
        h.settle();
        let many = h.notice().unwrap().0;
        assert!(
            many.ends_with(": нет прав; не записано файлов: 2"),
            "{many}"
        );

        h.panic_at(ComponentId::Status, ComponentCall::OnEvent, 0);
        h.key("Down");
        h.assert_panicked();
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
fn file_changed_outside_is_not_overwritten_and_reported() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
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
fn closing_that_waits_for_a_save_is_reported_over_everything() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        h.key("x");
        h.key("Ctrl+S");
        show(h, "сказано");
        h.exec.close_requested();
        assert!(h.see::<ExitPending>(&()).is_some());
        assert_eq!(
            h.notice(),
            Some(("окно закроется, когда файлы запишутся", Tone::Plain))
        );
        h.key("Down");
        assert_eq!(h.notice(), None);
        h.settle();
        assert!(!h.exec.should_close(), "действие отменило закрытие");
    });
}

/// Нажатие мышью и колесо отменяют отложенное закрытие окна, как и клавиша.
#[test]
fn press_or_wheel_cancels_the_closing_that_waits() {
    for wheel in [false, true] {
        in_both_orders(&[("a.txt", "раз\n")], |h| {
            h.open("a.txt", false);
            h.key("x");
            h.key("Ctrl+S");
            h.exec.close_requested();
            assert!(h.see::<ExitPending>(&()).is_some());
            let at = h.at(&h.text_area("a.txt"), 0, 1);
            match wheel {
                true => h.wheel(at, 1.0),
                false => h.click_at(at, crate::exec::input::Button::Left),
            }
            h.settle();
            assert!(!h.exec.should_close(), "колесо: {wheel}");
        });
    }
}

/// Паника компонента или кода вне их: сообщение, нажатие по нему открывает журнал.
#[test]
fn failure_leads_to_the_journal() {
    in_both_orders(
        &[("a.txt", "раз\n"), ("pepe.log", "журнал\n")],
        |h| {
            h.open("a.txt", false);
            h.exec.send(StatusMsg::Journal(h.path("pepe.log")));
            for part in [ComponentId::Search, ComponentId::Status] {
                h.panic_at(part, ComponentCall::OnEvent, 0);
                h.key("Down");
                h.assert_panicked();
                assert_eq!(h.notice(), Some((NOTICE, Tone::Error)), "{part:?}");
                h.advance_and_wake(PANIC_WINDOW);
            }
            h.key("Down");
            assert_eq!(h.notice(), None);
            h.exec.handle_internal_panic();
            h.exec.sleep_until();
            assert_eq!(h.notice(), Some((NOTICE, Tone::Error)));

            let path = middle(h, "a.txt");
            h.exec.move_pointer(path);
            assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
            let at = middle(h, NOTICE);
            h.exec.move_pointer(at);
            assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
            h.click_at(at, crate::exec::input::Button::Left);
            h.settle();
            let shown = h.see::<ShownFiles>(&()).unwrap();
            assert_eq!(shown.active(), Some(&h.path("pepe.log")));
            assert_eq!(h.focus(), h.text_area("pepe.log"));

            // Прочие сообщения не нажимаются.
            show(h, "сказано");
            h.exec.move_pointer(middle(h, "сказано"));
            assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        },
    );
}

/// Действия не сделать: причина - в строке.
#[test]
fn refusal_is_reported_in_the_line() {
    in_both_orders(&[("a.txt", "раз\n"), ("b.txt", "два\n")], |h| {
        h.open("a.txt", false);
        h.ask_open("b.txt", true);
        h.key("x");
        let why = t(UiText::EditWhileOpening);
        assert_eq!(h.notice(), Some((why, Tone::Plain)));
    });
}

/// Кодировка нажимается: подложка и рука, пока указатель на ней.
#[test]
fn encoding_is_hovered_under_the_pointer() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        let drawn = |h: &Harness| format!("{:?}", h.exec.drawn(&STATUS_AREA).next().unwrap());
        let rest = drawn(h);
        let at = middle(h, "UTF-8");
        h.exec.move_pointer(at);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        assert_ne!(drawn(h), rest);
        h.exec.move_pointer(Point { x: at.x, y: 200.0 });
        assert_eq!(drawn(h), rest);
    });
}

#[test]
fn line_tells_about_the_shown_text() {
    let file = "\tтаб\r\nшир漢字окий\r\n    три\r\n";
    in_both_orders(&[("a.rs", file), ("b.txt", "b\n")], |h| {
        assert!(shown(h).is_empty(), "ничего не показано");
        fs::create_dir_all(h.path("один/два")).unwrap();
        fs::rename(h.path("a.rs"), h.path("один/два/a.rs")).unwrap();
        let name = "один/два/a.rs";
        h.set_initialize_result(None);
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
        h.exec.send(TextsMsg::MoveCaret {
            path: h.path(name),
            at: (1, 5).into(),
            cause: JumpCause::NoHistory,
        });
        assert_eq!(shown(h)[3..], ["CRLF · 4", "2:8"], "широкий знак - две");

        let ready = |h: &mut Harness| {
            h.servers_ready();
            while h.exec.receive_background() {}
            assert_eq!(shown(h)[1], "Rust · rust");
        };
        ready(h);
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
        assert_eq!(shown(h)[1], "UTF-8", "язык выключен");
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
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
        h.exec
            .send(ObserverProbeMsg::Decorate(path, Box::new(decor)));
        assert_eq!(shown(h)[1..4], ["1", "2", "Rust"]);
        h.open("b.txt", false);
        assert_eq!(shown(h), ["b.txt", "UTF-8", "LF · 4", "1:1"]);
    });
}

#[test]
fn line_counts_carets_and_the_selected() {
    in_both_orders(&[("a.txt", "имя имя\nимя\n")], |h| {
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
    in_both_orders(&[], |h| {
        fs::write(h.path("a.bin"), [0x00, 0xff, 0xfe, b'a']).unwrap();
        h.open("a.bin", false);
        assert_eq!(shown(h), ["a.bin"]);
    });
}

#[test]
fn every_sign_is_shown_or_awaited() {
    let hovered = [
        WorkIndicator::Opening,
        WorkIndicator::Listing,
        WorkIndicator::Moving,
        WorkIndicator::Copying,
        WorkIndicator::Saving,
        WorkIndicator::SavingSettings,
        WorkIndicator::Searching,
        WorkIndicator::Replacing,
        WorkIndicator::QueryingServer,
        WorkIndicator::InstallingServer,
        WorkIndicator::ScanningProject,
        WorkIndicator::IndexingUsages,
        WorkIndicator::CheckingEnvironment,
        WorkIndicator::Installing,
        WorkIndicator::ReadingVideoFrame,
        WorkIndicator::LoadingBranches,
        WorkIndicator::PreparingReview,
        WorkIndicator::SwitchingBranch,
        WorkIndicator::ChoosingFolder,
        WorkIndicator::Connecting,
        WorkIndicator::Chatting,
    ];
    let awaited = UNUSED_INDICATORS
        .iter()
        .flat_map(|(_, indicators)| indicators.iter().copied());
    let mut known: Vec<String> = hovered
        .into_iter()
        .chain(awaited)
        .map(|indicator| format!("{indicator:?}"))
        .collect();
    known.sort();
    known.dedup();
    assert_eq!(known.len(), 21);
}
