//! Нехватка внешней программы в момент нужды и проверка окружения. Спросивший получает ответ:
//! программа есть, поставлена или вопрос снят; недостающее - окошко "Для <действия> нужен <что>"
//! с кнопками "Установить" и "Отмена", по одному за раз в порядке прихода вопросов. Системный
//! пакет ставится `pkexec apt install`, языковой сервер - способом его записи реестра (после
//! разрешения), грамматики - способом редактора. Отменённое не спрашивается для того же действия
//! до перезапуска. Что есть на машине - по проверке окружения своим потоком.

mod component;
pub(crate) mod msg;
mod view;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
};

use crate::app::ask::{Asker, Pending, Ticket};
use crate::app::{Fx, Part};
use crate::chrome::popup::msg::Question;
use crate::lang::syntax::Language;
use crate::paint::Role;
use crate::platform::environment::Requirement;
use crate::platform::needs::{Installed, Purpose};
use crate::text::{Text, t};
use msg::NeedAnswer;
use pepe_lib::platform::needs::{CLAUDE_SETUP, Lack, Missing, install, lacking, lacking_grammar};

/// Кнопки окошка: отмена и установка (у Claude Code - ссылка).
const BACK: usize = 0;
const GO: usize = 1;

/// О чём вопрос.
#[derive(Debug)]
enum Ask {
    Lacking {
        programs: Vec<&'static str>,
        purpose: Purpose,
    },
    Server(Language),
    /// Грамматика языка открытого текста.
    Grammar(Language),
    /// Окошко с командой установки для терминала.
    Terminal(Lack, String),
}

/// Вопрос и кому ответ; `None` - свой вопрос (грамматика) или спросивший сброшен.
#[derive(Debug)]
struct Wait {
    ask: Ask,
    asker: Option<Asker<Need>>,
}

impl Wait {
    fn from(&self, part: Part) -> bool {
        (self.asker.as_ref()).is_some_and(|asker| asker.is_from(part))
    }
}

/// Итог вопроса по проверке окружения.
enum Verdict {
    /// Проверки ещё нет.
    Wait,
    Present,
    Lack(Lack),
}

/// Нехватки программ и итог проверки окружения.
#[derive(Debug)]
pub(crate) struct Need {
    /// Отменённые до перезапуска.
    declined: HashSet<Lack>,
    /// Языковые серверы, которые разрешено ставить.
    allowed: HashSet<&'static str>,
    /// Чем ставить недостающее.
    install: fn(Missing) -> Installed,
    /// Итог проверки окружения: помнится до конца работы.
    needs: Option<Vec<Requirement>>,
    /// Идёт проверка окружения.
    surveying: bool,
    /// Ждущие вопросы в порядке прихода.
    pending: VecDeque<Wait>,
    /// Открытое окошко нехватки: его нехватка и вопрос.
    asking: Pending<(Lack, Wait)>,
    /// Идущие установки по билету их окошка.
    installing: HashMap<Ticket, (Lack, Wait)>,
    /// Языки открытых текстов - копия `Opened`/`Closed`/`Moved`/`Resynced`.
    languages: HashMap<PathBuf, Language>,
    /// Копии в буфер обмена, ждущие ответа `Board`: что написать, когда скопировано.
    copying: Pending<Option<String>>,
    /// Выбранная строка раздела "Окружение" экрана настроек.
    picked: usize,
    /// Колонка раздела "Окружение": сдвиг в пикселях.
    scroll: crate::editor::scroll::List,
    /// Колонка раздела едет после колеса; срок следующего шага доезда.
    rolling: bool,
    glide: Option<std::time::Instant>,
}

impl Default for Need {
    fn default() -> Self {
        Self {
            declined: HashSet::new(),
            allowed: HashSet::new(),
            install,
            needs: None,
            surveying: false,
            pending: VecDeque::new(),
            asking: Pending::default(),
            installing: HashMap::new(),
            languages: HashMap::new(),
            copying: Pending::default(),
            picked: 0,
            scroll: crate::editor::scroll::List::default(),
            rolling: false,
            glide: None,
        }
    }
}

