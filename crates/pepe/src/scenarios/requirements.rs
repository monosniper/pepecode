//! Сценарии нехватки программ: вопросы об установке по одному, сама установка, команда для
//! терминала, проверка окружения.

use pepe_lib::{
    config::settings::Settings, infra::failure::Failure, lsp::registry::Install,
    platform::requirements::RUST_SETUP,
};
use pepe_ui::text::UiText;

use super::{
    harness::{HEIGHT, Harness, MAX_WORK_ROUNDS, WIDTH, in_both_orders, window},
    probes::{ObserverLog, ObserverProbeMsg},
    vcs::{both_repo, refresh},
};
use crate::{
    config::{msg::ConfigMsg, view::Language},
    exec::{ComponentId, Reply, view::AreaId},
    popup::view::Dialog,
    requirements::{
        msg::{Purpose, RequirementAnswer, RequirementQuestion, RequirementsMsg},
        view::Environment,
    },
    servers::view::{LanguageServer, ServerState},
    system::{InstallResult, Installable},
};

const FILES: &[(&str, &str)] = &[
    ("a.php", "<?php\n"),
    ("b.php", "<?php\n"),
    ("a.rs", "a\n"),
    ("b.rs", "b\n"),
];

/// Имена, под которыми сервер PHP ищут в каталоге серверов и в `PATH`.
const NO_PHP: &[&str] = &["phpantom_lsp", "PHPantom"];

