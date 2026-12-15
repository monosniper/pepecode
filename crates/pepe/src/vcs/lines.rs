//! Сведения git о тексте файла: авторы строк и строки, изменённые от ревизии просмотра, у
//! копий открытых текстов; сдвигаются вслед за правками до нового ответа. Факты о текстах,
//! показанном и курсоре; F7 по изменённым местам.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::Cursor;

use crate::{
    app::{Fact, Fx, Keep, Reply},
    chrome::notice::msg::NoticeMsg,
    editor::texts::msg::{Doc, Held, TextsMsg},
    infra::{answers::Key, process::LOCAL},
    lang::syntax::follow::{self, moved_line},
    text::{Text, t},
    vcs::{
        Lines, Vcs,
        msg::{VcsEvent, VcsMsg},
    },
    viewers::ViewKind,
};
use pepe_lib::vcs::git;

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
    /// Факты о текстах, показанном и курсоре: копии, авторы и изменённые строки едут за
    /// правками; записанный или перечитанный текст - авторы заново.
    pub(super) fn texts_fact(&mut self, fact: &Fact, fx: &mut Fx<Self>) {
        match fact {
            Fact::Opened(doc) => {
                self.text_changed(doc, &[]);
                self.diff(doc.path.clone(), fx);
            }
            Fact::Edited { doc, changes } => {
                let new = !self.docs.contains_key(&doc.path);
                self.text_changed(doc, changes);
                if new {
                    self.diff(doc.path.clone(), fx);
                }
                // Разрыв без правок (перечитан с диска, переехал) - авторы заново.
                if changes.is_empty() && !doc.dirty {
                    self.ask_blame(&doc.path, fx);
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
                if let Some(caret) = &state.caret {
                    self.caret = Some((caret.path.clone(), caret.caret));
                }
            }
            Fact::Closed { path, .. } => {
                self.forget_lines(path);
                fx.redraw();
            }
            // Авторы и изменения нового пути - по разрыву `Edited`.
            Fact::Moved(old, _) => {
                for path in crate::infra::util::under(self.docs.keys(), old) {
                    self.forget_lines(&path);
                }
            }
            Fact::Saved { path, clean, .. } => {
                follow::saved(&mut self.docs, path, *clean);
                self.stale(Some(std::slice::from_ref(path)));
                self.status_soon();
                if *clean {
                    self.ask_blame(path, fx);
                }
            }
            Fact::Shown { path, .. } => {
                self.shown.clone_from(path);
                self.blame_shown(fx);
            }
            Fact::Caret(caret) if !caret.peek => {
                self.caret = Some((caret.path.clone(), caret.caret));
            }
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

    /// Вкладки файла `path` больше нет: копия и сведения git о его тексте забываются.
    fn forget_lines(&mut self, path: &Path) {
        self.docs.remove(path);
        self.lines.remove(path);
    }

    /// Показанному тексту без авторов строк они нужны.
    pub(super) fn blame_shown(&mut self, fx: &mut Fx<Self>) {
        let Some(path) = self.shown.clone() else {
            return;
        };
        if (self.lines.get(&path)).is_none_or(|known| known.blame.is_none()) {
            self.ask_blame(&path, fx);
        }
    }

    /// Авторы строк текста `path` заново: показанный - вопрос git, скрытый - прежние забыты до
    /// показа. О тексте с правками git не спрашивают: он знает только записанный; без
    /// репозитория спрашивать некого.
    fn ask_blame(&mut self, path: &Path, fx: &mut Fx<Self>) {
        let Some(held) = self.docs.get(path) else {
            return;
        };
        if !self.repo || !held.doc.supported || held.doc.dirty {
            return;
        }
        let revision = held.doc.revision;
        self.blame_question += 1;
        let asked = self.blame_question;
        let shown = self.shown.as_deref() == Some(path);
        let known = self.lines.entry(path.to_owned()).or_default();
        (known.blame_asked, known.blame_text) = (asked, revision);
        if !shown {
            known.blame = None;
            return;
        }
        let path = path.to_owned();
        let key = Key::file(path.clone(), "blame".into());
        let answers = self.answers.clone();
        let lost = VcsMsg::Done(VcsEvent::BlameReady(path.clone(), asked, Vec::new()));
        let job = move |reply: Reply<Vcs>| {
            // Файл вне репозитория - пустой ответ: авторов у его строк нет.
            let fetch = || git::about(&path, &["blame", "--porcelain", "--"], LOCAL);
            answers.answer(
                key,
                || Some(fetch().unwrap_or_default()),
                |blamed| {
                    let blamed = VcsEvent::BlameReady(path.clone(), asked, git::blame(&blamed));
                    reply.send(VcsMsg::Done(blamed));
                },
            );
            reply.end();
        };
        fx.stream("авторы строк", job, lost, Keep::Detach);
    }

    /// Ответ git о строках открытого файла `path` на вопрос номер `asked`; ответ на прежний
    /// вопрос отбрасывается, ответ о тексте до правок сдвигается вслед за ними по копии текста.
    /// `true` - авторы сменились.
    pub(super) fn blamed(&mut self, path: &Path, asked: u64, lines: git::Blames) -> bool {
        let Some(held) = self.docs.get(path) else {
            return false;
        };
        let known = self.lines.entry(path.to_owned()).or_default();
        if known.blame_asked != asked {
            return false;
        }
        // Без записанных строк (файл вне репозитория) авторов нет: пустой список проверяется
        // в каждом кадре без прохода по строкам.
        let recorded = lines.iter().any(Option::is_some);
        let mut fresh = Lines {
            blame: Some(Arc::new(if recorded { lines } else { Vec::new() })),
            at: Some(known.blame_text),
            ..Lines::default()
        };
        fresh.follow(held);
        known.blame = fresh.blame;

        true
    }

    /// Строки открытого файла `path`, изменённые от ревизии просмотра; курсор только что
    /// открытого и показанного файла встаёт на первую из них.
    pub(super) fn review_lines(&mut self, path: PathBuf, lines: Vec<usize>, fx: &mut Fx<Self>) {
        let Some(revision) = self.docs.get(&path).map(|held| held.doc.revision) else {
            return;
        };
        let start = Cursor { line: 0, column: 0 };
        let fresh = self.shown.as_ref() == Some(&path)
            && self.caret.as_ref() == Some(&(path.clone(), start));
        let first = lines
            .first()
            .copied()
            .filter(|_| fresh && self.base.is_some());
        self.lines.entry(path.clone()).or_default().changes = Arc::new(lines);
        match first {
            Some(line) => fx.to(TextsMsg::Select {
                path,
                revision,
                from: Cursor { line, column: 0 },
                to: None,
                center: false,
                record: false,
                row: None,
            }),
            None => fx.redraw(),
        }
    }

    /// F7 и Shift+F7: курсор к началу следующего (`step` 1) или предыдущего (-1) изменённого
    /// места показанного файла, по кругу.
    pub(super) fn jump(&mut self, step: isize, fx: &mut Fx<Self>) {
        let Some(path) = self.shown.clone() else {
            return;
        };
        let Some(revision) = self.docs.get(&path).map(|held| held.doc.revision) else {
            return;
        };
        let changed =
            (self.lines.get(&path)).map_or_else(Arc::default, |known| known.changes.clone());
        let line = (self.caret.as_ref())
            .filter(|(at, _)| *at == path)
            .map_or(0, |(_, caret)| caret.line);
        match git::next_change(&changed, line, step) {
            Some(line) => fx.to(TextsMsg::Select {
                path,
                revision,
                from: Cursor { line, column: 0 },
                to: None,
                center: true,
                record: true,
                row: None,
            }),
            None => fx.to(NoticeMsg::Show(t(Text::NoChangedLines).into())),
        }
    }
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
        app.send(VcsMsg::ToggleBlame);
        let blames = vec![None, None, None, Some(blame), None];
        app.send(VcsMsg::Done(VcsEvent::BlameReady(path.clone(), 0, blames)));
        app.send(VcsMsg::Done(VcsEvent::ReviewChangedLines(path, vec![3])));
        crate::app::tests::insert_line(&mut app);

        let decor = app.decor(crate::app::tests::tab(&app, 0));
        assert_eq!(*decor.changed, vec![4]);
        let authors = crate::app::tests::review(&app)
            .authors(app.parts.texts.shown())
            .expect("авторы сдвинуты, а не сняты");
        assert!(authors[4].is_some() && authors[3].is_none() && authors.len() == 7);
    }
}