/// Ответы спросившему; свой вопрос ответа не ждёт.
fn answer_present(asker: Option<Asker<Need>>, fx: &mut Fx<Need>) {
    if let Some(asker) = asker {
        fx.answer(asker, NeedAnswer::Present);
    }
}

fn answer_installed(asker: Option<Asker<Need>>, fx: &mut Fx<Need>) {
    if let Some(asker) = asker {
        fx.answer(asker, NeedAnswer::Installed);
    }
}

fn answer_dropped(asker: Option<Asker<Need>>, fx: &mut Fx<Need>) {
    if let Some(asker) = asker {
        fx.answer(asker, NeedAnswer::Dropped);
    }
}

/// Вид окошка нехватки `lack`; `terminal` - команда установки скопирована для терминала.
fn question(lack: Lack, terminal: Option<&str>) -> Question {
    let missing = lack.missing;
    let (name, text) = lack.advice(terminal);
    let buttons = match (terminal, missing) {
        (Some(_), _) => vec![(t(Text::Understood).into(), Role::Primary)],
        (None, Missing::Claude) => vec![
            (t(Text::Cancel).into(), Role::Secondary),
            (t(Text::OpenLink).into(), Role::Primary),
        ],
        (None, _) => vec![
            (t(Text::Cancel).into(), Role::Secondary),
            (t(Text::Install).into(), Role::Primary),
        ],
    };

    Question {
        width: 480.0,
        warning: false,
        title: lack.title(),
        name,
        text: text.into(),
        rows: Vec::new(),
        paths: false,
        buttons,
        cancel: Some(BACK),
        save: None,
    }
}

