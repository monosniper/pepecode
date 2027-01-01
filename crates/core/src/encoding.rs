//! Кодировка файла. При чтении она определяется по метке порядка байтов (BOM), проверкой на UTF-8
//! или догадкой по байтам, при записи в неё переводится текст.

use std::{fmt, io};

/// Кодировка текста файла и есть ли в его начале метка порядка байтов (BOM).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileEncoding {
    charset: &'static encoding_rs::Encoding,
    bom: bool,
}

/// Кодировки на выбор без BOM: UTF и самые частые однобайтные и восточноазиатские.
const CHARSETS: [&encoding_rs::Encoding; 23] = {
    use encoding_rs::*;
    [
        &UTF_8_INIT,
        &UTF_16LE_INIT,
        &UTF_16BE_INIT,
        &WINDOWS_1251_INIT,
        &KOI8_R_INIT,
        &KOI8_U_INIT,
        &IBM866_INIT,
        &ISO_8859_5_INIT,
        &X_MAC_CYRILLIC_INIT,
        &WINDOWS_1252_INIT,
        &WINDOWS_1250_INIT,
        &ISO_8859_2_INIT,
        &ISO_8859_15_INIT,
        &WINDOWS_1253_INIT,
        &WINDOWS_1254_INIT,
        &WINDOWS_1255_INIT,
        &WINDOWS_1256_INIT,
        &WINDOWS_1257_INIT,
        &SHIFT_JIS_INIT,
        &EUC_JP_INIT,
        &EUC_KR_INIT,
        &GB18030_INIT,
        &BIG5_INIT,
    ]
};

/// Символ, которого нет в кодировке: текст с ним в ней не записать.
#[derive(Debug, PartialEq)]
struct Unencodable(char);

impl fmt::Display for Unencodable {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "U+{:04X}", u32::from(self.0))
    }
}

impl std::error::Error for Unencodable {}

impl FileEncoding {
    pub const UTF8: Self = Self {
        charset: &encoding_rs::UTF_8_INIT,
        bom: false,
    };

    /// Имя для показа: `UTF-8`, `windows-1251`, с меткой - `UTF-8 BOM`.
    pub fn name(self) -> String {
        match self.bom {
            true => format!("{} BOM", self.charset.name()),
            false => self.charset.name().to_owned(),
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        let (name, bom) = match name.strip_suffix(" BOM") {
            Some(name) => (name, true),
            None => (name, false),
        };
        let charset = encoding_rs::Encoding::for_label_no_replacement(name.as_bytes())?;

        (!bom || has_bom(charset)).then_some(Self { charset, bom })
    }

    /// Та же кодировка без метки порядка байтов.
    pub fn without_bom(self) -> Self {
        Self { bom: false, ..self }
    }

    /// Кодировки, в которые файл перечитывается: без меток.
    pub fn readable() -> impl Iterator<Item = Self> {
        CHARSETS.into_iter().map(|charset| Self {
            charset,
            bom: false,
        })
    }

    /// Кодировки, в которых файл сохраняется. UTF-8 предлагается без метки и с ней, UTF-16 - только
    /// с меткой.
    pub fn writable() -> impl Iterator<Item = Self> {
        let utf8 = Self::UTF8;
        let with_bom = CHARSETS[..3]
            .iter()
            .map(|&charset| Self { charset, bom: true });

        [utf8]
            .into_iter()
            .chain(with_bom)
            .chain(Self::readable().skip(3))
    }

    fn utf16_big_endian(self) -> Option<bool> {
        match self.charset {
            charset if charset == encoding_rs::UTF_16LE => Some(false),
            charset if charset == encoding_rs::UTF_16BE => Some(true),
            _ => None,
        }
    }

    /// Узнана ли кодировка по самим байтам файла. Однобайтные друг от друга не отличить: их `decode`
    /// без названной кодировки угадывает.
    pub fn is_certain(self) -> bool {
        self.is_unicode()
    }

    /// UTF-8 или UTF-16: в них есть любой символ.
    fn is_unicode(self) -> bool {
        self.charset == encoding_rs::UTF_8 || self.utf16_big_endian().is_some()
    }

    fn bom_bytes(self) -> &'static [u8] {
        match (self.bom, self.utf16_big_endian()) {
            (false, _) => b"",
            (true, Some(false)) => b"\xff\xfe",
            (true, Some(true)) => b"\xfe\xff",
            (true, None) => b"\xef\xbb\xbf",
        }
    }

