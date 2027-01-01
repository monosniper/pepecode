//! Сценарии строки статуса: сообщения, значок работы, сведения о показанном тексте, указатель над
//! ней.

use std::{fs, time::Duration};

use pepe_ui::{
    draw::parts::{Tone, WorkLook},
    text::{LanguageChoice, UiLanguage, UiText, t},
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
        input::{Button, CursorIcon, HitSpot, TooltipText},
        view::{Point, PointerTarget, Tooltip, Window, WorkId, WorkRank, WorkView},
    },
    panes::view::ShownFiles,
    status::{
        msg::{Notice, Origin, StatusMsg},
        view::{NOTICE_LIFETIME, SPINNER_INTERVAL, STATUS_AREA, StandingNotice, shown_work},
    },
    texts::msg::{JumpCause, OpenParams, TextsMsg},
};

/// Тексты, нарисованные в строке статуса, слева направо.
fn status_texts(h: &Harness) -> Vec<String> {
    let draw_list = h
        .exec
        .drawn(&STATUS_AREA)
        .next()
        .expect("строка нарисована");
    let mut texts = draw_list.texts();
    texts.sort_by(|left_text, right_text| left_text.left.total_cmp(&right_text.left));

    let texts = texts.iter().filter(|it| !it.text.is_empty());

    texts.map(|it| it.text.to_owned()).collect()
}

/// Работа, за которой следит `ObserverProbe`: просьба пользователя, начатая сейчас.
pub(super) fn own_work(h: &Harness, label: UiText) -> WorkView {
    WorkView {
        id: WorkId {
            component: ComponentId::ObserverProbe,
            number: 0,
        },
        label,
        look: WorkLook::Ring,
        rank: WorkRank::Requested,
        since: h.exec.now(),
        percent: None,
        can_stop: false,
        steps: None,
    }
}

fn show_message(h: &mut Harness, text: &str) {
    h.tell(Tone::Plain, text);
    assert_eq!(h.notice(), Some((text, Tone::Plain)));
}

/// Середина нарисованного текста `text`.
fn text_center(h: &Harness, text: &str) -> Point {
    let draw_list = h.exec.drawn(&STATUS_AREA).next().unwrap();
    let texts = draw_list.texts();
    let status_text = texts.iter().find(|it| it.text == text).expect(text);

    Point {
        x: f64::from(status_text.left + status_text.width / 2.0),
        y: HEIGHT - 10.0,
    }
}

/// Наводит указатель на ход показанной работы и возвращает место крестика; `None` - его нет.
pub(super) fn stop_cross(h: &mut Harness) -> Option<Point> {
    let work = shown_work(&h.exec.views())?;
    let label = text_center(h, t(work.label));
    h.exec.move_pointer(label);
    let width = h.see::<Window>(&())?.width as i32;
    let points = (0..width).map(|x| Point {
        x: f64::from(x),
        y: label.y,
    });
    let crosses: Vec<Point> = points
        .filter(|&at| {
            h.exec.move_pointer(at);

            hovered_spot(h) == Some(HitSpot::StopWork)
        })
        .collect();
    h.exec.move_pointer(label);

    crosses.get(crosses.len() / 2).copied()
}

fn hovered_spot(h: &Harness) -> Option<HitSpot> {
    let target = h.see::<PointerTarget>(&()).unwrap();

    target.hovered.as_ref().map(|(_, spot)| *spot)
}

/// Сообщение меняет язык вместе с интерфейсом: оно хранит фразу, а не строку.
#[test]
fn message_follows_the_language() {
    in_both_orders(&[], |h| {
        let choose = |h: &mut Harness, language| {
            h.configure(|settings| settings.ui_language = LanguageChoice::Fixed(language));
        };
        let origin = Origin::new(ComponentId::Status, UiText::Settings);
        let notice = Notice::new(origin, Tone::Error, UiText::NothingToUndo);
        h.exec.send(StatusMsg::Notify(notice));
        let russian = h.notice();
        assert_eq!(russian, Some((t(UiText::NothingToUndo), Tone::Error)));
        choose(h, UiLanguage::English);
        let english = h.notice();
        assert_eq!(english, Some((t(UiText::NothingToUndo), Tone::Error)));
        assert_ne!(russian, english);
        assert!(status_texts(h).contains(&t(UiText::NothingToUndo).to_owned()));
    });
}

