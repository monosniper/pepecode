//! Чем файл показывается во вкладке: текстом, картинкой, кадром видео, PDF, архивом.

use std::path::Path;

/// Расширение файла `path` прописными: "PNG".
pub fn format_of(path: &Path) -> String {
    (path.extension())
        .map(|extension| extension.to_string_lossy().to_uppercase())
        .unwrap_or_default()
}

/// Чем файл показывается во вкладке: по расширению.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ContentKind {
    Text,
    Picture,
    Video,
    Pdf,
    Archive(crate::viewers::archive::Format),
}

impl ContentKind {
    pub fn of(path: &Path) -> Self {
        if let Some(format) = crate::viewers::archive::format(path) {
            return Self::Archive(format);
        }
        match () {
            _ if crate::viewers::pdf::is_pdf(path) => Self::Pdf,
            _ if crate::viewers::video::is_video(path) => Self::Video,
            _ if crate::viewers::picture::is_picture(path) => Self::Picture,
            _ => Self::Text,
        }
    }

    /// Читает файл `path` для вкладки: текст - только у текстового вида, в кодировке `wanted`,
    /// если байты в ней читаются (`Buffer::open_in`).
    pub fn read(
        path: &Path,
        wanted: Option<pepe_core::FileEncoding>,
    ) -> std::io::Result<pepe_core::Buffer> {
        crate::infra::util::regular(path, crate::infra::util::MAX_FILE_SIZE)?;
        match Self::of(path) {
            Self::Text => pepe_core::Buffer::open_in(path, wanted),
            _ => Ok(pepe_core::Buffer::without_text(path)),
        }
    }

    /// Текст вкладки показан и правится: у PDF и архива на его месте страницы и список,
    /// у картинки и видео текста нет.
    pub fn edits_text(self) -> bool {
        self == Self::Text
    }
}
