//! Обновление редактора: когда проверяется, что говорит о каждом исходе, загрузка с отменой,
//! установка, перезапуск и поставленное другим окном.

use std::{path::PathBuf, time::Duration};

use pepe_core::local_revisions;
use pepe_lib::{
    infra::{failure::Failure, panics::internal_error},
    updates::{UpdateError, Version},
};
use pepe_ui::{
    draw::parts::{StatusSlot, Tone},
    text::{Phrase, UiText, Wording, t},
};

use super::harness::{Harness, in_both_orders, in_both_orders_from};
use crate::{
    config::msg::ConfigMsg,
    exec::{
        ComponentId,
        input::{Button, CursorIcon},
        place_of,
        view::{AreaId, Point, Stack},
        work::Answer,
    },
    panes::view::ShownFiles,
    session::view::SAVE_INTERVAL,
    settings_screen::view::SCREEN,
    status::view::{STATUS_AREA, shown_part},
    system::{EMPTY_WINDOW_FLAG, REQUEST_FLAG, System, UpdateSetup},
    texts::view::Text,
    updates::{
        msg::UpdatesMsg,
        view::{
            CHECK_INTERVAL, CheckTime, MIN_CHECK_INTERVAL, NewReleases, RestartWarning,
            UPDATE_CARD, UpdateStatus, UpdateStatusView, restart_arguments,
        },
    },
    viewers::view::{ViewerContent, ViewerContentView, viewer_area},
};

pub(super) const RUNNING: &str = "1.0.0-beta.1";
pub(super) const NEW: &str = "1.0.0-beta.2";
const NEXT: &str = "1.0.0-beta.3";
const SIZE: usize = 15 << 20;

/// Описание выпуска `version`: в нём изменения `changes`, а до него была запущенная версия.
pub(super) fn description(version: &str, changes: &[&str]) -> String {
    serde_json::json!({
        "version": version,
        "url": "https://github.com/monosniper/pepecode/a.tar.gz",
        "size": SIZE,
        "sha256": "00",
        "releases": [
            {"version": version, "date": "2026-12-22", "changes": changes},
            {"version": RUNNING, "date": "2026-12-21", "changes": ["Первая бета"]},
        ],
    })
    .to_string()
}

impl Harness {
    /// Редактор стоит версией `RUNNING`, последний выпуск - `latest` (пусто - нет связи).
    pub(super) fn install_running(&mut self, latest: &str) {
        let versions = self.path("").with_extension("versions");
        self.updates(|updates| {
            updates.setup = UpdateSetup {
                is_configured: true,
                versions: Some(versions),
            };
            updates.linked_version = Version::parse(RUNNING).ok();
            updates.latest = latest.into();
        });
    }

    pub(super) fn start_updates(&mut self) {
        self.exec.send(UpdatesMsg::Start);
        self.settle();
    }

    pub(super) fn update_status(&self) -> UpdateStatusView {
        self.see::<UpdateStatus>(&()).unwrap().clone()
    }

    fn is_card_open(&self) -> bool {
        self.is_visible(&UPDATE_CARD)
    }

    /// Метка об обновлении в строке состояния.
    fn update_mark(&self) -> Option<String> {
        let mark = shown_part(&self.exec.views(), StatusSlot::UpdateMark)?;

        Some(mark.text.to_string())
    }

    fn send(&mut self, msg: UpdatesMsg) {
        self.exec.send(msg);
        self.settle();
    }

    /// Нажимает кнопку плашки и доводит до конца всё, что она начала.
    fn press_card(&mut self, button: &str) {
        self.click_label(&UPDATE_CARD, button);
        self.settle();
    }

    /// Нажимает "Обновить", а после отказа - "Повторить".
    fn press_update(&mut self) {
        if !self.is_card_open() {
            self.press_mark();
        }
        let button = match self.update_status() {
            UpdateStatusView::UpdateFailed(_) => "Повторить",
            _ => "Обновить",
        };
        self.press_card(button);
    }

    /// Нажимает крестик плашки.
    fn press_cross(&mut self) {
        let card = place_of(&self.exec, &UPDATE_CARD).expect("плашка");
        let cross = Point {
            x: card.x + card.width - 26.0,
            y: card.y + 26.0,
        };
        self.click_at(cross, Button::Left);
        self.settle();
    }

    /// Нажимает метку в строке статуса.
    fn press_mark(&mut self) {
        let label = self.update_mark().expect("метка");
        self.click_label(&STATUS_AREA, &label);
        self.settle();
    }

    /// Открывает раздел "О программе".
    fn open_about(&mut self) {
        self.key("Ctrl+Comma");
        self.key("Shift+Tab");
        self.settle();
    }

    /// Просит проверку кнопкой раздела "О программе"; раздел остаётся открыт.
    fn click_check(&mut self) {
        self.open_about();
        let button = match self.update_status() {
            UpdateStatusView::CheckFailed(_) => "Повторить",
            _ => "Проверить обновления",
        };
        self.click_label(&SCREEN, button);
    }

    fn check_by_button(&mut self) {
        self.click_check();
        self.settle();
        self.key("Esc");
    }

    fn fetch_count(&self) -> usize {
        self.updates(|updates| updates.fetch_count)
    }

    /// Команда `pepe` теперь ведёт на версию `number`, и слежка об этом сообщила.
    fn link_from_outside(&mut self, number: &str) {
        self.updates(|updates| updates.linked_version = Version::parse(number).ok());
        self.versions_changed();
        self.settle();
    }

    fn switch_own_checks(&mut self, is_on: bool) {
        self.configure(|settings| settings.check_updates = is_on);
        self.settle();
    }
}

