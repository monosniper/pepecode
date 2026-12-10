//! Маршрутизация к просмотрщикам: архивы, выделение в предпросмотре.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use winit::keyboard::{Key, NamedKey};

use crate::{
    app::{App, Event, ViewEvent},
    chrome::need::{Again, Purpose},
    editor::{keys::scroll_lines, scroll::WheelInput},
    paint,
    paint::MarkdownSpot,
    text::Phrase,
    viewers::{archive, archive::Listing, archive_viewer::ArchiveView, preview::Preview},
};

impl App {
    /// Список архива `path` пришёл; не прочитан без нужной программы - окошко нехватки.
    pub(crate) fn archive_listed(
        &mut self,
        path: PathBuf,
        listing: Result<Listing, String>,
        target: String,
    ) {
        let failed = listing.is_err();
        self.viewers.archive_listed(&path, listing, target);
        let format = self.viewers.archive(&path).map(|view| view.format);
        let needed = format.and_then(|format| archive::program(&path, format));
        if let Some((program, extension)) = needed.filter(|_| failed) {
            self.lacking(program, Purpose::Archive(extension), Again::Reread(path));
        }
        self.redraw();
    }

    /// Архив показанной вкладки и путь к нему.
    pub(crate) fn shown_archive(&self) -> Option<(&Path, &ArchiveView)> {
        let path = self.tabs.shown_path()?;

        Some((path, self.viewers.archive(path)?))
    }

    /// Строк списка архива вкладки `tab` на экране.
    pub(crate) fn archive_page(&self, tab: usize) -> usize {
        let Some((area, scale)) = self.sheet(tab) else {
            return 1;
        };

        paint::archive_rows(area, scale).max(1)
    }

    /// Клавиша во вкладке архива: Enter распаковывает, стрелки и страницы листают список.
    /// `false` - клавиша не его.
    pub(crate) fn archive_key(&mut self, key: &Key, repeat: bool) -> bool {
        if self.shown_archive().is_none() {
            return false;
        }
        if *key == Key::Named(NamedKey::Enter) {
            if !repeat {
                self.unpack();
            }
            return true;
        }
        let Some(lines) = scroll_lines(key, 1.0, self.archive_page(self.tabs.active()) as f64)
        else {
            return false;
        };
        if self.archive_wheel(self.tabs.active(), WheelInput::Push(lines)) {
            self.redraw();
        }

        true
    }

    /// Колесо или тачпад над архивом показанной вкладки `tab`; `true` - нужен кадр.
    pub(crate) fn archive_wheel(&mut self, tab: usize, wheel: WheelInput) -> bool {
        let page = self.archive_page(tab);
        let Some(view) = self
            .view_mut(tab)
            .and_then(crate::viewers::View::as_archive_mut)
        else {
            return false;
        };
        let count = view.entries().len();

        view.scroll.wheel(wheel, Instant::now(), count, page)
    }

    /// Шаг доезда списков архивов обеих панелей в кадре; `true` - ещё едет.
    pub(crate) fn archive_step(&mut self, now: Instant) -> bool {
        let other = self.tabs.panes().shown_other();
        let other = other.is_some_and(|tab| self.archive_step_at(tab, now));

        self.archive_step_at(self.tabs.active(), now) | other
    }

    pub(crate) fn archive_step_at(&mut self, tab: usize, now: Instant) -> bool {
        let page = self.archive_page(tab);
        let Some(view) = self
            .view_mut(tab)
            .and_then(crate::viewers::View::as_archive_mut)
        else {
            return false;
        };
        let count = view.entries().len();

        view.scroll.step(count, page, now)
    }

    /// Нажатие в вкладке архива: на кнопке - распаковка. `true` - нажатие досталось кнопке.
    pub(crate) fn archive_click(&mut self) -> bool {
        if self.mouse.hovered_target() != paint::Target::Unpack {
            return false;
        }
        self.unpack();

        true
    }

    /// Распаковывает показанный архив в папку рядом, в фоне.
    pub(crate) fn unpack(&mut self) {
        if let Some(path) = self.tabs.shown_path().map(Path::to_owned) {
            self.unpack_archive(path);
        }
    }

