//! Сведения git о тексте файла: авторы строк и строки, изменённые от ревизии просмотра, у
//! копий открытых текстов; сдвигаются вслед за правками до нового ответа.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::Editor;

use crate::{
    app::{Fact, Fx},
    editor::texts::msg::{Doc, Held},
    lang::syntax::follow::{self, moved_line},
    vcs::{Vcs, git},
    viewers::ViewKind,
};

/// Сведения git о тексте открытого файла.
#[derive(Debug, Default)]
pub(crate) struct Lines {
    /// Строки, изменённые от ревизии просмотра, по сведениям git.
    changes: Arc<Vec<usize>>,
    /// Кто менял каждую строку, по сведениям git; `None` - не спрашивали.
    blame: Option<Arc<git::Blames>>,
    /// Номер последнего вопроса git о строках файла: ответы на прежние отбрасываются.
    blame_asked: u64,
    /// Номер текста, о строках которого спрошен git.
    blame_text: u64,
    /// Номер текста, к которому относятся строки; `None` - текста ещё не было.
    at: Option<u64>,
}

impl Lines {
    /// Строки едут вслед за правками копии `held`.
    fn follow(&mut self, held: &Held) {
        let moves = follow::since(&mut self.at, held);
        self.shift(&moves, held.doc.snapshot.line_count());
    }

    /// Строки после правок `moves`; `lines` - число строк после них.
    fn shift(&mut self, moves: &[pepe_core::Change], lines: usize) {
        if moves.is_empty() {
            return;
        }
        let line = |line| moved_line(line, moves);
        let mut changes: Vec<usize> = (self.changes.iter()).filter_map(|&at| line(at)).collect();
        changes.dedup();
        self.changes = Arc::new(changes);
        if let Some(blame) = self.blame.as_mut().filter(|blame| !blame.is_empty()) {
            let mut moved = vec![None; lines];
            for (at, author) in blame.iter().enumerate() {
                if let Some(slot) = line(at).and_then(|at| moved.get_mut(at))
                    && slot.is_none()
                {
                    slot.clone_from(author);
                }
            }
            *blame = Arc::new(moved);
        }
    }
}

impl Vcs {
    /// Авторов строк файла `path` спросили вопросом `asked` о тексте номер `revision`; у
    /// скрытой вкладки (`shown` ложно) прежние авторы забываются до показа.
    pub(crate) fn blame_asked(&mut self, path: PathBuf, asked: u64, revision: u64, shown: bool) {
        let parsed = self.lines.entry(path).or_default();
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
        let parsed = self.lines.entry(path.to_owned()).or_default();
        if parsed.blame_asked != asked {
            return false;
        }
        // Без записанных строк (файл вне репозитория) авторов нет: пустой список проверяется
        // в каждом кадре без прохода по строкам.
        let recorded = lines.iter().any(Option::is_some);
        let mut fresh = Lines {
            blame: Some(Arc::new(if recorded { lines } else { Vec::new() })),
            at: Some(parsed.blame_text),
            ..Lines::default()
        };
        if let Some(held) = held {
            fresh.follow(held);
        }
        parsed.blame = fresh.blame;

        true
    }

    /// Строки файла `path`, изменённые от ревизии просмотра.
    pub(crate) fn changed_lines(&mut self, path: PathBuf, lines: Vec<usize>) {
        self.lines.entry(path).or_default().changes = Arc::new(lines);
    }

    /// Вкладки файла `path` больше нет: копия и сведения git о его тексте забываются.
    pub(crate) fn forget_lines(&mut self, path: &Path) {
        self.docs.remove(path);
        self.lines.remove(path);
    }

