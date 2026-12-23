//! Обновление редактора: когда проверяется, что говорит о каждом исходе, загрузка с отменой,
//! установка, перезапуск и поставленное другим окном.

use std::{path::PathBuf, time::Duration};

use pepe_core::local_revisions;
use pepe_lib::updates::{UpdateError, Version};

use super::harness::{Harness, in_both_orders};
use crate::{
    config::msg::ConfigMsg,
    exec::{ComponentId, view::AreaId},
    status::view::STATUS_AREA,
    system::UpdateSetup,
    updates::{
        msg::UpdatesMsg,
        view::{
            CHECK_INTERVAL, CheckTime, MIN_CHECK_INTERVAL, NewReleases, RestartWarning,
            UPDATE_CARD, UpdateMark, UpdateNotice, UpdateStatus, UpdateStatusView,
            restart_arguments,
        },
    },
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
            updates.linked = Version::parse(RUNNING).ok();
            updates.latest = latest.into();
        });
    }

    pub(super) fn start_updates(&mut self) {
        self.exec.send(UpdatesMsg::Start { keeps_tabs: true });
        self.settle();
    }

    pub(super) fn update_status(&self) -> UpdateStatusView {
        self.see::<UpdateStatus>(&()).unwrap().clone()
    }

    fn is_card_open(&self) -> bool {
        self.see::<UpdateNotice>(&()).unwrap().is_card_open
    }

    fn update_mark(&self) -> Option<UpdateMark> {
        self.see::<UpdateNotice>(&()).unwrap().mark.clone()
    }

    fn send_update(&mut self, msg: UpdatesMsg) {
        self.exec.send(msg);
        self.settle();
    }

    fn fetch_count(&self) -> usize {
        self.updates(|updates| updates.fetch_count)
    }

    /// Команда `pepe` теперь ведёт на версию `number`, и слежка об этом сообщила.
    fn link_from_outside(&mut self, number: &str) {
        self.updates(|updates| updates.linked = Version::parse(number).ok());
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
        h.send_update(UpdatesMsg::Check);
        assert_eq!(h.update_status(), UpdateStatusView::NotConfigured);
        h.updates(|updates| updates.setup.is_configured = true);
        h.start_updates();
        h.send_update(UpdatesMsg::Check);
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

        h.send_update(UpdatesMsg::Postpone);
        let mark = Some(UpdateMark::Version(NEW.into()));
        assert_eq!((h.is_card_open(), h.update_mark()), (false, mark.clone()));
        h.send_update(UpdatesMsg::ToggleCard);
        assert_eq!((h.is_card_open(), h.update_mark()), (true, mark.clone()));
        h.send_update(UpdatesMsg::ToggleCard);
        assert!(!h.is_card_open());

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
            h.send_update(UpdatesMsg::Check);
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
        h.send_update(UpdatesMsg::Check);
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

        h.exec.send(UpdatesMsg::Check);
        assert_eq!(h.update_status(), UpdateStatusView::Checking);
        h.settle();
        let reason = "Нет связи с github.com".to_owned();
        assert_eq!(h.update_status(), UpdateStatusView::CheckFailed(reason));
        h.updates(|updates| updates.latest = "{}".into());
        h.send_update(UpdatesMsg::Check);
        let reason = "Описание версии не разобрано".to_owned();
        assert_eq!(h.update_status(), UpdateStatusView::CheckFailed(reason));
        h.updates(|updates| updates.latest = description(NEW, &["Одно"]));
        h.send_update(UpdatesMsg::Check);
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
        h.send_update(UpdatesMsg::Postpone);
        h.updates(|updates| updates.progress = vec![1 << 20, 6 << 20]);
        h.exec.send(UpdatesMsg::Update);
        let downloading = |downloaded| UpdateStatusView::Downloading {
            number: NEW.into(),
            downloaded,
            size: SIZE,
        };
        assert_eq!(h.update_status(), downloading(0));
        assert_eq!((h.is_card_open(), h.update_mark()), (true, None));
        let finished = h.run_works();
        assert!(h.exec.receive_background());
        assert_eq!(h.update_status(), downloading(1 << 20));
        while h.exec.receive_background() {}
        assert_eq!(h.update_status(), downloading(6 << 20));
        h.finish(finished);
        assert_eq!(h.update_status(), UpdateStatusView::Installing(NEW.into()));
        h.settle();
        assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));
        assert_eq!((h.is_card_open(), h.update_mark()), (true, None));
        assert_eq!(h.updates(|updates| updates.installs.clone()), [NEW]);

        h.send_update(UpdatesMsg::Postpone);
        let mark = Some(UpdateMark::Restart);
        assert_eq!((h.is_card_open(), h.update_mark()), (false, mark));
        // Проверка не предлагает поставленную версию снова.
        h.send_update(UpdatesMsg::Check);
        assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));
    });
}

