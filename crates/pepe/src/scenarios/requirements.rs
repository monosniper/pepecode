//! Когда не хватает программ: вопросы по одному, установка, команда для терминала, проверка
//! окружения.

use pepe_lib::platform::requirements::CLAUDE_SETUP;

use super::{
    harness::{Harness, in_both_orders},
    probes::{ObserverLog, ObserverProbeMsg},
};
use crate::{
    config::view::Language,
    exec::{
        ComponentId, Reply,
        view::{AreaId, WorkIndicator, WorkIndicators},
    },
    popup::view::Dialog,
    requirements::{
        msg::{Purpose, RequirementAnswer, RequirementQuestion, RequirementsMsg},
        view::Environment,
    },
    servers::view::{LanguageServer, ServerState},
    system::{InstallResult, Installable},
};

const FILES: &[(&str, &str)] = &[("a.php", "<?php\n"), ("b.php", "<?php\n"), ("a.rs", "a\n")];

/// Без сервера PHP: и в каталоге серверов, и в `PATH`.
const NO_PHP: &[&str] = &["phpantom_lsp", "PHPantom"];

fn programs(names: &[&'static str], purpose: Purpose) -> RequirementQuestion {
    RequirementQuestion::Programs {
        programs: names.to_vec(),
        purpose,
    }
}

fn video() -> RequirementQuestion {
    programs(&["ffmpeg"], Purpose::Video)
}

fn ask(h: &mut Harness, question: RequirementQuestion) {
    h.exec
        .send(ObserverProbeMsg::AskRequirements("проба", question));
}

fn requirement_answers(h: &Harness) -> Vec<Reply<RequirementAnswer>> {
    h.see::<ObserverLog>(&())
        .map_or(Vec::new(), |it| it.requirement_answers.clone())
}

fn title(h: &Harness) -> String {
    let dialog = h.see::<Dialog>(&AreaId::Modal);

    dialog.map_or(String::new(), |it| {
        format!("{}\n{}\n{}", it.title, it.name, it.text)
    })
}

fn signs(h: &Harness) -> Vec<WorkIndicator> {
    let indicators = h.see::<WorkIndicators>(&()).unwrap();

    indicators.iter().map(|(indicator, _)| *indicator).collect()
}

/// Окружение проверено снова: этих программ нет.
fn without(h: &mut Harness, names: &[&str]) {
    h.set_missing_programs(names);
    h.exec.send(RequirementsMsg::Recheck);
    h.settle();
}

/// Все языки включены, программ `names` нет.
fn php(h: &mut Harness, names: &[&str]) {
    h.configure(|_| {});
    without(h, names);
}

fn state(h: &Harness) -> Option<ServerState> {
    let served = h.see::<LanguageServer>(&Language::Php.module())?;

    Some(served.state)
}

const PRESENT: Reply<RequirementAnswer> = Reply::Answered(RequirementAnswer::Present);
const INSTALLED: Reply<RequirementAnswer> = Reply::Answered(RequirementAnswer::Installed);
const DROPPED: Reply<RequirementAnswer> = Reply::Answered(RequirementAnswer::Declined);

/// Отмена: сервера нет, и о нём до перезапуска не спрашивают.
#[test]
fn missing_server_is_asked_about_and_the_refusal_is_remembered() {
    in_both_orders(FILES, |h| {
        php(h, NO_PHP);
        h.open("a.php", false);
        let title = title(h);
        assert!(
            title.starts_with("Для подсказок PHP нужен PHPantom\n"),
            "{title}"
        );
        assert_eq!(
            (h.server_lookups(), state(h)),
            (vec![], Some(ServerState::Waits))
        );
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
fn allowed_server_is_installed_and_started() {
    in_both_orders(FILES, |h| {
        php(h, NO_PHP);
        h.open("a.php", false);
        h.key("Enter");
        assert_eq!(state(h), Some(ServerState::Preparing));
        assert_eq!(signs(h), [WorkIndicator::InstallingServer]);
        h.settle();
        assert_eq!(h.server_lookups(), ["PHPantom"]);
        assert_eq!((state(h), signs(h)), (Some(ServerState::Running), vec![]));
        h.set_missing_programs(&[]);
    });
}

/// Ставить сервер нечем: сперва инструмент, затем сервер.
#[test]
fn tool_of_the_installation_is_asked_about_after_the_permission() {
    in_both_orders(FILES, |h| {
        php(h, &["phpantom_lsp", "PHPantom", "curl"]);
        h.open("a.php", false);
        h.key("Enter");
        assert!(
            title(h).contains("нужен curl\nпакет curl\n"),
            "{}",
            title(h)
        );
        h.set_missing_programs(NO_PHP);
        h.key("Enter");
        assert_eq!(signs(h), [WorkIndicator::Installing]);
        h.settle();
        let curl = Installable::Package {
            program: "curl",
            package: "curl",
        };
        assert_eq!(h.installs(), [curl]);
        assert_eq!(
            (h.server_lookups().len(), state(h)),
            (1, Some(ServerState::Running))
        );
        h.set_missing_programs(&[]);
    });
}

#[test]
fn present_program_is_reported_at_once_and_the_absent_one_asked_about() {
    in_both_orders(FILES, |h| {
        ask(h, video());
        assert_eq!((requirement_answers(h), h.title()), (vec![PRESENT], None));
        without(h, &["ffprobe"]);
        ask(h, programs(&["ffmpeg", "ffprobe"], Purpose::Video));
        assert!(
            title(h).starts_with("Для видео нужен ffprobe\n"),
            "{}",
            title(h)
        );
        assert_eq!(requirement_answers(h).len(), 1);
        h.key("Enter");
        let done = h.run_works();
        h.finish(done);
        assert_eq!(requirement_answers(h), [PRESENT, INSTALLED]);
        ask(h, programs(&["ffprobe"], Purpose::Video));
        assert_eq!(
            (requirement_answers(h).last(), h.title()),
            (Some(&PRESENT), None)
        );
        h.settle();
        // До новой проверки поставленное считается найденным, и она идёт.
        assert_eq!(h.surveys(), 3);
        ask(h, programs(&["ffprobe"], Purpose::Video));
        assert!(h.title().is_some(), "проверка не нашла");
    });
}

/// Отказано для одного действия: для другого спрашивают.
#[test]
fn refusal_is_about_the_action() {
    in_both_orders(FILES, |h| {
        without(h, &["tar"]);
        let archive = |extension| programs(&["tar"], Purpose::Archive(extension));
        ask(h, archive("tgz"));
        h.key("Esc");
        assert_eq!(requirement_answers(h), [DROPPED]);
        ask(h, archive("tgz"));
        assert_eq!(
            (requirement_answers(h), h.title()),
            (vec![DROPPED; 2], None)
        );
        ask(h, archive("txz"));
        assert!(h.title().is_some());
    });
}

/// Окошко одно за раз, в порядке вопросов; первый отменён - встаёт следующий.
#[test]
fn questions_are_shown_one_by_one() {
    in_both_orders(FILES, |h| {
        without(h, &["ffmpeg", "git", "tar"]);
        ask(h, video());
        h.exec.send(ObserverProbeMsg::AskRequirements(
            "вторая",
            programs(&["git"], Purpose::Git),
        ));
        let third = programs(&["tar"], Purpose::Archive("tgz"));
        h.exec
            .send(ObserverProbeMsg::AskRequirements("третья", third));
        assert!(title(h).contains("нужен ffmpeg"));
        h.key("Esc");
        assert!(title(h).contains("нужен git"));
        h.exec.send(ObserverProbeMsg::CancelWork("вторая"));
        assert!(title(h).contains("нужен tar"), "вопрос снят - окошко тоже");
        h.exec.send(ObserverProbeMsg::CancelWork("третья"));
        assert_eq!((h.title(), requirement_answers(h)), (None, vec![DROPPED]));
    });
}

/// Без `pkexec` команда кладётся в буфер обмена, и окошко говорит, что с ней делать.
#[test]
fn command_for_the_terminal_is_copied_and_reported() {
    in_both_orders(FILES, |h| {
        without(h, &["ffmpeg"]);
        let command = "sudo apt install ffmpeg";
        h.install_ends(InstallResult::Terminal(command.into()));
        ask(h, video());
        h.key("Enter");
        h.settle();
        assert_eq!(h.copied().as_deref(), Some(command));
        assert!(title(h).contains(command));
        assert_eq!((h.notice(), requirement_answers(h)), (None, vec![]));
        h.key("Enter");
        assert_eq!((h.title(), requirement_answers(h)), (None, vec![DROPPED]));
        ask(h, video());
        assert_eq!(h.title(), None, "до перезапуска не спрашивает");
    });
}

#[test]
fn failed_installation_tells_why_and_asks_again_next_time() {
    in_both_orders(FILES, |h| {
        without(h, &["ffmpeg"]);
        h.install_ends(InstallResult::Failed("нет сети".into()));
        ask(h, video());
        h.key("Enter");
        h.settle();
        assert_eq!(h.notice().unwrap().0, "не установлено: нет сети");
        assert_eq!(requirement_answers(h), [DROPPED]);
        ask(h, video());
        assert!(h.title().is_some());
    });
}

/// Спросивший ушёл, пока ставилось: поставленное найдено, отвечать некому.
#[test]
fn installation_goes_on_without_the_one_who_asked() {
    in_both_orders(FILES, |h| {
        without(h, &["ffmpeg"]);
        ask(h, video());
        h.key("Enter");
        h.set_missing_programs(&[]);
        h.exec.send(ObserverProbeMsg::CancelWork("проба"));
        h.settle();
        assert_eq!((h.installs().len(), requirement_answers(h)), (1, vec![]));
        ask(h, video());
        assert_eq!(requirement_answers(h), [PRESENT]);
    });
}

#[test]
fn claude_is_only_a_link() {
    in_both_orders(FILES, |h| {
        without(h, &["claude"]);
        ask(h, programs(&[], Purpose::Chat));
        assert!(title(h).contains(CLAUDE_SETUP));
        h.key("Enter");
        h.settle();
        assert_eq!(h.browsed(), [CLAUDE_SETUP]);
        assert_eq!(requirement_answers(h), [DROPPED]);
        // Команда чата - из настроек.
        h.configure(|it| it.claude = "другой --ключ".into());
        ask(h, programs(&[], Purpose::Chat));
        assert_eq!(requirement_answers(h).last(), Some(&PRESENT));
    });
}

/// Грамматику открытого текста спрашивают сами; поставлена - текст разобран заново.
#[test]
fn missing_grammar_of_the_open_text_is_asked_about() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.parsed();
        without(h, &["rust"]);
        assert!(
            title(h).starts_with("Для подсветки Rust нужен файл грамматики rust.so"),
            "{}",
            title(h)
        );
        h.set_missing_programs(&[]);
        h.key("Enter");
        h.settle();
        assert_eq!(h.installs(), [Installable::Grammar("rust")]);
        assert_eq!(h.parsed(), ["a.rs"]);
        assert_eq!(h.title(), None);
    });
    in_both_orders(FILES, |h| {
        without(h, &["rust"]);
        assert_eq!(h.title(), None, "таких текстов нет");
        h.open("a.rs", false);
        assert!(h.title().is_some());
        h.key("Esc");
        h.key("x");
        h.settle();
        assert_eq!(h.title(), None);
    });
}

/// Вопрос ждёт первой проверки; её значок работы показан, пока она идёт, вторая рядом не заводится.
#[test]
fn question_waits_for_the_survey() {
    for reversed in [false, true] {
        let mut h = Harness::not_started(FILES, reversed);
        h.exec.start();
        assert!(signs(&h).contains(&WorkIndicator::CheckingEnvironment));
        assert_eq!(h.see::<Environment>(&()), Some(&None));
        ask(&mut h, video());
        h.exec.send(RequirementsMsg::ShowReport);
        h.exec.send(RequirementsMsg::Recheck);
        assert_eq!(requirement_answers(&h), []);
        h.settle();
        assert_eq!(
            (requirement_answers(&h), signs(&h), h.surveys()),
            (vec![PRESENT], vec![], 1)
        );
        h.exec.send(RequirementsMsg::ShowReport);
        h.settle();
        assert_eq!(h.surveys(), 1, "итог уже есть");
        h.exec.send(RequirementsMsg::Recheck);
        let going = h.run_works();
        h.exec.send(RequirementsMsg::Recheck);
        h.finish(going);
        h.settle();
        assert_eq!(h.surveys(), 2);
    }
}

/// Команды сменились, пока шла проверка: её итог - о новых.
#[test]
fn survey_is_about_the_commands_of_now() {
    in_both_orders(FILES, |h| {
        h.exec.send(RequirementsMsg::Recheck);
        h.configure(|it| it.claude = "мой-claude".into());
        let requirements = h.see::<Environment>(&()).unwrap().as_ref().unwrap();
        assert!(requirements.iter().any(|it| it.name == "мой-claude"));
    });
}

#[test]
fn row_of_the_environment_is_copied() {
    in_both_orders(FILES, |h| {
        without(h, &["ffmpeg"]);
        let row = |h: &Harness, name: &str| {
            let requirements = h.see::<Environment>(&()).unwrap().as_ref().unwrap();

            requirements.iter().position(|it| it.name == name).unwrap()
        };
        for (name, text) in [("git", "/bin/git"), ("ffmpeg", "sudo apt install ffmpeg")] {
            h.exec.send(RequirementsMsg::Copy(row(h, name)));
            h.settle();
            assert_eq!(h.copied().as_deref(), Some(text));
            assert_eq!(h.notice().unwrap().0, format!("скопировано: {text}"));
        }
        h.exec.send(RequirementsMsg::Copy(1000));
        h.settle();
        assert_eq!(
            h.copied().as_deref(),
            Some("sudo apt install ffmpeg"),
            "строки с таким номером нет"
        );
    });
}

/// Сброс: отказ и итог проверки остаются, спросившему - `Gone`, окошка нет, сервер языка не
/// потерян.
#[test]
fn reset_keeps_what_was_decided() {
    in_both_orders(FILES, |h| {
        php(h, &["ffmpeg", "phpantom_lsp", "PHPantom"]);
        ask(h, video());
        h.key("Esc");
        h.open("a.php", false);
        assert!(h.title().is_some());
        let surveys = h.surveys();
        h.exec.panic_component(ComponentId::Requirements);
        h.settle();
        assert!(title(h).contains("PHPantom"), "спрошено снова");
        ask(h, video());
        assert_eq!(requirement_answers(h), [DROPPED, DROPPED]);
        assert_eq!(h.surveys(), surveys);
        h.key("Enter");
        h.settle();
        assert_eq!(state(h), Some(ServerState::Running));
        h.set_missing_programs(&[]);
    });
}

/// Окошко закрыли не мы: вопрос ждёт следующего повода, а не пропадает.
#[test]
fn question_outlives_the_panicked_popup() {
    in_both_orders(FILES, |h| {
        without(h, &["ffmpeg"]);
        ask(h, video());
        h.exec.panic_component(ComponentId::Popup);
        h.settle();
        assert_eq!(
            (h.popup(AreaId::Modal), requirement_answers(h)),
            (false, vec![])
        );
        without(h, &["ffmpeg"]);
        assert!(title(h).contains("ffmpeg"));
        h.key("Esc");
        assert_eq!(requirement_answers(h), [DROPPED]);
    });
}
