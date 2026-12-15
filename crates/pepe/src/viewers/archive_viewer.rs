//! Вкладка архива: список содержимого и кнопка распаковки.

use std::path::{Path, PathBuf};

use crate::text::{CountNoun, Phrase, Text, t};
use crate::{editor::scroll::List, paint};
use pepe_lib::viewers::archive::{Format, Listing};

/// Открытый архив: формат, содержимое (`None` - ещё читается), прокрутка списка и идёт ли
/// распаковка.
#[derive(Debug)]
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
            (view.listing, view.target) =
                (Some(listing), Some(target).filter(|name| !name.is_empty()));
        }
    }
}