#[test]
fn sign_goes_out_at_every_end_of_the_work() {
    in_both_orders(&[("a.txt", "раз\n"), ("b.txt", "два\n")], |h| {
        h.ask_open("a.txt", false);
        assert_eq!(h.query_works(), [UiText::WorkOpening]);
        assert_eq!(status_texts(h), ["Открытие"]);
        h.work();
        assert_eq!(h.query_works(), [], "ответ");
        assert!(!status_texts(h).contains(&"Открытие".into()));

        h.ask_open("b.txt", false);
        let finished_reads = h.run_works();
        assert_eq!(h.query_works(), [UiText::WorkOpening], "чтение идёт");
        h.close("b.txt");
        assert_eq!(h.query_works(), [], "отмена");
        h.finish(finished_reads);
        assert_eq!(h.text("b.txt"), "<закрыт>");

        h.key("§");
        h.key("Ctrl+S");
        assert_eq!(h.query_works(), [UiText::WorkSaving]);
        h.settle();
        assert_eq!(h.query_works(), [], "поток упал");
        assert_eq!(h.notice(), Some((t(UiText::InternalError), Tone::Error)));
        h.key("Ctrl+Z");

        h.ask_open("b.txt", false);
        h.panic_at(ComponentId::Texts, ComponentCall::OnEvent, 0);
        h.key("Down");
        h.assert_panicked();
        assert_eq!(h.query_works(), [UiText::WorkOpening], "читается снова");
        h.settle();
        assert_eq!(h.query_works(), [], "хозяин сброшен");
        assert_eq!(h.text("b.txt"), "два\n");
    });
}

/// При смене проекта чтение файлов прежнего отменено, и его значок исчезает.
#[test]
fn sign_of_the_former_project_goes_out() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        h.ask_open("a.txt", false);
        let root = h.path("другой");
        fs::create_dir_all(&root).unwrap();
        h.exec.set_project(root);
        assert_eq!(h.query_works(), [UiText::WorkListing], "каталог нового");
        h.settle();
        assert_eq!(h.text("a.txt"), "<закрыт>");
    });
}

#[test]
fn colours_hover_and_checks_light_nothing() {
    in_both_orders(&[("a.rs", "let имя = 1;\n")], |h| {
        h.open("a.rs", false);
        h.key("x");
        assert_eq!(h.query_works(), [], "разбор, серверу - правка");
        h.point("a.rs", 0, 1);
        assert_eq!(h.query_works(), [], "подсказка");
        h.work();
        assert_eq!(h.query_works(), [], "ответ сервера держится");
        h.watched(&["a.rs"]);
        h.receive_all();
        assert_eq!(h.query_works(), [], "сверка с диском");
    });
}

/// Из нескольких работ показана та, что начата раньше. У одинаковых работ один значок, и он виден
/// до конца последней.
#[test]
fn the_earliest_work_is_shown() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        let shown_work = |h: &Harness| status_texts(h)[1].clone();
        h.exec
            .send(ObserverProbeMsg::StartWork(UiText::WorkSearching, "первая"));
        h.wait(10);
        let work = WorkView {
            since: h.exec.now(),
            percent: Some(42),
            ..own_work(h, UiText::WorkIndexing)
        };
        h.exec.send(ObserverProbeMsg::ShowWorks(vec![work]));
        h.wait(10);
        h.exec
            .send(ObserverProbeMsg::StartWork(UiText::WorkCopying, "вторая"));
        h.exec
            .send(ObserverProbeMsg::StartWork(UiText::WorkSearching, "третья"));
        assert_eq!(
            h.query_works(),
            [UiText::WorkSearching, UiText::WorkCopying]
        );
        assert_eq!(shown_work(h), "Поиск");
        h.exec.send(ObserverProbeMsg::CancelWork("первая"));
        assert_eq!(
            h.query_works(),
            [UiText::WorkCopying, UiText::WorkSearching]
        );
        assert_eq!(status_texts(h)[1..3], ["Индексация", "42%"]);
        h.exec.send(ObserverProbeMsg::ShowWorks(Vec::new()));
        assert_eq!(shown_work(h), "Копирование");
        h.exec.send(ObserverProbeMsg::CancelWork("вторая"));
        assert_eq!(shown_work(h), "Поиск");
        h.exec.send(ObserverProbeMsg::CancelWork("третья"));
        assert_eq!(shown_work(h), "Текст");
    });
}

