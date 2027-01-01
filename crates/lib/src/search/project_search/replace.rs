//! Заменяет найденное в файле проекта, который не открыт во вкладке.

use std::{
    io,
    path::{Path, PathBuf},
};

use pepe_core::{FileEncoding, Query};

use super::MAX_SEARCHED_FILE_SIZE;
use crate::files::disk::save::{self, FileStamp, WriteError};

/// Заменяет в тексте файла `path` искомое по шаблону. Возвращает новый текст, кодировку файла и
/// число замен; `None` - менять нечего: файл не похож на текст или искомого в нём нет. Ошибка - файл
/// не читается или велик, символа замены нет в его кодировке либо она только угадана, а замена
/// добавляет символы не из ASCII: в неверно угаданной они легли бы чужими буквами.
pub fn replaced_text(
    path: &Path,
    (query, template): (&Query, &str),
) -> Result<Option<(String, FileEncoding, usize)>, ReplaceError> {
    let Some((text, encoding)) = searched_text(path, query).map_err(ReplaceError::Failed)? else {
        return Ok(None);
    };
    let (text, count) = query.replace_text(&text, template);
    if count == 0 {
        return Ok(None);
    }
    if !template.is_ascii() && !encoding.is_certain() && !query.confirms_encoding() {
        return Err(ReplaceError::UncertainEncoding);
    }
    match encoding.unencodable(std::iter::once(text.as_str())) {
        Some(sign) => Err(ReplaceError::Unencodable(sign)),
        None => Ok(Some((text, encoding, count))),
    }
}

/// Есть ли в тексте файла `path` искомое. В файле, который не читается или велик, его нет.
pub fn has_matches(path: &Path, query: &Query) -> bool {
    let text = searched_text(path, query).ok().flatten();

    text.is_some_and(|(text, _)| {
        text.split(['\n', '\r'])
            .any(|line| query.first(line).is_some())
    })
}

/// Текст файла `path` и его кодировка; `None` - файл не похож на текст, или искомого в нём точно
/// нет.
fn searched_text(path: &Path, query: &Query) -> io::Result<Option<(String, FileEncoding)>> {
    let bytes = crate::infra::util::read_regular(path, MAX_SEARCHED_FILE_SIZE)?;
    if pepe_core::is_binary(&bytes) {
        return Ok(None);
    }

    Ok(pepe_core::decode(&bytes, None).filter(|(text, _)| query.may_be_in(text)))
}

/// Готовая замена в файле, ещё не записанная на диск.
pub struct PreparedReplacement {
    path: PathBuf,
    /// Отметка файла, снятая до чтения; `None` - файла не было.
    stamp: Option<FileStamp>,
    text: String,
    encoding: FileEncoding,
    count: usize,
}

/// Почему файл не записан.
#[derive(Debug)]
pub enum ReplaceError {
    /// Сменился, пока замену готовили.
    Changed,
    /// Символа нет в кодировке файла.
    Unencodable(char),
    /// Кодировка файла угадана и может быть не той, в которой писать замену.
    UncertainEncoding,
    Failed(io::Error),
}

/// Читает файл `path` и готовит его замену; `None` - менять нечего.
pub fn prepare_replacement(
    path: &Path,
    query_and_template: (&Query, &str),
) -> Result<Option<PreparedReplacement>, ReplaceError> {
    let stamp = save::stamp(path).map_err(ReplaceError::Failed)?;
    let replacement = replaced_text(path, query_and_template)?;

    Ok(
        replacement.map(|(text, encoding, count)| PreparedReplacement {
            path: path.to_owned(),
            stamp,
            text,
            encoding,
            count,
        }),
    )
}

