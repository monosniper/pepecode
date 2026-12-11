//! Маршрутизация к окошкам нехватки программ.

use std::{collections::HashSet, ffi::OsStr};

use crate::{
    app::{App, ChromeEvent, Event},
    chrome::{
        need::{Again, Asked, BACK, CLAUDE_SETUP, GO, Installed, Lack, Missing, Purpose},
        status::BackgroundWork,
    },
    lang::syntax::Language,
    lsp::{registry, registry::Install},
    paint::Focus,
    platform::{environment, environment::Kind},
    text::Phrase,
};

impl App {
    /// Действию не хватает `lack`: окошко с установкой, если для него не отменено и не открыто
    /// другое окошко. После установки делается `again`.
    pub(crate) fn need(&mut self, lack: Lack, again: Again) {
        if self.parts.chrome.need_declined(&lack) || self.parts.popup.modal().is_some() {
            return;
        }
        let asked = Asked {
            lack,
            again,
            terminal: None,
        };
        let (question, focus) = (asked.question(), Focus::Button(GO));
        let ask = crate::chrome::modal::Ask::Need(asked);
        self.within(
            |parts| &mut parts.popup,
            |popup, fx| popup.ask(question, focus, ask, fx),
        );
    }

    /// Нет программы `program` по проверке окружения: окошко нехватки её пакета для `purpose`.
    /// `true` - программы нет.
    pub(crate) fn lacking(&mut self, program: &str, purpose: Purpose, again: Again) -> bool {
        let Some(package) = environment::package(program) else {
            return false;
        };
        let lacks = self.parts.chrome.lacks(program) == Some(true);
        if lacks {
            let program = environment::program(program).unwrap_or_default();
            let missing = Missing::Package { program, package };
            self.need(Lack { missing, purpose }, again);
        }

        lacks
    }

    /// Нажата кнопка `button` окошка нехватки `asked`; следом спрашивается следующая нехватка.
    /// Отмена и окошко команды для терминала больше не спрашивают то же до перезапуска.
    pub(crate) fn need_press(&mut self, asked: Asked, button: usize) {
        match (button, asked.terminal, asked.lack.missing) {
            (BACK, ..) => {
                self.parts.chrome.decline(asked.lack);
            }
            (GO, None, Missing::Claude) => {
                if let Err(error) = crate::platform::open(OsStr::new(CLAUDE_SETUP)) {
                    self.fail(error);
                }
            }
            (GO, None, Missing::Server(name)) => {
                self.parts.chrome.allow(name);
                self.again(asked.again);
            }
            (GO, None, missing) => {
                let (lack, again) = (asked.lack, asked.again);
                let install = self.parts.chrome.installer();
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
                self.parts.chrome.found(lack.missing);
                self.check_environment();
                self.again(again);
            }
            Installed::Failed(error) => self.fail(Phrase::NotInstalledBecause(&error).to_string()),
            Installed::Terminal(command) => {
                self.parts.board.copy(command.clone());
                let asked = Asked {
                    lack,
                    again,
                    terminal: Some(command),
                };
                let (question, focus) = (asked.question(), Focus::Button(BACK));
                let ask = crate::chrome::modal::Ask::Need(asked);
                self.within(
                    |parts| &mut parts.popup,
                    |popup, fx| popup.ask(question, focus, ask, fx),
                );
            }
        }
    }

    /// Делает снова действие, которому не хватало установленного.
    pub(crate) fn again(&mut self, again: Again) {
        match again {
            Again::Reread(path) if self.parts.panes.index_of(&path).is_some() => {
                self.reread_view(path)
            }
            Again::Unpack(path) => self.within(
                |parts| &mut parts.viewers,
                |viewers, fx| viewers.start_unpacking(path, fx),
            ),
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
        let entry = registry::entry(module, &self.parts.config.settings().servers);
        let Some(entry) = entry.filter(|entry| entry.install != Install::Nothing) else {
            return true;
        };
        let Some(needs) = self.parts.chrome.surveyed() else {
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
        if !self.parts.chrome.allowed(name) {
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
        if let Some(name) = self.parts.chrome.lacking_grammar(language) {
            let missing = Missing::Grammar(name);
            let purpose = Purpose::Highlight(language.title());
            self.need(Lack { missing, purpose }, Again::Highlight);
        }
    }

    /// Проект в git, а git нет: окошко нехватки.
    pub(crate) fn need_git(&mut self) {
        if self.parts.review.repo() {
            self.lacking("git", Purpose::Git, Again::Git);
        }
    }

    /// Окружение проверено: нехватки открытого проекта и его вкладок спрашиваются.
    pub(crate) fn needs_surveyed(&mut self) {
        self.need_git();
        let open: HashSet<Language> = (0..self.parts.panes.len())
            .filter_map(|index| crate::frame::derive::language(&self.parts, index))
            .collect();
        for language in open {
            self.need_grammar(language);
        }
        self.start_servers_for_open_tabs();
    }

    /// Строка сообщения Claude; без Claude Code - окошко со ссылкой на установку.
    #[expect(
        dead_code,
        reason = "чаты спрятаны: их сочетания придут группой раскладки вместе с чатами"
    )]
    pub(crate) fn ask_chat(&mut self) {
        let command = self.parts.config.settings().claude.clone();
        let program = command.split_whitespace().next().unwrap_or("claude");
        if self.parts.chrome.lacks(program) == Some(true) {
            let lack = Lack {
                missing: Missing::Claude,
                purpose: Purpose::Chat,
            };
            return self.need(lack, Again::Nothing);
        }
        self.ask(crate::search::prompt::msg::PromptKind::Chat);
    }
}
