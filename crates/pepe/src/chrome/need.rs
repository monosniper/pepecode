//! Нехватка внешней программы в момент нужды: окошко "Для <действия> нужен <что>" с кнопками
//! "Установить" и "Отмена". Системный пакет (и сервер из пакета) ставится `pkexec apt install`,
//! языковой сервер - способом его записи реестра, грамматики - способом редактора; после
//! установки действие повторяется само. Отменённое не
//! спрашивается для того же действия до перезапуска. Что есть на машине - по проверке окружения.

use std::{collections::HashSet, ffi::OsString, path::PathBuf, time::Duration};

use crate::chrome::modal::View;
use crate::lang::syntax::Language;
use crate::paint::{Focus, Role};
use crate::platform::environment::{self, Kind};
use crate::text::{Phrase, Text, t};

/// Страница установки Claude Code.
pub(crate) const CLAUDE_SETUP: &str = "https://docs.claude.com/en/docs/claude-code/setup";

/// Срок установки пакета или сборки грамматик.
const INSTALL: Duration = Duration::from_secs(30 * 60);

/// Что поставить.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Missing {
    /// Программа `program` из системного пакета `package`.
    Package {
        program: &'static str,
        package: &'static str,
    },
    /// Языковой сервер с именем из проверки окружения: ставит редактор.
    Server(&'static str),
    /// Грамматика подсветки `<имя>.so`: ставит `tools/grammars.py`.
    Grammar(&'static str),
    /// Claude Code: только ссылка на установку.
    #[expect(
        dead_code,
        reason = "чаты спрятаны: их сочетания придут группой раскладки вместе с чатами"
    )]
    Claude,
}

/// Для какого действия.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Purpose {
    /// Архивы с расширением.
    Archive(&'static str),
    Video,
    Git,
    /// Скачать языковой сервер.
    Download,
    /// Языковой сервер языка с этим названием.
    Server(&'static str),
    Highlight(&'static str),
    Chat,
}

/// Чего не хватает действию; отменённое помнится по нему.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Lack {
    pub(crate) missing: Missing,
    pub(crate) purpose: Purpose,
}

/// Что сделать снова после установки.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Again {
    /// Прочитать заново вид файла (архив, видео).
    Reread(PathBuf),
    Unpack(PathBuf),
    Git,
    Serve(Language),
    Highlight,
    Nothing,
}

/// Окошко нехватки; `terminal` - команда установки скопирована для терминала.
#[derive(Debug)]
pub(crate) struct Asked {
    pub(crate) lack: Lack,
    pub(crate) again: Again,
    pub(crate) terminal: Option<String>,
}

/// Итог установки.
#[derive(Debug, PartialEq)]
pub(crate) enum Installed {
    Done,
    Failed(String),
    /// Поставить можно только из терминала: эта команда.
    Terminal(String),
}

/// Нехватки окна: отменённые до перезапуска, серверы, которые можно ставить, установщик.
#[derive(Debug)]
pub(crate) struct Needs {
    pub(super) declined: HashSet<Lack>,
    pub(super) allowed: HashSet<&'static str>,
    pub(super) install: fn(Missing) -> Installed,
}

impl Default for Needs {
    fn default() -> Self {
        Self {
            declined: HashSet::new(),
            allowed: HashSet::new(),
            install,
        }
    }
}

/// Кнопки окошка: отмена и установка (у Claude Code - ссылка).
pub(crate) const BACK: usize = 0;
pub(crate) const GO: usize = 1;

impl Asked {
    /// Кнопок и кнопка Esc.
    pub(crate) fn shape(&self) -> (usize, usize, Option<usize>) {
        match self.terminal {
            Some(_) => (0, 1, Some(BACK)),
            None => (0, 2, Some(BACK)),
        }
    }