/// Окошки нехватки для кадров: пакет, ссылка, команда для терминала.
#[cfg(test)]
pub(crate) fn samples() -> [Question; 3] {
    let package = Lack {
        missing: Missing::Package {
            program: "7z",
            package: "p7zip-full",
        },
        purpose: Purpose::Archive("7z"),
    };
    let claude = Lack {
        missing: Missing::Claude,
        purpose: Purpose::Chat,
    };
    let command = Some("sudo apt install p7zip-full");

    [
        question(package, None),
        question(claude, None),
        question(package, command),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::harness::{Harness, Scene, Step, scenario};
    use crate::app::{App, Event, Msg};
    use crate::chrome::busy::msg::BackgroundWork;
    use crate::paint::ModalSpot;
    use crate::platform::environment;
    use crate::viewers::msg::ViewersMsg;
    use msg::NeedMsg;
    use pepe_lib::lsp::registry;
    use pepe_lib::viewers::archive::Format;
    use std::path::Path;
    use std::{sync::mpsc::Receiver, time::Duration};

    /// Окружение проверено: нет `absent` и файлов серверов, грамматики на месте.
    fn surveyed(app: &mut App, absent: &[&str]) {
        let look =
            |name: &str| (!absent.contains(&name)).then(|| PathBuf::from("/usr/bin").join(name));
        let grammar = |path: &Path| path.extension().is_some_and(|extension| extension == "so");
        let servers = registry::entries(&pepe_lib::config::settings::Settings::default().servers);
        let needs =
            environment::check_environment("claude", &servers, look, grammar, Path::new("/d"));
        // Поток проверки машины отвечает в очередь событий теста, её никто не читает.
        app.send(NeedMsg::Survey);
        app.send(NeedMsg::Surveyed(needs));
    }

    /// Заголовок открытого окошка.
    fn title(app: &App) -> Option<String> {
        crate::app::tests::modal(app).map(|view| view.title)
    }

    /// Ответ потока установки - `Need`.
    fn reply(app: &mut App, events: &Receiver<Event>) {
        loop {
            match events.recv_timeout(Duration::from_secs(10)) {
                Ok(Event::Reply(msg @ Msg::Need(NeedMsg::Installed { .. }))) => {
                    return app.send(msg);
                }
                Ok(_) => {}
                Err(error) => panic!("установка не закончилась: {error}"),
            }
        }
    }

    /// Показанный архив `.7z` без программы `7z`.
    fn seven_z() -> (App, Receiver<Event>, PathBuf) {
        let (mut app, events) = crate::app::tests::headless();
        let archive = PathBuf::from("/pepe-absent/a.7z");
        let editor = pepe_core::Editor::new(pepe_core::Buffer::opaque(&archive));
        crate::app::tests::add_tab(&mut app, editor);
        app.parts
            .viewers
            .archive_opened(archive.clone(), Format::SevenZ);
        surveyed(&mut app, &["7z"]);

        (app, events, archive)
    }

    /// Enter над показанным архивом.
    const UNPACK: ViewersMsg = ViewersMsg::Act(pepe_ui::keys::Act::ArchiveUnpack);

    #[test]
    fn missing_program_asks_at_the_action_and_cancel_keeps_quiet_until_restart() {
        let (mut app, _events, archive) = seven_z();
        app.send(UNPACK);
        assert!(title(&app).expect("окошко нехватки").contains("7z"));
        assert!(!app.parts.viewers.archive(&archive).unwrap().unpacking);
        crate::app::tests::modal_press(&mut app, ModalSpot::Button(BACK));
        app.send(UNPACK);
        assert!(title(&app).is_none());
        assert!(!app.parts.viewers.archive(&archive).unwrap().unpacking);
    }

    #[test]
    fn action_repeats_by_itself_after_install() {
        let (mut app, events, archive) = seven_z();
        app.parts.need.install = |_| Installed::Done;
        app.send(UNPACK);
        assert!(title(&app).is_some());
        crate::app::tests::modal_press(&mut app, ModalSpot::Button(GO));
        reply(&mut app, &events);
        let environment = crate::chrome::setup::settings_dialog::ENVIRONMENT;
        let rows = crate::frame::derive::setup_rows(&app.parts, &app.painter, environment);
        let seven = rows
            .iter()
            .find(|row| row.label == "7z")
            .expect("строка 7z");
        assert!(matches!(seven.control, crate::paint::Control::Mark(true)));
        assert!(app.parts.viewers.archive(&archive).unwrap().unpacking);
    }

    #[test]
    fn missing_server_asks_before_installing_and_cancel_leaves_the_language_without_it() {
        let (mut app, _events) = crate::app::tests::with_tab("a.php", "<?php\n");
        crate::app::tests::open_project(&mut app, PathBuf::from("/pepe-absent"));
        let providing = |app: &App| {
            crate::app::component::Has::<crate::chrome::busy::Busy>::part(&app.parts)
                .has(BackgroundWork::Providing)
        };
        // Текст открыт: пока окружение не проверено, вопрос о его сервере ждёт.
        crate::app::tests::opened(&mut app, 0);
        assert!(title(&app).is_none() && !providing(&app));
        surveyed(&mut app, &["phpantom_lsp"]);
        assert!(title(&app).expect("окошко нехватки").contains("PHPantom"));
        assert!(!providing(&app));
        crate::app::tests::modal_press(&mut app, ModalSpot::Button(BACK));
        crate::app::tests::opened(&mut app, 0);
        assert!(title(&app).is_none() && !providing(&app));
    }

    #[test]
    fn without_pkexec_the_window_tells_to_run_the_copied_command() {
        let (mut app, events, _) = seven_z();
        app.parts.need.install = |_| Installed::Terminal("sudo apt install p7zip-full".into());
        app.send(UNPACK);
        crate::app::tests::modal_press(&mut app, ModalSpot::Button(GO));
        reply(&mut app, &events);
        let view = crate::app::tests::modal(&app).expect("окошко");
        let command = "sudo apt install p7zip-full".to_owned();
        assert_eq!(
            (view.name, view.text.as_str()),
            (command, t(Text::RunInTerminal))
        );
        assert_eq!(view.buttons.len(), 1);
    }

    /// Сброс на ответе окошка нехватки списка архива: итог проверки цел, вопрос `Viewers` забыт.
    #[test]
    fn reset_after_panic_on_the_answer_keeps_the_survey_and_copies_agree() {
        let scene = |s: Scene| s.project(&[("a.7z", "")]).open("a.7z").tools(&[]);
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Need, Step::Msg("Answered"));
            h.key("Enter");
        };
        let h = scenario!(Need, scene: scene, steps: fall);
        h.copies_agree();
        assert!(h.view::<Need>().surveyed().is_some());
    }
}
