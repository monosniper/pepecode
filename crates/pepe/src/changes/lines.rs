//! Изменения открытых текстов от записанной в git версии. Прежний текст читается один раз на
//! коммит, сравнение идёт в фоне, а пока его нет, известные изменения сдвигаются за правками.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{
    Buffer, FileEncoding, Gap, Snapshot, TAB_WIDTH, TextPosition,
    diff::{self, LineChange},
};
use pepe_lib::vcs::{objects::Object, submodules};
use pepe_ui::{
    draw::{LineFill, TextDecorations, parts::ChangeCardLayout},
    text::{Phrase, UiText, shown, t},
};

use super::{
    Changes,
    inline::Inline,
    msg::{ChangesMsg, OldText},
};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    panes::view::ShownFiles,
    status::msg::StatusMsg,
    system::GitOutput,
    texts::{
        msg::{JumpCause, JumpTarget, TextsMsg},
        view::{Caret, Decorations, Journal, LineGaps, LineGapsView, Text},
    },
    vcs::view::{
        CommittedBlames, CommittedFile, ComparedCommit, OpenedRequest, compared_commit_of,
    },
};

const OLD_TEXT: &str = "old text";
const COMPARISON: &str = "comparison";
const OLD_BLAMES: &str = "old blame";

/// Изменения одного открытого текста.
pub(super) struct TextChanges {
    /// Как прежний текст назван у git и в какой кодировке он прочитан.
    source: (String, FileEncoding),
    /// `None` - git ещё не ответил.
    pub(super) old: Option<OldText>,
    /// Добавлен ли в индекс файл, которого в коммите нет: только тогда он весь отмечен новым.
    is_tracked: bool,
    /// Ревизия, до которой сдвинуты изменения, и ревизия, с которой текст загружен с диска.
    revision: u64,
    history_start: u64,
    pub(super) changes: Arc<Vec<LineChange>>,
    /// Прежний текст, с которым они найдены: `old` мог уже смениться.
    pub(super) compared_old: Option<Snapshot>,
    /// Изменения ещё ни разу не приходили.
    pub(super) is_first: bool,
    /// Перед какой строкой раздвинут текст под окошко изменения и сколько в окошке прежних строк.
    pub(super) card: Option<(usize, usize)>,
    /// Сравнение, показанное прямо в тексте: только у запроса на слияние.
    pub(super) inline: Option<Inline>,
    /// Авторы строк прежнего текста: нужны только сравнению прямо в тексте.
    pub(super) old_blames: CommittedBlames,
}

impl TextChanges {
    /// Файл прежнего текста, с которым найдены изменения; `None` - прежний текст вот-вот сменится.
    fn compared_file(&self, toplevel: PathBuf) -> Option<CommittedFile> {
        let is_same_old = match (&self.old, &self.compared_old) {
            (Some(OldText::Known(old)), Some(compared_old)) => {
                old.revision() == compared_old.revision()
            }
            _ => false,
        };
        let (commit, name) = self.source.0.split_once(':').filter(|_| is_same_old)?;

        Some(CommittedFile {
            toplevel,
            commit: commit.to_owned(),
            name: name.to_owned(),
        })
    }
}

impl ComputeView<LineGaps> for TextChanges {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> LineGapsView {
        let gap = self.card.map(|(next_line, line_count)| Gap {
            next_line,
            rows: ChangeCardLayout::rows(views.style(), line_count),
        });

        if let Some(inline) = &self.inline {
            let text = views.read::<Text>(path);
            let tab_width = text.map_or(TAB_WIDTH, |text| text.indentation.tab_width);

            return LineGapsView {
                revision: self.revision,
                gaps: inline.gaps(),
                is_revealed: false,
                folds: inline.diff.folds.clone(),
                old_line_count: Some(inline.diff.old.line_count()),
                columns: inline.diff.removed_columns(tab_width),
            };
        }

        LineGapsView {
            revision: self.revision,
            gaps: gap.into_iter().collect(),
            is_revealed: true,
            ..LineGapsView::default()
        }
    }
}

impl ComputeView<Decorations> for TextChanges {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> TextDecorations {
        if let Some(inline) = &self.inline {
            let added_lines = inline
                .diff
                .changes
                .iter()
                .filter(|change| !change.new.is_empty());
            let added_lines = added_lines.map(|change| (change.new.clone(), LineFill::Added));

            return TextDecorations {
                inline_diff: Some(Arc::clone(&inline.diff)),
                line_fills: Arc::new(added_lines.collect()),
                ..TextDecorations::default()
            };
        }

        TextDecorations {
            line_changes: Arc::clone(&self.changes),
            ..TextDecorations::default()
        }
    }
}