impl PreparedReplacement {
    /// Пишет файл, если с чтения он на диске не изменился. Возвращает число замен. `backups` - каталог
    /// резервных копий, см. `save::write`.
    pub fn write(self, backups: Option<&Path>) -> Result<usize, ReplaceError> {
        let text = std::iter::once(&*self.text);
        let result = save::replace_unchanged(&self.path, self.stamp, backups, |writer| {
            self.encoding.write(text, writer)
        });

        match result {
            Ok(()) => Ok(self.count),
            Err(WriteError::Changed) => Err(ReplaceError::Changed),
            Err(error) => Err(ReplaceError::Failed(error.into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use pepe_core::SearchFlags;

    use super::*;
    use crate::{files::disk::encodings::tests::encoded, infra::util::TempDir};

    #[test]
    fn file_changed_after_it_was_read_is_left_alone() {
        let directory = TempDir::new("swap");
        let path = directory.join("a.txt");
        fs::write(&path, "id1 id2\r\n").unwrap();
        let query = Query::new("id", SearchFlags::default()).unwrap();
        let query_and_template = (&query, "x");
        let first = prepare_replacement(&path, query_and_template)
            .unwrap()
            .unwrap();
        assert_eq!(first.write(None).unwrap(), 2);
        assert_eq!(fs::read_to_string(&path).unwrap(), "x1 x2\r\n");
        fs::write(&path, "id").unwrap();
        let second = prepare_replacement(&path, query_and_template)
            .unwrap()
            .unwrap();
        fs::write(&path, "чужое id").unwrap();
        assert!(matches!(second.write(None), Err(ReplaceError::Changed)));
        assert_eq!(fs::read_to_string(&path).unwrap(), "чужое id");
        let missing_result = prepare_replacement(&directory.join("нет"), query_and_template);
        assert!(matches!(missing_result, Err(ReplaceError::Failed(_))));
    }

    #[test]
    fn encoding_of_the_file_is_kept_or_refuses() {
        let directory = TempDir::new("swap-cp1251");
        let path = directory.join("a.txt");
        let cp1251 = FileEncoding::named("windows-1251").unwrap();
        let text = crate::files::disk::encodings::tests::SAMPLE;
        fs::write(&path, encoded(text, cp1251)).unwrap();
        let query = Query::new("булок", SearchFlags::default()).unwrap();
        let refusal = prepare_replacement(&path, (&query, "中"));
        assert!(matches!(refusal, Err(ReplaceError::Unencodable('中'))));
        assert_eq!(fs::read(&path).unwrap(), encoded(text, cp1251));
        let replacement = prepare_replacement(&path, (&query, "пирожков"))
            .unwrap()
            .unwrap();
        assert_eq!(replacement.write(None).unwrap(), 1);
        let replaced_text = text.replace("булок", "пирожков");
        assert_eq!(fs::read(&path).unwrap(), encoded(&replaced_text, cp1251));
    }

    /// Письмо в KOI8-R, принятое за другую кодировку, не получает чужих букв.
    #[test]
    fn letters_are_not_written_in_a_guessed_encoding() {
        let directory = TempDir::new("swap-guessed");
        let path = directory.join("a.txt");
        let query = |text: &str, regex| {
            let flags = SearchFlags {
                regex,
                ..SearchFlags::default()
            };

            Query::new(text, flags).unwrap()
        };
        let koi8 = FileEncoding::named("KOI8-R").unwrap();
        fs::write(&path, encoded("id: Ёж\n", koi8)).unwrap();
        let bytes = fs::read(&path).unwrap();
        let (_, guessed) = pepe_core::decode(&bytes, None).unwrap();
        assert_ne!(guessed, koi8, "догадка по короткому тексту неверна");
        for query in [query("id", false), query(r"\w+", true)] {
            let refusal = prepare_replacement(&path, (&query, "номер"));
            assert!(matches!(refusal, Err(ReplaceError::UncertainEncoding)));
        }
        // Остальные байты остаются прежними и в неверной кодировке.
        let replacement = prepare_replacement(&path, (&query("id", false), "no"));
        assert_eq!(replacement.unwrap().unwrap().write(None).unwrap(), 1);
        assert_eq!(fs::read(&path).unwrap(), encoded("no: Ёж\n", koi8));
        // Без догадки писать можно любые знаки.
        fs::write(&path, "id: Ёж\n").unwrap();
        let replacement = prepare_replacement(&path, (&query("id", false), "номер"));
        assert_eq!(replacement.unwrap().unwrap().write(None).unwrap(), 1);
        assert_eq!(fs::read_to_string(&path).unwrap(), "номер: Ёж\n");
    }

    #[test]
    fn only_a_file_with_matches_is_to_be_changed() {
        let directory = TempDir::new("swap-matches");
        let path = directory.join("a.txt");
        let has = |content: &[u8], text: &str, flags: SearchFlags| {
            fs::write(&path, content).unwrap();

            has_matches(&path, &Query::new(text, flags).unwrap())
        };
        let plain = SearchFlags::default();
        let whole_word = SearchFlags {
            word: true,
            ..plain
        };
        let regex = SearchFlags {
            regex: true,
            ..plain
        };
        assert!(has(b"x\r\nid", "id", plain));
        assert!(!has(b"x\n", "id", plain));
        assert!(has(b"idx\rid\n", "id", whole_word));
        assert!(!has(b"idx\nxid\n", "id", whole_word));
        assert!(
            !has(b"a\nb\n", r"a\sb", regex),
            "вхождение - в одной строке"
        );
        assert!(!has(b"\0id\n", "id", plain), "не текст");
        assert!(!has_matches(
            &directory.join("нет.txt"),
            &Query::new("id", plain).unwrap()
        ));
    }
}