    /// Пишет куски текста `chunks` в `output` в этой кодировке с её меткой. Символ, которого
    /// в кодировке нет, - ошибка `InvalidData` с `Unencodable`.
    pub fn write<'a>(
        self,
        chunks: impl Iterator<Item = &'a str>,
        output: &mut dyn io::Write,
    ) -> io::Result<()> {
        output.write_all(self.bom_bytes())?;
        if self.charset == encoding_rs::UTF_8 {
            return chunks
                .into_iter()
                .try_for_each(|chunk| output.write_all(chunk.as_bytes()));
        }
        if let Some(is_big_endian) = self.utf16_big_endian() {
            for chunk in chunks {
                let bytes: Vec<u8> = (chunk.encode_utf16())
                    .flat_map(|unit| match is_big_endian {
                        true => unit.to_be_bytes(),
                        false => unit.to_le_bytes(),
                    })
                    .collect();
                output.write_all(&bytes)?;
            }
            return Ok(());
        }
        let mut encoder = self.charset.new_encoder();
        let mut buffer = [0; 4096];
        let mut chunks = chunks.peekable();
        while let Some(mut chunk) = chunks.next() {
            let is_last = chunks.peek().is_none();
            loop {
                let (result, read_length, written_length) =
                    encoder.encode_from_utf8_without_replacement(chunk, &mut buffer, is_last);
                output.write_all(&buffer[..written_length])?;
                chunk = &chunk[read_length..];
                match result {
                    encoding_rs::EncoderResult::InputEmpty => break,
                    encoding_rs::EncoderResult::OutputFull => {}
                    encoding_rs::EncoderResult::Unmappable(ch) => {
                        return Err(io::Error::new(io::ErrorKind::InvalidData, Unencodable(ch)));
                    }
                }
            }
        }

        Ok(())
    }

    /// Первый символ кусков текста `chunks`, которого нет в этой кодировке.
    pub fn unencodable<'a>(self, chunks: impl Iterator<Item = &'a str>) -> Option<char> {
        if self.is_unicode() {
            return None;
        }
        let error = self.write(chunks, &mut io::sink()).err()?;

        error
            .get_ref()?
            .downcast_ref::<Unencodable>()
            .map(|unencodable| unencodable.0)
    }
}

fn has_bom(charset: &'static encoding_rs::Encoding) -> bool {
    CHARSETS[..3].contains(&charset)
}

/// Текст байтов `bytes` и их кодировка. Если в начале стоит метка порядка байтов, кодировка
/// известна по ней. Иначе пробуются `requested_encoding` (кроме случая, когда байты - UTF-8 с
/// символами не из ASCII), UTF-8 и догадка по байтам. `None` - это не текст: в кодировке нет таких
/// байтов, в однобайтной встретились управляющие символы или текст записывается обратно другими
/// байтами.
pub fn decode(
    bytes: &[u8],
    requested_encoding: Option<FileEncoding>,
) -> Option<(String, FileEncoding)> {
    if let Some((charset, bom_len)) = encoding_rs::Encoding::for_bom(bytes) {
        let encoding = FileEncoding { charset, bom: true };

        return read(&bytes[bom_len..], encoding).map(|text| (text, encoding));
    }
    let utf8_text = std::str::from_utf8(bytes).ok();
    let requested_encoding = requested_encoding
        .map(FileEncoding::without_bom)
        .filter(|_| utf8_text.is_none() || bytes.is_ascii());
    if let Some(decoded) = requested_encoding.and_then(|requested_encoding| {
        read(bytes, requested_encoding).map(|text| (text, requested_encoding))
    }) {
        return Some(decoded);
    }
    if let Some(text) = utf8_text {
        return Some((text.to_owned(), FileEncoding::UTF8));
    }
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    detector.feed(bytes, true);
    let charset = detector.guess(None, chardetng::Utf8Detection::Deny);
    let encoding = FileEncoding {
        charset,
        bom: false,
    };

    read(bytes, encoding).map(|text| (text, encoding))
}

/// Не текст ли `bytes`: в них есть нулевой байт, а метки порядка байтов, с которой это UTF-16, нет.
pub fn is_binary(bytes: &[u8]) -> bool {
    bytes.contains(&0) && encoding_rs::Encoding::for_bom(bytes).is_none()
}

/// Байт управляющего символа, которого в тексте не бывает: всё ниже пробела, кроме табуляции,
/// переводов строки и страницы, `ESC` и конца файла DOS.
fn is_control(byte: u8) -> bool {
    matches!(byte, 0..=8 | 0x0e..=0x19 | 0x1c..=0x1f)
}

