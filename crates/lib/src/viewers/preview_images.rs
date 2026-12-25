//! Загружает картинки предпросмотра Markdown. Путь из разметки считается от директории файла или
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

/// Прочитанные картинки. В `cached_images` по пути лежат время изменения файла и растр; `None` -
/// файл не декодируется.
#[derive(Clone, Debug, Default)]
pub struct Images {
    cached_images: HashMap<PathBuf, (SystemTime, Option<ImageRaster>)>,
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
        if let Some((cached_time, raster)) = self.cached_images.get(&path)
            && *cached_time == modified_time
        {
            return raster.clone();
        }
        let picture_and_size = crate::viewers::picture::open_sized(&path)
            .inspect_err(|error| log!("картинка {}: {error}", path.display()))
            .ok();
        let raster = picture_and_size.map(|(picture, natural)| ImageRaster {
            picture: Arc::new(picture),
            natural,
        });
        let pixel_count = pixels_of(raster.as_ref());
        // Файл сменился: прежний растр уступает место новому.
        if let Some((_, outdated)) = self.cached_images.remove(&path) {
            self.pixels -= pixels_of(outdated.as_ref());
        }
        // Ограничение: на пределе сбрасывается весь кэш. Если это станет мешать, вытеснять по
        // давности.
        if self.pixels + pixel_count > MAX_CACHED_PIXELS {
            (self.cached_images, self.pixels) = (HashMap::new(), 0);
        }
        self.pixels += pixel_count;
        self.cached_images
            .insert(path, (modified_time, raster.clone()));

        raster
    }
}

fn pixels_of(raster: Option<&ImageRaster>) -> usize {
    raster.map_or(0, |raster| raster.picture.pixels.len())
}

/// Путь картинки `src` из разметки файла `file`; относительный считается от директории файла. Адрес
/// бывает закодирован (`my%20pic.png`) и с хвостом (`a.png?raw=true`, `a.svg#id`): так он читается,
/// если файла с таким именем буквально нет. `None` - это адрес с протоколом, кроме `file://`.
fn local_path(file: &Path, src: &str) -> Option<PathBuf> {
    let src = src.strip_prefix("file://").unwrap_or(src);
    if src.is_empty() || src.contains("://") || src.starts_with("data:") {
        return None;
    }
    let folder = file.parent()?;
    // Абсолютный путь заменяет директорию целиком.
    let literal_path = folder.join(src);
    if literal_path.exists() {
        return Some(literal_path);
    }
    let address = src.split(['?', '#']).next().unwrap_or(src);

    Some(folder.join(crate::platform::os_string(percent_decoded(address))))
}

/// Байты адреса `text`, в котором `%XX` заменены своими байтами; прочие `%` остаются.
fn percent_decoded(text: &str) -> Vec<u8> {
    let mut rest = text.as_bytes();
    let mut bytes = Vec::with_capacity(rest.len());
    let digit = |byte: u8| (byte as char).to_digit(16);
    while let Some((&byte, tail)) = rest.split_first() {
        let code = match (byte, tail) {
            (b'%', [high, low, ..]) => digit(*high).zip(digit(*low)),
            _ => None,
        };
        let (decoded, next) = match code {
            Some((high, low)) => ((high * 16 + low) as u8, &tail[2..]),
            None => (byte, tail),
        };
        bytes.push(decoded);
        rest = next;
    }

    bytes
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

    const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"/>"#;

    #[test]
    fn address_is_decoded_unless_a_file_has_that_very_name() {
        let directory = crate::infra::util::TempDir::new("md-images-address");
        for name in ["моя картинка.svg", "50%.svg", "a#b.svg"] {
            std::fs::write(directory.join(name), SVG).unwrap();
        }
        let path = |src: &str| local_path(&directory.join("README.md"), src).unwrap();
        let encoded = "%D0%BC%D0%BE%D1%8F%20картинка.svg";
        for src in [encoded.to_owned(), format!("{encoded}?raw=true#начало")] {
            assert_eq!(path(&src), directory.join("моя картинка.svg"), "{src}");
        }
        assert_eq!(path("50%.svg?x"), directory.join("50%.svg"));
        assert_eq!(path("a#b.svg"), directory.join("a#b.svg"));
        assert!(
            Images::default()
                .load(&directory.join("a.md"), encoded)
                .is_some()
        );
    }

    #[test]
    fn rewritten_picture_is_counted_once() {
        let directory = crate::infra::util::TempDir::new("md-images-rewritten");
        let picture = directory.join("a.svg");
        std::fs::write(&picture, SVG).unwrap();
        let mut images = Images::default();
        let load = |images: &mut Images| images.load(&directory.join("a.md"), "a.svg").unwrap();
        load(&mut images);
        let pixels = images.pixels;
        assert!(pixels > 0);
        let later_time = SystemTime::now() + std::time::Duration::from_secs(5);
        let file = std::fs::File::options().write(true).open(&picture).unwrap();
        file.set_modified(later_time).unwrap();
        load(&mut images);
        assert_eq!(images.pixels, pixels);
    }
}
