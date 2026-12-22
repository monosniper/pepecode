//! Авторы строк и изменённые строки текстов: вопросы git, сдвиг за правками, переход по ним.

use std::{path::PathBuf, sync::Arc};

use pepe_core::TextPosition;
use pepe_lib::vcs::{branch_review::GIT_NETWORK_TIMEOUT, git};
use pepe_ui::{
    draw::TextDecorations,
    text::{UiText, t},
};

use super::{BLAME, DIFF, LineInfo, Review, Vcs, git_output, msg::VcsMsg, output_or_empty};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader,
        work::{Answer, DependsOn, Query, RequestSlot, WorkQueue},
    },
    panes::view::ShownFiles,
    status::msg::StatusMsg,
    system::GitOutput,
    texts::{
        msg::{JumpCause, JumpTarget, TextsMsg},
        view::{Caret, Decorations, Journal, Text},
    },
};

impl ComputeView<Decorations> for LineInfo {
    /// Подпись строки курсора и изменённые строки - у показанного текста.
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> TextDecorations {
        let shown = views
            .read::<ShownFiles>(&())
            .and_then(|shown| shown.active());
        if shown != Some(path) {
            return TextDecorations::default();
        }
        let line = views.read::<Caret>(path).map(|caret| caret.position.line);
        let blame = self.blame.as_ref().zip(line);
        let note = blame.and_then(|(blames, line)| {
            let blame = blames.get(line)?.as_ref()?;
            let date = git::date(blame.time);

            Some((
                line,
                format!("{}, {date} · {}", blame.author, blame.summary),
            ))
        });

        TextDecorations {
            line_end_note: note,
            changed_lines: Arc::clone(&self.changes),
            ..TextDecorations::default()
        }
    }
}

/// Авторы строк.
impl Vcs {
    pub(super) fn shown(cx: &Cx<Self>) -> Option<PathBuf> {
        cx.read::<ShownFiles>(&())?.active().cloned()
    }

    /// Показанному тексту без авторов строк они нужны.
    pub(super) fn blame_shown(&mut self, cx: &mut Cx<Self>) {
        let Some(path) = Self::shown(cx) else {
            return;
        };
        if self
            .lines
            .get(&path)
            .is_none_or(|lines| lines.blame.is_none())
        {
            self.ask_blame(&path, cx);
        }
    }

    /// Авторы строк текста `path` заново: показанный - вопрос git, скрытый - прежние забыты до
    /// показа. О тексте с правками git не спрашивают: он знает только записанный.
    fn ask_blame(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            return;
        };
        if !self.local_branches.has_repo || !text.supported || text.dirty {
            return;
        }
        let revision = text.revision();
        if Self::shown(cx).as_ref() != Some(path) {
            if let Some(lines) = self.lines.get_mut(path, cx) {
                lines.blame = None;
            }
            return;
        }
        let file = path.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else {
                return GitOutput(Some(String::new()));
            };
            let name = name.to_string_lossy();