fn programs_question(programs: &[&'static str], purpose: Purpose) -> RequirementQuestion {
    RequirementQuestion::Programs {
        programs: programs.to_vec(),
        purpose,
    }
}

fn video_question() -> RequirementQuestion {
    programs_question(&["ffmpeg"], Purpose::Video)
}

fn ask(h: &mut Harness, question: RequirementQuestion) {
    h.exec
        .send(ObserverProbeMsg::AskRequirements("проба", question));
}

fn requirement_answers(h: &Harness) -> Vec<Reply<RequirementAnswer>> {
    h.see::<ObserverLog>(&())
        .map_or(Vec::new(), |it| it.requirement_answers.clone())
}

fn dialog_text(h: &Harness) -> String {
    let dialog = h.see::<Dialog>(&AreaId::Modal);

    dialog.map_or(String::new(), |dialog_view| {
        format!(
            "{}\n{}\n{}",
            dialog_view.title, dialog_view.name, dialog_view.text
        )
    })
}

/// Проверяет окружение заново так, будто программ `names` нет.
fn recheck_without(h: &mut Harness, names: &[&str]) {
    h.set_missing_programs(names);
    h.exec.send(RequirementsMsg::Recheck);
    h.settle();
}

/// Включает все языки и проверяет окружение без программ `names`.
fn configure_without(h: &mut Harness, names: &[&str]) {
    h.configure(|_| {});
    recheck_without(h, names);
}

fn php_server_state(h: &Harness) -> Option<ServerState> {
    let server = h.see::<LanguageServer>(&Language::Php.module())?;

    Some(server.state)
}

const PRESENT: Reply<RequirementAnswer> = Reply::Answered(RequirementAnswer::Present);
const INSTALLED: Reply<RequirementAnswer> = Reply::Answered(RequirementAnswer::Installed);
const DECLINED: Reply<RequirementAnswer> = Reply::Answered(RequirementAnswer::Declined);

/// Сервер, который редактор ставит сам, ставится в фоне: окошка нет, ход - в строке состояния.
#[test]
fn missing_server_is_installed_without_a_question() {
    in_both_orders(FILES, |h| {
        configure_without(h, NO_PHP);
        h.ask_open("a.php", false);
        while php_server_state(h) != Some(ServerState::Preparing) {
            let finished_works = h.run_works();
            assert!(!finished_works.is_empty(), "сервер не готовится");
            h.finish(finished_works);
        }
        assert_eq!(h.title(), None);
        assert!(h.query_works().contains(&UiText::WorkProviding));
        h.settle();
        assert_eq!(h.server_lookups(), ["PHPantom"]);
        assert_eq!(h.server_lookup_roots(), [h.starts()[0].root.clone()]);
        assert_eq!(
            (php_server_state(h), h.query_works()),
            (Some(ServerState::Running), vec![])
        );
        assert_eq!(h.title(), None);
        h.set_missing_programs(&[]);
    });
}

/// Сервер в настройках сменили, пока ставился прежний: ненужная установка узнаёт об этом.
#[test]
fn install_of_a_replaced_server_is_cancelled() {
    in_both_orders(FILES, |h| {
        configure_without(h, NO_PHP);
        h.ask_open("a.php", false);
        while php_server_state(h) != Some(ServerState::Preparing) {
            let finished_works = h.run_works();
            h.finish(finished_works);
        }
        let install = h.exec.take_works();
        let mut settings = Box::new(Settings::default());
        settings.servers[Language::Php.module()].install =
            Some(Install::parse("npm other@1.0.0").unwrap());
        h.exec.send(ConfigMsg::Settings(settings));
        for work in install {
            let finished_work = work.run(&*h.system);
            h.exec.work_finished(finished_work);
        }
        assert_eq!(h.unneeded_server_lookups(), ["PHPantom"]);
        h.settle();
        assert_eq!(h.server_lookups().len(), 2, "новый сервер ищется сразу");
        h.set_missing_programs(&[]);
    });
}

/// Для установки сервера нужна программа, которую ставит система: о ней спрашивают, и от неё можно
/// отказаться до перезапуска.
#[test]
fn tool_of_the_installation_is_asked_about() {
    let missing_programs = &["phpantom_lsp", "PHPantom", "curl"];
    in_both_orders(FILES, |h| {
        configure_without(h, missing_programs);
        h.open("a.php", false);
        assert!(
            dialog_text(h).contains("нужен curl\nпакет curl\n"),
            "{}",
            dialog_text(h)
        );
        assert_eq!(
            (h.server_lookups(), php_server_state(h)),
            (vec![], Some(ServerState::Waits))
        );
        h.set_missing_programs(NO_PHP);
        h.key("Enter");
        assert_eq!(h.query_works(), [UiText::WorkInstalling]);
        h.settle();
        let curl_package = Installable::Package {
            program: "curl",
            package: "curl",
        };
        assert_eq!(h.installs(), [curl_package]);
        assert_eq!(
            (h.server_lookups().len(), php_server_state(h)),
            (1, Some(ServerState::Running))
        );
        h.set_missing_programs(&[]);
    });
    in_both_orders(FILES, |h| {
        configure_without(h, missing_programs);
        h.open("a.php", false);
        h.key("Esc");
        h.settle();
        assert_eq!(h.title(), None);
        h.open("b.php", false);
        h.key("x");
        h.settle();
        assert_eq!((h.title(), h.server_lookups()), (None, vec![]));
    });
}

#[test]
fn present_program_is_reported_at_once_and_the_absent_one_asked_about() {
    in_both_orders(FILES, |h| {
        ask(h, video_question());
        assert_eq!((requirement_answers(h), h.title()), (vec![PRESENT], None));
        recheck_without(h, &["ffprobe"]);
        ask(h, programs_question(&["ffmpeg", "ffprobe"], Purpose::Video));
        assert!(
            dialog_text(h).starts_with("Для видео нужен ffprobe\n"),
            "{}",
            dialog_text(h)
        );
        assert_eq!(requirement_answers(h).len(), 1);
        h.key("Enter");
        let finished_installs = h.run_works();
        h.finish(finished_installs);
        assert_eq!(requirement_answers(h), [PRESENT, INSTALLED]);
        ask(h, programs_question(&["ffprobe"], Purpose::Video));
        assert_eq!(
            (requirement_answers(h).last(), h.title()),
            (Some(&PRESENT), None)
        );
        h.settle();
        // До новой проверки установленная программа считается найденной, а сама проверка уже идёт.
        assert_eq!(h.surveys(), 3);
        ask(h, programs_question(&["ffprobe"], Purpose::Video));
        assert!(h.title().is_some(), "проверка не нашла");
    });
}

/// Отказ относится к одному действию: ради другого о той же программе спрашивают снова.
#[test]
fn refusal_is_about_the_action() {
    in_both_orders(FILES, |h| {
        recheck_without(h, &["tar"]);
        let archive_question = |extension| programs_question(&["tar"], Purpose::Archive(extension));
        ask(h, archive_question("tgz"));
        h.key("Esc");
        assert_eq!(requirement_answers(h), [DECLINED]);
        ask(h, archive_question("tgz"));
        assert_eq!(
            (requirement_answers(h), h.title()),
            (vec![DECLINED; 2], None)
        );
        ask(h, archive_question("txz"));
        assert!(h.title().is_some());
    });
}

/// Вопросы показаны по одному в том порядке, в каком заданы. Когда вопрос отменён, показан
/// следующий.
#[test]
fn questions_are_shown_one_by_one() {
    in_both_orders(FILES, |h| {
        recheck_without(h, &["ffmpeg", "git", "tar"]);
        ask(h, video_question());
        h.exec.send(ObserverProbeMsg::AskRequirements(
            "вторая",
            programs_question(&["git"], Purpose::Git),
        ));
        let third_question = programs_question(&["tar"], Purpose::Archive("tgz"));
        h.exec
            .send(ObserverProbeMsg::AskRequirements("третья", third_question));
        assert!(dialog_text(h).contains("нужен ffmpeg"));
        h.key("Esc");
        assert!(dialog_text(h).contains("нужен git"));
        h.exec.send(ObserverProbeMsg::CancelWork("вторая"));
        assert!(
            dialog_text(h).contains("нужен tar"),
            "вопрос снят - окошко тоже"
        );
        h.exec.send(ObserverProbeMsg::CancelWork("третья"));
        assert_eq!((h.title(), requirement_answers(h)), (None, vec![DECLINED]));
    });
}

/// Без `pkexec` команда установки копируется в буфер обмена, а окошко говорит, что с ней делать.
#[test]
fn command_for_the_terminal_is_copied_and_reported() {
    in_both_orders(FILES, |h| {
        recheck_without(h, &["ffmpeg"]);
        let command = "sudo apt install ffmpeg";
        h.install_ends(InstallResult::Terminal(command.into()));
        ask(h, video_question());
        h.key("Enter");
        h.settle();
        assert_eq!(h.copied_text().as_deref(), Some(command));
        assert!(dialog_text(h).contains(command));
        assert_eq!((h.notice(), requirement_answers(h)), (None, vec![]));
        h.key("Enter");
        assert_eq!((h.title(), requirement_answers(h)), (None, vec![DECLINED]));
        ask(h, video_question());
        assert_eq!(h.title(), None, "до перезапуска не спрашивает");
    });
}

#[test]
fn failed_installation_tells_why_and_asks_again_next_time() {
    in_both_orders(FILES, |h| {
        recheck_without(h, &["ffmpeg"]);
        h.install_ends(InstallResult::Failed(Failure::new(
            UiText::SystemError,
            "нет сети",
        )));
        ask(h, video_question());
        h.key("Enter");
        h.settle();
        assert_eq!(h.notice().unwrap().0, "не установлено: ошибка системы");
        assert_eq!(requirement_answers(h), [DECLINED]);
        ask(h, video_question());
        assert!(h.title().is_some());
    });
}

/// Спросивший отменил вопрос во время установки: установленная программа найдена, но ответа никто
/// не получает.
#[test]
fn installation_goes_on_without_the_one_who_asked() {
    in_both_orders(FILES, |h| {
        recheck_without(h, &["ffmpeg"]);
        ask(h, video_question());
        h.key("Enter");
        h.set_missing_programs(&[]);
        h.exec.send(ObserverProbeMsg::CancelWork("проба"));
        h.settle();
        assert_eq!((h.installs().len(), requirement_answers(h)), (1, vec![]));
        ask(h, video_question());
        assert_eq!(requirement_answers(h), [PRESENT]);
    });
}

#[test]
fn cargo_is_only_a_link() {
    in_both_orders(FILES, |h| {
        // В отчёте `cargo` есть, только если им ставится какой-нибудь сервер.
        h.configure(|it| {
            let server = &mut it.servers[Language::Rust.module()];
            server.install = Install::parse("cargo own@1.0.0").ok();
        });
        recheck_without(h, &["cargo"]);
        ask(h, programs_question(&["cargo"], Purpose::Server("Rust")));
        assert!(dialog_text(h).contains(RUST_SETUP), "{}", dialog_text(h));
        h.key("Enter");
        h.settle();
        assert_eq!(h.browsed_links(), [RUST_SETUP]);
        assert_eq!(requirement_answers(h), [DECLINED]);
    });
}

/// Ссылка на установку - не отказ: о сервере спросят со следующим открытым текстом, а повтор
/// известия о тех же настройках окошка не открывает.
#[test]
fn repeated_settings_do_not_ask_about_the_server_again() {
    in_both_orders(FILES, |h| {
        configure_without(h, &["rust-analyzer", "rustup"]);
        h.open("a.rs", false);
        assert!(dialog_text(h).contains(RUST_SETUP), "{}", dialog_text(h));
        h.key("Enter");
        h.settle();
        assert_eq!(h.browsed_links(), [RUST_SETUP]);
        assert_eq!(h.title(), None);
        h.check();
        assert_eq!(h.title(), None);
        h.open("b.rs", false);
        assert!(dialog_text(h).contains(RUST_SETUP), "{}", dialog_text(h));
    });
}

/// Вопрос ждёт конца первой проверки. Пока она идёт, показан её значок работы, а вторая рядом с ней
/// не начинается.
#[test]
fn question_waits_for_the_survey() {
    for is_order_reversed in [false, true] {
        let mut h = Harness::not_started(FILES, is_order_reversed);
        h.exec.start();
        assert!(h.query_works().contains(&UiText::WorkCheckingEnvironment));
        assert_eq!(h.see::<Environment>(&()), Some(&None));
        ask(&mut h, video_question());
        h.exec.send(RequirementsMsg::ShowReport);
        h.exec.send(RequirementsMsg::Recheck);
        assert_eq!(requirement_answers(&h), []);
        h.settle();
        assert_eq!(
            (requirement_answers(&h), h.query_works(), h.surveys()),
            (vec![PRESENT], vec![], 1)
        );
        h.exec.send(RequirementsMsg::ShowReport);
        h.settle();
        assert_eq!(h.surveys(), 1, "итог уже есть");
        h.exec.send(RequirementsMsg::Recheck);
        let finished_checks = h.run_works();
        h.exec.send(RequirementsMsg::Recheck);
        h.finish(finished_checks);
        h.settle();
        assert_eq!(h.surveys(), 2);
    }
}

/// Команды сменились, пока шла проверка: её итог относится к новым.
#[test]
fn survey_is_about_the_commands_of_now() {
    in_both_orders(FILES, |h| {
        h.exec.send(RequirementsMsg::Recheck);
        h.configure(|it| it.servers[Language::Rust.module()].name = "мой-сервер".into());
        let requirements = h.see::<Environment>(&()).unwrap().as_ref().unwrap();
        assert!(requirements.iter().any(|it| it.name == "мой-сервер"));
    });
}

#[test]
fn row_of_the_environment_is_copied() {
    in_both_orders(FILES, |h| {
        recheck_without(h, &["ffmpeg"]);
        let row_index = |h: &Harness, name: &str| {
            let requirements = h.see::<Environment>(&()).unwrap().as_ref().unwrap();

            requirements.iter().position(|it| it.name == name).unwrap()
        };
        for (name, copied) in [("git", "/bin/git"), ("ffmpeg", "sudo apt install ffmpeg")] {
            h.exec.send(RequirementsMsg::Copy(row_index(h, name)));
            h.settle();
            assert_eq!(h.copied_text().as_deref(), Some(copied));
            assert_eq!(h.notice().unwrap().0, format!("скопировано: {copied}"));
        }
        h.exec.send(RequirementsMsg::Copy(1000));
        h.settle();
        assert_eq!(
            h.copied_text().as_deref(),
            Some("sudo apt install ffmpeg"),
            "строки с таким номером нет"
        );
    });
}

/// Сброс не теряет отказа и итога проверки. Окошко закрывается, спросивший получает `Gone`, а о
/// сервере языка спрашивают снова.
#[test]
fn reset_keeps_what_was_decided() {
    in_both_orders(FILES, |h| {
        configure_without(h, &["ffmpeg", "phpantom_lsp", "PHPantom", "curl"]);
        ask(h, video_question());
        h.key("Esc");
        h.open("a.php", false);
        assert!(h.title().is_some());
        let surveys = h.surveys();
        h.exec.panic_component(ComponentId::Requirements);
        h.settle();
        assert!(dialog_text(h).contains("curl"), "спрошено снова");
        ask(h, video_question());
        assert_eq!(requirement_answers(h), [DECLINED, DECLINED]);
        assert_eq!(h.surveys(), surveys);
        h.key("Enter");
        h.settle();
        assert_eq!(php_server_state(h), Some(ServerState::Running));
        h.set_missing_programs(&[]);
    });
}

/// Окошко закрылось не ответом, а паникой `Popup`: вопрос не пропадает и показывается после
/// следующей проверки.
#[test]
fn question_outlives_the_panicked_popup() {
    in_both_orders(FILES, |h| {
        recheck_without(h, &["ffmpeg"]);
        ask(h, video_question());
        h.exec.panic_component(ComponentId::Popup);
        h.settle();
        assert_eq!(
            (h.popup(AreaId::Modal), requirement_answers(h)),
            (false, vec![])
        );
        recheck_without(h, &["ffmpeg"]);
        assert!(dialog_text(h).contains("ffmpeg"));
        h.key("Esc");
        assert_eq!(requirement_answers(h), [DECLINED]);
    });
}

/// Команда сервера сменилась после проверки: ответ на вопрос о нём ждёт новой.
#[test]
fn changed_command_is_checked_before_the_answer() {
    in_both_orders(FILES, |h| {
        let surveys = h.surveys();
        h.set_missing_programs(&["нет-такого", "rust-analyzer", "cargo"]);
        h.configure(|it| {
            let server = &mut it.servers[Language::Rust.module()];
            server.command = "нет-такого --stdio".into();
            server.install = Install::parse("cargo own@1.0.0").ok();
        });
        ask(h, RequirementQuestion::Server(Language::Rust));
        assert_eq!(h.surveys(), surveys + 1);
        assert_eq!(requirement_answers(h), []);
        assert!(
            h.title().is_some(),
            "ставить сервер нечем, и об этом спрошено"
        );
    });
}

/// Окошко о git пропало вместе со сбросом `Requirements`: при следующем чтении веток о нём
/// спрашивают снова.
#[test]
fn git_is_asked_about_again_after_the_reset() {
    both_repo(&[("a.txt", "а\n")], |h| {
        let size = window(WIDTH, HEIGHT);
        let mut second = Harness::with_project(h.path(""), size, h.is_order_reversed);
        second.set_missing_programs(&["git"]);
        second.begin();
        second.settle();
        let asks = |h: &Harness| dialog_text(h).contains("git");
        assert!(asks(&second));
        second.exec.panic_component(ComponentId::Requirements);
        second.settle();
        assert!(!asks(&second));
        refresh(&mut second);
        assert!(asks(&second), "спрошено снова");
        second.check();
    });
}

/// Пакеты ставятся по одному: менеджер пакетов занят, пока ставит прежний.
#[test]
fn installations_go_one_by_one() {
    in_both_orders(&[], |h| {
        recheck_without(h, &["git-lfs", "ffmpeg"]);
        for program in ["git-lfs", "ffmpeg"] {
            let purpose = Purpose::Video;
            let question = RequirementQuestion::Install { program, purpose };
            h.exec
                .send(ObserverProbeMsg::AskRequirements(program, question));
        }
        let mut started = (Vec::new(), Vec::new());
        for _ in 0..MAX_WORK_ROUNDS {
            h.finish(std::mem::take(&mut started.0));
            started = (h.run_works(), h.installs());
            if !started.1.is_empty() {
                break;
            }
        }
        let package = |program| Installable::Package {
            program,
            package: program,
        };
        assert_eq!(started.1, [package("git-lfs")]);
        h.finish(started.0);
        h.settle();
        assert_eq!(h.installs(), [package("ffmpeg")], "вторая - после первой");
    });
}
