//! Определяет по расширению, а у своих страниц - по каталогу, чем файл показывается во вкладке: текстом, картинкой, кадром видео,
//! страницами PDF или списком архива.

use std::path::Path;

/// Расширение файла `path` прописными: "PNG".
pub fn format_of(path: &Path) -> String {
    (path.extension())
        .map(|extension| extension.to_string_lossy().to_uppercase())
        .unwrap_or_default()
}

/// Чем файл показывается во вкладке.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ContentKind {
    Text,
    Picture,
    Video,
    Pdf,
    /// Оформленный Markdown на всю вкладку (`markdown_page`).
    MarkdownPage,
    Archive(crate::viewers::archive::Format),
}

impl ContentKind {
    pub fn of(path: &Path) -> Self {
        if let Some(format) = crate::viewers::archive::format(path) {
            return Self::Archive(format);
        }
        match () {
            _ if crate::viewers::markdown_page::is_markdown_page(path) => Self::MarkdownPage,
            _ if crate::viewers::pdf::is_pdf(path) => Self::Pdf,
            _ if crate::viewers::video::is_video(path) => Self::Video,
            _ if crate::viewers::picture::is_picture(path) => Self::Picture,
            _ => Self::Text,
        }
    }

    /// Читает файл `path` для вкладки. Текст читается только у текстового вида, в кодировке
    /// `encoding`, если байты к ней подходят (`Buffer::open_in`).
    pub fn read(
        path: &Path,
        encoding: Option<pepe_core::FileEncoding>,
    ) -> std::io::Result<pepe_core::Buffer> {
        crate::infra::util::regular(path, crate::infra::util::MAX_FILE_SIZE)?;
        match Self::of(path) {
            Self::Text => pepe_core::Buffer::open_in(path, encoding),
            _ => Ok(pepe_core::Buffer::without_text(path)),
        }
    }

    /// Показан ли во вкладке текст, который можно править. У остальных видов на его месте страницы,
    /// список или картинка.
    pub fn edits_text(self) -> bool {
        self == Self::Text
    }
}