/// Отменённая загрузка узнаёт об этом, её итог не приходит, и обновить можно снова.
#[test]
fn cancelled_download_leaves_the_version_available() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.exec.send(UpdatesMsg::Update);
        let works = h.exec.take_works();
        h.exec.send(UpdatesMsg::Cancel);
        assert_eq!(h.update_status(), available(NEW, &["Одно"], 1));
        h.updates(|updates| updates.progress = vec![1]);
        let finished = works.into_iter().map(|work| work.run(&*h.system)).collect();
        h.finish(finished);
        h.settle();
        assert_eq!(h.updates(|updates| updates.downloads.clone()), [false]);
        assert_eq!(h.update_status(), available(NEW, &["Одно"], 1));
        assert!(h.is_card_open());
        h.send_update(UpdatesMsg::Update);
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
        h.send_update(UpdatesMsg::Update);
        let failed = |reason: &str| UpdateStatusView::UpdateFailed(reason.into());
        assert_eq!(h.update_status(), failed("Нет места на диске"));
        assert!(h.is_card_open());
        h.send_update(UpdatesMsg::Postpone);
        let mark = Some(UpdateMark::Version(NEW.into()));
        assert_eq!((h.is_card_open(), h.update_mark()), (false, mark));
        let error = UpdateError::DoesNotStart("нет glibc".into());
        h.updates(|updates| updates.install_error = Some(error));
        h.send_update(UpdatesMsg::Update);
        let reason = "Новая версия не запустилась на этой системе: нет glibc";
        assert_eq!(h.update_status(), failed(reason));
        h.send_update(UpdatesMsg::Update);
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
        h.send_update(UpdatesMsg::Postpone);
        h.link_from_outside(NEW);
        assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));
        assert!(h.is_card_open());
        h.send_update(UpdatesMsg::Postpone);
        h.link_from_outside(NEW);
        assert!(!h.is_card_open(), "о том же второй раз не говорится");
        h.link_from_outside(RUNNING);
        assert!(matches!(h.update_status(), UpdateStatusView::Latest(_)));
        assert_eq!((h.is_card_open(), h.update_mark()), (false, None));
    });
}

/// Вышла версия новее поставленной, но ещё не запущенной: предлагается она.
#[test]
fn version_newer_than_the_installed_one_is_offered() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.updates(|updates| updates.linked = Version::parse(NEW).ok());
        h.start_updates();
        assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));
        h.updates(|updates| updates.latest = description(NEXT, &["Другое"]));
        h.advance_and_wake(CHECK_INTERVAL);
        h.settle();
        assert_eq!(h.update_status(), available(NEXT, &["Другое"], 1));
    });
}

/// Перезапуск закрывает окно и просит запустить редактор снова; обычное закрытие - нет.
#[test]
fn restart_closes_the_window_and_asks_for_a_new_one() {
    for restarts in [true, false] {
        local_revisions(1);
        let mut h = ready_harness(&[("a.txt", "x\n")]);
        match restarts {
            true => h.send_update(UpdatesMsg::Restart),
            false => h.quit(),
        }
        h.settle();
        assert!(h.exec.should_close());
        assert_eq!(h.exec.should_restart(), restarts);
    }
}

/// Окно, где поставлена и ждёт перезапуска новая версия.
fn ready_harness(files: &[(&str, &str)]) -> Harness {
    let mut h = Harness::new(files, false);
    h.install_running(&description(NEW, &["Одно"]));
    h.start_updates();
    h.send_update(UpdatesMsg::Update);
    assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));

    h
}

/// Вопрос о правках при перезапуске отменили: позже окно закрывают крестиком, и оно не открывается
/// снова. Ответ "Не сохранять" и запись перезапускают.
#[test]
fn cancelled_question_forgets_the_restart() {
    for (answer, restarts) in [("Esc", false), ("Left", true), ("Enter", true)] {
        local_revisions(1);
        let mut h = ready_harness(&[("a.txt", "x\n")]);
        h.open("a.txt", false);
        h.key("z");
        h.send_update(UpdatesMsg::Restart);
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
    }
}

