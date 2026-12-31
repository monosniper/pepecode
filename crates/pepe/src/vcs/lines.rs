//! Авторы строк: вопросы git о текстах и сдвиг ответов вслед за правками.

use std::{path::PathBuf, sync::Arc};

use pepe_lib::vcs::path::RepoPath;

use crate::system::GitOutput;

use pepe_lib::vcs::git;
use pepe_ui::draw::TextDecorations;

use super::{BLAME, LineInfo, Vcs, git_output, msg::VcsMsg, output_or_none};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader,
        work::{Answer, DependsOn, Query, RequestSlot, WorkQueue},
    },
    panes::view::ShownFiles,
    system::GitAnswer,
    texts::view::{Caret, Decorations, Journal, Text},
};

impl ComputeView<Decorations> for LineInfo {
    /// Подпись строки курсора; только у показанного текста.
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> TextDecorations {
        let active_path = views
            .read::<ShownFiles>(&())
            .and_then(|active_path| active_path.active());
        if active_path != Some(path) {
            return TextDecorations::default();
        }
        let caret_line = views.read::<Caret>(path).map(|caret| caret.position.line);
        let line_blames = self.blame.as_ref().zip(caret_line);
        let note =
            line_blames.and_then(|(blames, line)| Some((line, blames.get(line)?.as_ref()?.note())));

        TextDecorations {
            line_end_note: note,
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
        let has_repo = self.local_branches.has_repo() || self.review().is_some();
        if !has_repo || !text.is_supported || text.is_dirty {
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
            // Репозиторий у файла свой, если он лежит в подмодуле: git спрашивают в его директории.
            let place = file
                .parent()
                .and_then(|dir| Some((dir, RepoPath::of(dir, &file)?)));
            let Some((dir, name)) = place else {
                return GitAnswer(Some(GitOutput::default()));
            };

            git_output(system, dir, &git::blame_args(None, &name))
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
        answer: Answer<GitAnswer>,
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
        let (current_revision, loaded_revision, line_count) = (
            text.revision(),
            text.history_start,
            text.snapshot.line_count(),
        );
        let mut lines = LineInfo {
            revision: current_revision,
            loaded_revision,
            time_range: pepe_ui::draw::parts::blame_time_range([&blames]),
            blame: Some(Arc::new(blames)),
        };
        git::shift(&mut lines.blame, &edits, line_count);
        self.lines.insert(path, lines, cx);
    }

    /// Текст сменился, появился или закрыт. Сведения о строках сдвигаются за правками, а у
    /// перечитанного с диска спрашиваются заново.
    pub(super) fn text_changed(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            self.lines.remove(path, cx);
            return;
        };
        let (revision, loaded_revision, line_count) = (
            text.revision(),
            text.history_start,
            text.snapshot.line_count(),
        );
        let Some(lines) = self.lines.get(path) else {
            return;
        };
        if lines.loaded_revision != loaded_revision {
            self.lines.remove(path, cx);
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
            Some(edits) => git::shift(&mut lines.blame, &edits, line_count),
            // Журнал правок не доходит до той ревизии: авторы придут со свежим ответом.
            None => lines.blame = None,
        }
    }

    /// Текст `path` записан на диск: ответы git о нём устарели, авторы спрашиваются заново.
    pub(super) fn text_written(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        self.outdate(std::slice::from_ref(path), false, cx);
        self.ask_blame(path, cx);
    }
}
