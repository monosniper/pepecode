//! Вкладка архива: список содержимого и кнопка распаковки.

use crate::app::ViewEvent;
use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use winit::keyboard::{Key, NamedKey};

use crate::chrome::need::{Again, Purpose};
use crate::text::{CountNoun, Phrase, Text, t};
use crate::{
    app::{App, Event},
    editor::keys::scroll_lines,
};
use crate::{
    editor::scroll::{List, WheelInput},
    paint,
    viewers::archive::{self, Format, Listing},
};

/// Открытый архив: формат, содержимое (`None` - ещё читается), прокрутка списка и идёт ли
/// распаковка.
pub(crate) struct ArchiveView {
    pub(crate) format: Format,
    pub(crate) listing: Option<Result<Listing, String>>,
    pub(crate) scroll: List,
    pub(crate) unpacking: bool,
    /// Имя папки (или файла), куда ляжет распаковка: считается в фоне, без диска в кадре.
    pub(crate) target: Option<String>,
}

impl ArchiveView {
    /// Архив формата `format`, содержимое которого ещё читается.
    pub(crate) fn new(format: Format) -> Self {
        Self {
            format,
            listing: None,
            scroll: List::default(),
            unpacking: false,
            target: None,
        }
    }

    /// Подпись кнопки распаковки; пока список читается, имя места распаковки неизвестно.
    pub(crate) fn button(&self) -> String {
        match (self.unpacking, &self.target, self.format) {
            (true, ..) => t(Text::Unpacking).into(),
            (_, None, _) => t(Text::Unpack).into(),
            (_, Some(name), Format::Gz) => Phrase::UnpackToFile(&name).to_string(),
            (_, Some(name), _) => Phrase::UnpackToFolder(&name).to_string(),
        }
    }

    /// Сведения об архиве объёмом `bytes`: формат, объём, число файлов и размер после
    /// распаковки.
    pub(crate) fn summary(&self, bytes: Option<u64>) -> String {
        let mut facts = vec![self.format.name().to_owned()];
        facts.extend(bytes.map(crate::infra::util::size));
        if let Some(Ok(listing)) = &self.listing {
            facts.push(Phrase::Count(CountNoun::Files, listing.count).to_string());
            let size = crate::infra::util::size(listing.size);
            facts.push(Phrase::AfterUnpack(&size).to_string());
        }

        facts.join(" · ")
    }

    /// Надпись на месте таблицы: список читается или не прочитан.
    pub(crate) fn notice(&self) -> Option<paint::Notice> {
        let (error, title, detail) = match &self.listing {
            None => (false, t(Text::ReadingContents), ""),
            Some(Err(error)) => (true, t(Text::ArchiveUnreadable), error.as_str()),
            Some(Ok(_)) => return None,
        };

        Some(paint::Notice {
            sign: paint::Icon::Archive,
            error,
            title: title.into(),
            detail: detail.into(),
        })
    }

    pub(crate) fn entries(&self) -> &[(String, String)] {
        match &self.listing {
            Some(Ok(listing)) => &listing.entries,
            _ => &[],
        }
    }
}

impl super::Viewers {
    /// Файл `path` - архив формата `format`: вкладка встаёт с его видом.
    pub(crate) fn archive_opened(&mut self, path: PathBuf, format: Format) {
        let view = crate::viewers::View::Archive(ArchiveView::new(format));
        self.views.insert(path, view);
    }

    /// Содержимое архива `path` прочитано; `target` - куда ляжет распаковка.
    pub(crate) fn archive_listed(
        &mut self,
        path: &Path,
        listing: Result<Listing, String>,
        target: String,
    ) {
        if let Some(view) = self.archive_mut(path) {
            (view.listing, view.target) = (Some(listing), Some(target));
        }
    }
}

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
    fn archive_page(&self, tab: usize) -> usize {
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

    fn archive_step_at(&mut self, tab: usize, now: Instant) -> bool {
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
