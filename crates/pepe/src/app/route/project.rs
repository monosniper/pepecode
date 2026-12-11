//! Маршрутизация к сеансу: запись сеанса и прошлый сеанс прочитан.

use crate::{
    app::App,
    project::session::{Resume, SaveTiming},
};

impl App {
    /// Текст сеанса проекта: раскрытые каталоги, вкладки левой (`tab`) и правой (`side`)
    /// панели, кодировки вкладок не в UTF-8 (`encoding`), перенос строк вкладок, у которых его
    /// переключали (`wrap`), показанная вкладка, показанная в другой панели, доля левой, спрятана
    /// ли панель файлов (`hidden`), места вкладок и закрытых файлов (`place`). Сеанса нет у окна
    /// просмотра ветки и пока прошлый сеанс не прочитан: его бы затёрло пустым.
    pub(crate) fn session_state(&self) -> Option<Vec<u8>> {
        let ready = self.parts.files.has_project()
            && self.parts.review.base().is_none()
            && self.parts.session.is_read();
        if !ready {
            return None;
        }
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

        Some(text)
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
        let window = self.surface.as_ref().map(|surface| {
            let (window, size) = (surface.window(), surface.window().inner_size());
            match window.is_maximized() {
                true => b"maximized".to_vec(),
                false => format!("{} {}", size.width, size.height).into_bytes(),
            }
        });
        let session = self.session_state();
        self.parts
            .session
            .write(window, session, when == SaveTiming::Exit);
        if when == SaveTiming::Exit {
            self.fuse.leave();
        }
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
