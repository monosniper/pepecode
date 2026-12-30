//! Декодирует картинки для вкладки: PNG, JPEG и GIF с анимацией, и рисует в растр SVG для
//! предпросмотра. Всё это долго и делается в фоновом потоке.

use crate::{
    infra::failure::Failure,
    text::{Phrase, UiText, shown},
};
use std::{fmt::Display, io::Cursor, path::Path, sync::LazyLock};

use resvg::{tiny_skia, usvg};

use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

/// Наибольшая сторона картинки.
const MAX_SIDE: usize = 16_384;
/// Наибольшее число пикселей картинки: картинка 20000x20000 заняла бы 1.6 ГБ.
const MAX_PIXELS: usize = 40_000_000;

pub use pepe_ui::picture::Picture;

/// Умеет ли редактор показать файл картинкой; судит по расширению.
pub fn is_picture(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());

    extension.is_some_and(|extension| {
        ["png", "jpg", "jpeg", "gif"].contains(&extension.to_ascii_lowercase().as_str())
    })
}

pub fn is_svg(path: &Path) -> bool {
    (path.extension()).is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
}

/// Читает и декодирует картинку. Вызывать не из UI-потока. Паника декодера на кривом файле
/// становится ошибкой, чтобы поток, открывающий файл, дошёл до конца.
pub fn open(path: &Path) -> Result<Picture, Failure> {
    crate::infra::panics::guarded(UiText::DecoderFailed, || decode(path))
}

fn decode(path: &Path) -> Result<Picture, Failure> {
    let bytes = crate::infra::util::read_regular(path, crate::infra::util::MAX_FILE_SIZE)?;
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(&bytes)
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        jpeg(&bytes)
    } else if bytes.starts_with(b"GIF8") {
        gif(&bytes)
    } else {
        Err(UiText::NotPicture.into())
    }
}

/// Наименьшая и наибольшая длина длинной стороны растра SVG. Мелкий значок рисуется крупнее
/// натурального, иначе в предпросмотре он рассыпался бы на пиксели.
pub(super) const SVG_SIDE_RANGE: (f32, f32) = (1024.0, 4096.0);

/// Системные шрифты для `<text>`. Читаются, когда встретился первый текст, и остаются до выхода.
static FONTS: LazyLock<usvg::FontdbResolver> = LazyLock::new(usvg::FontdbResolver::system);

/// Рисует SVG `text` в растр. Вызывать не из UI-потока. Ошибка разбора начинается с места:
/// "строка:столбец: что не так".
pub fn svg(text: &str) -> Result<Picture, Failure> {
    crate::infra::panics::guarded(UiText::SvgFailed, || render_svg(text))
        .map(|(picture, _)| picture)
}

/// Картинка из файла и её натуральный размер. Читает PNG, JPEG, первый кадр GIF и SVG, растр
/// которого бывает крупнее натурального. Вызывать не из UI-потока.
pub fn open_sized(path: &Path) -> Result<(Picture, (usize, usize)), Failure> {
    if is_svg(path) {
        let text = crate::infra::util::read_text(path)?;

        return crate::infra::panics::guarded(UiText::SvgFailed, || render_svg(&text));
    }
    let mut picture = open(path)?;
    picture.frames.clear();
    let natural = (picture.width, picture.height);

    Ok((picture, natural))
}

fn render_svg(text: &str) -> Result<(Picture, (usize, usize)), Failure> {
    let resolvers = usvg::Resolvers {
        font: &*FONTS,
        ..Default::default()
    };
    let tree =
        (usvg::Tree::from_str(text, &usvg::Options::default(), &resolvers)).map_err(|error| {
            match error {
                usvg::Error::ParsingFailed(error) => {
                    let position = error.pos();
                    let message = error.to_string();
                    let message = message
                        .strip_suffix(&format!(" at {position}"))
                        .unwrap_or(&message);
                    Failure::new(Phrase::SvgNotParsedAt(shown(position)), message)
                }
                usvg::Error::InvalidSize => UiText::SvgNoSize.into(),
                error => Failure::new(UiText::SvgNotParsed, error),
            }
        })?;
    let size = tree.size();
    let longest_side = size.width().max(size.height());
    let scale = longest_side.clamp(SVG_SIDE_RANGE.0, SVG_SIDE_RANGE.1) / longest_side;
    let raster_side = |side: f32| ((side * scale).ceil() as usize).max(1);
    let (width, height) = (raster_side(size.width()), raster_side(size.height()));
    check_size(width, height)?;
    let mut pixmap =
        tiny_skia::Pixmap::new(width as u32, height as u32).ok_or(UiText::SvgTooLarge)?;
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let pixels = pixmap.pixels().iter().map(|pixel| {
        let color = pixel.demultiply();
        u32::from_be_bytes([color.alpha(), color.red(), color.green(), color.blue()])
    });

    let picture = Picture {
        width,
        height,
        pixels: pixels.collect(),
        frames: Vec::new(),
    };
    let natural_side = |side: f32| (side.round() as usize).max(1);

    Ok((
        picture,
        (natural_side(size.width()), natural_side(size.height())),
    ))
}