    pub(super) fn view(&self, focus: Focus) -> View {
        let Lack { missing, purpose } = self.lack;
        let what = match missing {
            Missing::Package { program, .. } => program.to_owned(),
            Missing::Server(name) => name.into(),
            Missing::Grammar(name) => Phrase::GrammarOf(&name).to_string(),
            Missing::Claude => "Claude Code".into(),
        };
        let (name, text) = match (&self.terminal, missing) {
            (Some(command), _) => (command.clone(), t(Text::RunInTerminal)),
            (None, Missing::Package { package, .. }) => (
                Phrase::AptPackage(&package).to_string(),
                t(Text::PackageNote),
            ),
            (None, Missing::Claude) => (CLAUDE_SETUP.into(), t(Text::ClaudeSetupNote)),
            (None, _) => (String::new(), t(Text::OwnInstallNote)),
        };
        let buttons = match (&self.terminal, missing) {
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

        View {
            width: 480.0,
            warning: false,
            title: Phrase::NeedFor {
                purpose: &purpose_text(purpose),
                what: &what,
            }
            .to_string(),
            close: true,
            name,
            text,
            checks: Vec::new(),
            buttons,
            focus,
        }
    }
}

fn purpose_text(purpose: Purpose) -> String {
    match purpose {
        Purpose::Archive(extension) => Phrase::ForArchives(&extension).to_string(),
        Purpose::Video => t(Text::ForVideo).into(),
        Purpose::Git => t(Text::ForGit).into(),
        Purpose::Download => t(Text::ForDownload).into(),
        Purpose::Server(title) => Phrase::ForServer(&title).to_string(),
        Purpose::Highlight(title) => Phrase::ForHighlight(&title).to_string(),
        Purpose::Chat => t(Text::ForChat).into(),
    }
}

/// Ставит `missing` (системный пакет или грамматики); вызывать из фонового потока.
pub(crate) fn install(missing: Missing) -> Installed {
    let home = crate::platform::home().unwrap_or_default();
    let tool = |name: &str| crate::infra::process::tool(name, &home);
    let (command, terminal): (Option<Vec<OsString>>, String) = match missing {
        Missing::Package { package, .. } => {
            let words = ["apt", "install", "-y"]
                .into_iter()
                .chain(package.split(' '));
            let command = tool("pkexec").map(|pkexec| {
                let words = words.map(OsString::from);
                std::iter::once(pkexec.into()).chain(words).collect()
            });
            (command, format!("sudo apt install {package}"))
        }
        Missing::Grammar(_) => {
            let command = (tool("python3").zip(grammars_script()))
                .map(|(python, script)| vec![python.into(), script.into()]);
            (command, "tools/grammars.py".into())
        }
        Missing::Server(_) | Missing::Claude => return Installed::Done,
    };
    let Some((program, arguments)) = command.as_deref().and_then(<[OsString]>::split_first) else {
        return Installed::Terminal(terminal);
    };
    match crate::infra::process::run(program, arguments, None, None, INSTALL) {
        Ok(ran) if ran.success => Installed::Done,
        Ok(ran) => {
            let said = ran.failed.trim().lines().last().unwrap_or_default();
            Installed::Failed(said.to_owned())
        }
        Err(error) => Installed::Failed(error),
    }
}

/// `tools/grammars.py` исходников, из которых собран редактор: `<исходники>/target/<сборка>/pepe`.
fn grammars_script() -> Option<PathBuf> {
    let binary = std::env::current_exe().ok()?.canonicalize().ok()?;
    let script = binary.ancestors().nth(3)?.join("tools/grammars.py");

    script.is_file().then_some(script)
}

impl crate::chrome::Chrome {
    /// Итог проверки окружения; `None` - проверки ещё не было.
    pub(crate) fn surveyed(&self) -> Option<&[environment::Requirement]> {
        self.setup.needs.as_deref()
    }

    /// Имя грамматики языка `language`, которой нет по проверке окружения.
    pub(crate) fn lacking_grammar(&self, language: Language) -> Option<&'static str> {
        let module = language.module();
        let missing = (self.surveyed()?.iter())
            .filter(|need| need.kind == Kind::Grammar && need.found.is_none())
            .find(|need| need.modules.contains(&module))?;
        let names = Language::grammars().into_iter().map(|(name, _)| name);

        names.into_iter().find(|name| *name == missing.name)
    }

    /// Нет ли программы `name` по проверке окружения; `None` - проверки ещё не было.
    pub(crate) fn lacks(&self, name: &str) -> Option<bool> {
        let needs = self.surveyed()?;

        Some((needs.iter()).any(|need| need.name == name && need.found.is_none()))
    }

