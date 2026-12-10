//! Маршрутизация к проекту и сеансу: смена проекта, запись и чтение сеанса.

use std::path::PathBuf;

use crate::{
    app::{App, Event, ProjectEvent},
    project::{
        session::{Resume, SaveTiming, encodings, entry, session_name, wraps},
        welcome,
    },
    text::Phrase,
};

impl App {
    /// Открыть проект в этом окне (меню проекта, стартовый экран, диалог выбора папки) -
    /// единственная точка. Несохранённые правки сначала сохраняют: вкладки прежнего проекта
    /// закрываются.
    pub(crate) fn switch_project(&mut self, root: PathBuf) {
        if self.tabs.any_dirty() {
            let save = self.painter.key(pepe_ui::keys::Act::FileSave);
            return self.show_notice(Phrase::SaveBeforeProject(&save).to_string());
        }
        self.keep(crate::project::session::SaveTiming::Now);
        let all: Vec<PathBuf> = (self.tabs.iter())
            .map(|editor| editor.buffer().path().to_owned())
            .collect();
        self.drop_tabs(&all);
        self.tabs.reset_panes();
        self.hide_listing();
        self.close_setup();
        self.history.clear();
        self.painter.forget_rows();
        self.open_project(root);
    }

    /// Открывает проект в этом окне и запоминает его среди недавних.
    pub(crate) fn open_project(&mut self, root: PathBuf) {
        log!("проект {}", root.display());
        // Сервер живёт, пока открыт проект: закрытие последней вкладки языка его не
        // останавливает, иначе следующий файл ждал бы полной индексации заново.
        // Итоги своих проверок снимаются до остановки серверов: она сводит замечания заново.
        self.lang.forget_checks();
        self.stop_servers();
        self.find.forget_project();
        self.files.open_project(root.clone());
        self.show_panel();
        self.split.project = true;
        self.list(root.clone(), false);
        self.session.set_read(false);
        self.session.forget_places();
        self.recall_session();
        self.git(crate::vcs::Git::Project(root.clone()));
        // Свои проверки проходят по области из настроек.
        self.check_scope();
        self.survey_project();
        self.send(|app| &mut app.session, welcome::Project::Opened(root));
        if let Some(surface) = &self.surface {
            surface.window().set_title(&self.files.title());
        }
        self.point();
        self.update_cursor_icon();
        self.redraw();
    }
}

impl App {
    /// Файл прошлого сеанса проекта в каталоге состояния: по файлу на корень проекта.
    pub(crate) fn session(&self) -> Option<PathBuf> {
        Some(
            crate::platform::state()?
                .join("sessions")
                .join(session_name(self.files.tree().root())),
        )
    }

    /// Файл сеанса проекта и его текст: раскрытые каталоги, вкладки левой (`tab`) и правой
    /// (`side`) панели, кодировки вкладок не в UTF-8 (`encoding`), перенос строк вкладок, у которых
    /// его переключали (`wrap`), показанная вкладка, показанная
    /// в другой панели, доля левой, спрятана ли панель файлов (`hidden`), места вкладок и
    /// закрытых файлов (`place`). Сеанса
    /// нет у окна просмотра ветки и пока прошлый сеанс не прочитан: его бы затёрло пустым.
    pub(crate) fn session_state(&self) -> Option<(PathBuf, Vec<u8>)> {
        let ready =
            self.files.has_project() && self.review.base().is_none() && self.session.is_read();
        let session = self.session().filter(|_| ready)?;
        let dirs = self
            .files
            .tree()
            .nodes()
            .iter()
            .filter(|node| node.dir && node.open);
        let dirs = dirs
            .map(|node| node.path.as_path())
            .chain(self.files.tree().open_inside_collapsed());
        let mut text: Vec<u8> = dirs.flat_map(|dir| entry("dir", dir)).collect();
        let len = self.tabs.len();
        for (kind, right) in [("tab", false), ("side", true)] {
            let span = self.tabs.panes().span(right, len);
            let paths = self.tabs[span].iter().map(|editor| editor.buffer().path());
            text.extend(paths.flat_map(|path| entry(kind, path)));
        }
        let encoded = (self.tabs.iter())
            .map(|editor| (editor.buffer().encoding(), editor.buffer().path()))
            .filter(|(encoding, _)| *encoding != pepe_core::Encoding::UTF8);
        for (encoding, path) in encoded {
            let kind = format!("encoding {}", encoding.name().replace(' ', "_"));
            text.extend(entry(&kind, path));
        }
        for (path, on) in self.tabs.wrap_states() {
            text.extend(entry(if on { "wrap on" } else { "wrap off" }, path));
        }
        let shown = [
            ("shown", Some(self.tabs.active())),
            ("other", self.tabs.panes().shown_other()),
        ];
        for (kind, index) in shown {
            let editor = index.and_then(|index| self.tabs.get(index));
            text.extend(
                editor
                    .into_iter()
                    .flat_map(|editor| entry(kind, editor.buffer().path())),
            );
        }
        if self.tabs.panes().cut.is_some() {
            text.extend(format!("share {}\n", self.tabs.panes().share).into_bytes());
        }
        if self.split.panel == 0.0 {
            text.extend(b"hidden\n");
        }
        text.extend(crate::project::places::places_text(
            &self.session,
            &self.tabs,
        ));

        Some((session, text))
    }