/// Чтение проекта сервером показано раньше просьбы пользователя, хотя начато позже, а она - раньше
/// фоновой работы, начатой до неё.
#[test]
fn important_work_is_shown_before_an_earlier_one() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        let background = WorkView {
            rank: WorkRank::Background,
            percent: Some(7),
            ..own_work(h, UiText::WorkReferencing)
        };
        h.exec
            .send(ObserverProbeMsg::ShowWorks(vec![background.clone()]));
        assert_eq!(h.shown_work(), Some(UiText::WorkReferencing));
        h.wait(10);
        h.exec.send(ObserverProbeMsg::StartWork(
            UiText::WorkSearching,
            "просьба",
        ));
        assert_eq!(h.shown_work(), Some(UiText::WorkSearching));
        h.wait(10);
        let preparing = WorkView {
            rank: WorkRank::Preparing,
            percent: Some(42),
            ..own_work(h, UiText::WorkIndexing)
        };
        h.exec.send(ObserverProbeMsg::ShowWorks(vec![
            background.clone(),
            preparing,
        ]));
        assert_eq!(status_texts(h), [t(UiText::WorkIndexing), "42%"]);
        h.exec.send(ObserverProbeMsg::ShowWorks(vec![background]));
        assert_eq!(h.shown_work(), Some(UiText::WorkSearching));
        h.exec.send(ObserverProbeMsg::CancelWork("просьба"));
        assert_eq!(status_texts(h), [t(UiText::WorkReferencing), "7%"]);
    });
}

#[test]
fn work_of_a_panicked_owner_is_cleared() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        let work = WorkView {
            since: h.exec.now(),
            percent: None,
            ..own_work(h, UiText::WorkIndexing)
        };
        h.exec.send(ObserverProbeMsg::ShowWorks(vec![work]));
        assert_eq!(status_texts(h), ["Индексация"]);
        h.panic_at(ComponentId::ObserverProbe, ComponentCall::OnEvent, 0);
        h.key("Down");
        h.assert_panicked();
        assert_eq!(status_texts(h), [t(UiText::InternalError)]);
    });
}

/// Значок вращается, требуя по кадру на поворот. Когда работы нет или показаны проценты, кадры не
/// нужны.
#[test]
fn sign_turns_by_a_frame_at_a_time() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        h.wait(3000);
        assert_eq!(h.exec.sleep_until(), None);
        h.exec
            .send(ObserverProbeMsg::StartWork(UiText::WorkSearching, "работа"));
        let (started_at, initial_count) = (h.exec.now(), h.exec.frame_count());
        assert_eq!(h.exec.sleep_until(), Some(started_at + SPINNER_INTERVAL));
        h.advance_and_wake(SPINNER_INTERVAL);
        h.advance_and_wake(SPINNER_INTERVAL);
        assert_eq!(h.exec.frame_count(), initial_count + 2);
        h.advance_and_wake(SPINNER_INTERVAL / 2);
        assert_eq!(h.exec.frame_count(), initial_count + 2);
        // Одна работа сменила другую без перерыва, поэтому вращение продолжается.
        h.exec
            .send(ObserverProbeMsg::StartWork(UiText::WorkCopying, "другая"));
        h.exec.send(ObserverProbeMsg::CancelWork("работа"));
        assert_eq!(
            h.exec.sleep_until(),
            Some(started_at + SPINNER_INTERVAL * 3)
        );
        h.exec.send(ObserverProbeMsg::CancelWork("другая"));
        assert_eq!(h.exec.sleep_until(), None);

        let mut work = WorkView {
            since: h.exec.now(),
            percent: None,
            ..own_work(h, UiText::WorkIndexing)
        };
        h.exec.send(ObserverProbeMsg::ShowWorks(vec![work.clone()]));
        let work_start = h.exec.now();
        assert_eq!(
            h.exec.sleep_until(),
            Some(work_start + SPINNER_INTERVAL),
            "вращение - заново"
        );
        work.percent = Some(0);
        h.exec.send(ObserverProbeMsg::ShowWorks(vec![work]));
        assert_eq!(h.exec.sleep_until(), None);
    });
}