fn available(number: &str, changes: &[&str], change_count: usize) -> UpdateStatusView {
    UpdateStatusView::Available {
        number: number.into(),
        changes: changes.iter().map(|&change| change.into()).collect(),
        change_count,
    }
}

fn ready(number: &str, warning: RestartWarning) -> UpdateStatusView {
    UpdateStatusView::Ready {
        number: number.into(),
        warning,
    }
}

/// Без ключа и у сборки из исходников ничего не качается, даже по просьбе.
#[test]
fn without_a_key_or_an_installation_nothing_is_checked() {
    in_both_orders(&[], |h| {
        assert_eq!(h.update_status(), UpdateStatusView::NotConfigured);
        h.start_updates();
        h.send(UpdatesMsg::Check);
        assert_eq!(h.update_status(), UpdateStatusView::NotConfigured);
        h.updates(|updates| updates.setup.is_configured = true);
        h.start_updates();
        h.send(UpdatesMsg::Check);
        assert_eq!(h.update_status(), UpdateStatusView::FromSources);
        h.advance_and_wake(CHECK_INTERVAL);
        h.settle();
        assert_eq!(h.fetch_count(), 0);
        assert_eq!(h.exec.next_deadline(), None);
    });
}

/// При запуске о вышедшей версии говорит плашка. Убранная, она оставляет метку, а при следующем
/// запуске о той же версии не всплывает; о следующей - всплывает снова.
#[test]
fn new_version_is_told_once() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно", "Другое"]));
        h.start_updates();
        assert_eq!(h.update_status(), available(NEW, &["Одно", "Другое"], 2));
        assert_eq!((h.is_card_open(), h.update_mark()), (true, None));
        let releases = h.see::<NewReleases>(&()).unwrap();
        assert_eq!(releases.len(), 1);

        h.press_cross();
        let mark = Some(NEW.to_owned());
        assert_eq!((h.is_card_open(), h.update_mark()), (false, mark.clone()));
        h.press_mark();
        assert_eq!((h.is_card_open(), h.update_mark()), (true, mark.clone()));
        h.press_mark();
        assert!(!h.is_card_open());

        // Компонент всё забыл, а на диске версия отложена.
        h.exec.panic_component(ComponentId::Updates);
        h.settle();
        assert_eq!((h.is_card_open(), h.update_mark()), (false, mark.clone()));
        h.start_updates();
        assert_eq!((h.is_card_open(), h.update_mark()), (false, mark));
        h.updates(|updates| updates.latest = description(NEXT, &["Третье"]));
        h.advance_and_wake(CHECK_INTERVAL);
        h.settle();
        assert_eq!(h.update_status(), available(NEXT, &["Третье"], 1));
        assert_eq!((h.is_card_open(), h.update_mark()), (true, None));
    });
}

/// "Ещё N" считает изменения всех пропущенных версий, а пункты - только последней.
#[test]
fn changes_of_every_missed_version_are_counted() {
    in_both_orders(&[], |h| {
        let latest = serde_json::json!({
            "version": NEXT, "url": "", "size": 1, "sha256": "",
            "releases": [
                {"version": NEXT, "date": "2026-12-23", "changes": ["а", "б"]},
                {"version": NEW, "date": "2026-12-22", "changes": ["в", "г", "д"]},
                {"version": RUNNING, "date": "2026-12-21", "changes": ["е"]},
            ],
        });
        h.install_running(&latest.to_string());
        h.start_updates();
        assert_eq!(h.update_status(), available(NEXT, &["а", "б"], 5));
        assert_eq!(h.see::<NewReleases>(&()).unwrap().len(), 2);
    });
}

/// Прежняя и та же версии не предлагаются.
#[test]
fn older_version_is_not_offered() {
    in_both_orders(&[], |h| {
        for number in ["0.9.0", RUNNING] {
            h.install_running(&description(number, &["Старое"]));
            h.start_updates();
            h.check_by_button();
            assert!(matches!(h.update_status(), UpdateStatusView::Latest(_)));
            assert!(!h.is_card_open());
            assert!(h.see::<NewReleases>(&()).unwrap().is_empty());
        }
    });
}

/// Сам редактор проверяет при запуске и раз в сутки, но не чаще раза в час: окно, открытое раньше,
/// берёт сохранённое описание.
#[test]
fn own_checks_go_once_a_day_and_not_more_often_than_hourly() {
    in_both_orders(&[], |h| {
        h.install_running(&description(RUNNING, &["Первая"]));
        h.start_updates();
        assert_eq!(h.fetch_count(), 1);
        h.advance_and_wake(MIN_CHECK_INTERVAL - Duration::from_secs(1));
        h.start_updates();
        assert_eq!(h.fetch_count(), 1, "недавнее описание");
        let latest_at = |h: &Harness| match h.update_status() {
            UpdateStatusView::Latest(CheckTime { time, .. }) => time.map(|it| (it.hour, it.minute)),
            status => panic!("{status:?}"),
        };
        assert_eq!(latest_at(h), Some((14, 2)), "время прежней проверки");
        // Сутки считаются от проверки, а не от запуска.
        h.advance_and_wake(CHECK_INTERVAL - MIN_CHECK_INTERVAL);
        h.settle();
        assert_eq!(h.fetch_count(), 1);
        h.advance_and_wake(Duration::from_secs(1));
        h.settle();
        assert_eq!(h.fetch_count(), 2);
        h.advance_and_wake(MIN_CHECK_INTERVAL);
        h.start_updates();
        assert_eq!(h.fetch_count(), 3, "описание устарело");
        h.check_by_button();
        assert_eq!(h.fetch_count(), 4, "по просьбе - всегда");
    });
}

