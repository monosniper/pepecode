//! Картинки предпросмотра Markdown: путь из разметки - от папки файла или абсолютный,
//! декодирование общим путём картинок вкладки в потоке предпросмотра, кэш по пути и времени
//! изменения. По сети не ходим: адрес с протоколом остаётся заглушкой. Нейтральный модуль: кэш
//! живёт в потоке разбора и возвращается `Viewers` с ответом (`ViewersMsg::Previewed`).

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use crate::markdown::ImageRaster;

/// Пикселей в кэше, после которых он сбрасывается: 128 МБ.
const MAX_CACHED_PIXELS: usize = 32_000_000;

/// Прочитанные картинки по пути: время изменения файла и растр (`None` - не декодируется).
#[derive(Clone, Debug, Default)]
pub struct Images {
    cached: HashMap<PathBuf, (SystemTime, Option<ImageRaster>)>,
    pixels: usize,
}

impl Images {
    /// Растр картинки `src` из разметки файла `file`; нет файла, не декодируется или адрес в
    /// сети - `None`. Вызывать не из UI-потока.
    pub fn load(&mut self, file: &Path, src: &str) -> Option<ImageRaster> {
        let path = local(file, src)?;
        let changed = std::fs::metadata(&path)
            .and_then(|meta| meta.modified())
            .ok()?;
        if let Some((known, shown)) = self.cached.get(&path)
            && *known == changed
        {
            return shown.clone();
        }
        let opened = crate::viewers::picture::open_sized(&path).ok();
        let shown = opened.map(|(picture, natural)| ImageRaster {
            picture: Arc::new(picture),
            natural,
        });
        let size = (shown.as_ref()).map_or(0, |shown| shown.picture.pixels.len());
        // ponytail: сброс всего кэша на пределе; вытеснять по давности, если станет мешать.
        if self.pixels + size > MAX_CACHED_PIXELS {
            (self.cached, self.pixels) = (HashMap::new(), 0);
        }
        self.pixels += size;
        self.cached.insert(path, (changed, shown.clone()));

        shown
    }
}

/// Путь картинки `src` из разметки файла `file`: относительный - от папки файла; адрес с
/// протоколом, кроме `file://`, - `None`.
fn local(file: &Path, src: &str) -> Option<PathBuf> {
    let src = src.strip_prefix("file://").unwrap_or(src);
    if src.is_empty() || src.contains("://") || src.starts_with("data:") {
        return None;
    }
    let path = Path::new(src);

    Some(match path.is_absolute() {
        true => path.to_owned(),
        false => file.parent()?.join(path),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_pictures_are_cached_by_path_and_time_and_others_are_not_loaded() {
        let folder = crate::infra::util::TempDir::new("md-images");
        std::fs::create_dir(folder.join("img")).unwrap();
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"/>"#;
        std::fs::write(folder.join("img/a.svg"), svg).unwrap();
        std::fs::write(folder.join("broken.png"), b"\x89PNG\r\n\x1a\nxx").unwrap();
        let file = folder.join("README.md");
        let mut images = Images::default();
        let shown = images.load(&file, "img/a.svg").unwrap();
        assert_eq!(shown.natural, (40, 20));
        let again = images.load(&file, "img/a.svg").unwrap();
        assert!(Arc::ptr_eq(&shown.picture, &again.picture));
        let absolute = folder.join("img/a.svg");
        assert!(images.load(&file, absolute.to_str().unwrap()).is_some());
        assert!(images.load(&file, "missing.png").is_none());
        assert!(images.load(&file, "broken.png").is_none());
        assert!(images.load(&file, "https://example.com/a.png").is_none());
    }
}
