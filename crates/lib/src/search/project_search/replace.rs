//! Замена в файле проекта, который не открыт.

use std::{
    io,
    path::{Path, PathBuf},
};

use pepe_core::{FileEncoding, Query};

use super::MAX_SEARCHED_FILE_SIZE;
use crate::files::disk::save::{self, FileStamp};

/// Текст файла `path` с заменой искомого шаблоном, его кодировка и сколько замен; `None` - менять
/// нечего: файл не читается, велик, не похож на текст или искомого в нём нет. Отказ - символ,
/// которого нет в кодировке файла.
pub fn swapped(
    path: &Path,
    (query, with): (&Query, &str),
) -> Result<Option<(String, FileEncoding, usize)>, char> {
    let bytes = crate::infra::util::read_regular(path, MAX_SEARCHED_FILE_SIZE).unwrap_or_default();
    if bytes.contains(&0) {
        return Ok(None);
    }
    let Some((text, encoding)) = pepe_core::decode(&bytes, None) else {
        return Ok(None);
    };
    if !query.may_be_in(&text) {
        return Ok(None);
    }
    let (text, count) = query.replace_text(&text, with);
    if count == 0 {
        return Ok(None);
    }
    match encoding.unencodable(std::iter::once(text.as_str())) {
        Some(sign) => Err(sign),
        None => Ok(Some((text, encoding, count))),
    }
}

/// Файл с готовой заменой: ещё не записан.
pub struct PreparedReplacement {
    path: PathBuf,
    /// Отметка до чтения.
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
    by: (&Query, &str),
) -> Result<Option<PreparedReplacement>, ReplaceError> {
    let stamp = save::stamp(path);
    let swapped = swapped(path, by).map_err(ReplaceError::Unencodable)?;

    Ok(swapped.map(|(text, encoding, count)| PreparedReplacement {
        path: path.to_owned(),
        stamp,
        text,
        encoding,
        count,
    }))
}

impl PreparedReplacement {
    /// Пишет файл, если на диске всё ещё то, что читали; итог - сколько замен.
    pub fn write(self) -> Result<usize, ReplaceError> {
        if save::stamp(&self.path) != self.stamp {
            return Err(ReplaceError::Changed);
        }
        let text = std::iter::once(&*self.text);
        save::replace(&self.path, |writer| self.encoding.write(text, writer))
            .map_err(ReplaceError::Failed)?;

        Ok(self.count)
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
        let dir = TempDir::new("swap");
        let path = dir.join("a.txt");
        fs::write(&path, "id1 id2\r\n").unwrap();
        let query = Query::new("id", SearchFlags::default()).unwrap();
        let by = (&query, "x");
        let first = prepare_replacement(&path, by).unwrap().unwrap();
        assert_eq!(first.write().unwrap(), 2);
        assert_eq!(fs::read_to_string(&path).unwrap(), "x1 x2\r\n");
        fs::write(&path, "id").unwrap();
        let second = prepare_replacement(&path, by).unwrap().unwrap();
        fs::write(&path, "чужое id").unwrap();
        assert!(matches!(second.write(), Err(ReplaceError::Changed)));
        assert_eq!(fs::read_to_string(&path).unwrap(), "чужое id");
        assert!(prepare_replacement(&dir.join("нет"), by).unwrap().is_none());
    }

    #[test]
    fn encoding_of_the_file_is_kept_or_refuses() {
        let dir = TempDir::new("swap-cp1251");
        let path = dir.join("a.txt");
        let cp1251 = FileEncoding::named("windows-1251").unwrap();
        let text = crate::files::disk::encodings::tests::SAMPLE;
        fs::write(&path, encoded(text, cp1251)).unwrap();
        let query = Query::new("булок", SearchFlags::default()).unwrap();
        let refused = prepare_replacement(&path, (&query, "中"));
        assert!(matches!(refused, Err(ReplaceError::Unencodable('中'))));
        assert_eq!(fs::read(&path).unwrap(), encoded(text, cp1251));
        let swap = prepare_replacement(&path, (&query, "пирожков"))
            .unwrap()
            .unwrap();
        assert_eq!(swap.write().unwrap(), 1);
        let swapped = text.replace("булок", "пирожков");
        assert_eq!(fs::read(&path).unwrap(), encoded(&swapped, cp1251));
    }
}