/// Время проверки из будущего считается отсутствующим, а без часов проверка всё равно идёт.
#[test]
fn clock_set_back_and_missing_clock_do_not_stop_checks() {
    in_both_orders(&[], |h| {
        h.install_running(&description(RUNNING, &["Первая"]));
        h.start_updates();
        h.updates(|updates| updates.clock_lag = 60);
        h.start_updates();
        assert_eq!(h.fetch_count(), 2);
        h.updates(|updates| updates.has_no_clock = true);
        h.start_updates();
        assert_eq!(h.fetch_count(), 3);
        let expected = CheckTime {
            time: None,
            is_today: false,
        };
        assert_eq!(h.update_status(), UpdateStatusView::Latest(expected));
    });
}

/// После полуночи о прошлой проверке больше не говорится "сегодня".
#[test]
fn today_ends_at_midnight() {
    in_both_orders(&[], |h| {
        h.install_running(&description(RUNNING, &["Первая"]));
        h.start_updates();
        let is_today = |h: &Harness| match h.update_status() {
            UpdateStatusView::Latest(time) => time.is_today,
            status => panic!("{status:?}"),
        };
        assert!(is_today(h));
        let to_midnight = Duration::from_secs((9 * 60 + 58) * 60);
        h.advance_and_wake(to_midnight - Duration::from_secs(1));
        assert!(is_today(h));
        h.advance_and_wake(Duration::from_secs(1));
        assert!(!is_today(h));
        assert_eq!(h.fetch_count(), 1);
    });
}

/// Своя проверка без связи молчит и повторяется через час, а проверка по просьбе называет причину.
#[test]
fn only_a_requested_check_tells_its_failure() {
    in_both_orders(&[], |h| {
        h.install_running("");
        h.start_updates();
        assert_eq!(h.update_status(), UpdateStatusView::NotChecked);
        assert_eq!((h.is_card_open(), h.notice()), (false, None));
        h.advance_and_wake(MIN_CHECK_INTERVAL);
        h.settle();
        assert_eq!(h.fetch_count(), 2);

        h.click_check();
        assert_eq!(h.update_status(), UpdateStatusView::Checking);
        h.settle();
        h.key("Esc");
        let reason = Phrase::NoConnectionTo("github.com".into()).into();
        assert_eq!(h.update_status(), UpdateStatusView::CheckFailed(reason));
        h.updates(|updates| updates.latest = "{}".into());
        h.check_by_button();
        let reason = UiText::BadUpdateDescription.into();
        assert_eq!(h.update_status(), UpdateStatusView::CheckFailed(reason));
        h.updates(|updates| updates.latest = description(NEW, &["Одно"]));
        h.check_by_button();
        assert_eq!(h.update_status(), available(NEW, &["Одно"], 1));
    });
}

/// Выключенный ключ `check_updates` снимает свои проверки, включённый - возвращает.
#[test]
fn own_checks_are_switched_by_the_setting() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.switch_own_checks(false);
        h.start_updates();
        h.advance_and_wake(CHECK_INTERVAL);
        h.settle();
        assert_eq!(h.fetch_count(), 0);
        assert_eq!(h.update_status(), UpdateStatusView::NotChecked);
        h.switch_own_checks(true);
        h.advance_and_wake(Duration::ZERO);
        h.settle();
        assert_eq!(h.fetch_count(), 1);
        assert!(h.is_card_open());
        h.switch_own_checks(false);
        h.advance_and_wake(CHECK_INTERVAL);
        h.settle();
        assert_eq!(h.fetch_count(), 1);
    });
}

/// Загрузка показывает ход, установка идёт следом, а поставленная версия ждёт перезапуска.
#[test]
fn update_goes_through_every_step() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.press_cross();
        h.press_mark();
        h.updates(|updates| updates.progress = vec![1 << 20, 6 << 20]);
        h.click_label(&UPDATE_CARD, "Обновить");
        let downloading = |downloaded_size| UpdateStatusView::Downloading {
            number: NEW.into(),
            downloaded_size,
            size: SIZE,
        };
        assert_eq!(h.update_status(), downloading(0));
        assert_eq!((h.is_card_open(), h.update_mark()), (true, None));
        let finished_works = h.run_works();
        assert!(h.exec.receive_background());
        assert_eq!(h.update_status(), downloading(1 << 20));
        h.receive_all();
        assert_eq!(h.update_status(), downloading(6 << 20));
        h.finish(finished_works);
        assert_eq!(h.update_status(), UpdateStatusView::Installing(NEW.into()));
        h.settle();
        assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));
        assert_eq!((h.is_card_open(), h.update_mark()), (true, None));
        assert_eq!(h.updates(|updates| updates.installs.clone()), [NEW]);

        h.press_cross();
        let mark = Some("Перезапустить".to_owned());
        assert_eq!((h.is_card_open(), h.update_mark()), (false, mark));
        // Проверка не предлагает поставленную версию снова.
        h.send(UpdatesMsg::Check);
        assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));
    });
}

/// Отменённая загрузка узнаёт об этом, её итог не приходит, и обновить можно снова.
#[test]
fn cancelled_download_leaves_the_version_available() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.click_label(&UPDATE_CARD, "Обновить");
        let works = h.exec.take_works();
        h.click_label(&UPDATE_CARD, "Отмена");
        assert_eq!(h.update_status(), available(NEW, &["Одно"], 1));
        h.updates(|updates| updates.progress = vec![1]);
        let finished_works = works.into_iter().map(|work| work.run(&*h.system)).collect();
        h.finish(finished_works);
        h.settle();
        assert_eq!(h.updates(|updates| updates.downloads.clone()), [false]);
        assert_eq!(h.update_status(), available(NEW, &["Одно"], 1));
        assert!(h.is_card_open());
        h.press_update();
        assert_eq!(
            h.updates(|updates| updates.downloads.clone()),
            [false, true]
        );
        assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));
    });
}