/// Декодер отказался от файла; причина у него своя и на своём языке.
fn unreadable(error: impl Display) -> Failure {
    Failure::new(UiText::DecoderFailed, error)
}

/// Проверяет размеры картинки из заголовка: это делается до выделения памяти под пиксели.
fn check_size(width: usize, height: usize) -> Result<(), Failure> {
    if width > MAX_SIDE || height > MAX_SIDE || width * height > MAX_PIXELS {
        return Err(Phrase::PictureTooBig { width, height }.into());
    }

    Ok(())
}

/// Декодирует PNG из памяти; так приходит и кадр видео от `ffmpeg`.
pub fn png(bytes: &[u8]) -> Result<Picture, Failure> {
    let limits = png::Limits {
        bytes: MAX_PIXELS * 4 + (1 << 20),
    };
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), limits);
    // Палитра, 16 бит и прозрачный цвет приводятся к 8 битам на канал с альфой.
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().map_err(unreadable)?;
    let (width, height) = reader.info().size();
    let (width, height) = (width as usize, height as usize);
    check_size(width, height)?;
    let size = reader
        .output_buffer_size()
        .ok_or(UiText::PictureTooBigForMemory)?;
    let mut buffer = vec![0; size];
    reader.next_frame(&mut buffer).map_err(unreadable)?;
    let packed_pixel =
        |[red, green, blue, alpha]: [u8; 4]| u32::from_be_bytes([alpha, red, green, blue]);
    let pixels = match reader.output_color_type().0 {
        png::ColorType::Rgba => {
            let (pixels, _) = buffer.as_chunks::<4>();

            pixels.iter().map(|&rgba| packed_pixel(rgba)).collect()
        }
        png::ColorType::GrayscaleAlpha => {
            let (pixels, _) = buffer.as_chunks::<2>();

            pixels
                .iter()
                .map(|&[gray, alpha]| packed_pixel([gray, gray, gray, alpha]))
                .collect()
        }
        kind => {
            log!("PNG: вид цвета {kind:?}");

            return Err(UiText::UnexpectedColor.into());
        }
    };

    Ok(Picture {
        width,
        height,
        pixels,
        frames: Vec::new(),
    })
}

