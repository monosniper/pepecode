//! Авторы строк и изменённые строки: вопросы git о текстах, сдвиг ответов вслед за правками,
//! переход по изменённым строкам.

use std::{path::PathBuf, sync::Arc};

use pepe_core::TextPosition;
use pepe_lib::vcs::{branch_review::GIT_NETWORK_TIMEOUT, git};
use pepe_ui::{
    draw::TextDecorations,
    text::{Phrase, UiText, t},
};

use super::{BLAME, DIFF, LineInfo, Review, Vcs, git_output, msg::VcsMsg, output_or_none};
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
    /// Подпись строки курсора и изменённые строки; только у показанного текста.
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> TextDecorations {
        let active_path = views
            .read::<ShownFiles>(&())
            .and_then(|active_path| active_path.active());
        if active_path != Some(path) {
            return TextDecorations::default();
        }
        let caret_line = views.read::<Caret>(path).map(|caret| caret.position.line);
        let line_blames = self.blame.as_ref().zip(caret_line);
        let note = line_blames.and_then(|(blames, line)| {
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

impl Vcs {
    pub(super) fn shown_path(cx: &Cx<Self>) -> Option<PathBuf> {
        cx.read::<ShownFiles>(&())?.active().cloned()
    }

    /// Спрашивает авторов строк показанного текста, если они ещё не известны.
    pub(super) fn ask_shown_blame(&mut self, cx: &mut Cx<Self>) {
        let Some(path) = Self::shown_path(cx) else {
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

    /// Спрашивает авторов строк показанного текста заново; у скрытого прежние забываются, а новые
    /// понадобятся при показе. О тексте с правками git не спрашивают: он знает только записанный.
    fn ask_blame(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            return;
        };
        if !self.local_branches.has_repo() || !text.supported || text.dirty {
            return;
        }
        let revision = text.revision();
        if Self::shown_path(cx).as_ref() != Some(path) {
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

    /// Пришли авторы строк текста ревизии `revision`: они сдвигаются за правками, сделанными с тех
    /// пор.
    pub(super) fn blame_received(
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
            // Пока git отвечал, текст перечитали с диска.
            return self.ask_blame(&path, cx);
        };
        let blames = git::blame(&output_or_none(answer).unwrap_or_default());
        // Без записанных строк (файл вне репозитория) авторов нет.
        let blames = match blames.iter().any(Option::is_some) {
            true => blames,
            false => Vec::new(),
        };
        let (current_revision, loaded_revision, line_count) =
            (text.revision(), text.loaded, text.snapshot.line_count());
        let changes = self.lines.get(&path).map(|it| Arc::clone(&it.changes));
        let mut lines = LineInfo {
            revision: current_revision,
            loaded_revision,
            blame: Some(Arc::new(blames)),
            changes: changes.unwrap_or_default(),
        };
        // Изменённые строки уже сдвинуты к нынешней ревизии: здесь сдвигаются только авторы.
        let mut unused_changes = Arc::default();
        git::shift(&mut unused_changes, &mut lines.blame, &edits, line_count);
        self.lines.insert(path, lines, cx);
    }

    /// Текст сменился, появился или закрыт. Сведения о строках сдвигаются за правками, а у
    /// перечитанного с диска спрашиваются заново.
    pub(super) fn text_changed(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            self.lines.remove(path, cx);
            self.diff_requested.remove(path);
            return;
        };
        let (revision, loaded_revision, line_count) =
            (text.revision(), text.loaded, text.snapshot.line_count());
        let Some(lines) = self.lines.get(path) else {
            return self.ask_diff(path, cx);
        };
        if lines.loaded_revision != loaded_revision {
            self.lines.remove(path, cx);
            self.diff_requested.remove(path);
            self.ask_diff(path, cx);
            return self.ask_blame(path, cx);
        }
        if lines.revision == revision {
            return;
        }
        let edits = cx
            .read::<Journal>(path)
            .and_then(|it| it.changes_since(lines.revision));
        let Some(lines) = self.lines.get_mut(path, cx) else {
            return;
        };
        lines.revision = revision;
        match edits {
            Some(edits) => git::shift(&mut lines.changes, &mut lines.blame, &edits, line_count),
            // Журнал правок не доходит до той ревизии: авторы придут со свежим ответом.
            None => lines.blame = None,
        }
        // Прошлый вопрос об изменённых строках мог остаться без ответа.
        self.ask_diff(path, cx);
    }

    /// Спрашивает, какие строки текста `path` изменены от ревизии просмотра: один раз на открытие.
    fn ask_diff(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(Review { base, .. }) = &self.review else {
            return;
        };
        let Some(text) = cx.read::<Text>(path) else {
            return;
        };
        // О файле вне рабочего каталога просмотра git ничего не знает.
        if !path.starts_with(&self.root) {
            return;
        }
        if !self.diff_requested.insert(path.clone()) {
            return;
        }
        let (file, base, revision) = (path.clone(), base.clone(), text.revision());
        let query = Query::new(WorkQueue::Git, move |system| {
            let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else {
                return GitOutput(Some(String::new()));
            };
            let name = name.to_string_lossy();
            // Рабочий каталог просмотра - частичный клон: содержимое git дочитывает с сервера.
            // Сравнивается сам файл, а не HEAD: в нём могут быть записанные правки без коммита.
            let arguments = ["diff", "-U0", &base, "--", &name];

            GitOutput(system.git(dir, &arguments, GIT_NETWORK_TIMEOUT).ok())
        });
        let cache_key = format!("diff {}", self.review.as_ref().map_or("", |it| &it.base));
        let query = query.cached_for(DependsOn::File(path.clone()), cache_key);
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

    /// Пришли строки текста `revision`, изменённые от ревизии просмотра. Если текст показан и
    /// курсор ещё в самом начале, он переходит на первую из них.
    pub(super) fn diff_requested(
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
            // Пока git отвечал, текст перечитали с диска.
            self.diff_requested.remove(&path);
            return self.ask_diff(&path, cx);
        };
        let Some(output) = output_or_none(answer) else {
            // Вопрос повторится, когда текст сменится или откроется снова.
            self.diff_requested.remove(&path);
            let message = Phrase::ChangedLinesUnknown(&path.display()).to_string();

            return cx.send(StatusMsg::Fail(message));
        };
        let (current_revision, loaded_revision, line_count) =
            (text.revision(), text.loaded, text.snapshot.line_count());
        let mut changes = Arc::new(git::changed(&output));
        git::shift(&mut changes, &mut None, &edits, line_count);
        let start = TextPosition { line: 0, column: 0 };
        let is_caret_at_start = Self::shown_path(cx).as_ref() == Some(&path)
            && cx
                .read::<Caret>(&path)
                .is_some_and(|caret| caret.position == start);
        let first_change = changes.first().copied().filter(|_| is_caret_at_start);
        match self.lines.get_mut(&path, cx) {
            Some(lines) => lines.changes = changes,
            None => {
                let lines = LineInfo {
                    revision: current_revision,
                    loaded_revision,
                    blame: None,
                    changes,
                };
                self.lines.insert(path.clone(), lines, cx);
            }
        }
        if let Some(line) = first_change {
            let target = JumpTarget {
                at: TextPosition { line, column: 0 },
                end: None,
                center: false,
                utf16: false,
            };
            cx.send(TextsMsg::MoveCaret {
                path,
                at: target,
                cause: JumpCause::NoHistory,
            });
        }
    }

    /// F7 и Shift+F7: ставит курсор в начало следующего (`step` 1) или прошлого (-1) изменённого
    /// места показанного текста, по кругу.
    pub(super) fn jump(&mut self, step: isize, cx: &mut Cx<Self>) {
        let Some(path) = Self::shown_path(cx) else {
            return;
        };
        let changes = self.lines.get(&path).map(|it| Arc::clone(&it.changes));
        let line = cx
            .read::<Caret>(&path)
            .map_or(0, |caret| caret.position.line);
        match git::next_change(&changes.unwrap_or_default(), line, step) {
            Some(line) => {
                let target = JumpTarget {
                    at: TextPosition { line, column: 0 },
                    end: None,
                    center: true,
                    utf16: false,
                };
                cx.send(TextsMsg::MoveCaret {
                    path,
                    at: target,
                    cause: JumpCause::Jump,
                });
            }
            None => cx.send(StatusMsg::Show(t(UiText::NoChangedLines).into())),
        }
    }

    /// Текст `path` записан на диск: ответы git о нём устарели, авторы спрашиваются заново.
    pub(super) fn text_written(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        self.outdate(std::slice::from_ref(path), false, cx);
        self.ask_blame(path, cx);
    }
}