/// Отказ загрузки и установки называет причину, и обновление можно повторить.
#[test]
fn failed_update_tells_why_and_is_repeated() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.updates(|updates| updates.download_error = Some(UpdateError::NoSpace));
        h.press_update();
        let failed = UpdateStatusView::UpdateFailed;
        assert_eq!(h.update_status(), failed(UiText::NoDiskSpace.into()));
        assert!(h.is_card_open());
        h.press_cross();
        let mark = Some(NEW.to_owned());
        assert_eq!((h.is_card_open(), h.update_mark()), (false, mark));
        let error = UpdateError::DoesNotStart(Failure::new(Phrase::ExitCode(1), "нет glibc"));
        h.updates(|updates| updates.install_error = Some(error));
        h.press_update();
        let reason = Wording::from(UiText::VersionDoesNotStart).because(Phrase::ExitCode(1));
        assert_eq!(h.update_status(), failed(reason));
        h.press_update();
        assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));
    });
}

/// Версию поставило другое окно: перезапуск предлагает и это. Команду вернули на прежнюю версию -
/// перезапускаться незачем.
#[test]
fn version_installed_by_another_window_is_noticed() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.press_cross();
        h.link_from_outside(NEW);
        assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));
        assert!(h.is_card_open());
        h.press_cross();
        h.link_from_outside(NEW);
        assert!(!h.is_card_open(), "о том же второй раз не говорится");
        h.link_from_outside(RUNNING);
        assert_eq!(h.update_status(), available(NEW, &["Одно"], 1));
        assert!(!h.is_card_open());
    });
}

/// О версии, которую поставило и убрало другое окно, проверка этого окна не знала: последней
/// запущенная не названа.
#[test]
fn removed_version_nobody_checked_is_not_forgotten() {
    in_both_orders(&[], |h| {
        h.install_running(&description(RUNNING, &[]));
        h.start_updates();
        assert!(matches!(h.update_status(), UpdateStatusView::Latest(_)));
        h.link_from_outside(NEW);
        assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));
        h.link_from_outside(RUNNING);
        assert_eq!(h.update_status(), UpdateStatusView::NotChecked);
    });
}

/// Версия поставлена, но ссылку тут же вернули: её снова предлагают поставить.
#[test]
fn version_unlinked_during_its_installation_is_offered_again() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.click_label(&UPDATE_CARD, "Обновить");
        h.work_until_installing();
        let finished_works = h.run_works();
        h.updates(|updates| updates.linked_version = Version::parse(RUNNING).ok());
        h.finish(finished_works);
        h.settle();
        assert_eq!(h.update_status(), available(NEW, &["Одно"], 1));
    });
}

/// Вышла версия новее поставленной, но ещё не запущенной: предлагается она.
#[test]
fn version_newer_than_the_installed_one_is_offered() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.updates(|updates| updates.linked_version = Version::parse(NEW).ok());
        h.start_updates();
        assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));
        h.updates(|updates| updates.latest = description(NEXT, &["Другое"]));
        h.advance_and_wake(CHECK_INTERVAL);
        h.settle();
        assert_eq!(h.update_status(), available(NEXT, &["Другое"], 1));
    });
}

/// Другое окно поставило версию старее той, которую ставит это: установка идёт дальше, а её отказ
/// называет причину.
#[test]
fn older_version_from_another_window_does_not_stop_the_update() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEXT, &["Другое"]));
        h.start_updates();
        h.link_from_outside(NEW);
        assert_eq!(h.update_status(), available(NEXT, &["Другое"], 1));
        h.click_label(&UPDATE_CARD, "Обновить");
        h.exec
            .send(UpdatesMsg::Linked(Answer::Fresh(Version::parse(NEW).ok())));
        assert!(matches!(
            h.update_status(),
            UpdateStatusView::Downloading { .. }
        ));
        h.work_until_installing();
        h.updates(|updates| updates.install_error = Some(UpdateError::NoSpace));
        h.exec
            .send(UpdatesMsg::Linked(Answer::Fresh(Version::parse(NEW).ok())));
        h.settle();
        let failed = UpdateStatusView::UpdateFailed(UiText::NoDiskSpace.into());
        assert_eq!(h.update_status(), failed);
        h.link_from_outside(NEXT);
        assert_eq!(h.update_status(), ready(NEXT, RestartWarning::Nothing));
    });
}

/// Проверка, которая нашла ту же версию, плашку не трогает: ни открытую меткой, ни убранную.
#[test]
fn same_version_found_again_leaves_the_card() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.press_cross();
        let fetch_count = h.fetch_count();
        h.send(UpdatesMsg::Check);
        assert_eq!(h.fetch_count(), fetch_count + 1);
        assert!(!h.is_card_open());
        h.press_mark();
        h.send(UpdatesMsg::Check);
        assert_eq!(h.fetch_count(), fetch_count + 2);
        assert!(h.is_card_open());
    });
}

/// Своя проверка идёт раз в сутки: перемена других настроек её не приближает.
#[test]
fn other_settings_do_not_hurry_the_check() {
    assert_eq!(CHECK_INTERVAL.as_secs(), 86_400);
    assert_eq!(MIN_CHECK_INTERVAL.as_secs(), 3_600);
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.advance_and_wake(MIN_CHECK_INTERVAL * 2);
        h.configure(|settings| settings.wrap = !settings.wrap);
        h.settle();
        h.advance_and_wake(Duration::from_secs(1));
        h.settle();
        assert_eq!(h.fetch_count(), 1);
        h.advance_and_wake(CHECK_INTERVAL);
        h.settle();
        assert_eq!(h.fetch_count(), 2);
    });
}