/// Перезапуск во время записи ждёт её конца; действие пользователя его отменяет.
#[test]
fn restart_waits_for_the_write() {
    for is_interrupted in [false, true] {
        local_revisions(1);
        let mut h = ready_harness(&[("a.txt", "x\n")]);
        h.open("a.txt", false);
        h.key("z");
        h.key("Ctrl+S");
        h.exec.send(UpdatesMsg::Restart);
        assert!(!h.exec.should_close());
        if is_interrupted {
            h.key("Down");
        }
        h.settle();
        assert_eq!(h.exec.should_restart(), !is_interrupted);
    }
}

/// Перезапущенный редактор открывает то же: проект, просмотр ветки с его ревизией и подписью, а без
/// проекта - показанный файл. Если в окне просмотра открыли другой проект, ревизия к нему не
/// относится.
#[test]
fn restart_opens_the_same_window() {
    let mut h = Harness::new(&[("a.txt", "x\n")], false);
    let root = h.exec.views().project().unwrap().clone();
    let words = |h: &Harness, review: (&PathBuf, Option<&str>)| -> Vec<String> {
        let (review_root, base) = review;
        let label = base.map(|_| "ветка".to_owned());
        let review = (review_root.clone(), base.map(Into::into), label);
        let arguments = restart_arguments(&h.exec.views(), &review);

        arguments
            .iter()
            .map(|it| it.display().to_string())
            .collect()
    };
    let root_word = root.display().to_string();
    assert_eq!(words(&h, (&root, None)), [&*root_word]);
    assert_eq!(
        words(&h, (&root, Some("0123"))),
        [&root_word, "0123", "ветка"]
    );
    let other = PathBuf::from("/другой");
    assert_eq!(words(&h, (&other, Some("0123"))), [root_word]);
    h.open("a.txt", false);
    h.exec.set_project(PathBuf::new());
    h.settle();
    assert_eq!(words(&h, (&other, Some("0123"))), Vec::<String>::new());
    h.open("a.txt", false);
    let file = h.path("a.txt").display().to_string();
    assert_eq!(words(&h, (&other, None)), [file]);
}

/// После нескольких паник подряд редактор закрывается насовсем.
#[test]
fn crashed_editor_is_not_restarted() {
    let mut h = ready_harness(&[]);
    h.exec.send(UpdatesMsg::Restart);
    for _ in 0..3 {
        h.exec.handle_internal_panic();
    }
    h.settle();
    assert!(h.exec.should_close() && !h.exec.should_restart());
}

/// Окно, которое вкладок не хранит, об этом говорит.
#[test]
fn window_of_a_review_warns_about_its_tabs() {
    let mut h = Harness::new(&[], false);
    h.install_running(&description(NEW, &["Одно"]));
    h.updates(|updates| updates.linked = Version::parse(NEW).ok());
    h.exec.send(UpdatesMsg::Start { keeps_tabs: false });
    h.settle();
    assert_eq!(h.update_status(), ready(NEW, RestartWarning::Tabs));
}

/// Паника во время загрузки начинает всё заново, а поставленное до сброса не теряется.
#[test]
fn reset_during_the_update_starts_over() {
    in_both_orders(&[], |h| {
        h.install_running(&description(NEW, &["Одно"]));
        h.start_updates();
        h.exec.send(UpdatesMsg::Update);
        h.exec.panic_component(ComponentId::Updates);
        h.settle();
        assert_eq!(h.update_status(), available(NEW, &["Одно"], 1));
        assert_eq!(h.fetch_count(), 1);

        h.exec.send(UpdatesMsg::Update);
        h.work_until_installing();
        h.exec.panic_component(ComponentId::Updates);
        h.settle();
        assert_eq!(h.update_status(), ready(NEW, RestartWarning::Nothing));
    });
}

impl Harness {
    /// Доводит загрузку до конца, но установку не начинает.
    fn work_until_installing(&mut self) {
        let finished = self.run_works();
        self.finish(finished);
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
        assert_eq!(h.update_status(), UpdateStatusView::NotConfigured);
        h.make_state_panic(false, false);
        h.start_updates();
        assert!(h.is_card_open());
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

pub(super) fn start_and_update(h: &mut Harness) {
    start_with_a_new_version(h);
    h.send_update(UpdatesMsg::Update);
}

/// Нажимает "Позже", а затем метку в строке статуса.
pub(super) fn postpone_and_show(h: &mut Harness) {
    h.click_label(&UPDATE_CARD, "Позже");
    h.settle();
    h.click_label(&STATUS_AREA, NEW);
    h.settle();
}

pub(super) fn switch_own_checks_twice(h: &mut Harness) {
    h.switch_own_checks(false);
    h.switch_own_checks(true);
}