fn stoppable_work(h: &Harness, can_stop: bool) -> WorkView {
    WorkView {
        percent: Some(36),
        can_stop,
        ..own_work(h, UiText::WorkFetching)
    }
}

/// Крестик виден только под указателем на работе, которую можно остановить; под указателем рука
/// только у него, подсказка тоже, а соседи не двигаются.
#[test]
fn cross_appears_beside_a_stoppable_work() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        let places = |h: &Harness| {
            let texts = h.exec.drawn(&STATUS_AREA).next().unwrap().texts();

            texts
                .iter()
                .map(|it| (it.text.to_owned(), it.left))
                .collect::<Vec<_>>()
        };
        let drawing = |h: &Harness| format!("{:?}", h.exec.drawn(&STATUS_AREA).next().unwrap());
        h.exec
            .send(ObserverProbeMsg::ShowWorks(vec![stoppable_work(h, false)]));
        let (resting_places, resting_drawing) = (places(h), drawing(h));
        assert_eq!(stop_cross(h), None);
        assert_eq!(drawing(h), resting_drawing, "остановить нельзя");

        h.exec
            .send(ObserverProbeMsg::ShowWorks(vec![stoppable_work(h, true)]));
        let cross = stop_cross(h).expect("крестик");
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default, "подпись");
        assert_eq!(places(h), resting_places);
        let shown_drawing = drawing(h);
        assert_ne!(shown_drawing, resting_drawing, "крестик нарисован");
        // Дорога от подписи до крестика его не прячет.
        let percent = text_center(h, "36%");
        for x in percent.x as i32..cross.x as i32 {
            h.exec.move_pointer(Point {
                x: f64::from(x),
                y: cross.y,
            });
            assert_ne!(drawing(h), resting_drawing, "{x}");
        }
        h.exec.move_pointer(cross);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        assert_ne!(drawing(h), shown_drawing, "подложка");
        assert_eq!(places(h), resting_places);
        h.wait(3000);
        let tooltip = h.see::<Tooltip>(&()).unwrap().as_ref().expect("подсказка");
        assert_eq!(tooltip.text, TooltipText::Text(t(UiText::StopWork).into()));
        assert_eq!((tooltip.anchor.width, tooltip.anchor.height), (20.0, 20.0));
        h.exec.move_pointer(Point { x: 5.0, y: 200.0 });
        assert_eq!(drawing(h), resting_drawing);
    });
}

/// Обычное сообщение и "готово" гаснут сами одним пробуждением, а ошибка ждёт действия.
#[test]
fn message_goes_out_by_itself_and_an_error_stays() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        // Без открытого текста других сроков нет: в нём мигал бы курсор.
        h.wait(3000);
        for tone in [Tone::Plain, Tone::Done] {
            h.tell(tone, "прежнее");
            h.advance_and_wake(NOTICE_LIFETIME / 2);
            // Срок считается от последнего сообщения.
            h.tell(tone, "сказано");
            let shown_at = h.exec.now();
            assert_eq!(h.exec.sleep_until(), Some(shown_at + NOTICE_LIFETIME));
            h.advance_and_wake(NOTICE_LIFETIME - Duration::from_millis(1));
            assert_eq!(h.notice().map(|it| it.0), Some("сказано"));
            h.advance_and_wake(Duration::from_millis(1));
            assert_eq!(h.notice(), None);
            assert_eq!(h.exec.sleep_until(), None);
        }
        h.tell(Tone::Plain, "сказано");
        h.tell(Tone::Error, "отказ");
        assert_eq!(h.exec.sleep_until(), None);
        h.advance_and_wake(NOTICE_LIFETIME * 2);
        assert_eq!(h.notice(), Some(("отказ", Tone::Error)));
    });
}

