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
/// не читается или велик либо символа замены нет в его кодировке.
pub fn replaced_text(
    path: &Path,
    (query, template): (&Query, &str),
) -> Result<Option<(String, FileEncoding, usize)>, ReplaceError> {
    let bytes = crate::infra::util::read_regular(path, MAX_SEARCHED_FILE_SIZE)
        .map_err(ReplaceError::Failed)?;
    if pepe_core::is_binary(&bytes) {
        return Ok(None);
    }
    let Some((text, encoding)) = pepe_core::decode(&bytes, None) else {
        return Ok(None);
    };
    if !query.may_be_in(&text) {
        return Ok(None);
    }
    let (text, count) = query.replace_text(&text, template);
    if count == 0 {
        return Ok(None);
    }
    match encoding.unencodable(std::iter::once(text.as_str())) {
        Some(sign) => Err(ReplaceError::Unencodable(sign)),
        None => Ok(Some((text, encoding, count))),
    }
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
}
