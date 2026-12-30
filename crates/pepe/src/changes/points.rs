//! Точки: поставить, выбрать, показать изменения с неё, принять их или откатить. Точка перед
//! разрушительным действием ставится сама, вместе с ним.

use std::path::Path;

use pepe_lib::{
    infra::{failure::Failure, process::LOCAL_TIMEOUT},
    vcs::{
        git::statuses,
        points::{POINT_LIFETIME_DAYS, POINTS_COMMAND, SavedPoint, points},
        status::{line_totals, of_letter},
        submodules,
    },
};
use pepe_ui::{
    draw::Icon,
    git_status::GitStatus,
    text::{Phrase, UiText, shown, t},
};

use super::{
    Changes,
    msg::{ChangesMsg, FileSincePoint, PointPurpose},
    rows::{ChangedFile, CommitShift, Group},
    tab::Part,
};
use crate::{
    diffs::msg::ComparedFile,
    exec::{
        Cx, Reply,
        view::Point,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    popup::{
        Popup,
        msg::{
            Anchor, Item, ItemIcon, MenuRequest, PopupAnswer, PopupQuestion, PopupRequest,
            QuestionOption,
        },
    },
    system::{Observer, System, UserResult},
    vcs::{
        Vcs,
        msg::{GitWrite, WriteResult},
    },
};

const POINTS: RequestSlot = RequestSlot::new("points");
const SINCE_POINT: RequestSlot = RequestSlot::new("since point");
const MAKE_POINT: RequestSlot = RequestSlot::new("make point");
const SOURCES: RequestSlot = RequestSlot::new("change sources");
const REVERT_ALL_QUESTION: RequestSlot = RequestSlot::new("revert-all question");
const REVERT_ALL: RequestSlot = RequestSlot::new("revert-all");

/// Сколько последних точек предлагает меню.
const SHOWN_POINTS: usize = 20;

/// Изменения показаны с этой точки.
pub(super) struct SincePoint {
    pub(super) point: SavedPoint,
    pub(super) files: Vec<ChangedFile>,
}

impl From<FileSincePoint> for ChangedFile {
    fn from(FileSincePoint { file, lines }: FileSincePoint) -> Self {
        ChangedFile {
            group: Group::SincePoint,
            is_new: file.status == GitStatus::Added,
            path: file.path,
            original: file.original,
            status: file.status,
            lines,
            is_partial: false,
            submodule: None,
            note: String::new(),
        }
    }
}

/// Чем рабочая копия `root` отличается от точки `commit`.
fn files_since(
    system: &dyn System,
    (root, git_dir): (&Path, &Path),
    commit: &str,
) -> Result<Vec<FileSincePoint>, Failure> {
    let tree = system.working_tree(root, git_dir)?;
    let diff = |format: &str| {
        let arguments = [
            "diff-tree",
            "-r",
            "--no-renames",
            "-z",
            format,
            commit,
            &tree,
        ];

        system.git(root, &arguments, LOCAL_TIMEOUT)
    };
    let (names, totals) = (diff("--name-status")?, diff("--numstat")?);
    let totals: std::collections::BTreeMap<&str, (usize, usize)> =
        line_totals(&totals).into_iter().collect();
    let files = statuses(&names)
        .into_iter()
        .map(|(letter, path)| FileSincePoint {
            file: ComparedFile {
                path: path.to_owned(),
                original: None,
                status: of_letter(letter),
            },
            lines: totals.get(path).copied().unwrap_or_default(),
        });

    Ok(files.collect())
}

/// Возвращает рабочую копию к точке `commit`: новых с тех пор файлов не остаётся, остальные такие,
/// какими были. Индекс не меняется.
fn restore(
    system: &dyn System,
    (root, git_dir): (&Path, &Path),
    commit: &str,
    observer: &Observer,
) -> WriteResult {
    let files = files_since(system, (root, git_dir), commit)?;
    let is_new = |it: &FileSincePoint| it.file.status == GitStatus::Added;
    let (new, old): (Vec<_>, Vec<_>) = files.into_iter().partition(is_new);
    for new in new {
        system.trash(&root.join(&new.file.path))?;
    }
    let done = UserResult::Done {
        output: String::new(),
        log: String::new(),
    };
    if old.is_empty() {
        return Ok(done);
    }
    let paths: String = old.iter().flat_map(|it| [&*it.file.path, "\0"]).collect();
    let source = format!("--source={commit}");
    let command = [
        "--literal-pathspecs",
        "restore",
        &source,
        "--worktree",
        "--pathspec-from-file=-",
        "--pathspec-file-nul",
    ];

    system.git_for_user(root, &command, Some(&paths), observer)
}

fn done_result(point: SavedPoint) -> UserResult {
    UserResult::Done {
        output: point.commit,
        log: String::new(),
    }
}

impl Changes {
    pub(super) fn ask_points(&self, cx: &mut Cx<Self>) {
        let Some(root) = self.toplevel() else {
            return;
        };
        let query = Query::new(WorkQueue::Git, move |system| {
            let output = system.git(&root, &POINTS_COMMAND, LOCAL_TIMEOUT)?;

            Ok(points(&output))
        });
        cx.query(query.in_slot(POINTS), ChangesMsg::Points);
    }

    pub(super) fn points_received(
        &mut self,
        answer: Answer<Result<Vec<SavedPoint>, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        // Git не ответил: прежний список и точка, которую в нём ждут, остаются до следующего
        // вопроса.
        let points = match answer {
            Answer::Cached(Ok(points)) | Answer::Fresh(Ok(points)) => points,
            Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) => {
                return log!("точки не прочитаны: {error}");
            }
            Answer::Failed => return,
        };
        self.points = points;
        if let Some(commit) = self.awaited_point.take() {
            let point = self.points.iter().find(|point| point.commit == commit);
            self.select_source(point.cloned(), cx);
        }
    }

    /// Ставит точку по кнопке или как новую отправную после "Принять всё".
    pub(super) fn make_point(&mut self, purpose: PointPurpose, cx: &mut Cx<Self>) {
        let Some(repository) = &self.repository else {
            return;
        };
        let (root, git_dir) = (repository.toplevel.clone(), repository.git_dir.clone());
        let reason = t(match purpose {
            PointPurpose::Manual => UiText::ManualPoint,
            PointPurpose::Accept => UiText::AcceptedPoint,
        });
        // Снимок собирается во временном индексе: прерванный, он не оставляет следов.
        let write = GitWrite::stoppable(move |system, _, observer| {
            let point = system.make_point(&root, &git_dir, reason, observer)?;

            Ok(point.map_or(UserResult::Stopped, done_result))
        });
        let write = write.shown_as(UiText::WorkSaving);
        cx.ask::<Vcs>(write, MAKE_POINT, move |reply| {
            ChangesMsg::PointMade(purpose, reply)
        });
    }

    pub(super) fn point_made(
        &mut self,
        purpose: PointPurpose,
        reply: Reply<WriteResult>,
        cx: &mut Cx<Self>,
    ) {
        let commit = match reply {
            Reply::Answered(Ok(UserResult::Done { output, .. })) => output,
            Reply::Answered(Ok(UserResult::Refused { log, .. })) => {
                return cx.tell_failure(UiText::MakePoint, Failure::new(UiText::PointNotMade, log));
            }
            Reply::Answered(Err(error)) => {
                return cx.tell_failure(UiText::MakePoint, error.of(UiText::PointNotMade));
            }
            _ => return,
        };
        match purpose {
            PointPurpose::Manual => {
                let days = POINT_LIFETIME_DAYS;

                cx.tell_done(UiText::MakePoint, Phrase::PointMade { days })
            }
            PointPurpose::Accept => {
                self.awaited_point = Some(commit);
                cx.tell_done(UiText::MakePoint, UiText::ChangesAccepted);
            }
        }
        self.ask_points(cx);
    }

    /// Меню у кнопки под списком: с чем сравнивать рабочую копию.
    pub(super) fn open_source_menu(&self, at: Point, cx: &mut Cx<Self>) {
        let commit = Item {
            text: t(UiText::SinceCommit).into(),
            icon: Some(ItemIcon::Action(Icon::Branch)),
            ..Item::default()
        };
        let points: Vec<SavedPoint> = self.points.iter().take(SHOWN_POINTS).cloned().collect();
        let items = points.iter().map(|point| Item {
            text: Phrase::SincePoint(shown(&point.shown_time)).to_string(),
            detail: point.reason.clone(),
            icon: Some(ItemIcon::Action(Icon::Commit)),
            ..Item::default()
        });
        let request = MenuRequest {
            cause: None,
            anchor: Anchor::Point(at),
            items: [commit].into_iter().chain(items).collect(),
            two_line_rows: !points.is_empty(),
            locations_header: None,
        };
        cx.ask::<Popup>(PopupRequest::Menu(request), SOURCES, move |reply| {
            ChangesMsg::SourceChosen(points.clone(), reply)
        });
    }

    pub(super) fn source_chosen(
        &mut self,
        points: Vec<SavedPoint>,
        reply: Reply<PopupAnswer>,
        cx: &mut Cx<Self>,
    ) {
        if let Reply::Answered(PopupAnswer::Item { item, .. }) = reply {
            let point = item.checked_sub(1).and_then(|index| points.get(index));
            self.select_source(point.cloned(), cx);
        }
    }

    /// Показывает изменения с точки `point`, а без неё - с последнего коммита.
    pub(super) fn select_source(&mut self, point: Option<SavedPoint>, cx: &mut Cx<Self>) {
        self.since_point = point.map(|point| SincePoint {
            point,
            files: Vec::new(),
        });
        if self.since_point.is_some() {
            self.focus_part(Part::List, cx);
        }
        self.update_rows(cx);
        self.ask_since_point(cx);
    }

    /// Спрашивает, что изменилось с выбранной точки.
    pub(super) fn ask_since_point(&self, cx: &mut Cx<Self>) {
        let (Some(since_point), Some(repository)) = (&self.since_point, &self.repository) else {
            return;
        };
        let (root, git_dir) = (repository.toplevel.clone(), repository.git_dir.clone());
        let commit = since_point.point.commit.clone();
        let asked_commit = commit.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            files_since(system, (&root, &git_dir), &commit)
        });
        cx.query(query.in_slot(SINCE_POINT), move |answer| {
            ChangesMsg::SinceFiles(asked_commit.clone(), answer)
        });
    }

    pub(super) fn since_files_received(
        &mut self,
        commit: String,
        answer: Answer<Result<Vec<FileSincePoint>, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let files = match answer {
            Answer::Cached(Ok(files)) | Answer::Fresh(Ok(files)) => files,
            Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) => {
                return cx.tell_failure(UiText::MakePoint, error);
            }
            Answer::Failed => return,
        };
        if let Some(since_point) = self
            .since_point
            .as_mut()
            .filter(|it| it.point.commit == commit)
        {
            let repository = self.repository.as_ref();
            // Строки у подмодуля не считаются, а в точке записан только его коммит.
            let shift_of = |path: &str| {
                let repository = repository?;
                let root = repository.toplevel.join(path);
                let submodule = submodules::at(&repository.submodules, &root)?;

                Some(CommitShift {
                    old: None,
                    new: submodule.commit().map(str::to_owned),
                })
            };
            let files = files.into_iter().map(|file| {
                let shift = shift_of(&file.file.path);
                let file = ChangedFile::from(file);

                match shift {
                    Some(shift) => file.with_shift(shift),
                    None => file,
                }
            });
            since_point.files = files.collect();
            self.update_rows(cx);
        }
    }

    /// "Откатить всё": спрашивает, вернуть ли рабочую копию к выбранной точке.
    pub(super) fn ask_revert_all(&self, cx: &mut Cx<Self>) {
        let Some(since_point) = self.since_point.as_ref().filter(|it| !it.files.is_empty()) else {
            return;
        };
        if self.refuse_unsaved(&since_point.files, cx) {
            return;
        }
        let question = PopupQuestion {
            title: t(UiText::RevertAllTitle).into(),
            text: Phrase::RevertAllNote {
                files: since_point.files.len(),
                time: shown(&since_point.point.shown_time),
            }
            .to_string(),
            options: vec![
                QuestionOption::new(t(UiText::Dismiss)),
                QuestionOption::danger(t(UiText::RevertAll)),
            ],
            primary: 0,
            cancel: Some(0),
            warning: true,
            ..PopupQuestion::default()
        };
        let commit = since_point.point.commit.clone();
        cx.ask::<Popup>(
            PopupRequest::Question(question),
            REVERT_ALL_QUESTION,
            move |reply| ChangesMsg::RevertAllAnswered(commit.clone(), reply),
        );
    }

    pub(super) fn revert_all_answered(
        &mut self,
        commit: String,
        reply: Reply<PopupAnswer>,
        cx: &mut Cx<Self>,
    ) {
        let is_accepted = matches!(
            reply,
            Reply::Answered(PopupAnswer::Button { option: 1, .. })
        );
        let Some(repository) = self.repository.as_ref().filter(|_| is_accepted) else {
            return;
        };
        let (root, git_dir) = (repository.toplevel.clone(), repository.git_dir.clone());
        let write = GitWrite::new(move |system, _, observer| {
            let point = system.make_point(&root, &git_dir, t(UiText::BeforeRevertAll), observer)?;
            if point.is_none() {
                return Ok(UserResult::Stopped);
            }

            restore(system, (&root, &git_dir), &commit, observer)
        });
        cx.ask::<Vcs>(write.changing_files(), REVERT_ALL, ChangesMsg::RevertedAll);
    }

    pub(super) fn reverted_all(&mut self, reply: Reply<WriteResult>, cx: &mut Cx<Self>) {
        match reply {
            Reply::Answered(Ok(UserResult::Done { .. })) => {
                cx.tell_done(UiText::MakePoint, UiText::RevertedAll);
            }
            Reply::Answered(Ok(UserResult::Refused { log, .. })) => cx.tell_failure(
                UiText::MakePoint,
                Failure::new(UiText::FileNotReverted, log),
            ),
            Reply::Answered(Err(error)) => {
                cx.tell_failure(UiText::MakePoint, error.of(UiText::FileNotReverted));
            }
            _ => return,
        }
        self.ask_points(cx);
        self.ask_since_point(cx);
    }

    /// Надпись кнопки под списком.
    pub(super) fn source_label(&self) -> String {
        match &self.since_point {
            Some(since_point) => {
                Phrase::SincePoint(shown(&since_point.point.shown_time)).to_string()
            }
            None => t(UiText::SinceCommit).to_owned(),
        }
    }

    pub(super) fn is_changed_since_point(&self) -> bool {
        (self.since_point.as_ref()).is_some_and(|since_point| !since_point.files.is_empty())
    }
}
