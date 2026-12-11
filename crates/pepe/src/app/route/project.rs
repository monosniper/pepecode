//! Маршрутизация к проекту и сеансу: смена проекта, запись и чтение сеанса.

use std::path::PathBuf;

use crate::{
    app::{App, Event, ProjectEvent},
    editor::texts::msg::TextsMsg,
    project::{
        session::{Resume, SaveTiming, resume, session_name},
        welcome,
    },
    text::Phrase,
};

impl App {
    /// Открыть проект в этом окне (меню проекта, стартовый экран, диалог выбора папки) -
    /// единственная точка. Несохранённые правки сначала сохраняют: вкладки прежнего проекта
    /// закрываются.
    pub(crate) fn switch_project(&mut self, root: PathBuf) {
        if self.parts.texts.any_dirty() {
            let save = self.painter.key(pepe_ui::keys::Act::FileSave);
            return self.show_notice(Phrase::SaveBeforeProject(&save).to_string());
        }
        self.keep(crate::project::session::SaveTiming::Now);
        let all = self.parts.panes.tabs().to_vec();
        self.send(TextsMsg::Drop(all));
        self.parts.panes.reset_panes();
        self.hide_listing();
        self.close_setup();
        self.parts.history.clear();
        self.painter.forget_rows();
        self.open_project(root);
    }

    /// Открывает проект в этом окне и запоминает его среди недавних.
    pub(crate) fn open_project(&mut self, root: PathBuf) {
        log!("проект {}", root.display());
        // Сервер живёт, пока открыт проект: закрытие последней вкладки языка его не
        // останавливает, иначе следующий файл ждал бы полной индексации заново.
        // Итоги своих проверок снимаются до остановки серверов: она сводит замечания заново.
        self.parts.diag.forget_checks();
        self.stop_servers();
        self.parts.search.forget_project();
        self.parts.prompt.forget_project();
        self.send(crate::files::msg::FilesMsg::OpenProject(root.clone()));
        self.parts.session.set_read(false);
        self.parts.session.forget_places();
        self.recall_session();
        self.git(crate::vcs::Git::Project(root.clone()));
        // Свои проверки проходят по области из настроек.
        self.check_scope();
        self.survey_project();
        self.send(welcome::Project::Opened(root));
        if let Some(surface) = &self.surface {
            surface.window().set_title(&self.parts.files.title());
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
                .join(session_name(self.parts.files.tree().root())),
        )
    }

    /// Файл сеанса проекта и его текст: раскрытые каталоги, вкладки левой (`tab`) и правой
    /// (`side`) панели, кодировки вкладок не в UTF-8 (`encoding`), перенос строк вкладок, у которых
    /// его переключали (`wrap`), показанная вкладка, показанная
    /// в другой панели, доля левой, спрятана ли панель файлов (`hidden`), места вкладок и
    /// закрытых файлов (`place`). Сеанса
    /// нет у окна просмотра ветки и пока прошлый сеанс не прочитан: его бы затёрло пустым.
    pub(crate) fn session_state(&self) -> Option<(PathBuf, Vec<u8>)> {
        let ready = self.parts.files.has_project()
            && self.parts.review.base().is_none()
            && self.parts.session.is_read();
        let session = self.session().filter(|_| ready)?;
        let mut text = self.parts.files.session_text();
        text.extend(self.parts.panes.session_text());
        text.extend(self.parts.texts.session_text());
        if self.parts.layout.split().panel == 0.0 {
            text.extend(b"hidden\n");
        }
        text.extend(crate::project::places::places_text(
            &self.parts.session,
            &self.parts.texts.ordered(self.parts.panes.tabs()),
        ));

        Some((session, text))
    }

    /// Запоминает, развёрнуто ли окно и какого оно размера, и сеанс проекта, если они изменились:
    /// следующий запуск начнёт с них. Пишет фоновый поток; в работе - не чаще раза в две
    /// секунды, при смене проекта - сразу, при выходе - сразу и с ожиданием записи: иначе
    /// процесс завершился бы раньше потока, - и окно закрывается. Без событий с прошлой проверки
    /// (мигание курсора) отложенная проверка не ставится.
    pub(crate) fn keep(&mut self, when: SaveTiming) {
        let now = when != SaveTiming::Later;
        if !self.parts.session.keep_now(now) {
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
        self.parts.session.write(files, when == SaveTiming::Exit);
        if when == SaveTiming::Exit {
            self.fuse.leave();
        }
    }

    /// Читает прошлый сеанс проекта в фоновом потоке; он приходит событием `SessionRead`.
    pub(crate) fn recall_session(&self) {
        let Some(session) = self
            .session()
            .filter(|_| self.parts.review.base().is_none())
        else {
            return;
        };
        let proxy = self.proxy.clone();
        proxy.spawn(move || {
            let text = crate::infra::util::read_regular(&session, crate::infra::util::STATE);
            let text = text.unwrap_or_default();
            Event::Project(ProjectEvent::SessionRead(resume(&text)))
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
        self.parts.session.set_read(true);
        self.parts.session.resume_places(places);
        if hidden && self.parts.layout.split().panel != 0.0 {
            self.flip_panel();
        }
        self.parts.files.unfold_later(dirs);
        self.within(|parts| &mut parts.files, |files, fx| files.unfold(fx));
        let fresh = self.parts.panes.is_empty() && !self.parts.busy.opening();
        // Раскладка панелей прошлого сеанса - только если окно ещё пустое.
        let cut = (fresh && !sides.is_empty() && !tabs.is_empty()).then_some(tabs.len());
        tabs.extend(sides);
        let layout = crate::editor::SavedTabLayout {
            shown: shown.filter(|_| fresh),
            cut,
            other: other.filter(|_| fresh),
            share: share.filter(|_| fresh),
        };
        self.parts.panes.resume(tabs.clone(), layout);
        self.parts.texts.resume_encodings(encodings);
        self.parts.texts.resume_wraps(wraps);
        for path in tabs {
            let how = crate::editor::texts::msg::How::quiet();
            self.send(crate::editor::texts::msg::TextsMsg::Open {
                path,
                at: None,
                how,
            });
        }
    }
}