    /// Копии открытых текстов: сведения git едут за правками; текст без правок сменился разрывом
    /// (перечитан с диска) - авторы строк заново; закрытый текст забыт.
    pub(super) fn texts_fact(&mut self, fact: &Fact, fx: &mut Fx<Self>) {
        match fact {
            Fact::Opened(doc) => self.text_changed(doc, &[]),
            Fact::Edited { doc, changes } => {
                self.text_changed(doc, changes);
                if changes.is_empty() && !doc.dirty && self.repo {
                    let path = doc.path.clone();
                    // мост: Т13
                    fx.legacy("авторы перечитанного", move |app| {
                        if let Some(index) = app.parts.panes.index_of(&path) {
                            app.ask_blame(index);
                        }
                    });
                }
            }
            Fact::Resynced(state) => {
                let (gone, fresh) = follow::resync(&mut self.docs, state);
                for path in gone {
                    self.forget_lines(&path);
                    fx.redraw();
                }
                for (doc, _) in fresh {
                    self.text_changed(doc, &[]);
                }
            }
            Fact::Closed { path, .. } => {
                self.forget_lines(path);
                fx.redraw();
            }
            Fact::Saved { path, clean, .. } => follow::saved(&mut self.docs, path, *clean),
            _ => {}
        }
    }

    /// Текст `doc` открыт или сменился правками `changes`: строки едут за правками.
    fn text_changed(&mut self, doc: &Doc, changes: &[pepe_core::Change]) {
        let held = follow::keep(&mut self.docs, doc, changes);
        if ViewKind::of(&doc.path).edits_text() {
            self.lines.entry(doc.path.clone()).or_default().follow(held);
        }
    }
}

/// Авторы строк показанного файла для колонки авторов: она включена и показан текст файла
/// из репозитория. Строки, вставленные после записи, без автора.
pub(crate) fn authors(vcs: &Vcs, shown: Option<&Editor>) -> Option<Arc<git::Blames>> {
    if !vcs.blaming() {
        return None;
    }
    let editor = shown?;
    // У файла вне репозитория авторов нет: колонка для него не нужна.
    let blames = vcs.lines.get(editor.buffer().path())?.blame.as_ref()?;

    (!blames.is_empty()).then(|| blames.clone())
}

/// Подпись строки под курсором показанного файла: кто и когда менял её последним.
pub(crate) fn note(vcs: &Vcs, shown: Option<&Editor>) -> Option<(usize, String)> {
    let editor = shown?;
    let line = editor.cursor().line;
    let blames = vcs.lines.get(editor.buffer().path())?.blame.as_ref()?;
    let blame = blames.get(line)?.as_ref()?;
    let date = git::date(blame.time);

    Some((
        line,
        format!("{}, {date} · {}", blame.author, blame.summary),
    ))
}

/// Строки показанного файла, изменённые от ревизии просмотра.
pub(crate) fn changed(vcs: &Vcs, shown: Option<&Editor>) -> Arc<Vec<usize>> {
    let parsed = shown.and_then(|editor| vcs.lines.get(editor.buffer().path()));

    parsed.map_or_else(Arc::default, |parsed| Arc::clone(&parsed.changes))
}

/// Нужны ли авторы строк показанной вкладке: показан файл, о котором их ещё не знают.
pub(crate) fn blame_missing(vcs: &Vcs, shown: Option<&Editor>) -> bool {
    let shown = shown.map(|editor| editor.buffer().path());

    shown.is_some_and(|path| (vcs.lines.get(path)).is_none_or(|parsed| parsed.blame.is_none()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_lines_and_authors_below_an_inserted_line_follow_their_text() {
        let source = "<?php\ninterface A\n{\n    function a();\n}\n";
        let (mut app, _events) = crate::app::tests::with_tab("marks.php", source);
        crate::app::tests::opened(&mut app, 0);
        let path = crate::app::tests::tab(&app, 0).buffer().path().to_owned();
        let blame = Arc::new(git::Blame {
            author: "А".into(),
            time: 0,
            summary: String::new(),
            label: "А".into(),
        });
        let known = app.parts.review.lines.entry(path).or_default();
        known.changes = Arc::new(vec![3]);
        known.blame = Some(Arc::new(vec![None, None, None, Some(blame), None]));
        app.parts.review.set_blaming(true);
        crate::app::tests::insert_line(&mut app);

        let decor = app.decor(crate::app::tests::tab(&app, 0));
        assert_eq!(*decor.changed, vec![4]);
        let authors = authors(&app.parts.review, app.parts.texts.shown())
            .expect("авторы сдвинуты, а не сняты");
        assert!(authors[4].is_some() && authors[3].is_none() && authors.len() == 7);
    }
}
