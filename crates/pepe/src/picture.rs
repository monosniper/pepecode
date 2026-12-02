//! Картинки во вкладке: декодирование PNG и JPEG в фоновом потоке.

use std::{fs, io::Cursor, path::Path};

use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

/// Наибольшие сторона и число пикселей картинки: картинка 20000x20000 заняла бы 1.6 ГБ.
const MAX_SIDE: usize = 16_384;
const MAX_PIXELS: usize = 40_000_000;
/// Файл крупнее этого не читается.
const MAX_FILE: u64 = 256 << 20;

/// Декодированная картинка: пиксели 0xAARRGGBB по строкам.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

/// Похож ли файл на картинку, которую редактор умеет показать: по расширению.
pub fn is_picture(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());

    extension.is_some_and(|extension| {
        ["png", "jpg", "jpeg"].contains(&extension.to_ascii_lowercase().as_str())
    })
}

/// Читает и декодирует картинку: вызывать не из UI-потока.
pub fn open(path: &Path) -> Result<Picture, String> {
    let size = fs::metadata(path).map_err(|error| error.to_string())?.len();
    if size > MAX_FILE {
        return Err(format!("файл больше {} МБ", MAX_FILE >> 20));
    }
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(&bytes)
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        jpeg(&bytes)
    } else {
        Err("не PNG и не JPEG".into())
    }
}

/// Проверяет размеры из заголовка до выделения памяти под пиксели.
fn check(width: usize, height: usize) -> Result<(), String> {
    if width > MAX_SIDE || height > MAX_SIDE || width * height > MAX_PIXELS {
        return Err(format!("картинка {width}x{height} слишком большая"));
    }

    Ok(())
}

fn png(bytes: &[u8]) -> Result<Picture, String> {
    let limits = png::Limits {
        bytes: MAX_PIXELS * 4 + (1 << 20),
    };
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), limits);
    // Палитра, 16 бит и прозрачный цвет приводятся к 8 битам на канал с альфой.
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
    let (width, height) = reader.info().size();
    let (width, height) = (width as usize, height as usize);
    check(width, height)?;
    let size = reader
        .output_buffer_size()
        .ok_or("размер картинки не помещается в память")?;
    let mut buffer = vec![0; size];
    reader
        .next_frame(&mut buffer)
        .map_err(|error| error.to_string())?;
    let pixel = |[red, green, blue, alpha]: [u8; 4]| u32::from_be_bytes([alpha, red, green, blue]);
    let pixels = match reader.output_color_type().0 {
        png::ColorType::Rgba => {
            let (pixels, _) = buffer.as_chunks::<4>();

            pixels.iter().map(|&rgba| pixel(rgba)).collect()
        }
        png::ColorType::GrayscaleAlpha => {
            let (pixels, _) = buffer.as_chunks::<2>();

            pixels
                .iter()
                .map(|&[gray, alpha]| pixel([gray, gray, gray, alpha]))
                .collect()
        }
        kind => return Err(format!("неожиданный вид цвета {kind:?}")),
    };

    Ok(Picture {
        width,
        height,
        pixels,
    })
}

fn jpeg(bytes: &[u8]) -> Result<Picture, String> {
    // RGB, а не RGBA: zune-jpeg 0.5.15 портит цвета CMYK при выводе в RGBA.
    let options = DecoderOptions::default()
        .set_max_width(MAX_SIDE)
        .set_max_height(MAX_SIDE)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder
        .decode_headers()
        .map_err(|error| error.to_string())?;
    let (width, height) = decoder
        .dimensions()
        .ok_or("в файле нет размеров картинки")?;
    check(width, height)?;
    let rgb = decoder.decode().map_err(|error| error.to_string())?;
    let (pixels, _) = rgb.as_chunks::<3>();
    let pixels = pixels
        .iter()
        .map(|&[red, green, blue]| u32::from_be_bytes([0xff, red, green, blue]));

    Ok(Picture {
        width,
        height,
        pixels: pixels.collect(),
    })
}

/// Размер, в который картинка `width` x `height` вписывается в область `room`, не увеличиваясь.
pub fn fit((width, height): (usize, usize), room: (usize, usize)) -> (usize, usize) {
    if width <= room.0 && height <= room.1 {
        return (width, height);
    }
    // Сравнение сторон в целых: какая сторона упирается в область первой.
    if width * room.1 >= height * room.0 {
        (room.0, (height * room.0 / width).max(1))
    } else {
        ((width * room.1 / height).max(1), room.1)
    }
}

impl Picture {
    /// Картинка размером `width` x `height` поверх фона `background`: пиксели 0x00RRGGBB.
    // ponytail: ближайший пиксель; при сильном уменьшении даёт ступеньки, усреднение по
    // площади - когда это начнёт мешать.
    pub fn scaled(&self, (width, height): (usize, usize), background: u32) -> Vec<u32> {
        let mut scaled = Vec::with_capacity(width * height);
        for y in 0..height {
            let row = (y * self.height / height) * self.width;
            for x in 0..width {
                let pixel = self.pixels[row + x * self.width / width];
                scaled.push(mix(background, pixel & 0xff_ffff, pixel >> 24));
            }
        }

        scaled
    }
}

/// Смешивает цвета 0x00RRGGBB; `alpha` от 0 (`under`) до 255 (`over`).
fn mix(under: u32, over: u32, alpha: u32) -> u32 {
    let channel = |shift: u32| {
        let (under, over) = ((under >> shift) & 0xff, (over >> shift) & 0xff);

        ((under * (255 - alpha) + over * alpha + 127) / 255) << shift
    };

    channel(16) | channel(8) | channel(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PNG 2x1: красный непрозрачный пиксель и синий полупрозрачный.
    const PNG: [u8; 71] = [
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0xf4,
        0x22, 0x7f, 0x8a, 0x00, 0x00, 0x00, 0x0e, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xf8,
        0xcf, 0xc0, 0x00, 0x42, 0x0d, 0x00, 0x0f, 0x7a, 0x03, 0x7e, 0x6a, 0x81, 0x31, 0xe1, 0x00,
        0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    #[test]
    fn png_is_decoded_with_its_alpha() {
        let picture = png(&PNG).unwrap();

        assert_eq!((picture.width, picture.height), (2, 1));
        assert_eq!(picture.pixels, [0xffff_0000, 0x8000_00ff]);
        // Полупрозрачный синий поверх чёрного и поверх белого.
        assert_eq!(picture.scaled((2, 1), 0x000000), [0xff0000, 0x000080]);
        assert_eq!(picture.scaled((2, 1), 0xffffff)[1], 0x7f7fff);
        assert_eq!(picture.scaled((4, 2), 0).len(), 8);
        assert!(png(&PNG[..40]).is_err());
        assert!(jpeg(&[0xff, 0xd8, 0xff, 0x00]).is_err());
    }

    #[test]
    fn picture_fits_the_room_without_growing() {
        assert_eq!(fit((100, 50), (400, 400)), (100, 50));
        assert_eq!(fit((800, 400), (400, 400)), (400, 200));
        assert_eq!(fit((400, 800), (400, 400)), (200, 400));
        assert_eq!(fit((10_000, 1), (100, 100)), (100, 1));
        assert_eq!(fit((5, 5), (0, 0)), (0, 1));
        assert!(
            check(20_000, 10).is_err() && check(8000, 8000).is_err() && check(6000, 4000).is_ok()
        );
        assert!(is_picture(Path::new("a/B.PNG")) && is_picture(Path::new("x.jpeg")));
        assert!(!is_picture(Path::new("x.gif")) && !is_picture(Path::new("png")));
    }
}