    /// Поставлено `missing`: в проверке окружения оно найдено до следующей проверки.
    pub(crate) fn found(&mut self, missing: Missing) {
        let Some(needs) = &mut self.setup.needs else {
            return;
        };
        for need in needs {
            let installed = match missing {
                Missing::Package { package, .. } => need.install == environment::apt(package),
                Missing::Grammar(_) => need.kind == Kind::Grammar,
                Missing::Server(name) => need.name == name,
                Missing::Claude => false,
            };
            if installed {
                need.found.get_or_insert_with(|| PathBuf::from(&need.name));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::app::ChromeEvent;
    use crate::app::Event;
    use crate::chrome::modal::Kind;
    use crate::chrome::status::BackgroundWork;
    use crate::lsp::registry;
    use crate::viewers::msg::{Format, ViewersMsg};
    use std::{path::Path, sync::mpsc::Receiver};

    /// Окружение проверено: нет `absent` и файлов серверов, грамматики на месте.
    fn surveyed(app: &mut App, absent: &[&str]) {
        let look =
            |name: &str| (!absent.contains(&name)).then(|| PathBuf::from("/usr/bin").join(name));
        let grammar = |path: &Path| path.extension().is_some_and(|extension| extension == "so");
        let servers = registry::entries(&app.parts.config.settings().servers);
        let needs =
            environment::check_environment("claude", &servers, look, grammar, Path::new("/d"));
        app.parts.chrome.setup.needs = Some(needs);
    }

    /// Открытое окошко нехватки, закрытое для ответа.
    fn asked(app: &mut App) -> Option<Asked> {
        match app.parts.chrome.modal.take()?.kind {
            Kind::Need(asked) => Some(asked),
            _ => None,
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
        let asked = asked(&mut app).expect("окошко нехватки");
        let missing = Missing::Package {
            program: "7z",
            package: "p7zip-full",
        };
        assert_eq!(asked.lack.missing, missing);
        assert!(!app.parts.viewers.archive(&archive).unwrap().unpacking);
        app.need_press(asked, BACK);
        app.send(UNPACK);
        assert!(app.parts.chrome.modal.is_none());
        assert!(!app.parts.viewers.archive(&archive).unwrap().unpacking);
    }

    #[test]
    fn action_repeats_by_itself_after_install() {
        let (mut app, events, archive) = seven_z();
        app.parts.chrome.need.install = |_| Installed::Done;
        app.send(UNPACK);
        let asked = asked(&mut app).expect("окошко нехватки");
        app.need_press(asked, GO);
        let wait = Duration::from_secs(10);
        let (lack, again, installed) = loop {
            match events.recv_timeout(wait) {
                Ok(Event::Chrome(ChromeEvent::Installed(lack, again, installed))) => {
                    break (lack, again, installed);
                }
                Ok(_) => {}
                Err(error) => panic!("установка не закончилась: {error}"),
            }
        };
        app.installed(lack, again, installed);
        assert_eq!(app.parts.chrome.lacks("7z"), Some(false));
        assert!(app.parts.viewers.archive(&archive).unwrap().unpacking);
    }

    #[test]
    fn missing_server_asks_before_installing_and_cancel_leaves_the_language_without_it() {
        let (mut app, _events) = crate::app::tests::with_tab("a.php", "<?php\n");
        app.parts.files.open_project(PathBuf::from("/pepe-absent"));
        // Пока окружение не проверено, сервер ждёт.
        app.prepare_server(Language::Php);
        assert!(app.parts.chrome.modal.is_none() && !app.parts.busy.has(BackgroundWork::Providing));
        surveyed(&mut app, &["phpantom_lsp"]);
        app.prepare_server(Language::Php);
        assert!(!app.parts.busy.has(BackgroundWork::Providing));
        let asked = asked(&mut app).expect("окошко нехватки");
        assert_eq!(asked.lack.missing, Missing::Server("PHPantom"));
        app.need_press(asked, BACK);
        app.prepare_server(Language::Php);
        assert!(app.parts.chrome.modal.is_none() && !app.parts.busy.has(BackgroundWork::Providing));
    }

    #[test]
    fn without_pkexec_the_window_tells_to_run_the_copied_command() {
        let (mut app, _events) = crate::app::tests::headless();
        let missing = Missing::Package {
            program: "7z",
            package: "p7zip-full",
        };
        let lack = Lack {
            missing,
            purpose: Purpose::Archive(".7z"),
        };
        let command = "sudo apt install p7zip-full".to_owned();
        app.installed(lack, Again::Nothing, Installed::Terminal(command.clone()));
        let view = app.modal_view().expect("окошко");
        assert_eq!((view.name, view.text), (command, t(Text::RunInTerminal)));
        assert_eq!(view.buttons.len(), 1);
    }
}