/// Работа, которую начал пользователь, убирает сообщение о прошлой. Работа, начатая сама вслед за
/// сообщением, его не трогает, а нажатие в самой строке - не новое дело.
#[test]
fn new_work_clears_the_message_about_the_past_one() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        for tone in [Tone::Done, Tone::Error] {
            h.exec.send(ObserverProbeMsg::StartWork(
                UiText::WorkSearching,
                "прежняя",
            ));
            h.tell(tone, "сказано");
            h.exec
                .send(ObserverProbeMsg::StartWork(UiText::WorkCopying, "следом"));
            assert!(h.notice().is_some(), "начата не пользователем");
            let in_status = Point {
                x: 2.0,
                y: HEIGHT - 10.0,
            };
            h.click_at(in_status, Button::Left);
            h.exec
                .send(ObserverProbeMsg::StartWork(UiText::WorkFetching, "сама"));
            assert!(h.notice().is_some(), "нажатие в строке");
            h.exec.send(ObserverProbeMsg::CancelWork("прежняя"));
            assert!(h.notice().is_some(), "конец работы");
            h.key("Down");
            h.exec
                .send(ObserverProbeMsg::StartWork(UiText::WorkReplacing, "новая"));
            assert_eq!(h.notice(), None);
            for name in ["следом", "сама", "новая"] {
                h.exec.send(ObserverProbeMsg::CancelWork(name));
            }
        }
    });
}

/// Клавиша, которая только закрыла вопрос, - ответ на него, а не новое дело: остаётся и ошибка.
#[test]
fn answer_without_a_work_keeps_the_message() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        h.key("x");
        h.key("Ctrl+W");
        assert!(h.title().is_some());
        h.tell(Tone::Error, "отказ");
        h.key("Esc");
        h.settle();
        assert_eq!(h.title(), None);
        assert_eq!(h.notice(), Some(("отказ", Tone::Error)));
    });
}

/// Ошибка видна, пока пользователь не взялся за другое; прокрутка - не другое дело. Обычное
/// сообщение гаснет само.
#[test]
fn error_lives_until_the_next_act() {
    let text = "строка\n".repeat(100);
    in_both_orders(&[("a.txt", &text)], |h| {
        h.open("a.txt", false);
        let text_area = h.text_area("a.txt");
        let fail = |h: &mut Harness| h.tell(Tone::Error, "сказано");
        fail(h);
        h.point("a.txt", 2, 2);
        h.change_on_disk("a.txt", "с диска\n");
        assert_eq!(h.notice().unwrap().0, "сказано");
        assert_eq!(status_texts(h)[1], "сказано");
        h.wheel(h.at(&text_area, 0, 0), 1.0);
        assert_eq!(h.notice().unwrap().0, "сказано", "колесо");

        let actions: [&dyn Fn(&mut Harness); 2] =
            [&|h| h.key("Down"), &|h| h.click(&text_area, 0, 0)];
        for action in actions {
            fail(h);
            action(h);
            assert_eq!(h.notice(), None);
            show_message(h, "сказано");
            action(h);
            assert_eq!(h.notice(), Some(("сказано", Tone::Plain)));
        }
    });
}

/// Переход ставит курсор на место без команды тексту, поэтому сообщение остаётся.
#[test]
fn jump_keeps_the_message() {
    in_both_orders(
        &[("a.txt", "раз\nдва\n"), ("b.txt", "раз\nдва\n")],
        |h| {
            h.open("a.txt", false);
            show_message(h, "сказано");
            let (path, position) = (h.path("a.txt"), (1, 0).into());
            h.exec.send(TextsMsg::MoveCaret {
                path,
                at: position,
                cause: JumpCause::NoHistory,
            });
            assert_eq!(h.notice(), Some(("сказано", Tone::Plain)));

            show_message(h, "сказано");
            h.ask_open("b.txt", false);
            h.settle();
            assert_eq!(
                h.notice(),
                Some(("сказано", Tone::Plain)),
                "открыт без места"
            );
            let (path, params) = (h.path("a.txt"), OpenParams::default());
            h.exec.send(TextsMsg::Open {
                path,
                at: Some((1, 0).into()),
                params,
            });
            assert_eq!(h.notice(), Some(("сказано", Tone::Plain)));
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

        // Открытый файл не удалось прочесть с диска: об этом сказано один раз.
        h.open("a.txt", false);
        h.no_reads(true);
        h.change_on_disk("a.txt", "другое, подлиннее\n");
        let path = h.path("a.txt").display().to_string();
        let expected_message = format!("{path}: не прочитан: нет прав");
        assert_eq!(h.notice(), Some((&*expected_message, Tone::Error)));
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
        assert_eq!(h.notice(), Some((t(UiText::NoGrammar), Tone::Error)));
    });
}