impl Changes {
    /// Тексты могли смениться все разом: другой коммит, другие состояния файлов.
    pub(super) fn sync_texts(&mut self, cx: &mut Cx<Self>) {
        let shown_files = cx.read::<ShownFiles>(&()).into_iter();
        let shown_paths: Vec<PathBuf> = shown_files
            .flat_map(|shown_files| shown_files.paths().cloned())
            .collect();
        for path in self.texts.ids().into_iter().chain(shown_paths) {
            self.sync_text(&path, cx);
        }
    }

    /// Текст появился, сменился или закрыт. О тексте, который ещё не показывали, git не
    /// спрашивают.
    pub(super) fn text_changed(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let is_shown = || {
            (cx.read::<ShownFiles>(&()))
                .is_some_and(|shown_files| shown_files.paths().any(|it| it == path))
        };
        if self.texts.get(path).is_some() || is_shown() {
            self.sync_text(path, cx);
        }
    }

    /// Как git назовёт прежний текст файла и есть ли файл в индексе; `None` - файл не из этой
    /// рабочей копии. Файл подмодуля принадлежит его репозиторию.
    fn old_text_name(&self, path: &Path, cx: &Cx<Self>) -> Option<(String, bool)> {
        let views = cx.views();
        let compared_commit = compared_commit_of(path, &views)?;
        let name = path.strip_prefix(&compared_commit.toplevel).ok()?;
        if name.starts_with(".git") {
            return None;
        }
        let name = name.to_str()?;
        let repository = self.repository.as_ref();
        let submodule = repository.and_then(|it| submodules::containing(&it.submodules, path));
        let entries = match submodule {
            Some(submodule) => submodule.entries(),
            None => repository.map_or(&[][..], |it| &it.entries[..]),
        };
        let entry = entries.iter().find(|entry| entry.path == name);
        // У переименованного файла прежний текст лежит под прежним именем.
        let old_name = (entry.and_then(|entry| entry.original.as_deref())).unwrap_or(name);
        let is_tracked =
            compared_commit.is_review || entry.is_some_and(|entry| entry.staged.is_some());

        Some((format!("{}:{old_name}", compared_commit.commit), is_tracked))
    }

    fn sync_text(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let text = cx.read::<Text>(path).filter(|text| text.is_supported);
        let Some((text, (name, is_tracked))) = text.zip(self.old_text_name(path, cx)) else {
            self.texts.remove(path, cx);
            self.sync_inline(path, cx);
            return self.sync_card(path, cx);
        };
        let source = (name, text.snapshot.encoding());
        let (revision, history_start, line_count) = (
            text.revision(),
            text.history_start,
            text.snapshot.line_count(),
        );
        let Some(known_text) = self.texts.get(path) else {
            let changes = TextChanges {
                source,
                old: None,
                is_tracked,
                revision,
                history_start,
                changes: Arc::default(),
                compared_old: None,
                is_first: true,
                card: None,
                inline: None,
                old_blames: CommittedBlames::default(),
            };
            self.texts.insert(path.clone(), changes, cx);

            return self.ask_old_text(path, cx);
        };
        let has_new_source = known_text.source != source;
        let is_same_text = known_text.revision == revision;
        if !has_new_source && is_same_text && known_text.is_tracked == is_tracked {
            return;
        }
        let edits = (known_text.history_start == history_start)
            .then(|| cx.read::<Journal>(path)?.changes_since(known_text.revision))
            .flatten();
        let shifted_changes = match &edits {
            Some(edits) if edits.is_empty() || known_text.changes.is_empty() => None,
            Some(edits) => Some(diff::shift_changes(&known_text.changes, edits)),
            // Текст перечитан с диска: где теперь прежние изменения, неизвестно.
            None => {
                let is_inside = |change: &&LineChange| change.new.end <= line_count;

                Some(
                    known_text
                        .changes
                        .iter()
                        .filter(is_inside)
                        .cloned()
                        .collect(),
                )
            }
        };
        let is_old_text_known = known_text.old.is_some() && !has_new_source;
        if let Some(changes) = self.texts.get_mut(path, cx) {
            (changes.revision, changes.history_start) = (revision, history_start);
            (changes.source, changes.is_tracked) = (source, is_tracked);
            if let Some(shifted_changes) = shifted_changes {
                changes.changes = Arc::new(shifted_changes);
            }
        }
        match is_old_text_known {
            true => self.compare(path, cx),
            false => self.ask_old_text(path, cx),
        }
        self.sync_inline(path, cx);
        self.sync_card(path, cx);
    }

