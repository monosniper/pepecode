//! Загружает картинки предпросмотра Markdown. Путь из разметки считается от папки файла или
//! абсолютным; к сети редактор не обращается, картинка с адресом остаётся заглушкой. Прочитанное
//! хранится в кэше по пути и времени изменения файла. Кэш живёт в потоке разбора и возвращается
//! `Preview` вместе с ответом (`PreviewMsg::Parsed`).

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use crate::markdown::ImageRaster;

/// При стольких пикселях (128 МБ) кэш сбрасывается.
const MAX_CACHED_PIXELS: usize = 32_000_000;

/// Прочитанные картинки. В `cached` по пути лежат время изменения файла и растр; `None` - файл
/// не декодируется.
#[derive(Clone, Debug, Default)]
pub struct Images {
    cached: HashMap<PathBuf, (SystemTime, Option<ImageRaster>)>,
    pixels: usize,
}

impl Images {
    /// Растр картинки `src` из разметки файла `file`. `None` - файла нет, он не декодируется или
    /// это адрес в сети. Вызывать не из UI-потока.
    pub fn load(&mut self, file: &Path, src: &str) -> Option<ImageRaster> {
        let path = local_path(file, src)?;
        let modified_time = std::fs::metadata(&path)
            .and_then(|metadata| metadata.modified())
            .ok()?;
        if let Some((cached_time, raster)) = self.cached.get(&path)
            && *cached_time == modified_time
        {
            return raster.clone();
        }
        let picture_and_size = crate::viewers::picture::open_sized(&path).ok();
        let raster = picture_and_size.map(|(picture, natural)| ImageRaster {
            picture: Arc::new(picture),
            natural,
        });
        let pixel_count = (raster.as_ref()).map_or(0, |raster| raster.picture.pixels.len());
        // Ограничение: на пределе сбрасывается весь кэш. Если это станет мешать, вытеснять по
        // давности.
        if self.pixels + pixel_count > MAX_CACHED_PIXELS {
            (self.cached, self.pixels) = (HashMap::new(), 0);
        }
        self.pixels += pixel_count;
        self.cached.insert(path, (modified_time, raster.clone()));

        raster
    }
}

/// Путь картинки `src` из разметки файла `file`; относительный считается от папки файла. `None` -
/// это адрес с протоколом, кроме `file://`.
fn local_path(file: &Path, src: &str) -> Option<PathBuf> {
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
        let directory = crate::infra::util::TempDir::new("md-images");
        std::fs::create_dir(directory.join("img")).unwrap();
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"/>"#;
        std::fs::write(directory.join("img/a.svg"), svg).unwrap();
        std::fs::write(directory.join("broken.png"), b"\x89PNG\r\n\x1a\nxx").unwrap();
        let file = directory.join("README.md");
        let mut images = Images::default();
        let raster = images.load(&file, "img/a.svg").unwrap();
        assert_eq!(raster.natural, (40, 20));
        let cached_raster = images.load(&file, "img/a.svg").unwrap();
        assert!(Arc::ptr_eq(&raster.picture, &cached_raster.picture));
        let absolute_path = directory.join("img/a.svg");
        assert!(
            images
                .load(&file, absolute_path.to_str().unwrap())
                .is_some()
        );
        assert!(images.load(&file, "missing.png").is_none());
        assert!(images.load(&file, "broken.png").is_none());
        assert!(images.load(&file, "https://example.com/a.png").is_none());
    }
}