/// Файл на диске больше не текстовый: открытый текст остаётся, а сообщение показано один раз.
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
        h.advance_and_wake(NOTICE_LIFETIME);
        h.watched(&["a.txt"]);
        h.settle();
        assert_eq!((h.notice(), h.questions()), (None, 0));
        // Запись поверх изменения снаружи спрашивает, а не идёт молча.
        h.key("x");
        h.key("Ctrl+S");
        h.settle();
        assert_eq!(h.questions(), 1);
        assert_eq!(fs::read(h.path("a.txt")).unwrap(), [0x00, 0xff, 0xfe, b'a']);
    });
}

/// "Взять с диска" не удалось: об этом сказано, и вопрос остаётся.
#[test]
fn refused_take_is_reported() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        h.key("x");
        h.change_on_disk("a.txt", "с диска\n");
        h.no_reads(true);
        h.key("Left");
        h.key("Enter");
        h.settle();
        let path = h.path("a.txt").display().to_string();
        assert_eq!(
            h.notice(),
            Some((&*format!("{path}: нет прав"), Tone::Error))
        );
        assert_eq!(h.questions(), 1);
        h.no_reads(false);
        h.key("Left");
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
        let single_error = format!("не удалось сохранить {path}: нет прав");
        assert_eq!(h.notice(), Some((&*single_error, Tone::Error)));
        h.key("Down");
        assert_eq!(
            h.notice(),
            Some((&*single_error, Tone::Error)),
            "действие не снимает"
        );
        show_message(h, "сказано");
        h.advance_and_wake(NOTICE_LIFETIME);
        assert_eq!(h.notice(), Some((&*single_error, Tone::Error)));

        let paths = vec![h.path("a.txt"), h.path("b.txt")];
        h.exec.send(TextsMsg::Save {
            paths,
            overwrite: Overwrite::default(),
        });
        h.settle();
        let combined_error = h.notice().unwrap().0.to_owned();
        assert!(
            combined_error.ends_with(": нет прав; не записано файлов: 2"),
            "{combined_error}"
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
        h.advance_and_wake(PANIC_WINDOW);
        h.key("Down");
        assert_eq!(h.notice(), Some((&*combined_error, Tone::Error)));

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
        show_message(h, "сказано");
        h.exec.close_requested();
        assert!(
            h.see::<StandingNotice>(&ComponentId::UnsavedChanges)
                .is_some()
        );
        assert_eq!(
            h.notice(),
            Some(("окно закроется, когда файлы запишутся", Tone::Plain))
        );
        h.key("Down");
        assert_eq!(h.notice(), Some(("сказано", Tone::Plain)));
        h.settle();
        assert!(!h.exec.should_close(), "действие отменило закрытие");
    });
}

/// Нажатие мыши и колесо, как и клавиша, отменяют закрытие окна, которое ждёт записи.
#[test]
fn press_or_wheel_cancels_the_closing_that_waits() {
    for is_wheel in [false, true] {
        in_both_orders(&[("a.txt", "раз\n")], |h| {
            h.open("a.txt", false);
            h.key("x");
            h.key("Ctrl+S");
            h.exec.close_requested();
            assert!(
                h.see::<StandingNotice>(&ComponentId::UnsavedChanges)
                    .is_some()
            );
            let point = h.at(&h.text_area("a.txt"), 0, 1);
            match is_wheel {
                true => h.wheel(point, 1.0),
                false => h.click_at(point, Button::Left),
            }
            h.settle();
            assert!(!h.exec.should_close(), "колесо: {is_wheel}");
        });
    }
}