    /// Запоминает, развёрнуто ли окно и какого оно размера, и сеанс проекта, если они изменились:
    /// следующий запуск начнёт с них. Пишет фоновый поток; в работе - не чаще раза в две
    /// секунды, при смене проекта - сразу, при выходе - сразу и с ожиданием записи: иначе
    /// процесс завершился бы раньше потока. Без событий с прошлой проверки (мигание курсора)
    /// отложенная проверка не ставится.
    pub(crate) fn keep(&mut self, when: SaveTiming) {
        let now = when != SaveTiming::Later;
        if !self.session.keep_now(now) {
            return;
        }
        let window = self
            .surface
            .as_ref()
            .zip(crate::platform::state())
            .map(|(surface, state)| {
                let (window, size) = (surface.window(), surface.window().inner_size());
                let kept = match window.is_maximized() {
                    true => b"maximized".to_vec(),
                    false => format!("{} {}", size.width, size.height).into_bytes(),
                };

                (state.join("window"), kept)
            });
        let files: Vec<(PathBuf, Vec<u8>)> =
            window.into_iter().chain(self.session_state()).collect();
        self.session.write(files, when == SaveTiming::Exit);
    }

    /// Читает прошлый сеанс проекта в фоновом потоке; он приходит событием `SessionRead`.
    pub(crate) fn recall_session(&self) {
        let Some(session) = self.session().filter(|_| self.review.base().is_none()) else {
            return;
        };
        let proxy = self.proxy.clone();
        proxy.spawn(move || {
            let text = crate::infra::util::read_regular(&session, crate::infra::util::STATE);
            let text = text.unwrap_or_default();
            let of = |kind: &str| {
                let paths = (text.split(|&byte| byte == b'\n'))
                    .filter_map(|line| line.strip_prefix(kind.as_bytes())?.strip_prefix(b" "));

                paths
                    .map(|path| PathBuf::from(crate::platform::os_str(path)))
                    .collect::<Vec<_>>()
            };
            // Файл, которого с прошлого сеанса не стало, не открывается.
            let exist = |kind| of(kind).into_iter().filter(|path| path.is_file()).collect();
            let share = (text.split(|&byte| byte == b'\n'))
                .filter_map(|line| std::str::from_utf8(line.strip_prefix(b"share ")?).ok())
                .find_map(|share| share.trim().parse().ok());
            let hidden = text
                .split(|&byte| byte == b'\n')
                .any(|line| line == b"hidden");
            let encodings = encodings(&text);
            let wraps = wraps(&text);
            let places = crate::project::places::places(&text);
            Event::Project(ProjectEvent::SessionRead(Resume {
                dirs: of("dir"),
                tabs: exist("tab"),
                sides: exist("side"),
                shown: of("shown").pop(),
                other: of("other").pop(),
                share,
                hidden,
                encodings,
                wraps,
                places,
            }))
        });
    }

    /// Прошлый сеанс проекта прочитан: каталоги раскрываются по мере появления в дереве,
    /// вкладки открываются. Файл, открытый при запуске, остаётся показанным.
    pub(crate) fn resume(&mut self, resume: Resume) {
        let Resume {
            dirs,
            mut tabs,
            sides,
            shown,
            other,
            share,
            hidden,
            encodings,
            wraps,
            places,
        } = resume;
        self.session.set_read(true);
        self.session.resume_places(places);
        if hidden && self.split.panel != 0.0 {
            self.flip_panel();
        }
        self.files.unfold_later(dirs);
        self.unfold();
        let fresh = self.tabs.is_empty() && !self.busy.opening();
        // Раскладка панелей прошлого сеанса - только если окно ещё пустое.
        let cut = (fresh && !sides.is_empty() && !tabs.is_empty()).then_some(tabs.len());
        tabs.extend(sides);
        let layout = crate::editor::SavedTabLayout {
            shown: shown.filter(|_| fresh),
            cut,
            other: other.filter(|_| fresh),
            share: share.filter(|_| fresh),
            encodings,
        };
        self.tabs.resume(tabs.clone(), layout);
        self.tabs.resume_wraps(wraps);
        let how = crate::editor::jump::JumpOptions {
            skip_history: true,
            ..Default::default()
        };
        for path in tabs {
            self.go_to(path, None, how);
        }
    }
}