    /// Распаковывает архив вкладки `path` в папку рядом, в фоне; без нужной программы - окошко
    /// нехватки.
    pub(crate) fn unpack_archive(&mut self, path: PathBuf) {
        let format = self.viewers.archive(&path).map(|view| view.format);
        let needed = format.and_then(|format| archive::program(&path, format));
        if let Some((program, extension)) = needed {
            let again = Again::Unpack(path.clone());
            if self.lacking(program, Purpose::Archive(extension), again) {
                return;
            }
        }
        let Some(view) = self
            .viewers
            .archive_mut(&path)
            .filter(|view| !view.unpacking)
        else {
            return;
        };
        view.unpacking = true;
        let (format, proxy) = (view.format, self.proxy.clone());
        proxy.spawn(move || {
            let target = archive::target(&path);
            let done = archive::extract(&path, format, &target).map(|()| target);
            let next = archive::target_name(&path);
            Event::View(ViewEvent::Unpacked(path, done, next))
        });
        self.redraw();
    }

    /// Распаковка закончилась: итог в строке статуса.
    pub(crate) fn unpacked(&mut self, path: PathBuf, done: Result<PathBuf, String>, next: String) {
        if let Some(view) = self.viewers.archive_mut(&path) {
            (view.unpacking, view.target) = (false, Some(next));
        }
        let root = self.files.tree().root().to_owned();
        let shown = |target: &Path| {
            crate::infra::util::relative(target, &root)
                .display()
                .to_string()
        };
        match done {
            Ok(target) => self.done(Phrase::Unpacked(&shown(&target)).to_string()),
            Err(error) => self.fail(Phrase::NotUnpacked(&error).to_string()),
        }
    }
}

impl App {
    /// Выделение в предпросмотре показанной вкладки.
    pub(crate) fn preview_chosen(&self) -> Option<(MarkdownSpot, MarkdownSpot)> {
        let (path, from, to) = self.viewers.preview_range()?;

        (Some(path.as_path()) == self.tabs.shown_path()).then_some((*from, *to))
    }

    /// Показан ли справа предпросмотр Markdown.
    pub(crate) fn markdown_shown(&self) -> bool {
        let known = self
            .tabs
            .shown_path()
            .and_then(|path| self.lang.text_facts(path));

        matches!(
            known.and_then(|known| known.preview.as_ref()),
            Some(Preview::Markdown(_))
        )
    }

    /// Нажатие левой кнопки над предпросмотром Markdown: место под указателем, слово (второе
    /// нажатие подряд) или абзац (третье); с одиночного нажатия начинается протяжка. `false` -
    /// справа не Markdown.
    pub(crate) fn preview_press(&mut self) -> bool {
        let window = (self.mouse.window().x, self.mouse.window().y);
        let (true, Some(path)) = (
            self.markdown_shown(),
            self.tabs.shown_path().map(PathBuf::from),
        ) else {
            return false;
        };
        let Some(spot) = self.painter.markdown_spot(window) else {
            return false;
        };
        let link = match self.mouse.hovered_target() {
            crate::paint::Target::Link(index) => {
                self.painter.link(index).map(|link| link.url.clone())
            }
            _ => None,
        };
        let clicks = self.viewers.preview_clicks(spot, Instant::now());
        let (from, to) = match clicks {
            1 => (spot, spot),
            2 => self.painter.markdown_word(spot),
            _ => self.painter.markdown_paragraph(spot),
        };
        self.viewers.preview_select((path, from, to), clicks, link);
        self.redraw();

        true
    }

    /// Указатель двинулся при протяжке в предпросмотре: конец выделения идёт за ним, ссылка под
    /// нажатием уже не откроется.
    pub(crate) fn preview_drag(&mut self) {
        if !self.viewers.preview_dragging() {
            return;
        }
        let window = (self.mouse.window().x, self.mouse.window().y);
        let Some(spot) = self.painter.markdown_spot(window) else {
            return;
        };
        if self.viewers.preview_drag_to(spot) {
            self.redraw();
        }
    }

    /// Кнопка отпущена: протяжка кончилась; нажатие на ссылке без протяжки открывает её.
    pub(crate) fn preview_release(&mut self) {
        if let Some(url) = self.viewers.preview_released() {
            self.open_url(&url);
        }
    }

    /// Нажатие мимо предпросмотра снимает выделение в нём и забирает у него Ctrl+C.
    pub(crate) fn preview_leave(&mut self) {
        if self.viewers.preview_leave() {
            self.redraw();
        }
    }

    /// Ctrl+C после нажатия в предпросмотре: выделенный в нём текст - в буфер обмена. `false` -
    /// Ctrl+C не о предпросмотре.
    pub(crate) fn preview_copy(&mut self) -> bool {
        if !self.viewers.preview_focused() {
            return false;
        }
        let text = (self.preview_chosen()).map(|(from, to)| self.painter.markdown_text(from, to));
        if let (Some(clipboard), Some(text)) =
            (&self.clipboard, text.filter(|text| !text.is_empty()))
        {
            clipboard.copy(text);
        }

        true
    }
}