/// О панике компонента или кода вне компонентов говорит сообщение, и нажатие на него открывает
/// журнал.
#[test]
fn failure_leads_to_the_journal() {
    in_both_orders(
        &[("a.txt", "раз\n"), ("pepe.log", "журнал\n")],
        |h| {
            h.open("a.txt", false);
            for component in [ComponentId::Search, ComponentId::Status] {
                h.panic_at(component, ComponentCall::OnEvent, 0);
                h.key("Down");
                h.assert_panicked();
                assert_eq!(
                    h.notice(),
                    Some((t(UiText::InternalError), Tone::Error)),
                    "{component:?}"
                );
                h.advance_and_wake(PANIC_WINDOW);
            }
            h.key("Down");
            assert_eq!(h.notice(), None);
            h.exec.handle_internal_panic();
            h.exec.sleep_until();
            assert_eq!(h.notice(), Some((t(UiText::InternalError), Tone::Error)));

            let path_point = text_center(h, "a.txt");
            h.exec.move_pointer(path_point);
            assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
            let message_point = text_center(h, t(UiText::InternalError));
            h.exec.move_pointer(message_point);
            assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
            h.click_at(message_point, Button::Left);
            h.settle();
            let shown_files = h.see::<ShownFiles>(&()).unwrap();
            assert_eq!(shown_files.active(), Some(&h.path("pepe.log")));
            assert_eq!(h.focus(), h.text_area("pepe.log"));

            // Остальные сообщения не нажимаются.
            show_message(h, "сказано");
            h.exec.move_pointer(text_center(h, "сказано"));
            assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        },
    );
}

/// Когда действие выполнить нельзя, причина показана в строке статуса.
#[test]
fn refusal_is_reported_in_the_line() {
    in_both_orders(&[("a.txt", "раз\n"), ("b.txt", "два\n")], |h| {
        h.open("a.txt", false);
        h.ask_open("b.txt", true);
        h.key("x");
        let reason = t(UiText::EditWhileOpening);
        assert_eq!(h.notice(), Some((reason, Tone::Plain)));
    });
}

/// Кодировку можно нажать: под указателем у неё подложка, а сам указатель - рука.
#[test]
fn encoding_is_hovered_under_the_pointer() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        let drawn_text = |h: &Harness| format!("{:?}", h.exec.drawn(&STATUS_AREA).next().unwrap());
        let initial_drawing = drawn_text(h);
        let encoding_point = text_center(h, "UTF-8");
        h.exec.move_pointer(encoding_point);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        assert_ne!(drawn_text(h), initial_drawing);
        h.exec.move_pointer(Point {
            x: encoding_point.x,
            y: 200.0,
        });
        assert_eq!(drawn_text(h), initial_drawing);
    });
}

#[test]
fn line_tells_about_the_shown_text() {
    let source = "\tтаб\r\nшир漢字окий\r\n\tтри\r\n";
    in_both_orders(&[("a.rs", source), ("b.txt", "b\n")], |h| {
        assert!(status_texts(h).is_empty(), "ничего не показано");
        fs::create_dir_all(h.path("один/два")).unwrap();
        fs::rename(h.path("a.rs"), h.path("один/два/a.rs")).unwrap();
        let file_name = "один/два/a.rs";
        h.set_initialize_result(None);
        h.open(file_name, false);
        let shown_path = "один / два / a.rs";
        assert_eq!(
            status_texts(h),
            [shown_path, "Rust", "UTF-8", "CRLF · Таб 4", "1:1"]
        );
        h.key("Right");
        h.key("Right");
        assert_eq!(
            status_texts(h)[3..],
            ["CRLF · Таб 4", "1:6"],
            "таб - до своей ячейки"
        );
        h.exec.send(TextsMsg::MoveCaret {
            path: h.path(file_name),
            at: (1, 5).into(),
            cause: JumpCause::NoHistory,
        });
        assert_eq!(
            status_texts(h)[3..],
            ["CRLF · Таб 4", "2:8"],
            "широкий знак - две"
        );

        let finish_server_start = |h: &mut Harness| {
            h.servers_ready();
            h.receive_all();
            assert_eq!(status_texts(h)[1], "Rust · rust");
        };
        finish_server_start(h);
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
        assert_eq!(status_texts(h)[1], "Текст", "язык выключен");
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Rust));
        assert_eq!(status_texts(h)[1], "Rust", "новый сервер ещё не готов");
        finish_server_start(h);
        h.servers_die();
        h.settle();
        let notice = h.notice().map(|(text, _)| text.to_owned());
        assert!(notice.unwrap().contains("Ctrl+B"));
        h.key("Right");
        assert_eq!(status_texts(h)[1], "Rust");

        h.open("b.txt", false);
        assert_eq!(
            status_texts(h),
            ["b.txt", "Текст", "UTF-8", "LF · 4", "1:1"]
        );
    });
}

