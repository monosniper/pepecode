//! Нехватка внешней программы в момент нужды: окошко "Для <действия> нужен <что>" с кнопками
//! "Установить" и "Отмена". Системный пакет (и сервер из пакета) ставится `pkexec apt install`,
//! языковой сервер - способом его записи реестра, грамматики - способом редактора; после
//! установки действие повторяется само. Отменённое не
//! спрашивается для того же действия до перезапуска. Что есть на машине - по проверке окружения.

use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    path::PathBuf,
    time::Duration,
};

use crate::app::{App, ChromeEvent, Event};
use crate::chrome::{modal::View, status::BackgroundWork};
use crate::lang::syntax::Language;
use crate::lsp::registry::{self, Install};
use crate::paint::{Focus, Role};
use crate::platform::environment::{self, Kind};
use crate::text::{Phrase, Text, t};

/// Страница установки Claude Code.
const CLAUDE_SETUP: &str = "https://docs.claude.com/en/docs/claude-code/setup";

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
pub(crate) struct Needs {
    declined: HashSet<Lack>,
    allowed: HashSet<&'static str>,
    install: fn(Missing) -> Installed,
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
const BACK: usize = 0;
const GO: usize = 1;

impl Asked {
    /// Кнопок и кнопка Esc.
    pub(super) fn shape(&self) -> (usize, usize, Option<usize>) {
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
fn install(missing: Missing) -> Installed {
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

impl App {
    /// Действию не хватает `lack`: окошко с установкой, если для него не отменено и не открыто
    /// другое окошко. После установки делается `again`.
    pub(crate) fn need(&mut self, lack: Lack, again: Again) {
        if self.chrome.need.declined.contains(&lack) || self.chrome.modal.is_some() {
            return;
        }
        let asked = Asked {
            lack,
            again,
            terminal: None,
        };
        self.ask_need(asked, Focus::Button(GO));
    }

    /// Нет программы `program` по проверке окружения: окошко нехватки её пакета для `purpose`.
    /// `true` - программы нет.
    pub(crate) fn lacking(&mut self, program: &str, purpose: Purpose, again: Again) -> bool {
        let Some(package) = environment::package(program) else {
            return false;
        };
        let lacks = self.chrome.lacks(program) == Some(true);
        if lacks {
            let program = environment::program(program).unwrap_or_default();
            let missing = Missing::Package { program, package };
            self.need(Lack { missing, purpose }, again);
        }

        lacks
    }

    /// Нажата кнопка `button` окошка нехватки `asked`; следом спрашивается следующая нехватка.
    /// Отмена и окошко команды для терминала больше не спрашивают то же до перезапуска.
    pub(super) fn need_press(&mut self, asked: Asked, button: usize) {
        match (button, asked.terminal, asked.lack.missing) {
            (BACK, ..) => {
                self.chrome.need.declined.insert(asked.lack);
            }
            (GO, None, Missing::Claude) => {
                if let Err(error) = crate::platform::open(OsStr::new(CLAUDE_SETUP)) {
                    self.fail(error);
                }
            }
            (GO, None, Missing::Server(name)) => {
                self.chrome.need.allowed.insert(name);
                self.again(asked.again);
            }
            (GO, None, missing) => {
                let (lack, again) = (asked.lack, asked.again);
                let install = self.chrome.need.install;
                self.begin(BackgroundWork::Installing);
                self.proxy.clone().spawn(move || {
                    Event::Chrome(ChromeEvent::Installed(lack, again, install(missing)))
                });
            }
            _ => {}
        }
        self.needs_surveyed();
    }

    /// Установка того, чего не хватало `lack`, закончилась: удачная повторяет `again`.
    pub(crate) fn installed(&mut self, lack: Lack, again: Again, installed: Installed) {
        match installed {
            Installed::Done => {
                self.chrome.found(lack.missing);
                self.check_environment();
                self.again(again);
            }
            Installed::Failed(error) => self.fail(Phrase::NotInstalledBecause(&error).to_string()),
            Installed::Terminal(command) => {
                if let Some(clipboard) = &self.clipboard {
                    clipboard.copy(command.clone());
                }
                let asked = Asked {
                    lack,
                    again,
                    terminal: Some(command),
                };
                self.ask_need(asked, Focus::Button(BACK));
            }
        }
    }

    /// Делает снова действие, которому не хватало установленного.
    fn again(&mut self, again: Again) {
        match again {
            Again::Reread(path) if self.tabs.index_of(&path).is_some() => self.reread_view(path),
            Again::Unpack(path) => self.unpack_archive(path),
            Again::Git => {
                self.outdate_all();
                self.git(crate::vcs::Git::Heads);
            }
            Again::Serve(language) => self.prepare_server(language),
            Again::Highlight => self.restart_highlighting(),
            Again::Reread(_) | Again::Nothing => {}
        }
    }

    /// Можно ли запускать языковой сервер языка `language`: он не ставится, есть либо его
    /// разрешено поставить и для установки всё есть. Иначе - окошко нехватки (системного пакета
    /// сервера или установки редактором); пока окружение не проверено, сервер ждёт проверки.
    pub(crate) fn server_ready(&mut self, language: Language) -> bool {
        let module = language.module();
        let entry = registry::entry(module, &self.chrome.settings().servers);
        let Some(entry) = entry.filter(|entry| entry.install != Install::Nothing) else {
            return true;
        };
        let Some(needs) = self.chrome.surveyed() else {
            return false;
        };
        let lacking = (needs.iter()).any(|need| {
            need.kind == Kind::Server
                && need.found.is_none()
                && need.name == entry.name
                && need.modules.contains(&module)
        });
        if !lacking {
            return true;
        }
        let (name, again) = (registry::interned(&entry.name), Again::Serve(language));
        let purpose = Purpose::Server(language.title());
        if let Install::Package(package) = &entry.install {
            let program = entry.command.split_whitespace().next().unwrap_or_default();
            let missing = Missing::Package {
                program: registry::interned(program),
                package: registry::interned(package),
            };
            self.need(Lack { missing, purpose }, again);
            return false;
        }
        if !self.chrome.need.allowed.contains(name) {
            let missing = Missing::Server(name);
            self.need(Lack { missing, purpose }, again);
            return false;
        }
        let purpose = match entry.install {
            Install::Download { .. } => Purpose::Download,
            _ => purpose,
        };

        !(entry.install.tools().iter()).any(|program| self.lacking(program, purpose, again.clone()))
    }

    /// Открыт файл языка `language`: нет его грамматики - окошко нехватки.
    pub(crate) fn need_grammar(&mut self, language: Language) {
        let Some(needs) = self.chrome.surveyed() else {
            return;
        };
        let module = language.module();
        let grammar = (needs.iter())
            .filter(|need| need.kind == Kind::Grammar && need.found.is_none())
            .find(|need| need.modules.contains(&module))
            .map(|need| need.name.clone());
        let grammar = grammar.and_then(|missing| {
            let names = Language::grammars().into_iter().map(|(name, _)| name);
            names.into_iter().find(|name| *name == missing)
        });
        if let Some(name) = grammar {
            let lack = Lack {
                missing: Missing::Grammar(name),
                purpose: Purpose::Highlight(language.title()),
            };
            self.need(lack, Again::Highlight);
        }
    }

    /// Проект в git, а git нет: окошко нехватки.
    pub(crate) fn need_git(&mut self) {
        if self.review.repo() {
            self.lacking("git", Purpose::Git, Again::Git);
        }
    }

    /// Окружение проверено: нехватки открытого проекта и его вкладок спрашиваются.
    pub(crate) fn needs_surveyed(&mut self) {
        self.need_git();
        let open: HashSet<Language> = (0..self.tabs.len())
            .filter_map(|index| self.language(index))
            .collect();
        for language in open {
            self.need_grammar(language);
        }
        self.start_servers_for_open_tabs();
    }

    /// Ctrl+L: строка сообщения Claude; без Claude Code - окошко со ссылкой на установку.
    pub(crate) fn ask_chat(&mut self) {
        let command = self.chrome.settings().claude.clone();
        let program = command.split_whitespace().next().unwrap_or("claude");
        if self.chrome.lacks(program) == Some(true) {
            let lack = Lack {
                missing: Missing::Claude,
                purpose: Purpose::Chat,
            };
            return self.need(lack, Again::Nothing);
        }
        self.ask(crate::search::prompt::PromptKind::Chat);
    }
}

impl crate::chrome::Chrome {
    /// Итог проверки окружения; `None` - проверки ещё не было.
    fn surveyed(&self) -> Option<&[environment::Requirement]> {
        self.setup.needs.as_deref()
    }

    /// Нет ли программы `name` по проверке окружения; `None` - проверки ещё не было.
    pub(crate) fn lacks(&self, name: &str) -> Option<bool> {
        let needs = self.surveyed()?;

        Some((needs.iter()).any(|need| need.name == name && need.found.is_none()))
    }

    /// Поставлено `missing`: в проверке окружения оно найдено до следующей проверки.
    fn found(&mut self, missing: Missing) {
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
    use crate::chrome::modal::Kind;
    use crate::viewers::archive::Format;
    use std::{path::Path, sync::mpsc::Receiver};

    /// Окружение проверено: нет `absent` и файлов серверов, грамматики на месте.
    fn surveyed(app: &mut App, absent: &[&str]) {
        let look =
            |name: &str| (!absent.contains(&name)).then(|| PathBuf::from("/usr/bin").join(name));
        let grammar = |path: &Path| path.extension().is_some_and(|extension| extension == "so");
        let servers = registry::entries(&app.chrome.settings().servers);
        let needs =
            environment::check_environment("claude", &servers, look, grammar, Path::new("/d"));
        app.chrome.setup.needs = Some(needs);
    }

    /// Открытое окошко нехватки, закрытое для ответа.
    fn asked(app: &mut App) -> Option<Asked> {
        match app.chrome.modal.take()?.kind {
            Kind::Need(asked) => Some(asked),
            _ => None,
        }
    }

    /// Архив `.7z` во вкладке без программы `7z`.
    fn seven_z() -> (App, Receiver<Event>, PathBuf) {
        let (mut app, events) = crate::app::tests::headless();
        let archive = PathBuf::from("/pepe-absent/a.7z");
        app.viewers.archive_opened(archive.clone(), Format::SevenZ);
        surveyed(&mut app, &["7z"]);

        (app, events, archive)
    }

    #[test]
    fn missing_program_asks_at_the_action_and_cancel_keeps_quiet_until_restart() {
        let (mut app, _events, archive) = seven_z();
        app.unpack_archive(archive.clone());
        let asked = asked(&mut app).expect("окошко нехватки");
        let missing = Missing::Package {
            program: "7z",
            package: "p7zip-full",
        };
        assert_eq!(asked.lack.missing, missing);
        assert!(!app.viewers.archive(&archive).unwrap().unpacking);
        app.need_press(asked, BACK);
        app.unpack_archive(archive.clone());
        assert!(app.chrome.modal.is_none());
        assert!(!app.viewers.archive(&archive).unwrap().unpacking);
    }

    #[test]
    fn action_repeats_by_itself_after_install() {
        let (mut app, events, archive) = seven_z();
        app.chrome.need.install = |_| Installed::Done;
        app.unpack_archive(archive.clone());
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
        assert_eq!(app.chrome.lacks("7z"), Some(false));
        assert!(app.viewers.archive(&archive).unwrap().unpacking);
    }

    #[test]
    fn missing_server_asks_before_installing_and_cancel_leaves_the_language_without_it() {
        let (mut app, _events) = crate::app::tests::with_tab("a.php", "<?php\n");
        app.files.open_project(PathBuf::from("/pepe-absent"));
        // Пока окружение не проверено, сервер ждёт.
        app.prepare_server(Language::Php);
        assert!(app.chrome.modal.is_none() && !app.busy.has(BackgroundWork::Providing));
        surveyed(&mut app, &["phpantom_lsp"]);
        app.prepare_server(Language::Php);
        assert!(!app.busy.has(BackgroundWork::Providing));
        let asked = asked(&mut app).expect("окошко нехватки");
        assert_eq!(asked.lack.missing, Missing::Server("PHPantom"));
        app.need_press(asked, BACK);
        app.prepare_server(Language::Php);
        assert!(app.chrome.modal.is_none() && !app.busy.has(BackgroundWork::Providing));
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