/// Нажатие на плашку клавиш у текста не отнимает, а кнопка под указателем видна по его значку.
#[test]
fn card_leaves_the_keys_to_the_text() {
    in_both_orders(&[("a.txt", "x\n"), ("b.txt", "y\n")], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.open("a.txt", false);
        let title = h.label(&UPDATE_CARD, "У вас 1.0.0-beta.1");
        h.click_at(title, Button::Left);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        h.key("z");
        h.settle();
        assert_eq!(h.text("a.txt"), "zx\n");
        h.click_label(&UPDATE_CARD, "Позже");
        h.press_mark();
        let button = h.label(&UPDATE_CARD, "Позже");
        h.exec.move_pointer(button);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
    });
}

/// В невысоком окне выбор последней строки раздела прокручивает его до неё.
#[test]
fn about_section_scrolls_to_the_chosen_row() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.resize(700.0, 260.0);
        h.open_about();
        let is_visible = |h: &Harness, text: &str| {
            let screen = place_of(&h.exec, &SCREEN).unwrap();
            let rows = h.rows(&SCREEN);

            (rows.iter().find(|(_, label)| label == text)).is_some_and(|(rect, _)| {
                rect.y >= screen.y && rect.y + rect.height <= screen.y + screen.height
            })
        };
        assert!(!is_visible(h, "Исходный код"));
        h.key("End");
        h.wait(1000);
        assert!(is_visible(h, "Исходный код"));
    });
}

/// Перезапуск закрывает окно и просит запустить редактор снова; обычное закрытие - нет.
#[test]
fn restart_closes_the_window_and_asks_for_a_new_one() {
    for is_order_reversed in [false, true] {
        for restarts in [true, false] {
            let mut h = ready_harness(&[("a.txt", "x\n")], is_order_reversed);
            match restarts {
                true => h.press_card("Перезапустить"),
                false => h.quit(),
            }
            h.settle();
            assert!(h.exec.should_close());
            assert_eq!(h.exec.should_restart(), restarts);
            h.check();
        }
    }
}

/// Окно, где поставлена и ждёт перезапуска новая версия.
fn ready_harness(files: &[(&str, &str)], is_order_reversed: bool) -> Harness {
    local_revisions(1);
    let mut h = Harness::new(files, is_order_reversed);
    h.install_running(&description(NEW, &["Одно"]));
    h.start_updates();
    h.press_update();
    assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));

    h
}

/// Вопрос о правках при перезапуске отменили: позже окно закрывают крестиком, и оно не открывается
/// снова. Ответ "Не сохранять" и запись перезапускают.
#[test]
fn cancelled_question_forgets_the_restart() {
    for is_order_reversed in [false, true] {
        for (answer, restarts) in [("Esc", false), ("Left", true), ("Enter", true)] {
            let mut h = ready_harness(&[("a.txt", "x\n")], is_order_reversed);
            h.open("a.txt", false);
            h.key("z");
            h.press_card("Перезапустить");
            assert!(h.popup(AreaId::Modal), "вопрос о правках");
            if answer == "Left" {
                // "Не сохранять" стоит через кнопку от "Сохранить".
                h.key("Left");
                h.key("Left");
                h.key("Enter");
            } else {
                h.key(answer);
            }
            h.settle();
            assert_eq!(h.exec.should_close(), restarts, "{answer}");
            assert_eq!(h.exec.should_restart(), restarts, "{answer}");
            if !restarts {
                h.key("Ctrl+S");
                h.settle();
                h.quit();
                h.settle();
                assert!(h.exec.should_close() && !h.exec.should_restart());
            }
            h.check();
        }
    }
}

/// Перезапуск во время записи ждёт её конца; действие пользователя его отменяет.
#[test]
fn restart_waits_for_the_write() {
    for is_order_reversed in [false, true] {
        for is_interrupted in [false, true] {
            let mut h = ready_harness(&[("a.txt", "x\n")], is_order_reversed);
            h.open("a.txt", false);
            h.key("z");
            h.key("Ctrl+S");
            h.click_label(&UPDATE_CARD, "Перезапустить");
            assert!(!h.exec.should_close());
            if is_interrupted {
                h.key("Down");
            }
            h.settle();
            assert_eq!(h.exec.should_restart(), !is_interrupted);
            assert_eq!(h.exec.should_close(), !is_interrupted);
            h.check();
        }
    }
}

/// Перезапущенный редактор открывает то же: проект, а без проекта - показанный файл. Запрос на
/// слияние передаётся ссылкой вместе с проектом, из которого его открыли.
#[test]
fn restart_opens_the_same_window() {
    let words = |h: &Harness| -> Vec<String> {
        let arguments = restart_arguments(&h.exec.views());

        arguments
            .iter()
            .map(|it| it.display().to_string())
            .collect()
    };
    let path_text = |path: PathBuf| path.display().to_string();
    let files = &[("a.txt", "x\n")];
    in_both_orders(files, |h| {
        let root = h.exec.views().project().unwrap().clone();
        assert_eq!(words(h), [path_text(root)]);
        h.open("a.txt", false);
        h.exec.set_project(PathBuf::new());
        h.settle();
        assert_eq!(words(h), [EMPTY_WINDOW_FLAG]);
        h.open("a.txt", false);
        assert_eq!(words(h), [path_text(h.path("a.txt"))]);
    });
    in_both_orders_from(
        |is_order_reversed| {
            super::vcs::review_window(files, &[("a.txt", "y\n")], is_order_reversed)
        },
        |h| {
            let home = path_text(h.state_file("дом"));
            assert_eq!(words(h), [REQUEST_FLAG, super::vcs::REQUEST_LINK, &home]);
        },
    );
}