#[test]
fn line_counts_carets_and_the_selected() {
    in_both_orders(&[("a.txt", "имя имя\nимя\n")], |h| {
        h.open("a.txt", false);
        h.key("Alt+j");
        assert_eq!(status_texts(h)[1], "выделено: 3");
        h.key("Ctrl+F");
        h.work();
        assert_eq!(status_texts(h)[1], "Текст", "при строке ввода - нет");
        h.key("Esc");
        assert_eq!(status_texts(h)[1], "выделено: 3");
        h.key("Alt+j");
        h.key("Alt+j");
        assert_eq!(status_texts(h)[1], "3 курсора");
    });
}

/// Для файла, который не текст, показан только путь.
#[test]
fn line_of_a_file_without_text_is_its_path() {
    in_both_orders(&[], |h| {
        fs::write(h.path("a.bin"), [0x00, 0xff, 0xfe, b'a']).unwrap();
        h.open("a.bin", false);
        assert_eq!(status_texts(h), ["a.bin"]);
    });
}

/// Первая запись файла не удалась, а вторая прошла, пока писался другой: старой ошибки в строке
/// нет.
#[test]
fn error_of_a_write_goes_with_the_next_write_of_the_file() {
    for is_saved_again in [false, true] {
        in_both_orders(&[("a.txt", "a\n"), ("b.txt", "b\n")], |h| {
            for name in ["a.txt", "b.txt"] {
                h.open(name, false);
                h.key("x");
            }
            let save = |h: &mut Harness, names: &[&str]| {
                h.exec.send(TextsMsg::Save {
                    paths: names.iter().map(|name| h.path(name)).collect(),
                    overwrite: Default::default(),
                });
            };
            save(h, &["a.txt", "b.txt"]);
            // Записи идут по одной: первая отказала, пока вторая ждёт.
            h.no_writes(true);
            let first_write = h.run_works();
            h.finish(first_write);
            h.no_writes(false);
            if is_saved_again {
                save(h, &["a.txt"]);
            }
            h.settle();
            let dirty = (h.is_dirty("a.txt"), h.is_dirty("b.txt"));
            assert_eq!(dirty, (!is_saved_again, false));
            assert_eq!(h.notice().is_some(), !is_saved_again, "{:?}", h.notice());
        });
    }
}

/// Длинное сообщение укорачивается многоточием и не заходит на сведения о тексте справа.
#[test]
fn long_message_gives_way_to_the_text_summary() {
    in_both_orders(&[("a.rs", "let имя = 1;\n")], |h| {
        h.open("a.rs", false);
        let message = "ветка не переключена: ".to_owned() + &"очень длинный вывод git ".repeat(30);
        show_message(h, &message);
        let draw_list = h.exec.drawn(&STATUS_AREA).next().unwrap();
        let texts = draw_list.texts();
        let message_text = texts
            .iter()
            .find(|it| it.text.starts_with("ветка не переключена"))
            .unwrap();
        assert!(message_text.text.ends_with('…'), "{}", message_text.text);
        let right_texts: Vec<_> = (texts.iter())
            .filter(|it| it.left > message_text.left && it.text != message_text.text)
            .collect();
        assert!(!right_texts.is_empty(), "сведения справа на месте");
        for right_text in right_texts {
            assert!(
                message_text.left + message_text.width <= right_text.left,
                "{} над {}",
                message_text.text,
                right_text.text
            );
        }
    });
}

/// В узком окне сведения о тексте, которым не хватило места, не рисуются, а не уходят за край.
#[test]
fn items_do_not_leave_a_narrow_window() {
    in_both_orders(&[("a.txt", "раз\n")], |h| {
        h.open("a.txt", false);
        let items = |h: &Harness| {
            let draw_list = h.exec.drawn(&STATUS_AREA).next().unwrap();
            let texts = draw_list.texts().into_iter();

            texts
                .filter(|it| !it.text.is_empty())
                .map(|it| (it.left, it.text.to_owned()))
                .collect::<Vec<_>>()
        };
        let all_items = items(h).len();
        for width in [60.0, 90.0, 120.0] {
            h.resize(width, HEIGHT);
            let shown_items = items(h);
            assert!(
                shown_items.iter().all(|(left, _)| *left >= 0.0),
                "{shown_items:?}"
            );
            assert!(
                (1..all_items).contains(&shown_items.len()),
                "{shown_items:?}"
            );
        }
    });
}
