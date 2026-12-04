//! Картинки во вкладке: декодирование PNG, JPEG и GIF с анимацией в фоновом потоке,
//! вписывание в область.

use std::{fs, io::Cursor, path::Path};

use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

/// Наибольшие сторона и число пикселей картинки: картинка 20000x20000 заняла бы 1.6 ГБ.
const MAX_SIDE: usize = 16_384;
const MAX_PIXELS: usize = 40_000_000;
/// Файл крупнее этого не читается.
const MAX_FILE: u64 = 256 << 20;

/// Декодированная картинка: пиксели 0xAARRGGBB по строкам. У анимации - ещё кадры целиком
/// и их длительность в миллисекундах; `pixels` - первый кадр, его место в `frames` пусто.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
    pub frames: Vec<(Vec<u32>, u32)>,
}

impl Picture {
    /// Кадр анимации на момент `elapsed` от её начала (по кругу) и сколько ему ещё стоять;
    /// `None` - картинка не анимирована.
    pub fn frame_at(&self, elapsed: std::time::Duration) -> Option<(usize, std::time::Duration)> {
        let total: u64 = self.frames.iter().map(|(_, delay)| u64::from(*delay)).sum();
        if self.frames.len() < 2 || total == 0 {
            return None;
        }
        let mut at = elapsed.as_millis() as u64 % total;
        for (index, (_, delay)) in self.frames.iter().enumerate() {
            let delay = u64::from(*delay);
            if at < delay {
                return Some((index, std::time::Duration::from_millis(delay - at)));
            }
            at -= delay;
        }

        Some((0, std::time::Duration::ZERO))
    }
}

/// Похож ли файл на картинку, которую редактор умеет показать: по расширению.
pub fn is_picture(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());

    extension.is_some_and(|extension| {
        ["png", "jpg", "jpeg", "gif"].contains(&extension.to_ascii_lowercase().as_str())
    })
}

/// Читает и декодирует картинку: вызывать не из UI-потока. Паника декодера на кривом файле
/// становится ошибкой: поток, открывающий файл, должен дойти до конца.
pub fn open(path: &Path) -> Result<Picture, String> {
    guarded("декодер картинки остановился с ошибкой", || decode(path))
}

/// Выполняет разбор чужого файла: паника разборщика становится ошибкой `failure`, а поток,
/// открывающий файл, доходит до конца.
pub fn guarded<T>(failure: &str, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));

    done.unwrap_or_else(|_| Err(failure.to_owned()))
}

fn decode(path: &Path) -> Result<Picture, String> {
    let size = fs::metadata(path).map_err(|error| error.to_string())?.len();
    if size > MAX_FILE {
        return Err(format!("файл больше {} МБ", MAX_FILE >> 20));
    }
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(&bytes)
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        jpeg(&bytes)
    } else if bytes.starts_with(b"GIF8") {
        gif(&bytes)
    } else {
        Err("не PNG, не JPEG и не GIF".into())
    }
}

/// Проверяет размеры из заголовка до выделения памяти под пиксели.
fn check(width: usize, height: usize) -> Result<(), String> {
    if width > MAX_SIDE || height > MAX_SIDE || width * height > MAX_PIXELS {
        return Err(format!("картинка {width}x{height} слишком большая"));
    }

    Ok(())
}

/// PNG из памяти: кадр видео от `ffmpeg`.
pub fn png(bytes: &[u8]) -> Result<Picture, String> {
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
        frames: Vec::new(),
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
        frames: Vec::new(),
    })
}

/// Наибольший объём кадров анимации в пикселях (64 МБ): длиннее - показывается только первый
/// кадр.
const MAX_FRAMES: usize = 16_000_000;