/// После нескольких паник подряд редактор закрывается насовсем.
#[test]
fn crashed_editor_is_not_restarted() {
    in_both_orders_from(
        |is_order_reversed| ready_harness(&[], is_order_reversed),
        |h| {
            h.click_label(&UPDATE_CARD, "Перезапустить");
            for _ in 0..3 {
                h.exec.handle_internal_panic();
            }
            h.settle();
            assert!(h.exec.should_close() && !h.exec.should_restart());
        },
    );
}

/// Плашка не отнимает клавиш у текста, а меню, окошки и настройки ложатся поверх неё.
#[test]
fn card_keeps_the_focus_of_the_text_and_lies_under_popups() {
    in_both_orders(&[("a.txt", "x\n")], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.open("a.txt", false);
        let card = place_of(&h.exec, &UPDATE_CARD).unwrap();
        let empty_place = Point {
            x: card.x + 8.0,
            y: card.y + 8.0,
        };
        h.click_at(empty_place, Button::Left);
        assert_eq!(h.focus(), h.text_area("a.txt"));
        h.key("z");
        assert_eq!(h.text("a.txt"), "zx\n");
        let order = |h: &Harness| h.see::<Stack>(&()).unwrap().order.clone();
        let is_over_card = |h: &Harness, area: &AreaId| {
            let order = order(h);
            let position = |area: &AreaId| order.iter().position(|it| it.area == *area);

            position(area).unwrap() < position(&AreaId::UpdateCard).unwrap()
        };
        assert!(!is_over_card(h, &AreaId::Status));
        h.quit();
        assert!(is_over_card(h, &AreaId::Modal));
        h.key("Esc");
        h.menu_button();
        h.settle();
        assert!(is_over_card(h, &AreaId::Menu));
        h.key("Esc");
        h.key("Ctrl+Comma");
        assert!(is_over_card(h, &AreaId::Settings));
    });
}

/// Плашка держится угла окна при смене его размера.
#[test]
fn card_follows_the_corner_of_the_window() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        let right_and_bottom = |h: &Harness| {
            let card = place_of(&h.exec, &UPDATE_CARD).unwrap();

            (card.x + card.width, card.y + card.height)
        };
        let before = right_and_bottom(h);
        let (width, height) = (super::harness::WIDTH, super::harness::HEIGHT);
        h.resize(width + 100.0, height + 100.0);
        assert_eq!(right_and_bottom(h), (before.0 + 100.0, before.1 + 100.0));
    });
}

/// "Что нового" открывает вкладку с оформленным списком. Она только для чтения и в сеанс не
/// попадает; "Список изменений" раздела "О программе" - такая же.
#[test]
fn changes_open_in_a_tab_the_session_does_not_keep() {
    in_both_orders(&[("a.txt", "x\n")], |h| {
        h.install_running(&description(NEW, &["Одно", "Второе"]));
        h.start_updates();
        h.open("a.txt", false);
        h.press_card("Что нового");
        assert!(h.tabs().contains("*Что нового"), "{}", h.tabs());
        let page_path = |h: &Harness| h.see::<ShownFiles>(&()).unwrap().active().unwrap().clone();
        let path = page_path(h);
        let texts = |h: &Harness, path: &PathBuf| -> Vec<String> {
            let area = viewer_area(path.clone());

            h.rows(&area).into_iter().map(|(_, text)| text).collect()
        };
        let page_text = texts(h, &path).concat();
        assert!(
            page_text.contains("Второе") && !page_text.contains("Первая бета"),
            "{page_text}"
        );
        h.key("z");
        h.settle();
        assert!(!h.see::<Text>(&path).unwrap().is_dirty);

        h.key("Ctrl+Comma");
        h.key("Shift+Tab");
        h.key("Down");
        h.key("Down");
        h.key("Enter");
        h.settle();
        assert!(h.tabs().contains("*Список изменений"), "{}", h.tabs());
        assert!(!h.is_visible(&SCREEN));
        assert!(texts(h, &page_path(h)).concat().contains("Первая бета"));

        h.advance_and_wake(SAVE_INTERVAL);
        h.settle();
        let sessions = std::fs::read_dir(h.state_file("sessions")).unwrap();
        let sessions: Vec<_> = sessions
            .map(|session| std::fs::read_to_string(session.unwrap().path()).unwrap())
            .collect();
        assert!(!sessions.is_empty(), "сеанс записан");
        for session in sessions {
            assert!(session.contains("a.txt"), "{session}");
            assert!(!session.contains(".pepe-pages"), "{session}");
        }
    });
}

/// Длинная страница прокручивается колесом и клавишами до конца и обратно.
#[test]
fn long_page_is_scrolled() {
    in_both_orders(&[], |h| {
        let changes: Vec<String> = (0..60)
            .map(|number| format!("Изменение {number}"))
            .collect();
        let changes: Vec<&str> = changes.iter().map(String::as_str).collect();
        h.install_running(&description(NEW, &changes));
        h.start_updates();
        h.press_card("Ещё 57");
        let path = h.see::<ShownFiles>(&()).unwrap().active().unwrap().clone();
        let top = |h: &Harness| match h.see::<ViewerContent>(&path) {
            Some(ViewerContentView::MarkdownPage { top, .. }) => *top,
            content => panic!("{content:?}"),
        };
        h.press_cross();
        h.wheel(Point { x: 500.0, y: 200.0 }, 1.0);
        let after_wheel = top(h);
        assert!(after_wheel > 0.0);
        // Открытая снова, страница перечитывается и остаётся на месте.
        h.updates(|updates| updates.latest = description(NEXT, &changes));
        h.send(UpdatesMsg::Check);
        h.press_card("Ещё 57");
        assert_eq!(top(h), after_wheel);
        h.press_cross();
        h.key("End");
        h.wait(1000);
        let end = top(h);
        assert!(end > after_wheel);
        let last_line = h.rows(&viewer_area(path.clone())).pop().unwrap();
        assert!(last_line.1.contains("Изменение 59"), "{last_line:?}");
        let height = place_of(&h.exec, &viewer_area(path.clone()))
            .unwrap()
            .height;
        h.key("PageUp");
        h.wait(1000);
        let page = end - top(h);
        assert!(
            page > height / 2.0 && page <= height * 1.1,
            "{page} {height}"
        );
        h.key("Home");
        h.wait(1000);
        assert_eq!(top(h), 0.0);
    });
}

