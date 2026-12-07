//! Вкладка архива: список содержимого и кнопка распаковки.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use winit::keyboard::{Key, NamedKey};

use super::{App, Event, keys::scroll_lines};
use crate::{
    archive::{self, Format, Listing},
    paint,
    scroll::{List, Wheel},
};

/// Открытый архив: формат, содержимое (`None` - ещё читается), прокрутка списка и идёт ли
/// распаковка.
pub(super) struct ArchiveView {
    pub(super) format: Format,
    pub(super) listing: Option<Result<Listing, String>>,
    pub(super) scroll: List,
    pub(super) unpacking: bool,
    /// Имя папки (или файла), куда ляжет распаковка: считается в фоне, без диска в кадре.
    pub(super) target: Option<String>,
}

impl ArchiveView {
    /// Архив формата `format`, содержимое которого ещё читается.
    pub(super) fn new(format: Format) -> Self {
        Self {
            format,
            listing: None,
            scroll: List::default(),
            unpacking: false,
            target: None,
        }
    }

    /// Подпись кнопки распаковки; пока список читается, имя места распаковки неизвестно.
    pub(super) fn button(&self) -> String {
        match (self.unpacking, &self.target, self.format) {
            (true, ..) => "Распаковка…".into(),
            (_, None, _) => "Распаковать".into(),
            (_, Some(name), Format::Gz) => format!("Распаковать в файл {name}"),
            (_, Some(name), _) => format!("Распаковать в папку {name}/"),
        }
    }

    /// Сведения об архиве объёмом `bytes`: формат, объём, число файлов и размер после
    /// распаковки.
    pub(super) fn summary(&self, bytes: Option<u64>) -> String {
        let mut facts = vec![self.format.name().to_owned()];
        facts.extend(bytes.map(archive::size));
        if let Some(Ok(listing)) = &self.listing {
            let noun = crate::util::plural(listing.count, ["файл", "файла", "файлов"]);
            facts.push(format!("{} {noun}", listing.count));
            facts.push(format!("{} после распаковки", archive::size(listing.size)));
        }

        facts.join(" · ")
    }

    /// Надпись на месте таблицы: список читается или не прочитан.
    pub(super) fn notice(&self) -> Option<paint::Notice> {
        let (error, title, detail) = match &self.listing {
            None => (false, "читаю содержимое…", ""),
            Some(Err(error)) => (true, "архив не читается", error.as_str()),
            Some(Ok(_)) => return None,
        };

        Some(paint::Notice {
            sign: paint::icons::ARCHIVE,
            error,
            title: title.into(),
            detail: detail.into(),
        })
    }

    pub(super) fn entries(&self) -> &[(String, String)] {
        match &self.listing {
            Some(Ok(listing)) => &listing.entries,
            _ => &[],
        }
    }
}

impl App {
    /// Файл `path` - архив формата `format`: вкладка встаёт с его видом.
    pub(super) fn archive_opened(&mut self, path: PathBuf, format: Format) {
        let view = super::view::View::Archive(ArchiveView::new(format));
        self.views.insert(path, view);
        self.redraw();
    }

    /// Содержимое архива `path` прочитано; `target` - куда ляжет распаковка.
    pub(super) fn archive_listed(
        &mut self,
        path: &Path,
        listing: Result<Listing, String>,
        target: String,
    ) {
        if let Some(view) = self.archive_mut(path) {
            (view.listing, view.target) = (Some(listing), Some(target));
        }
        self.redraw();
    }

    /// Архив показанной вкладки и путь к нему.
    pub(super) fn shown_archive(&self) -> Option<(&Path, &ArchiveView)> {
        let path = self.tabs.get(self.active)?.buffer().path();

        Some((path, self.archive(path)?))
    }

    /// Строк списка архива на экране.
    fn archive_page(&self) -> usize {
        let Some((area, scale)) = self.pane_frame() else {
            return 1;
        };

        paint::archive_rows(area, scale).max(1)
    }

    /// Клавиша во вкладке архива: Enter распаковывает, стрелки и страницы листают список.
    /// `false` - клавиша не его.
    pub(super) fn archive_key(&mut self, key: &Key, repeat: bool) -> bool {
        if self.shown_archive().is_none() {
            return false;
        }
        if *key == Key::Named(NamedKey::Enter) {
            if !repeat {
                self.unpack();
            }
            return true;
        }
        let Some(lines) = scroll_lines(key, 1.0, self.archive_page() as f64) else {
            return false;
        };
        if self.archive_wheel(Wheel::Push(lines)) {
            self.redraw();
        }

        true
    }

    /// Колесо или тачпад над архивом; `true` - нужен кадр.
    pub(super) fn archive_wheel(&mut self, wheel: Wheel) -> bool {
        let page = self.archive_page();
        let Some(view) = self.shown_archive_mut() else {
            return false;
        };
        let count = view.entries().len();

        view.scroll.wheel(wheel, Instant::now(), count, page)
    }

    /// Шаг доезда списка архива в кадре; `true` - ещё едет.
    pub(super) fn archive_step(&mut self, now: Instant) -> bool {
        let page = self.archive_page();
        let Some(view) = self.shown_archive_mut() else {
            return false;
        };
        let count = view.entries().len();

        view.scroll.step(count, page, now)
    }

    /// Указатель на кнопке распаковки показанного архива.
    pub(super) fn over_unpack(&mut self) -> bool {
        let Some((area, scale)) = self.pane_frame() else {
            return false;
        };
        let point = (self.mouse.at.x, self.mouse.at.y);
        let Some((_, view)) = self.shown_archive() else {
            return false;
        };
        let label = view.button();

        // Окошки и списки поверх вкладки забирают указатель себе.
        self.pane_free()
            && self
                .painter
                .archive_button(point, scale, area.width, &label)
    }

    /// Нажатие в вкладке архива: на кнопке - распаковка. `true` - нажатие досталось кнопке.
    pub(super) fn archive_click(&mut self) -> bool {
        if !self.over_unpack() {
            return false;
        }
        self.unpack();

        true
    }

    /// Распаковывает показанный архив в папку рядом, в фоне.
    pub(super) fn unpack(&mut self) {
        let Some(path) = self
            .tabs
            .get(self.active)
            .map(|editor| editor.buffer().path().to_owned())
        else {
            return;
        };
        let Some(view) = self.archive_mut(&path).filter(|view| !view.unpacking) else {
            return;
        };
        view.unpacking = true;
        let (format, proxy) = (view.format, self.proxy.clone());
        proxy.spawn(move || {
            let target = archive::target(&path);
            let done = archive::extract(&path, format, &target).map(|()| target);
            let next = archive::target_name(&path);
            Event::Unpacked(path, done, next)
        });
        self.redraw();
    }

    /// Распаковка закончилась: итог в строке статуса.
    pub(super) fn unpacked(&mut self, path: PathBuf, done: Result<PathBuf, String>, next: String) {
        if let Some(view) = self.archive_mut(&path) {
            (view.unpacking, view.target) = (false, Some(next));
        }
        let root = self.tree.root().to_owned();
        let shown = |target: &Path| {
            target
                .strip_prefix(&root)
                .unwrap_or(target)
                .display()
                .to_string()
        };
        match done {
            Ok(target) => self.done(format!("распаковано: {}", shown(&target))),
            Err(error) => self.fail(format!("не распаковано: {error}")),
        }
    }

    /// Подсветка кнопки распаковки под указателем.
    pub(super) fn archive_hover(&mut self) -> Option<paint::Hover> {
        self.over_unpack().then_some(paint::Hover::Unpack)
    }
}