    fn ask_old_text(&self, path: &PathBuf, cx: &mut Cx<Self>) {
        let (Some(changes), Some(compared_commit)) =
            (self.texts.get(path), compared_commit_of(path, &cx.views()))
        else {
            return;
        };
        let (toplevel, source) = (compared_commit.toplevel, changes.source.clone());
        let file = path.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            let (name, encoding) = source;

            Ok(match system.git_object(&toplevel, &name)? {
                Object::Bytes(bytes) => {
                    let buffer = Buffer::decoded(&file, &bytes, Some(encoding));

                    match buffer.is_supported() {
                        true => OldText::Known(buffer.snapshot()),
                        false => OldText::Unreadable,
                    }
                }
                Object::Missing => OldText::Missing,
                Object::TooLarge => OldText::Unreadable,
            })
        });
        let (path, source) = (path.clone(), changes.source.0.clone());
        let slot = RequestSlot::for_file(OLD_TEXT, &path);
        cx.query(query.in_slot(slot), move |answer| ChangesMsg::OldText {
            path: path.clone(),
            source: source.clone(),
            answer,
        });
    }

    pub(super) fn old_text_received(
        &mut self,
        path: PathBuf,
        source: String,
        answer: Answer<Result<OldText, String>>,
        cx: &mut Cx<Self>,
    ) {
        let is_wanted = (self.texts.get(&path)).is_some_and(|it| it.source.0 == source);
        if !is_wanted {
            return;
        }
        match answer {
            Answer::Cached(Ok(old)) | Answer::Fresh(Ok(old)) => {
                if let Some(changes) = self.texts.get_mut(&path, cx) {
                    changes.old = Some(old);
                }
                self.compare(&path, cx);
            }
            Answer::Cached(Err(_)) | Answer::Fresh(Err(_)) | Answer::Failed => {
                // Вопрос повторится, когда текст сменится или откроется снова.
                self.texts.remove(&path, cx);
                self.sync_inline(&path, cx);
                self.sync_card(&path, cx);
                let message = Phrase::ChangedLinesUnknown(shown(path.display())).to_string();
                cx.send(StatusMsg::Fail(message));
            }
        }
    }

    /// Сравнивает текст с прежним в фоне.
    fn compare(&self, path: &PathBuf, cx: &mut Cx<Self>) {
        let (Some(changes), Some(text)) = (self.texts.get(path), cx.read::<Text>(path)) else {
            return;
        };
        let old = match &changes.old {
            Some(OldText::Known(old)) => old.clone(),
            Some(OldText::Missing) if changes.is_tracked => Buffer::empty(path).snapshot(),
            _ => return self.nothing_to_compare(path, cx),
        };
        let (new, revision) = (text.snapshot.clone(), text.revision());
        let compared_old = old.clone();
        let query = Query::new(WorkQueue::Highlight, move |_| {
            diff::line_changes(&old, &new)
        });
        let path = path.clone();
        let slot = RequestSlot::for_file(COMPARISON, &path);
        cx.query(query.in_slot(slot), move |answer| ChangesMsg::Compared {
            path: path.clone(),
            revision,
            old: compared_old.clone(),
            answer,
        });
    }

    /// Спрашивает авторов строк, которые удалил запрос на слияние: один раз на прежний текст.
    pub(super) fn ask_old_blames(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let compared_commit = compared_commit_of(path, &cx.views()).filter(|it| it.is_review);
        let Some((known_text, compared_commit)) = self.texts.get(path).zip(compared_commit) else {
            return;
        };
        let has_removed_lines = known_text.changes.iter().any(|it| !it.old.is_empty());
        let file = known_text.compared_file(compared_commit.toplevel);
        let Some(file) = file.filter(|_| has_removed_lines) else {
            return;
        };
        if known_text.old_blames.is_of(Some(&file)) {
            return;
        }
        let old_blames = CommittedBlames::of(Some(file.clone()));
        let query = old_blames.query();
        if let Some(known_text) = self.texts.get_mut(path, cx) {
            known_text.old_blames = old_blames;
        }
        if let Some(query) = query {
            let slot = RequestSlot::for_file(OLD_BLAMES, path);
            let path = path.clone();
            cx.query(query.in_slot(slot), move |answer| {
                ChangesMsg::OldBlamed(path.clone(), file.clone(), answer)
            });
        }
    }

    pub(super) fn old_blames_received(
        &mut self,
        path: &PathBuf,
        file: &CommittedFile,
        answer: Answer<GitOutput>,
        cx: &mut Cx<Self>,
    ) {
        let known_text = self.texts.get(path);
        let old_blames = known_text.and_then(|it| it.old_blames.answered(file, answer));
        if let Some((known_text, old_blames)) = self.texts.get_mut(path, cx).zip(old_blames) {
            known_text.old_blames = old_blames;
            self.sync_inline(path, cx);
        }
    }

    /// После сброса ответы, которых ждали, не придут: авторы спрашиваются заново.
    pub(super) fn ask_lost_blames(&mut self, cx: &mut Cx<Self>) {
        for path in self.texts.ids() {
            if let Some(known_text) = self.texts.get_mut(&path, cx)
                && known_text.old_blames.blames().is_none()
            {
                known_text.old_blames = CommittedBlames::default();
            }
            self.ask_old_blames(&path, cx);
        }
    }

    fn nothing_to_compare(&self, path: &PathBuf, cx: &mut Cx<Self>) {
        let revision = cx.read::<Text>(path).map_or(0, |text| text.revision());
        cx.send(ChangesMsg::Compared {
            path: path.clone(),
            revision,
            old: Buffer::empty(path).snapshot(),
            answer: Answer::Fresh(Vec::new()),
        });
    }

    /// Пришли изменения текста `revision`: они сдвигаются за правками, сделанными с тех пор.
    pub(super) fn store_changes(
        &mut self,
        path: PathBuf,
        (revision, old): (u64, Snapshot),
        answer: Answer<Vec<LineChange>>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Cached(line_changes) | Answer::Fresh(line_changes)) = answer else {
            return;
        };
        let edits = (cx.read::<Journal>(&path)).and_then(|it| it.changes_since(revision));
        let Some(known_text) = self.texts.get(&path) else {
            return;
        };
        let Some(edits) = edits else {
            // Пока шло сравнение, текст перечитали с диска.
            return self.compare(&path, cx);
        };
        let line_changes = diff::shift_changes(&line_changes, &edits);
        let is_first = known_text.is_first;
        let is_same_old = known_text
            .compared_old
            .as_ref()
            .is_some_and(|it| it.revision() == old.revision());
        if (is_first || !is_same_old || *known_text.changes != line_changes)
            && let Some(changes) = self.texts.get_mut(&path, cx)
        {
            (changes.changes, changes.is_first) = (Arc::new(line_changes), false);
            changes.compared_old = Some(old);
        }
        self.sync_inline(&path, cx);
        self.sync_card(&path, cx);
        if is_first && self.arriving_step.is_none() {
            self.show_first_change(&path, cx);
        }
        self.finish_jump(cx);
    }

    /// У запроса на слияние курсор показанного файла, если его ещё не двигали, переходит на первое
    /// изменение.
    fn show_first_change(&self, path: &PathBuf, cx: &mut Cx<Self>) {
        let start = TextPosition { line: 0, column: 0 };
        let is_review = (cx.read::<ComparedCommit>(&())).is_some_and(|it| it.is_review);
        let is_shown = Self::shown_path(cx).as_ref() == Some(path);
        let is_untouched = (cx.read::<Caret>(path)).is_some_and(|caret| caret.position == start);
        let first = self.texts.get(path).and_then(|it| it.changes.first());
        let Some(change) = first.filter(|_| is_review && is_shown && is_untouched) else {
            return;
        };
        cx.send(TextsMsg::MoveCaret {
            path: path.clone(),
            at: JumpTarget {
                center: false,
                ..(change.line(), 0).into()
            },
            cause: JumpCause::NoHistory,
        });
    }

    pub(super) fn shown_path(cx: &Cx<Self>) -> Option<PathBuf> {
        cx.read::<ShownFiles>(&())?.active().cloned()
    }

    /// F7 и Shift+F7: ставит курсор на следующее (`step` 1) или прошлое (-1) изменение показанного
    /// текста, по кругу, и открывает его окошко.
    pub(super) fn jump(&mut self, step: isize, cx: &mut Cx<Self>) {
        let Some(path) = Self::shown_path(cx) else {
            return;
        };
        if cx.read::<OpenedRequest>(&()).is_some() {
            return self.jump_in_request(path, step, cx);
        }
        let changes = self.texts.get(&path).map(|it| Arc::clone(&it.changes));
        let changes = changes.unwrap_or_default();
        let line = (cx.read::<Caret>(&path)).map_or(0, |caret| caret.position.line);
        let count = changes.len();
        let index = match self.card.get(&()).filter(|card| card.path == path) {
            Some(card) if count > 0 => {
                Some((card.number as isize + step).rem_euclid(count as isize) as usize)
            }
            _ => diff::next_change(&changes, line, step),
        };
        let Some(index) = index else {
            return cx.send(StatusMsg::Show(t(UiText::NoChangedLines).into()));
        };
        cx.send(TextsMsg::MoveCaret {
            path: path.clone(),
            at: (changes[index].line(), 0).into(),
            cause: JumpCause::Jump,
        });
        self.show_card(path, index, cx);
    }
}
