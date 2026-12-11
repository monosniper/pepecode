//! Сведения git о тексте файла: авторы строк и строки, изменённые от ревизии просмотра.
//! Хранятся с остальным известным о тексте и сдвигаются вслед за правками.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::Editor;

use crate::{
    lang::{Lang, text_analysis::TextFacts},
    vcs::{Vcs, git},
};

impl Lang {
    /// Авторов строк файла `path` спросили вопросом `asked` о тексте номер `revision`; у
    /// скрытой вкладки (`shown` ложно) прежние авторы забываются до показа.
    pub(crate) fn blame_asked(&mut self, path: PathBuf, asked: u64, revision: u64, shown: bool) {
        let parsed = self.text_facts_entry(path);
        (parsed.blame_asked, parsed.blame_text) = (asked, revision);
        if !shown {
            parsed.blame = None;
        }
    }

    /// Ответ git о строках файла `path` на вопрос номер `asked`; ответ на прежний вопрос
    /// отбрасывается, ответ о тексте до правок сдвигается вслед за ними по копии текста.
    /// `true` - авторы сменились.
    pub(crate) fn blamed(&mut self, path: &Path, asked: u64, lines: git::Blames) -> bool {
        let held = self.docs.get(path);
        let parsed = self.text_facts.entry(path.to_owned()).or_default();
        if parsed.blame_asked != asked {
            return false;
        }
        // Без записанных строк (файл вне репозитория) авторов нет: пустой список проверяется
        // в каждом кадре без прохода по строкам.
        let recorded = lines.iter().any(Option::is_some);
        let fresh = TextFacts {
            blame: Some(Arc::new(if recorded { lines } else { Vec::new() })),
            ..TextFacts::default()
        };
        parsed.blame = match held {
            Some(held) => fresh.caught_up(parsed.blame_text, held).blame,
            None => fresh.blame,
        };

        true
    }

    /// Строки файла `path`, изменённые от ревизии просмотра.
    pub(crate) fn changed_lines(&mut self, path: PathBuf, lines: Vec<usize>) {
        self.text_facts_entry(path).changes = Arc::new(lines);
    }
}

/// Авторы строк показанного файла для колонки авторов: она включена и показан текст файла
/// из репозитория. Строки, вставленные после записи, без автора.
pub(crate) fn authors(vcs: &Vcs, shown: Option<&Editor>, lang: &Lang) -> Option<Arc<git::Blames>> {
    if !vcs.blaming() {
        return None;
    }
    let editor = shown?;
    // У файла вне репозитория авторов нет: колонка для него не нужна.
    let blames = lang.text_facts(editor.buffer().path())?.blame.as_ref()?;

    (!blames.is_empty()).then(|| blames.clone())
}

/// Подпись строки под курсором показанного файла: кто и когда менял её последним.
pub(crate) fn note(shown: Option<&Editor>, lang: &Lang) -> Option<(usize, String)> {
    let editor = shown?;
    let line = editor.cursor().line;
    let blames = lang.text_facts(editor.buffer().path())?.blame.as_ref()?;
    let blame = blames.get(line)?.as_ref()?;
    let date = git::date(blame.time);

    Some((
        line,
        format!("{}, {date} · {}", blame.author, blame.summary),
    ))
}

/// Строки показанного файла, изменённые от ревизии просмотра.
pub(crate) fn changed(shown: Option<&Editor>, lang: &Lang) -> Arc<Vec<usize>> {
    let parsed = shown.and_then(|editor| lang.text_facts(editor.buffer().path()));

    parsed.map_or_else(Arc::default, |parsed| Arc::clone(&parsed.changes))
}

/// Нужны ли авторы строк показанной вкладке: показан файл, о котором их ещё не знают.
pub(crate) fn blame_missing(shown: Option<&Editor>, lang: &Lang) -> bool {
    let shown = shown.map(|editor| editor.buffer().path());

    shown.is_some_and(|path| {
        lang.text_facts(path)
            .is_none_or(|parsed| parsed.blame.is_none())
    })
}
