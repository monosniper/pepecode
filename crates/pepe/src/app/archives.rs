//! Вкладка архива: список содержимого и кнопка распаковки.

use std::path::{Path, PathBuf};

use super::{App, Event, Zone};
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
}

impl ArchiveView {
    /// Подпись кнопки распаковки.
    pub(super) fn button(&self, path: &Path) -> String {
        if self.unpacking {
            return "Распаковка…".into();
        }
        let target = archive::target(path);
        let name = target
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();

        match self.format {
            Format::Gz => format!("Распаковать в файл {name}"),
            _ => format!("Распаковать в папку {name}/"),
        }
    }

    /// Строка о содержимом: число файлов и размер, либо почему списка нет.
    pub(super) fn summary(&self) -> String {
        match &self.listing {
            None => "читаю содержимое…".into(),
            Some(Ok(listing)) => format!("файлов: {} · {}", listing.count, size(listing.size)),
            Some(Err(error)) => format!("Предпросмотр недоступен: {error}"),
        }
    }

    pub(super) fn entries(&self) -> &[(String, u64)] {
        match &self.listing {
            Some(Ok(listing)) => &listing.entries,
            _ => &[],
        }
    }
}

/// Размер для людей: байты, КБ, МБ, ГБ.
pub(super) fn size(bytes: u64) -> String {
    let units = ["Б", "КБ", "МБ", "ГБ", "ТБ"];
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 1024.0 && unit + 1 < units.len() {
        value /= 1024.0;
        unit += 1;
    }

    match unit {
        0 => format!("{bytes} Б"),
        _ => format!("{value:.1} {}", units[unit]),
    }
}

impl App {
    /// Архив показанной вкладки и путь к нему.
    pub(super) fn shown_archive(&self) -> Option<(&Path, &ArchiveView)> {
        let path = self.tabs.get(self.active)?.buffer().path();

        Some((path, self.archives.get(path)?))
    }

    /// Строк списка архива на экране.
    fn archive_page(&mut self) -> usize {
        let Some(surface) = self.surface.as_ref() else {
            return 1;
        };
        let window = surface.window();
        let (area, scale) = (
            super::pane(window, self.split),
            super::scale(window, self.split),
        );

        self.painter.archive_rows(area, scale).max(1)
    }

    /// Колесо или тачпад над архивом; `true` - нужен кадр.
    pub(super) fn archive_wheel(&mut self, wheel: Wheel) -> bool {
        let page = self.archive_page();
        let Some(path) = self
            .tabs
            .get(self.active)
            .map(|editor| editor.buffer().path().to_owned())
        else {
            return false;
        };
        let Some(view) = self.archives.get_mut(&path) else {
            return false;
        };
        let count = view.entries().len();

        view.scroll.wheel(wheel, count, page)
    }

    /// Шаг доезда списка архива в кадре; `true` - ещё едет.
    pub(super) fn archive_step(&mut self, now: std::time::Instant) -> bool {
        let page = self.archive_page();
        let Some(path) = self
            .tabs
            .get(self.active)
            .map(|editor| editor.buffer().path().to_owned())
        else {
            return false;
        };
        let Some(view) = self.archives.get_mut(&path) else {
            return false;
        };
        let count = view.entries().len();

        view.scroll.step(count, page, now)
    }

    /// Указатель на кнопке распаковки показанного архива.
    pub(super) fn over_unpack(&mut self) -> bool {
        let Some(surface) = self.surface.as_ref() else {
            return false;
        };
        let window = surface.window();
        let (area, scale) = (
            super::pane(window, self.split),
            super::scale(window, self.split),
        );
        let point = (self.pointer.x, self.pointer.y);
        let Some((path, view)) = self.shown_archive() else {
            return false;
        };
        let label = view.button(path);

        // Окошки и списки поверх вкладки забирают указатель себе.
        let covered = self.grepping() || self.listing_modal() || self.menu.is_some();
        let covered = covered || self.question().is_some();

        self.zone == Zone::Pane
            && !covered
            && self.painter.archive_button(point, area, scale, &label)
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
        let Some(view) = self.archives.get_mut(&path).filter(|view| !view.unpacking) else {
            return;
        };
        view.unpacking = true;
        let (format, proxy) = (view.format, self.proxy.clone());
        std::thread::spawn(move || {
            let target = archive::target(&path);
            let done = archive::extract(&path, format, &target).map(|()| target);
            let _ = proxy.send_event(Event::Unpacked(path, done));
        });
        self.redraw();
    }

    /// Распаковка закончилась: итог в строке статуса.
    pub(super) fn unpacked(&mut self, path: PathBuf, done: Result<PathBuf, String>) {
        if let Some(view) = self.archives.get_mut(&path) {
            view.unpacking = false;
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
            Ok(target) => self.say(format!("распаковано: {}", shown(&target))),
            Err(error) => self.say(format!("не распаковано: {error}")),
        }
    }

    /// Нужен ли кадр для `paint::Hover`: подсветка кнопки распаковки.
    pub(super) fn archive_hover(&mut self) -> Option<paint::Hover> {
        self.over_unpack().then_some(paint::Hover::Unpack)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_like_a_file_manager() {
        assert_eq!(size(512), "512 Б");
        assert_eq!(size(1536), "1.5 КБ");
        assert_eq!(size(56 << 20), "56.0 МБ");
    }
}