/// Ссылка страницы открывается в браузере.
#[test]
fn link_of_a_page_opens_the_browser() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Начало [ссылка](https://x.y) конец"]));
        h.start_updates();
        h.press_card("Что нового");
        let path = h.see::<ShownFiles>(&()).unwrap().active().unwrap().clone();
        let link = h.label(&viewer_area(path), "ссылка");
        let text = Point {
            x: link.x,
            y: link.y + 60.0,
        };
        h.click_at(text, Button::Left);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Default);
        h.settle();
        assert_eq!(h.browsed_links(), Vec::<String>::new());
        h.click_at(link, Button::Left);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.settle();
        assert_eq!(h.browsed_links(), ["https://x.y"]);
    });
}

/// Проверка сама видит, что команда ведёт на другую версию: поставленная ждёт перезапуска, а
/// возврат на прежнюю об обновлении не говорит.
#[test]
fn check_notices_where_the_command_leads() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.updates(|updates| updates.linked_version = Version::parse(NEW).ok());
        h.send(UpdatesMsg::Check);
        assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));

        h.updates(|updates| {
            updates.linked_version = Version::parse("0.9.0").ok();
            updates.latest = description(RUNNING, &[]);
        });
        h.send(UpdatesMsg::Check);
        assert!(matches!(h.update_status(), UpdateStatusView::Latest(_)));
        assert!(h.see::<NewReleases>(&()).unwrap().is_empty());
        assert!(!h.is_card_open());
    });
}

/// О том, что страницу не записать, говорит строка статуса.
#[test]
fn page_that_is_not_written_is_reported() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.no_writes(true);
        h.press_card("Что нового");
        let (text, tone) = h.notice().expect("сказано об отказе");
        assert_eq!((text, tone), ("Что нового: нет прав", Tone::Error));
    });
}

/// Кнопка раздела "О программе" ведёт обновление по тем же состояниям, что и плашка, а исходный код
/// открывает браузер.
#[test]
fn about_section_updates_like_the_card() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.open_about();
        h.click_label(&SCREEN, "Обновить");
        h.click_label(&SCREEN, "Отмена");
        h.settle();
        assert_eq!(h.update_status(), available(NEW, &["Одно"], 1));
        // Кнопка выбрана: её нажимает и клавиша.
        h.key("Enter");
        h.settle();
        assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));
        h.key("End");
        h.key("Enter");
        h.settle();
        assert_eq!(
            h.browsed_links(),
            ["https://github.com/monosniper/pepecode"]
        );
        h.click_label(&SCREEN, "Перезапустить");
        h.settle();
        assert!(h.exec.should_restart());
    });
}

/// Вкладок запроса на слияние сеанс не хранит, и об этом сказано.
#[test]
fn opened_request_warns_about_its_tabs() {
    let files = &[("a.txt", "x\n")];
    in_both_orders_from(
        |is_order_reversed| {
            super::vcs::review_window(files, &[("a.txt", "y\n")], is_order_reversed)
        },
        |h| {
            h.install_running(&description(NEW, &["Одно"]));
            h.updates(|updates| updates.linked_version = Version::parse(NEW).ok());
            h.exec.send(UpdatesMsg::Start);
            h.settle();
            assert_eq!(h.update_status(), ready(NEW, RestartWarning::Tabs));
        },
    );
}

/// Паника во время загрузки начинает всё заново, а поставленное до сброса не теряется.
#[test]
fn reset_during_the_update_starts_over() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.click_label(&UPDATE_CARD, "Обновить");
        h.exec.panic_component(ComponentId::Updates);
        h.settle();
        assert_eq!(h.update_status(), available(NEW, &["Одно"], 1));
        assert_eq!(h.fetch_count(), 1);

        h.click_label(&UPDATE_CARD, "Обновить");
        h.work_until_installing();
        h.exec.panic_component(ComponentId::Updates);
        h.settle();
        assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));
    });
}

impl Harness {
    /// Доводит загрузку до конца, но установку не начинает.
    fn work_until_installing(&mut self) {
        let finished_works = self.run_works();
        self.finish(finished_works);
        assert!(matches!(
            self.update_status(),
            UpdateStatusView::Installing(_)
        ));
    }
}

/// Паника самих работ - отказ: проверка по просьбе и обновление не остаются начатыми.
#[test]
fn panicked_work_is_a_refusal() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.make_state_panic(true, false);
        h.start_updates();
        let not_prepared = UpdateStatusView::CheckFailed(UiText::InternalError.into());
        assert_eq!(h.update_status(), not_prepared);
        h.make_state_panic(false, false);
        h.start_updates();
        assert!(h.is_card_open());

        let failed = UpdateStatusView::UpdateFailed(UiText::InternalError.into());
        h.click_label(&UPDATE_CARD, "Обновить");
        h.exec.send(UpdatesMsg::Downloaded(Answer::Failed));
        assert_eq!(h.update_status(), failed);
        h.click_label(&UPDATE_CARD, "Повторить");
        h.work_until_installing();
        h.exec.send(UpdatesMsg::Installed(Answer::Failed));
        assert_eq!(h.update_status(), failed);
    });
}

