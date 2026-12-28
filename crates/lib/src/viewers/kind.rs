//! Определяет по расширению, а у своих страниц - по каталогу, чем файл показывается во вкладке:
//! текстом, картинкой, кадром видео, страницами PDF или списком архива. Указатель Git LFS
//! узнаётся по содержимому.

use std::path::Path;

use pepe_core::Buffer;

use crate::vcs::lfs::Pointer;

/// Расширение файла `path` прописными: "PNG".
pub fn format_of(path: &Path) -> String {
    (path.extension())
        .map(|extension| extension.to_string_lossy().to_uppercase())
        .unwrap_or_default()
}

/// Тип содержимого файла `path` по его имени: "image/png".
pub fn media_type(path: &Path) -> String {
    let format = format_of(path).to_lowercase();
    let group = match ContentKind::of(path) {
        ContentKind::Picture => "image",
        ContentKind::Video => "video",
        ContentKind::Pdf | ContentKind::Archive(_) => "application",
        _ => return "application/octet-stream".into(),
    };
    let format = match format.as_str() {
        "jpg" => "jpeg",
        "svg" => "svg+xml",
        format => format,
    };

    format!("{group}/{format}")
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
    /// Вкладка git: сравнение версий (`GitPage`).
    GitPage,
    /// Указатель Git LFS вместо содержимого, каким бы ни был сам файл.
    LfsPointer,
    Archive(crate::viewers::archive::Format),
}

impl ContentKind {
    pub fn of(path: &Path) -> Self {
        if let Some(format) = crate::viewers::archive::format(path) {
            return Self::Archive(format);
        }
        match () {
            _ if crate::viewers::markdown_page::GitPage::of(path).is_some() => Self::GitPage,
            _ if crate::viewers::markdown_page::is_markdown_page(path) => Self::MarkdownPage,
            _ if crate::viewers::pdf::is_pdf(path) => Self::Pdf,
            _ if crate::viewers::video::is_video(path) => Self::Video,
            _ if crate::viewers::picture::is_picture(path) => Self::Picture,
            _ => Self::Text,
        }
    }

    /// Чем показан прочитанный файл `path`; `pointer` - указатель, который нашёлся вместо
    /// содержимого.
    pub fn of_read(path: &Path, pointer: Option<&std::sync::Arc<str>>) -> Self {
        match pointer {
            Some(_) => Self::LfsPointer,
            None => Self::of(path),
        }
    }

    /// Читает файл `path` для вкладки. Вместо указателя Git LFS открывается файл без текста, но с
    /// этим указателем. Текст читается только у текстового вида, в кодировке
    /// `encoding`, если байты к ней подходят (`Buffer::decoded`). Предел размера действует только на
    /// него: остальные виды читают свои файлы сами.
    pub fn read(path: &Path, encoding: Option<pepe_core::FileEncoding>) -> std::io::Result<Buffer> {
        use crate::infra::util;
        if let Ok(Some(pointer)) = Pointer::read(path) {
            return Ok(Buffer::with_pointer(path, &pointer.text));
        }
        match Self::of(path) {
            Self::Text => {
                let bytes = util::read_regular(path, util::MAX_FILE_SIZE)?;

                Ok(Buffer::decoded(path, &bytes, encoding))
            }
            _ => {
                util::regular(path, u64::MAX)?;

                Ok(Buffer::without_text(path))
            }
        }
    }

    /// Показан ли во вкладке текст, который можно править. У остальных видов на его месте страницы,
    /// список или картинка.
    pub fn edits_text(self) -> bool {
        self == Self::Text
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::*;
    use crate::infra::util::{MAX_FILE_SIZE, TempDir};

    #[test]
    fn pointer_replaces_the_content_of_any_kind() {
        let directory = TempDir::new("kind-pointer");
        let hash = "4d".repeat(32);
        let pointer =
            format!("version https://git-lfs.github.com/spec/v1\noid sha256:{hash}\nsize 7\n");
        for name in ["a.png", "a.txt"] {
            let path = directory.join(name);
            std::fs::write(&path, &pointer).unwrap();
            let buffer = ContentKind::read(&path, None).unwrap();
            assert!(!buffer.is_supported());
            assert_eq!(buffer.pointer().map(|it| &**it), Some(pointer.trim_end()));
            let kind = ContentKind::of_read(&path, buffer.pointer());
            assert_eq!(kind, ContentKind::LfsPointer);
            assert!(!kind.edits_text());
            std::fs::write(&path, "другое").unwrap();
            let replaced = ContentKind::read(&path, None).unwrap();
            assert!(!replaced.same_as(&buffer.snapshot()));
            assert_eq!(
                ContentKind::of_read(&path, replaced.pointer()),
                ContentKind::of(&path)
            );
        }
    }

    #[test]
    fn size_limit_is_only_for_text() {
        let directory = TempDir::new("kind-size");
        let read = |name: &str| {
            let path = directory.join(name);
            // Разреженный файл места на диске не занимает.
            (File::create(&path).unwrap())
                .set_len(MAX_FILE_SIZE + 1)
                .unwrap();

            ContentKind::read(&path, None)
        };
        assert!(!read("ролик.mp4").unwrap().is_supported());
        assert!(!read("архив.zip").unwrap().is_supported());
        assert!(read("текст.txt").is_err());
        assert!(ContentKind::read(&directory, None).is_err(), "каталог");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pipe_is_refused_and_not_waited_for() {
        let directory = TempDir::new("kind-pipe");
        let pipe = directory.join("канал.txt");
        crate::platform::fifo(&pipe).unwrap();
        assert!(ContentKind::read(&pipe, None).is_err());
    }
}