/// GIF: кадры накладываются на холст по правилам их смены (оставить, очистить, вернуть
/// прежнее); задержка меньше 20 мс считается 100 мс, как в браузерах.
fn gif(bytes: &[u8]) -> Result<Picture, String> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut decoder = options
        .read_info(Cursor::new(bytes))
        .map_err(|error| error.to_string())?;
    let (width, height) = (usize::from(decoder.width()), usize::from(decoder.height()));
    check(width, height)?;
    let mut canvas = vec![0u32; width * height];
    let mut frames: Vec<(Vec<u32>, u32)> = Vec::new();
    let mut whole = true;
    while let Some(frame) = decoder
        .read_next_frame()
        .map_err(|error| error.to_string())?
    {
        let before = (frame.dispose == gif::DisposalMethod::Previous).then(|| canvas.clone());
        let (left, top) = (usize::from(frame.left), usize::from(frame.top));
        let (wide, tall) = (usize::from(frame.width), usize::from(frame.height));
        let (pixels, _) = frame.buffer.as_chunks::<4>();
        for y in 0..tall.min(height.saturating_sub(top)) {
            for x in 0..wide.min(width.saturating_sub(left)) {
                let [red, green, blue, alpha] = pixels[y * wide + x];
                // Прозрачные места кадра оставляют то, что под ними.
                if alpha != 0 {
                    canvas[(top + y) * width + left + x] =
                        u32::from_be_bytes([alpha, red, green, blue]);
                }
            }
        }
        let delay = match u32::from(frame.delay) * 10 {
            delay if delay < 20 => 100,
            delay => delay,
        };
        frames.push((canvas.clone(), delay));
        if frames.len() * width * height > MAX_FRAMES {
            whole = false;
            break;
        }
        if let Some(before) = before {
            canvas = before;
        } else if frame.dispose == gif::DisposalMethod::Background {
            for y in top..(top + tall).min(height) {
                let row = &mut canvas[y * width..][..width];
                row[left.min(width)..(left + wide).min(width)].fill(0);
            }
        }
    }
    let first = (frames.first_mut())
        .map(|(pixels, _)| std::mem::take(pixels))
        .ok_or("в GIF нет кадров")?;
    if !whole || frames.len() == 1 {
        frames.clear();
    }

    Ok(Picture {
        width,
        height,
        pixels: first,
        frames,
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
    fn gif_frames_are_composed_and_timed() {
        // 2x1, палитра: красный, синий. Кадр 1 - оба красные, 50 мс; кадр 2 - только правый
        // синий поверх, задержка 0 - считается 100 мс.
        let mut bytes = Vec::new();
        {
            let palette = [255, 0, 0, 0, 0, 255];
            let mut encoder = gif::Encoder::new(&mut bytes, 2, 1, &palette).unwrap();
            let mut first = gif::Frame::default();
            (first.width, first.height, first.delay) = (2, 1, 5);
            first.buffer = std::borrow::Cow::Borrowed(&[0, 0]);
            encoder.write_frame(&first).unwrap();
            let mut second = gif::Frame::default();
            (second.left, second.width, second.height) = (1, 1, 1);
            second.buffer = std::borrow::Cow::Borrowed(&[1]);
            encoder.write_frame(&second).unwrap();
        }
        let picture = gif(&bytes).unwrap();
        assert_eq!(picture.frames.len(), 2);
        assert_eq!(picture.pixels, [0xffff_0000; 2]);
        assert_eq!(picture.frames[0], (Vec::new(), 50));
        assert_eq!(picture.frames[1], (vec![0xffff_0000, 0xff00_00ff], 100));
        let at = |ms| {
            picture
                .frame_at(std::time::Duration::from_millis(ms))
                .unwrap()
        };
        assert_eq!(at(10), (0, std::time::Duration::from_millis(40)));
        assert_eq!(at(60).0, 1);
        assert_eq!(at(160).0, 0);
    }

    #[test]
    fn png_is_decoded_with_its_alpha() {
        let picture = png(&PNG).unwrap();

        assert_eq!((picture.width, picture.height), (2, 1));
        assert_eq!(picture.pixels, [0xffff_0000, 0x8000_00ff]);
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
    }

    #[test]
    fn too_large_pictures_are_refused() {
        assert!(check(20_000, 10).is_err() && check(8000, 8000).is_err());
        assert!(check(6000, 4000).is_ok());
    }

    #[test]
    fn picture_is_known_by_the_extension() {
        assert!(is_picture(Path::new("a/B.PNG")) && is_picture(Path::new("x.jpeg")));
        assert!(is_picture(Path::new("x.gif")) && !is_picture(Path::new("png")));
    }
}
