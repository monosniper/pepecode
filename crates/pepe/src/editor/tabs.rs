//! Вкладки: открытие файла и чтение его в фоне, переключение и закрытие, раскладка вкладок по
//! рядам и их прокрутка.

use crate::app::ViewEvent;
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use pepe_core::Editor;

use crate::{app::Event, editor::commands::reveal, viewers::ViewKind};
use crate::{paint, viewers::picture};

/// Вид файла `path` вместо текста: картинка приходит раньше вкладки (вкладка встаёт уже с ней),
/// у архива - список содержимого, у PDF - документ.
pub(crate) fn read_view(path: &Path, proxy: &crate::app::Proxy) {
    match ViewKind::of(path) {
        ViewKind::Picture => {
            let _ = proxy.send_event(Event::View(ViewEvent::PictureDecoded(
                path.to_owned(),
                picture::open(path),
            )));
        }
        ViewKind::Archive(format) => {
            let _ = proxy.send_event(Event::View(ViewEvent::ArchiveOpened(
                path.to_owned(),
                format,
            )));
            let (path, proxy) = (path.to_owned(), proxy.clone());
            proxy.spawn(move || {
                let listing = crate::viewers::archive::list(&path, format);
                let target = crate::viewers::archive::target_name(&path);
                Event::View(ViewEvent::ArchiveListed(path, listing, target))
            });
        }
        ViewKind::Pdf => {
            let pages =
                proxy.map(|(path, job, page)| Event::View(ViewEvent::PdfPage(path, job, page)));
            let opened = crate::viewers::pdf::open(path, pages);
            let _ = proxy.send_event(Event::View(ViewEvent::PdfOpened(path.to_owned(), opened)));
        }
        ViewKind::Video | ViewKind::Text => {}
    }
}

/// Кадр-превью и сведения о видео `path`; `read` - файл прочитался. Событие `Video` приходит
/// на каждое чтение видео: оно закрывает работу `ReadingVideoFrame`.
pub(crate) fn read_frame(path: PathBuf, read: bool, proxy: &crate::app::Proxy) {
    let (frame, info) = match read.then(|| crate::viewers::video::open(&path)) {
        Some(Ok((frame, info))) => (Ok(frame), info),
        Some(Err(error)) => (Err(error), String::new()),
        None => (Err(String::new()), String::new()),
    };
    let _ = proxy.send_event(Event::View(ViewEvent::Video(path, frame, info)));
}

/// Место новой вкладки `path`: вкладка сеанса `order` встаёт перед первой открытой вкладкой
/// сеанса, стоящей в нём дальше неё; остальные - в конец.
pub(crate) fn slot<'a>(
    order: &[PathBuf],
    tabs: impl Iterator<Item = &'a Path>,
    path: &Path,
) -> usize {
    let rank = |path: &Path| order.iter().position(|known| known == path);
    let own = rank(path);
    let mut count = 0;
    for tab in tabs {
        if own.is_some_and(|own| rank(tab).is_some_and(|other| other > own)) {
            return count;
        }
        count += 1;
    }

    count
}

/// Число рядов вкладок `tabs` в полосе шириной `width` и ряд вкладки `shown` из них.
pub(crate) fn tab_row(
    painter: &mut paint::Painter,
    scale: f32,
    tabs: &[&Editor],
    width: usize,
    shown: usize,
) -> (usize, Option<usize>) {
    let placed = painter.tab_places(scale, tabs, width);
    let rows = (placed.iter()).map(|&(row, ..)| row + 1).max().unwrap_or(1);

    (rows, placed.get(shown).map(|&(row, ..)| row))
}

/// Верхний видимый ряд вкладок после прокрутки на `shift` рядов, если рядов `rows`, а на экране
/// их `page`: не дальше последнего ряда и так, чтобы ряд `show` был виден.
pub(crate) fn tab_top(
    top: usize,
    shift: isize,
    rows: usize,
    page: usize,
    show: Option<usize>,
) -> usize {
    let mut top = top.saturating_add_signed(shift) as f64;
    if let Some(row) = show.map(|row| row as f64) {
        top += reveal(row, row + 1.0, top, page as f64);
    }

    (top as usize).min(rows - page)
}

/// Создаёт файл с текстом `text`, если его нет; существующий не трогает.
pub(crate) fn create(path: &Path, text: &str) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => file.write_all(text.as_bytes()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_tabs_take_their_places_whatever_order_they_are_read_in() {
        let order: Vec<PathBuf> = ["/a", "/b", "/c"].map(PathBuf::from).into();
        let at =
            |tabs: &[&str], path: &str| slot(&order, tabs.iter().map(Path::new), Path::new(path));
        assert_eq!(at(&[], "/c"), 0);
        assert_eq!(at(&["/c"], "/a"), 0);
        assert_eq!(at(&["/a", "/c"], "/b"), 1);
        // Файл не из сеанса встаёт в конец, вкладки не из сеанса не мешают.
        assert_eq!(at(&["/a", "/c"], "/x"), 2);
        assert_eq!(at(&["/x", "/c"], "/b"), 1);
    }

    #[test]
    fn tab_rows_scroll_within_their_count_and_keep_the_shown_row_visible() {
        // Пять рядов, на экране три.
        assert_eq!(tab_top(0, 1, 5, 3, None), 1);
        assert_eq!(tab_top(1, 9, 5, 3, None), 2);
        assert_eq!(tab_top(1, -9, 5, 3, None), 0);
        assert_eq!(tab_top(0, 0, 5, 3, Some(4)), 2);
        assert_eq!(tab_top(2, 0, 5, 3, Some(0)), 0);
        assert_eq!(tab_top(1, 0, 5, 3, Some(2)), 1);
        // Рядов стало меньше, чем было прокручено.
        assert_eq!(tab_top(2, 0, 1, 1, None), 0);
    }
}