/// Текст байтов `bytes` без метки в кодировке `encoding`; `None` - байты в ней не читаются
/// или не записываются обратно теми же.
fn read(bytes: &[u8], encoding: FileEncoding) -> Option<String> {
    if !encoding.is_unicode() && bytes.iter().any(|&byte| is_control(byte)) {
        return None;
    }
    let text = (encoding.charset)
        .decode_without_bom_handling_and_without_replacement(bytes)?
        .into_owned();
    if !encoding.is_unicode() {
        let mut encoded = Vec::with_capacity(bytes.len());
        encoding
            .write(std::iter::once(text.as_str()), &mut encoded)
            .ok()?;
        if encoded != bytes {
            return None;
        }
    }

    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> FileEncoding {
        FileEncoding::named(name).unwrap()
    }

    fn encoded_bytes(text: &str, encoding: FileEncoding) -> Vec<u8> {
        let mut bytes = Vec::new();
        encoding
            .write(text.split_inclusive('\n'), &mut bytes)
            .unwrap();

        bytes
    }

    #[test]
    fn utf8_and_marks_are_found_first() {
        let (text, encoding) = decode("привет".as_bytes(), None).unwrap();
        assert_eq!((text.as_str(), encoding), ("привет", FileEncoding::UTF8));
        let mut with_bom = b"\xef\xbb\xbf".to_vec();
        with_bom.extend("да".as_bytes());
        assert_eq!(
            decode(&with_bom, Some(named("windows-1251"))),
            Some(("да".into(), named("UTF-8 BOM")))
        );
        let utf16 = [0xff, 0xfe, b'a', 0, 0x3f, 0x04];
        assert_eq!(
            decode(&utf16, None),
            Some(("aп".into(), named("UTF-16LE BOM")))
        );
        assert_eq!(encoded_bytes("aп", named("UTF-16LE BOM")), utf16);
        assert_eq!(
            encoded_bytes("a", named("UTF-16BE BOM")),
            [0xfe, 0xff, 0, b'a']
        );
    }

    #[test]
    fn single_byte_cyrillic_is_guessed_and_written_back() {
        let text = "Съешь же ещё этих мягких французских булок, да выпей чаю.\n";
        for name in ["windows-1251", "KOI8-R", "IBM866"] {
            let encoding = named(name);
            let bytes = encoded_bytes(text, encoding);
            let (decoded, found_encoding) = decode(&bytes, Some(encoding)).unwrap();
            assert_eq!((decoded.as_str(), found_encoding), (text, encoding));
            assert_eq!(encoded_bytes(&decoded, found_encoding), bytes);
        }
        let bytes = encoded_bytes(text, named("windows-1251"));
        assert_eq!(decode(&bytes, None).unwrap().1, named("windows-1251"));
    }

    #[test]
    fn wanted_encoding_gives_way_to_bytes_it_does_not_read() {
        let bytes = encoded_bytes("ok", named("UTF-16LE"));
        assert_eq!(bytes, b"o\0k\0");
        assert_eq!(
            decode(b"abc", Some(named("KOI8-R"))).unwrap().1,
            named("KOI8-R")
        );
        assert_eq!(
            decode(b"abc", Some(named("UTF-16LE"))).unwrap().1,
            FileEncoding::UTF8
        );
        assert_eq!(
            decode(b"abc", Some(named("UTF-8"))).unwrap().1,
            FileEncoding::UTF8
        );
        // UTF-8 с кириллицей - UTF-8 и у вкладки в однобайтной: файл перевели вне редактора.
        let utf8 = decode("привет".as_bytes(), Some(named("windows-1251")));
        assert_eq!(utf8, Some(("привет".into(), FileEncoding::UTF8)));
    }

    #[test]
    fn binary_bytes_are_not_text() {
        assert_eq!(decode(&[0xff, 0xfe, b'a'], None), None);
        assert_eq!(decode(&[b'a', 0x00, 0xe9], None), None);
        assert_eq!(decode(&[0x01, 0xe9], None), None);
    }

    #[test]
    fn unencodable_sign_is_found_before_writing() {
        let cp1251 = named("windows-1251");
        assert_eq!(cp1251.unencodable(["при", "вет ✓"].into_iter()), Some('✓'));
        assert_eq!(cp1251.unencodable(["привет"].into_iter()), None);
        assert_eq!(named("UTF-8 BOM").unencodable(["✓"].into_iter()), None);
    }

    #[test]
    fn names_round_trip_and_lists_start_with_unicode() {
        for encoding in FileEncoding::writable().chain(FileEncoding::readable()) {
            assert_eq!(FileEncoding::named(&encoding.name()), Some(encoding));
        }
        let names: Vec<String> = FileEncoding::writable()
            .take(5)
            .map(FileEncoding::name)
            .collect();
        assert_eq!(
            names,
            [
                "UTF-8",
                "UTF-8 BOM",
                "UTF-16LE BOM",
                "UTF-16BE BOM",
                "windows-1251"
            ]
        );
        assert_eq!(FileEncoding::named("KOI8-R BOM"), None);
        assert_eq!(FileEncoding::readable().count(), CHARSETS.len());
    }
}
