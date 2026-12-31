//! Вывод служебной команды git - байты: где в нём пути, а где слова, знает только разбор этой
//! команды.

use std::{borrow::Cow, path::PathBuf};

use pepe_core::shown_name;

use crate::platform;

/// Вывод служебной команды git. Читают его только запросы `vcs`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GitOutput(Vec<u8>);

impl From<Vec<u8>> for GitOutput {
    fn from(bytes: Vec<u8>) -> Self {
        GitOutput(bytes)
    }
}

impl GitOutput {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Содержимое файла, которое git напечатал как есть.
    pub(in crate::vcs) fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    pub(in crate::vcs) fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// Записи вывода с ключом `-z`: каждая кончается нулевым байтом.
    pub(in crate::vcs) fn records(&self) -> impl Iterator<Item = &[u8]> {
        let records = self.0.strip_suffix(b"\0").unwrap_or(&self.0);

        // У пустого вывода записей нет, а не одна пустая.
        (records.split(|&byte| byte == 0)).skip(usize::from(self.0.is_empty()))
    }

    /// Единственное значение вывода: хеш, число, имя ветки. `None` - оно не в UTF-8.
    pub(in crate::vcs) fn line(&self) -> Option<&str> {
        std::str::from_utf8(self.0.trim_ascii_end()).ok()
    }

    /// Имена ссылок, по одному в строке: пробелов и переводов строки git в них не допускает. Имя не в
    /// UTF-8 пропускается: такую ссылку не записать ни в адрес, ни в поле ввода.
    pub(in crate::vcs) fn references(&self) -> impl Iterator<Item = &str> {
        let lines = self.0.split(|&byte| byte == b'\n');

        lines
            .filter(|line| !line.is_empty())
            .filter_map(reference_name)
    }

    /// Единственный путь вывода. Перевод строки в конце git добавил сам, а прочие - из имени.
    pub(in crate::vcs) fn path(&self) -> Option<PathBuf> {
        let path = self.0.strip_suffix(b"\n").unwrap_or(&self.0);

        Some(PathBuf::from(platform::os_str(path)?)).filter(|path| !path.as_os_str().is_empty())
    }

    /// Слова людям: сообщения коммитов, имена авторов. Имён файлов и веток из них не достают.
    pub(in crate::vcs) fn text(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.0)
    }
}

/// Имя ссылки из байтов `name`; о том, что не в UTF-8, говорит журнал.
pub(in crate::vcs) fn reference_name(name: &[u8]) -> Option<&str> {
    let reference = std::str::from_utf8(name).ok();
    if reference.is_none() {
        log!("ссылка не в UTF-8 пропущена: {}", shown_name(name));
    }

    reference
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(bytes: &[u8]) -> GitOutput {
        GitOutput(bytes.into())
    }

    #[test]
    fn records_are_whole() {
        let records = |bytes: &[u8]| -> Vec<Vec<u8>> {
            output(bytes).records().map(<[u8]>::to_vec).collect()
        };
        assert_eq!(records(b""), Vec::<Vec<u8>>::new());
        assert_eq!(records(b"a\nb\0\xff\0"), [&b"a\nb"[..], b"\xff"]);
        assert_eq!(records(b"a\0\0b\0"), [&b"a"[..], b"", b"b"]);
        assert_eq!(records(b"a"), [b"a"], "вывод без последнего нуля");
    }

    #[test]
    fn references_not_in_utf8_are_left_out() {
        let output = output(b"refs/heads/a\nrefs/heads/\xff\nrefs/heads/\xd1\x8f\n");
        let references: Vec<&str> = output.references().collect();
        assert_eq!(references, ["refs/heads/a", "refs/heads/я"]);
    }

    #[test]
    fn single_value_loses_only_the_end_git_has_added() {
        assert_eq!(output(b"abc\n").line(), Some("abc"));
        assert_eq!(output(b"\xff\n").line(), None);
        let path = output(b"/r/a\n\n").path();
        assert_eq!(path.as_deref(), Some("/r/a\n".as_ref()));
        assert_eq!(output(b"\n").path(), None);
    }
}