            git_output(system, dir, &["blame", "--porcelain", "--", &name])
        });
        let query = query.cached_for(DependsOn::File(path.clone()), BLAME.into());
        let path = path.clone();
        cx.query(
            query.in_slot(RequestSlot::for_file(BLAME, &path)),
            move |answer| VcsMsg::Blamed {
                path: path.clone(),
                revision,
                answer,
            },
        );
    }

    /// Ответ git о строках текста `revision`: сдвинут вслед за правками с тех пор.
    pub(super) fn blamed(
        &mut self,
        path: PathBuf,
        revision: u64,
        answer: Answer<GitOutput>,
        cx: &mut Cx<Self>,
    ) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        let Some(edits) = cx
            .read::<Journal>(&path)
            .and_then(|it| it.changes_since(revision))
        else {
            return;
        };
        let blames = git::blame(&output_or_empty(answer));
        // Без записанных строк (файл вне репозитория) авторов нет.
        let blames = match blames.iter().any(Option::is_some) {
            true => blames,
            false => Vec::new(),
        };
        let (now, loaded, count) = (text.revision(), text.loaded, text.snapshot.line_count());
        let changes = self.lines.get(&path).map(|it| Arc::clone(&it.changes));
        let mut lines = LineInfo {
            revision: now,
            loaded,
            blame: Some(Arc::new(blames)),
            changes: changes.unwrap_or_default(),
        };
        // Изменённые строки уже о нынешней ревизии: сдвигаются только авторы.
        let mut kept = Arc::default();
        git::shift(&mut kept, &mut lines.blame, &edits, count);
        self.lines.insert(path, lines, cx);
    }

    /// Текст сменился, появился или закрыт: сведения сдвигаются за правками; перечитанный с диска -
    /// авторы заново.
    pub(super) fn follow(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            self.lines.remove(path, cx);
            self.diffed.remove(path);
            return;
        };
        let (revision, loaded, count) = (text.revision(), text.loaded, text.snapshot.line_count());
        let Some(known) = self.lines.get(path) else {
            return self.diff(path, cx);
        };
        if known.loaded != loaded {
            self.lines.remove(path, cx);
            self.diffed.remove(path);
            self.diff(path, cx);
            return self.ask_blame(path, cx);
        }
        if known.revision == revision {
            return;
        }
        let edits = cx
            .read::<Journal>(path)
            .and_then(|it| it.changes_since(known.revision));
        let Some(lines) = self.lines.get_mut(path, cx) else {
            return;
        };
        lines.revision = revision;
        match edits {
            Some(edits) => git::shift(&mut lines.changes, &mut lines.blame, &edits, count),
            // Журнал той ревизии не помнит: авторов ждут свежих.
            None => lines.blame = None,
        }
    }

    /// Строки текста `path`, изменённые от ревизии просмотра: спрашиваются раз на открытие.
    fn diff(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(Review { base, .. }) = &self.review else {
            return;
        };
        let Some(text) = cx.read::<Text>(path) else {
            return;
        };
        if !self.diffed.insert(path.clone()) {
            return;
        }
        let (file, base, revision) = (path.clone(), base.clone(), text.revision());
        let query = Query::new(WorkQueue::Git, move |system| {
            let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else {
                return GitOutput(Some(String::new()));
            };
            let name = name.to_string_lossy();
            // Рабочий каталог просмотра - частичный клон: содержимое git дочитывает с сервера.
            let diff = ["diff", "-U0", &base, "HEAD", "--", &name];

            GitOutput(Some(
                system
                    .git(dir, &diff, GIT_NETWORK_TIMEOUT)
                    .unwrap_or_default(),
            ))
        });
        let question = format!("diff {}", self.review.as_ref().map_or("", |it| &it.base));
        let query = query.cached_for(DependsOn::File(path.clone()), question);
        let path = path.clone();
        cx.query(
            query.in_slot(RequestSlot::for_file(DIFF, &path)),
            move |answer| VcsMsg::Diffed {
                path: path.clone(),
                revision,
                answer,
            },
        );
    }

    /// Строки, изменённые от ревизии просмотра, о тексте `revision`; курсор только что открытого и
    /// показанного текста встаёт на первую из них.
    pub(super) fn diffed(
        &mut self,
        path: PathBuf,
        revision: u64,
        answer: Answer<GitOutput>,
        cx: &mut Cx<Self>,
    ) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        let Some(edits) = cx
            .read::<Journal>(&path)
            .and_then(|it| it.changes_since(revision))
        else {
            return;
        };
        let (now, loaded, count) = (text.revision(), text.loaded, text.snapshot.line_count());
        let mut changes = Arc::new(git::changed(&output_or_empty(answer)));
        git::shift(&mut changes, &mut None, &edits, count);
        let start = TextPosition { line: 0, column: 0 };
        let fresh = Self::shown(cx).as_ref() == Some(&path)
            && cx
                .read::<Caret>(&path)
                .is_some_and(|caret| caret.position == start);
        let first = changes.first().copied().filter(|_| fresh);
        match self.lines.get_mut(&path, cx) {
            Some(lines) => lines.changes = changes,
            None => {
                let lines = LineInfo {
                    revision: now,
                    loaded,
                    blame: None,
                    changes,
                };
                self.lines.insert(path.clone(), lines, cx);
            }
        }
        if let Some(line) = first {
            let at = JumpTarget {
                at: TextPosition { line, column: 0 },
                end: None,
                center: false,
                utf16: false,
            };
            cx.send(TextsMsg::MoveCaret {
                path,
                at,
                cause: JumpCause::NoHistory,
            });
        }
    }

    /// F7, Shift+F7: курсор к началу следующего (`step` 1) или прошлого изменённого места
    /// показанного текста, по кругу.
    pub(super) fn jump(&mut self, step: isize, cx: &mut Cx<Self>) {
        let Some(path) = Self::shown(cx) else {
            return;
        };
        let changes = self.lines.get(&path).map(|it| Arc::clone(&it.changes));
        let line = cx
            .read::<Caret>(&path)
            .map_or(0, |caret| caret.position.line);
        match git::next_change(&changes.unwrap_or_default(), line, step) {
            Some(line) => {
                let at = JumpTarget {
                    at: TextPosition { line, column: 0 },
                    end: None,
                    center: true,
                    utf16: false,
                };
                cx.send(TextsMsg::MoveCaret {
                    path,
                    at,
                    cause: JumpCause::Jump,
                });
            }
            None => cx.send(StatusMsg::Show(t(UiText::NoChangedLines).into())),
        }
    }

    /// Записан текст `path`: ответы о нём устарели, авторы заново.
    pub(super) fn written(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        self.outdate(std::slice::from_ref(path), false, cx);
        self.ask_blame(path, cx);
    }
}
