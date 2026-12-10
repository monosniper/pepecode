//! Маршрутизация к окошкам нехватки программ.

use std::{collections::HashSet, ffi::OsStr};

use crate::{
    app::{App, ChromeEvent, Event},
    chrome::{
        need::{Again, Asked, BACK, CLAUDE_SETUP, GO, Installed, Lack, Missing, Purpose, install},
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
        if self.chrome.need_declined(&lack) {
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
    pub(crate) fn need_press(&mut self, asked: Asked, button: usize) {
        match (button, asked.terminal, asked.lack.missing) {
            (BACK, ..) => {
                self.chrome.decline(asked.lack);
            }
            (GO, None, Missing::Claude) => {
                if let Err(error) = crate::platform::open(OsStr::new(CLAUDE_SETUP)) {
                    self.fail(error);
                }
            }
            (GO, None, Missing::Server(name)) => {
                self.chrome.allow(name);
                self.again(asked.again);
            }
            (GO, None, missing) => {
                let (lack, again) = (asked.lack, asked.again);
                let install = self.chrome.installer();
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
    pub(crate) fn again(&mut self, again: Again) {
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
        if !self.chrome.allowed(name) {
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