/// Настройка `check_updates` приходит из файла.
#[test]
fn setting_is_read_from_the_file() {
    let read = |text: &str| pepe_lib::config::settings::parse(text).0.check_updates;
    assert!(read(""));
    assert!(!read("check_updates = off\n"));
    let mut h = Harness::new(&[], false);
    let values = vec![("check_updates".into(), Some("off".into()))];
    h.exec.send(ConfigMsg::Store(values));
    h.settle();
    h.install_running(&description(NEW, &["Одно"]));
    h.start_updates();
    assert_eq!(h.fetch_count(), 0);
}

/// До срока проверки компонент доводят в переборе паник.
pub(super) fn wait_a_day(h: &mut Harness) {
    h.advance_and_wake(CHECK_INTERVAL);
    h.settle();
}

pub(super) fn start_with_a_new_version(h: &mut Harness) {
    h.install_running(&description(NEW, &["Одно"]));
    h.start_updates();
}

/// После паники плашки может не быть: тогда нажимать нечего.
pub(super) fn start_and_update(h: &mut Harness) {
    start_with_a_new_version(h);
    if h.is_card_open() {
        h.press_update();
    }
}

/// Нажимает "Позже", а затем метку в строке статуса. После паники вместо метки снова плашка.
pub(super) fn postpone_and_show(h: &mut Harness) {
    h.click_label(&UPDATE_CARD, "Позже");
    h.settle();
    if h.update_mark().is_some() {
        h.press_mark();
    }
}

pub(super) fn switch_own_checks_twice(h: &mut Harness) {
    h.switch_own_checks(false);
    h.switch_own_checks(true);
}

/// Программа запущена без проекта, а проект открыт позже: вкладки вернёт его сеанс. Без проекта
/// возвращать их некому.
#[test]
fn warning_about_tabs_follows_the_open_project() {
    in_both_orders_from(
        |is_order_reversed| ready_harness(&[("a.txt", "x\n")], is_order_reversed),
        |h| {
            let root = h.path("");
            h.exec.set_project(PathBuf::new());
            h.settle();
            assert_eq!(h.update_status(), ready(NEW, RestartWarning::Tabs));
            h.exec.set_project(root);
            h.settle();
            assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));
        },
    );
}

/// За каталогом версий следить не удалось: об этом сказано, а поставленную другим окном версию
/// находит возврат в окно.
#[test]
fn installed_version_is_noticed_on_return_without_a_watch() {
    in_both_orders(&[], |h| {
        h.install_running(&description(RUNNING, &[]));
        h.start_updates();
        let refusal = crate::system::WatchEvent::Refused(UiText::NotWatched.into());
        h.send(UpdatesMsg::VersionsChanged(refusal));
        assert_eq!(h.notice(), Some((t(UiText::NotWatched), Tone::Error)));
        h.updates(|updates| updates.linked_version = Version::parse(NEW).ok());
        h.return_to_window();
        h.settle();
        assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));
    });
}

/// Плашку о новой версии убрали в другом окне: здесь она уже не всплывает, остаётся метка.
#[test]
fn version_postponed_in_another_window_does_not_pop_up() {
    in_both_orders(&[], |h| {
        h.install_running(&description(RUNNING, &["Первая"]));
        h.start_updates();
        h.updates(|updates| updates.latest = description(NEW, &["Одно"]));
        let postponed = (PathBuf::from("updates/postponed"), NEW.as_bytes().to_vec());
        assert!(h.system.write_state(&[postponed]));
        h.send(UpdatesMsg::Check);
        assert!(!h.is_card_open());
        assert!(h.update_mark().is_some());
    });
}

/// В другом окне уже отложена версия новее: в файле остаётся она.
#[test]
fn older_version_does_not_replace_the_postponed_one() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        let file = PathBuf::from("updates/postponed");
        let newest = b"9.9.9".to_vec();
        assert!(h.system.write_state(&[(file.clone(), newest.clone())]));
        h.press_card("Позже");
        assert_eq!(h.system.read_state(&file), Ok(Some(newest)));
    });
}

/// Страница изменений не записалась: нажатие без ответа не остаётся, и сказано, что за страница.
#[test]
fn panicked_write_of_the_page_is_told_about() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.exec
            .send(UpdatesMsg::PageWritten(UiText::WhatsNew, Answer::Failed));
        let (text, _) = h.notice().unwrap();
        assert!(text.starts_with(t(UiText::WhatsNew)), "{text}");
        assert!(text.contains(internal_error()), "{text}");
    });
}

/// Система проспала полночь, и часы сроков стояли: когда к окну вернулись, "сегодня" уже нет, а
/// через сутки проверка идёт снова.
#[test]
fn midnight_slept_through_is_noticed_on_return() {
    in_both_orders(&[], |h| {
        h.install_running(&description(RUNNING, &["Первая"]));
        h.start_updates();
        let is_today = |h: &Harness| match h.update_status() {
            UpdateStatusView::Latest(time) => time.is_today,
            status => panic!("{status:?}"),
        };
        let sleep = |h: &mut Harness, seconds: u64| {
            h.focus_window(false);
            h.updates(|updates| updates.slept += seconds);
            h.focus_window(true);
            h.settle();
        };
        assert!(is_today(h));
        sleep(h, 10 * 3600);
        assert!(!is_today(h));
        assert_eq!(h.fetch_count(), 1);
        sleep(h, 14 * 3600);
        h.advance_and_wake(Duration::from_secs(1));
        h.settle();
        assert_eq!(h.fetch_count(), 2);
    });
}