fn jpeg(bytes: &[u8]) -> Result<Picture, Failure> {
    // RGB, а не RGBA: zune-jpeg 0.5.15 портит цвета CMYK при выводе в RGBA.
    let options = DecoderOptions::default()
        .set_max_width(MAX_SIDE)
        .set_max_height(MAX_SIDE)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().map_err(unreadable)?;
    let (width, height) = decoder.dimensions().ok_or(UiText::NoPictureSize)?;
    check_size(width, height)?;
    let rgb = decoder.decode().map_err(unreadable)?;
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

/// Наибольший объём всех кадров анимации в пикселях (64 МБ). У анимации длиннее показывается
/// только первый кадр.
const MAX_ANIMATION_PIXELS: usize = 16_000_000;

/// Декодирует GIF: накладывает кадры на холст по правилам их смены (оставить, очистить, вернуть
/// прежнее). Задержка меньше 20 мс считается 100 мс, как в браузерах.
fn gif(bytes: &[u8]) -> Result<Picture, Failure> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut decoder = options.read_info(Cursor::new(bytes)).map_err(unreadable)?;
    let (width, height) = (usize::from(decoder.width()), usize::from(decoder.height()));
    check_size(width, height)?;
    let mut canvas = vec![0u32; width * height];
    let mut frames: Vec<(Vec<u32>, u32)> = Vec::new();
    let mut is_complete = true;
    while let Some(frame) = decoder.read_next_frame().map_err(unreadable)? {
        let previous_canvas =
            (frame.dispose == gif::DisposalMethod::Previous).then(|| canvas.clone());
        let (left, top) = (usize::from(frame.left), usize::from(frame.top));
        let (frame_width, frame_height) = (usize::from(frame.width), usize::from(frame.height));
        let (pixels, _) = frame.buffer.as_chunks::<4>();
        for y in 0..frame_height.min(height.saturating_sub(top)) {
            for x in 0..frame_width.min(width.saturating_sub(left)) {
                let [red, green, blue, alpha] = pixels[y * frame_width + x];
                // Под прозрачным местом кадра остаётся то, что было на холсте.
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
        if frames.len() * width * height > MAX_ANIMATION_PIXELS {
            is_complete = false;
            break;
        }
        if let Some(previous_canvas) = previous_canvas {
            canvas = previous_canvas;
        } else if frame.dispose == gif::DisposalMethod::Background {
            for y in top..(top + frame_height).min(height) {
                let row = &mut canvas[y * width..][..width];
                row[left.min(width)..(left + frame_width).min(width)].fill(0);
            }
        }
    }
    let first_frame = (frames.first_mut())
        .map(|(pixels, _)| std::mem::take(pixels))
        .ok_or(UiText::GifNoFrames)?;
    if !is_complete || frames.len() == 1 {
        frames.clear();
    }

    Ok(Picture {
        width,
        height,
        pixels: first_frame,
        frames,
    })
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
            let mut first_frame = gif::Frame::default();
            (first_frame.width, first_frame.height, first_frame.delay) = (2, 1, 5);
            first_frame.buffer = std::borrow::Cow::Borrowed(&[0, 0]);
            encoder.write_frame(&first_frame).unwrap();
            let mut second_frame = gif::Frame::default();
            (second_frame.left, second_frame.width, second_frame.height) = (1, 1, 1);
            second_frame.buffer = std::borrow::Cow::Borrowed(&[1]);
            encoder.write_frame(&second_frame).unwrap();
        }
        let picture = gif(&bytes).unwrap();
        assert_eq!(picture.frames.len(), 2);
        assert_eq!(picture.pixels, [0xffff_0000; 2]);
        assert_eq!(picture.frames[0], (Vec::new(), 50));
        assert_eq!(picture.frames[1], (vec![0xffff_0000, 0xff00_00ff], 100));
        let frame_at = |milliseconds| {
            picture
                .frame_at(std::time::Duration::from_millis(milliseconds))
                .unwrap()
        };
        assert_eq!(frame_at(10), (0, std::time::Duration::from_millis(40)));
        assert_eq!(frame_at(60).0, 1);
        assert_eq!(frame_at(160).0, 0);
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
    fn svg_is_drawn_into_a_raster_of_its_proportions() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10">
            <rect x="0" y="0" width="10" height="10" fill="#f00"/></svg>"##;
        let picture = super::svg(svg).unwrap();
        let side = SVG_SIDE_RANGE.0 as usize;
        assert_eq!((picture.width, picture.height), (side, side / 2));
        // Левая половина - красная непрозрачная, правая - пустая.
        assert_eq!(picture.pixels[side / 4 * side + 100], 0xffff_0000);
        assert_eq!(picture.pixels[side / 4 * side + side - 100] >> 24, 0);
    }

    #[test]
    fn broken_svg_tells_where() {
        let error = super::svg("<svg xmlns=\"http://www.w3.org/2000/svg\">\n<rect></svg>").err();
        let error = error.expect("SVG испорчен");
        assert!(error.to_string().contains(": 2:"), "{error}");
        let zero_width = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"0\" height=\"5\"/>";
        assert!(super::svg(zero_width).is_err());
    }

    #[test]
    fn too_large_pictures_are_refused() {
        assert!(check_size(MAX_SIDE + 1, 1).is_err());
        assert!(check_size(8000, MAX_PIXELS / 8000 + 1).is_err());
        assert!(check_size(6000, 4000).is_ok());
    }

    #[test]
    fn picture_is_known_by_the_extension() {
        assert!(is_picture(Path::new("a/B.PNG")) && is_picture(Path::new("x.jpeg")));
        assert!(is_picture(Path::new("x.gif")) && !is_picture(Path::new("png")));
    }
}
