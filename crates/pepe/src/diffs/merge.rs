//! Окно "Слияние": файлы с конфликтами, решение каждого конфликта и запись решённого файла.
//! Результат - настоящий текст файла: окно даёт ему место, подкрашивает строки и раздвигает их так,
//! чтобы все три версии стояли вровень.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{
    Buffer, Command, FileEncoding, Gap, Snapshot, TextPosition,
    diff::{Lines, MergeKind},
    merge_result::{
        ConflictState, MergeSide, ResultBlock, conflict_state, merged_text, placed_blocks,
        shift_blocks, side_edit,
    },
};
use pepe_lib::{
    infra::{failure::Failure, process::LOCAL_TIMEOUT},
    vcs::{
        commands,
        objects::{Object, ObjectRef},
        path::RepoPath,
        queries,
        repository::Operation,
    },
};
use pepe_ui::{
    draw::{LineFill, TextDecorations},
    git_status::GitStatus,
    syntax::FileHighlight,
    text::{Phrase, UiText, shown},
};

use super::{
    Diffs,
    msg::{ConflictVersions, DiffsMsg, MergeInfo},
};
use crate::{
    changes::{msg::ChangesMsg, view::ChangedFiles},
    disk::msg::Overwrite,
    exec::{
        Cx, Reply,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    highlighting::{
        Highlighting,
        msg::{FileColorsRequest, FileLineColors},
    },
    system::{System, UserResult},
    texts::{
        msg::{JumpCause, OpenParams, TextsMsg},
        view::{Journal, Text},
    },
    vcs::{
        Vcs,
        msg::{GitWrite, WriteResult},
        view::Repository,
    },
};

const INFO: RequestSlot = RequestSlot::new("merge info");
const CONFLICT: &str = "conflict";
const MERGE_COLORS: &str = "merge colors";
const SOLVED: RequestSlot = RequestSlot::new("solved");

/// Открытое окно.
pub(super) struct MergeWindow {
    pub(super) files: Vec<MergeFile>,
    pub(super) shown_index: usize,
    pub(super) operation: Operation,
    pub(super) branch: String,
    /// Чьи изменения вливают; пока git не ответил, пусто.
    pub(super) info: MergeInfo,
    /// Конфликт показанного файла, на котором стоят.
    pub(super) current: usize,
    /// К показанному файлу пришли назад: когда он прочитан, показывается последний конфликт.
    starts_at_last: bool,
    /// Файл, у которого нажали "Готово": он записывается, и его текст должен остаться этой ревизии.
    finishing: Option<(RepoPath, u64)>,
}

pub(super) struct MergeFile {
    /// Путь от корня репозитория и полный.
    pub(super) name: RepoPath,
    pub(super) path: PathBuf,
    pub(super) is_solved: bool,
    pub(super) merge: Option<FileMerge>,
}

/// Прочитанные версии файла и куски результата.
pub(super) struct FileMerge {
    base: Snapshot,
    ours: Snapshot,
    theirs: Snapshot,
    /// Сторона, на которой файл удалён.
    missing_side: Option<MergeSide>,
    /// Последней выбрана эта сторона: решённый файл удаляется, а не остаётся пустым.
    takes_deletion: bool,
    /// Сторону уже выбирали. Удалённый на одной стороне файл git оставляет таким, каким он стал на
    /// другой, и по тексту не видно, что выбора ещё не было.
    is_chosen: bool,
    /// Текст до выбора стороны. Выбор действует, пока отмена его не вернула.
    replaced_text: Option<Snapshot>,
    /// Сменился ли текст после выбора: выбранная сторона бывает и такой же.
    has_replaced: bool,
    is_choice_undone: bool,
    /// Результат, где конфликты ещё не решены, и его куски.
    merged_text: Snapshot,
    initial_blocks: Vec<ResultBlock>,
    /// Куски в нынешнем тексте; `None` - текст ещё не тот.
    pub(super) placed_blocks: Option<PlacedBlocks>,
    /// От каких изменений отказались: номер куска и сторона.
    refused: BTreeSet<(usize, bool)>,
    pub(super) colors: [Option<Arc<FileHighlight>>; 2],
}

pub(super) struct PlacedBlocks {
    pub(super) blocks: Vec<ResultBlock>,
    /// Что стоит на месте каждого куска; у куска без спора это `None`.
    states: Vec<Option<ConflictState>>,
    revision: u64,
    line_count: usize,
}

/// Затемнение под окном.
pub(super) struct MergeBackdrop;

/// Что окно добавляет к тексту результата.
pub(super) struct MergedText {
    pub(super) fills: Arc<Vec<(std::ops::Range<usize>, LineFill)>>,
    pub(super) gaps: Vec<Gap>,
    pub(super) revision: u64,
}

impl MergedText {
    pub(super) fn decorations(&self) -> TextDecorations {
        TextDecorations {
            line_fills: Arc::clone(&self.fills),
            ..TextDecorations::default()
        }
    }
}

impl FileMerge {
    pub(super) fn version(&self, side: MergeSide) -> &Snapshot {
        match side {
            MergeSide::Ours => &self.ours,
            MergeSide::Theirs => &self.theirs,
        }
    }

    pub(super) fn is_refused(&self, block: usize, side: MergeSide) -> bool {
        self.refused.contains(&(block, side == MergeSide::Theirs))
    }

    /// Что стоит на месте куска `block`; `None` - спора о нём нет или текст ещё не тот.
    pub(super) fn state(&self, block: usize) -> Option<ConflictState> {
        let state = (*self.placed_blocks.as_ref()?.states.get(block)?)?;

        let is_chosen = self.is_chosen && !self.is_choice_undone;
        Some(
            match self.missing_side.is_some() && !is_chosen && state != ConflictState::Edited {
                true => ConflictState::Open,
                false => state,
            },
        )
    }

    fn is_open(&self, block: usize) -> bool {
        let is_refused = |side| self.is_refused(block, side);

        self.state(block) == Some(ConflictState::Open)
            && !(is_refused(MergeSide::Ours) && is_refused(MergeSide::Theirs))
    }

    /// Номера кусков со спором.
    pub(super) fn conflicts(&self) -> Vec<usize> {
        let blocks = self.initial_blocks.iter().enumerate();

        (blocks.filter(|(_, block)| block.is_conflict()))
            .map(|(index, _)| index)
            .collect()
    }

    pub(super) fn open_conflicts(&self) -> Vec<usize> {
        match self.placed_blocks {
            Some(_) => {
                let conflicts = self.conflicts().into_iter();

                conflicts.filter(|block| self.is_open(*block)).collect()
            }
            None => self.conflicts(),
        }
    }

    /// Сколько рядов занимает кусок: по самой длинной версии. Кнопкам конфликта нужен хотя бы один.
    pub(super) fn rows(&self, block: &ResultBlock) -> usize {
        let sides = block.block.ours.len().max(block.block.theirs.len());

        (block.lines.len().max(sides)).max(usize::from(block.is_conflict()))
    }

    /// Запоминает выбор стороны `side`, сделанный в тексте `replaced_text`.
    fn choose(&mut self, side: MergeSide, replaced_text: Option<Snapshot>) {
        self.takes_deletion = self.missing_side == Some(side);
        (self.is_chosen, self.is_choice_undone, self.has_replaced) = (true, false, false);
        self.replaced_text = replaced_text.filter(|_| self.missing_side.is_some());
    }

    /// Ставит куски в текст `text`, если он уже результат слияния, а не вывод git с отметками.
    fn place(&mut self, text: &Snapshot, blocks: Vec<ResultBlock>) {
        if let Some(replaced_text) = &self.replaced_text {
            let is_same = replaced_text.line_count() == text.line_count()
                && replaced_text.text() == text.text();
            self.is_choice_undone = is_same && self.has_replaced;
            self.has_replaced |= !is_same;
        }
        let versions = (&self.base, &self.ours, &self.theirs);
        let states = blocks
            .iter()
            .map(|block| (block.is_conflict()).then(|| conflict_state(block, versions, text)));
        self.placed_blocks = Some(PlacedBlocks {
            states: states.collect(),
            blocks,
            revision: text.revision(),
            line_count: text.line_count(),
        });
    }

    fn merged_text(&self) -> Option<MergedText> {
        let placed_blocks = self.placed_blocks.as_ref()?;
        let mut fills = Vec::new();
        let mut gaps: Vec<Gap> = Vec::new();
        for (index, block) in placed_blocks.blocks.iter().enumerate() {
            let fill = match (block.block.kind, self.state(index)) {
                (MergeKind::Ours, _) => Some(LineFill::Ours),
                (MergeKind::Theirs, _) => Some(LineFill::Added),
                (_, Some(ConflictState::Taken(MergeSide::Ours))) => Some(LineFill::Ours),
                (_, Some(ConflictState::Taken(MergeSide::Theirs))) => Some(LineFill::Added),
                (_, Some(ConflictState::Edited)) => Some(LineFill::Edited),
                (_, Some(ConflictState::Open)) if self.is_open(index) => Some(LineFill::Conflict),
                _ => None,
            };
            if let Some(fill) = fill.filter(|_| !block.lines.is_empty()) {
                fills.push((block.lines.clone(), fill));
            }
            let rows = self.rows(block) - block.lines.len();
            match gaps.last_mut() {
                Some(gap) if gap.next_line == block.lines.end => gap.rows += rows,
                _ if rows > 0 => gaps.push(Gap {
                    next_line: block.lines.end,
                    rows,
                }),
                _ => {}
            }
        }

        Some(MergedText {
            fills: Arc::new(fills),
            gaps,
            revision: placed_blocks.revision,
        })
    }
}

/// Сколько в тексте строк с отметками, которые git ставит на месте конфликтов: начал и концов.
fn conflict_marks(text: &Snapshot) -> [usize; 2] {
    ["<<<<<<< ", ">>>>>>> "].map(|mark| {
        let lines = 0..text.line_count();

        lines
            .filter(|line| text.line(*line).starts_with(mark))
            .count()
    })
}

/// Вывод ли git с неразобранными конфликтами `text`: отметок в нём больше, чем в результате слияния
/// `merged_text`. В самом результате они бывают содержимым файла.
fn is_git_output(text: &Snapshot, merged_text: &Snapshot) -> bool {
    let (marks, own_marks) = (conflict_marks(text), conflict_marks(merged_text));

    marks[0] > own_marks[0] && marks[1] > own_marks[1]
}

/// Правка, которая заменяет весь текст на `new`.
fn whole_text(text: &Snapshot, new: String) -> Command {
    let last = text.line_count() - 1;
    let end = TextPosition {
        line: last,
        column: Lines::get(text, last).chars().count(),
    };

    Command::Replace(vec![(TextPosition { line: 0, column: 0 }, end, new)])
}

/// Версии файла `name` с конфликтом: они лежат в индексе. Слияние считается здесь же, в фоне.
fn conflict_versions(
    system: &dyn System,
    root: &Path,
    (name, encoding): (&RepoPath, Option<FileEncoding>),
) -> Result<Box<ConflictVersions>, Failure> {
    let path = &name.on_disk(root).unwrap_or_default();
    let read = |stage: u8| {
        let path_in_index = name.clone();
        let object = ObjectRef::InIndex {
            stage,
            path: path_in_index,
        };
        let object = system.git_object(root, &object)?;

        match object {
            Object::Bytes(bytes) => {
                let buffer = Buffer::decoded(path, &bytes, encoding);
                if !buffer.is_supported() {
                    return Err(Failure::from(UiText::NotMergeable));
                }

                Ok((buffer.snapshot(), true))
            }
            Object::Missing => Ok((Buffer::empty(path).snapshot(), false)),
            Object::TooLarge => Err(UiText::NotMergeable.into()),
        }
    };
    let ((base, _), (ours, has_ours), (theirs, has_theirs)) = (read(1)?, read(2)?, read(3)?);
    let (result_text, blocks) = merged_text(&base, &ours, &theirs);

    Ok(Box::new(ConflictVersions {
        merged_text: Buffer::decoded(path, result_text.as_bytes(), None).snapshot(),
        base,
        ours,
        theirs,
        missing_side: match (has_ours, has_theirs) {
            (false, _) => Some(MergeSide::Ours),
            (true, false) => Some(MergeSide::Theirs),
            (true, true) => None,
        },
        blocks,
    }))
}

/// Чьи изменения вливаются: имя ветки или короткий хеш, автор и время.
fn merge_info(system: &dyn System, root: &Path, operation: Operation) -> Option<MergeInfo> {
    let head = match operation {
        Operation::Merge => "MERGE_HEAD",
        Operation::CherryPick => "CHERRY_PICK_HEAD",
        Operation::Revert => "REVERT_HEAD",
        Operation::Rebase | Operation::Am => return None,
    };
    let commit = queries::commit_author(head);
    let commit = system.ask_git(root, &commit, LOCAL_TIMEOUT).ok()?;
    let name = system.ask_git(root, &queries::branch_of_commit(head), LOCAL_TIMEOUT);

    Some(MergeInfo {
        name: name.ok().flatten().unwrap_or(commit.short_hash),
        author: commit.author,
        date: commit.date,
    })
}

impl Diffs {
    /// Открывает окно на файле `name` или на первом из файлов с конфликтами.
    pub(super) fn open_merge(&mut self, name: Option<RepoPath>, cx: &mut Cx<Self>) {
        let Some(repository) = cx.read::<Repository>(&()).cloned() else {
            return;
        };
        let files = cx.read::<ChangedFiles>(&()).cloned().unwrap_or_default();
        let conflicts = files
            .iter()
            .filter(|file| file.status == GitStatus::Conflict);
        let files: Vec<MergeFile> = conflicts
            .filter_map(|file| {
                Some(MergeFile {
                    name: file.path.clone(),
                    path: file.path.on_disk(&repository.toplevel)?,
                    is_solved: false,
                    merge: None,
                })
            })
            .collect();
        if files.is_empty() {
            return cx.refuse(UiText::NoConflicts);
        }
        let shown_index = files
            .iter()
            .position(|file| Some(&file.name) == name.as_ref());
        let operation = repository.operation.unwrap_or(Operation::Merge);
        let names = files
            .iter()
            .map(|file| (file.name.clone(), file.path.clone()));
        let names: Vec<(RepoPath, PathBuf)> = names.collect();
        let window = MergeWindow {
            files,
            shown_index: shown_index.unwrap_or(0),
            operation,
            branch: repository.branch.clone(),
            info: MergeInfo::default(),
            current: 0,
            finishing: None,
            starts_at_last: false,
        };
        self.merge_backdrop.insert((), MergeBackdrop, cx);
        self.merge.insert((), window, cx);
        let root = repository.toplevel.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            merge_info(system, &root, operation)
        });
        cx.query(query.in_slot(INFO), DiffsMsg::MergeInfo);
        for (name, path) in names {
            let encoding = cx.read::<Text>(&path).map(|text| text.snapshot.encoding());
            let root = repository.toplevel.clone();
            let slot = RequestSlot::for_file(CONFLICT, &path);
            let read_name = name.clone();
            let query = Query::new(WorkQueue::Git, move |system| {
                conflict_versions(system, &root, (&read_name, encoding))
            });
            cx.query(query.in_slot(slot), move |answer| {
                DiffsMsg::ConflictRead(name.clone(), answer)
            });
        }
        self.show_merge_file(cx);
    }

    /// Показывает результат нынешнего файла: открывает его текст и даёт ему место.
    fn show_merge_file(&mut self, cx: &mut Cx<Self>) {
        for path in self.merge_text.ids() {
            self.merge_text.remove(&path, cx);
        }
        let Some(file) = self
            .merge
            .get(&())
            .map(|window| &window.files[window.shown_index])
        else {
            return;
        };
        let path = file.path.clone();
        // Куски файла, к которому вернулись, уже расставлены.
        let text = file.merge.as_ref().and_then(FileMerge::merged_text);
        let text = text.unwrap_or_else(|| MergedText {
            fills: Arc::default(),
            gaps: Vec::new(),
            revision: 0,
        });
        self.merge_text.insert(path.clone(), text, cx);
        cx.send(TextsMsg::Open {
            path,
            at: None,
            params: OpenParams {
                for_preview: true,
                cause: JumpCause::NoHistory,
                ..OpenParams::default()
            },
        });
        self.ask_merge_colors(cx);
        self.sync_merge(cx);
    }

    pub(super) fn close_merge(&mut self, cx: &mut Cx<Self>) {
        self.merge.remove(&(), cx);
        self.merge_backdrop.remove(&(), cx);
        for path in self.merge_text.ids() {
            self.merge_text.remove(&path, cx);
        }
    }

    pub(super) fn shown_merge(&self) -> Option<(&MergeWindow, &MergeFile)> {
        let window = self.merge.get(&())?;

        Some((window, &window.files[window.shown_index]))
    }

    fn shown_merge_mut(&mut self, cx: &mut Cx<Self>) -> Option<&mut FileMerge> {
        let window = self.merge.get_mut(&(), cx)?;

        window.files[window.shown_index].merge.as_mut()
    }

    pub(super) fn merge_info_received(
        &mut self,
        answer: Answer<Option<MergeInfo>>,
        cx: &mut Cx<Self>,
    ) {
        if let Answer::Cached(Some(info)) | Answer::Fresh(Some(info)) = answer
            && let Some(window) = self.merge.get_mut(&(), cx)
        {
            window.info = info;
        }
    }

    pub(super) fn conflict_read(
        &mut self,
        name: RepoPath,
        answer: Answer<Result<Box<ConflictVersions>, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let versions = match answer {
            Answer::Cached(Ok(versions)) | Answer::Fresh(Ok(versions)) => versions,
            Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) => {
                return cx.tell_failure(
                    UiText::MergeTitle,
                    error.of(Phrase::OfFile(shown(name.shown()))),
                );
            }
            Answer::Failed => return,
        };
        let Some(window) = self.merge.get_mut(&(), cx) else {
            return;
        };
        let Some(file) = window.files.iter_mut().find(|file| file.name == name) else {
            return;
        };
        file.merge = Some(FileMerge {
            base: versions.base,
            ours: versions.ours,
            theirs: versions.theirs,
            missing_side: versions.missing_side,
            takes_deletion: false,
            is_chosen: false,
            replaced_text: None,
            has_replaced: false,
            is_choice_undone: false,
            merged_text: versions.merged_text,
            initial_blocks: versions.blocks,
            placed_blocks: None,
            refused: BTreeSet::new(),
            colors: [None, None],
        });
        if window.files[window.shown_index].name == name {
            self.ask_merge_colors(cx);
            self.sync_merge(cx);
        }
    }

    fn ask_merge_colors(&self, cx: &mut Cx<Self>) {
        let Some((_, file)) = self.shown_merge() else {
            return;
        };
        let Some(merge) = &file.merge else {
            return;
        };
        for (index, side) in [MergeSide::Ours, MergeSide::Theirs].into_iter().enumerate() {
            let request = FileColorsRequest {
                path: file.path.clone(),
                from_tabs: false,
                text: Some(merge.version(side).clone()),
            };
            let name = file.name.clone();
            let slot = RequestSlot::indexed(MERGE_COLORS, &file.path, index);
            cx.ask::<Highlighting>(request, slot, move |reply| {
                DiffsMsg::MergeColored(name.clone(), index, reply)
            });
        }
    }

    pub(super) fn merge_colored(
        &mut self,
        name: RepoPath,
        side: usize,
        reply: Reply<FileLineColors>,
        cx: &mut Cx<Self>,
    ) {
        let (Reply::Answered(colors), Some(window)) = (reply, self.merge.get_mut(&(), cx)) else {
            return;
        };
        let file = window.files.iter_mut().find(|file| file.name == name);
        if let Some(merge) = file.and_then(|file| file.merge.as_mut()) {
            merge.colors[side] = colors;
        }
    }

    /// Текст результата сменился или прочитан: куски едут за правками, и по содержимому видно, что
    /// стало с каждым конфликтом. Вывод git с отметками заменяется результатом слияния, но только
    /// при открытии файла: дальше отметки мог вставить сам пользователь.
    pub(super) fn sync_merge(&mut self, cx: &mut Cx<Self>) {
        let Some((_, file)) = self.shown_merge() else {
            return;
        };
        let (path, Some(merge)) = (file.path.clone(), &file.merge) else {
            return;
        };
        let Some(text) = cx.read::<Text>(&path).filter(|text| text.is_supported) else {
            return;
        };
        let current = text.snapshot.clone();
        if file.is_solved || merge.is_synced(&current) {
            return;
        }
        if merge.placed_blocks.is_none() && is_git_output(&current, &merge.merged_text) {
            cx.send(TextsMsg::Edit {
                path,
                revision: text.revision(),
                command: whole_text(&current, merge.merged_text.text()),
                reveal: false,
            });
            return;
        }
        let edits = (merge.placed_blocks.as_ref()).and_then(|placed_blocks| {
            cx.read::<Journal>(&path)?
                .changes_since(placed_blocks.revision)
        });
        let blocks = match (&merge.placed_blocks, edits) {
            (Some(placed_blocks), Some(edits)) => {
                let mut blocks = placed_blocks.blocks.clone();
                let mut line_count = placed_blocks.line_count;
                for edit in &edits {
                    shift_blocks(&mut blocks, edit, line_count);
                    line_count = line_count + edit.new_end.line - edit.old_end.line;
                }

                blocks
            }
            // Файл уже решали раньше: места кусков ищутся сравнением.
            _ => placed_blocks(
                &merge.initial_blocks,
                &merge.merged_text,
                (&merge.ours, &merge.theirs),
                &current,
            ),
        };
        let is_first = merge.placed_blocks.is_none();
        let last = merge.conflicts().len().saturating_sub(1);
        if let Some(merge) = self.shown_merge_mut(cx) {
            merge.place(&current, blocks);
        }
        self.publish_merged_text(cx);
        if is_first {
            let starts_at_last = (self.merge.get(&())).is_some_and(|window| window.starts_at_last);
            self.show_conflict(if starts_at_last { last } else { 0 }, cx);
        }
    }

    fn publish_merged_text(&mut self, cx: &mut Cx<Self>) {
        let Some((_, file)) = self.shown_merge() else {
            return;
        };
        let path = file.path.clone();
        if let Some(text) = file.merge.as_ref().and_then(FileMerge::merged_text) {
            self.merge_text.insert(path, text, cx);
        }
    }

    /// Исполняет правки результата; они идут с конца текста к началу. Возвращает текст, который они
    /// меняют.
    fn edit_result(
        &self,
        edits: Vec<(TextPosition, TextPosition, String)>,
        cx: &mut Cx<Self>,
    ) -> Option<Snapshot> {
        let (_, file) = self.shown_merge()?;
        let text = cx.read::<Text>(&file.path).filter(|_| !edits.is_empty())?;
        let replaced_text = text.snapshot.clone();
        cx.send(TextsMsg::Edit {
            path: file.path.clone(),
            revision: text.revision(),
            command: Command::Replace(edits),
            reveal: false,
        });

        Some(replaced_text)
    }

    /// Ставит на место кусков `blocks` строки стороны `side`. Возвращает текст, который был до этого;
    /// `None` - строки уже такие.
    fn take_blocks(
        &self,
        side: MergeSide,
        blocks: &[usize],
        cx: &mut Cx<Self>,
    ) -> Option<Snapshot> {
        let (_, file) = self.shown_merge()?;
        let (merge, text) = (file.merge.as_ref()?, cx.read::<Text>(&file.path)?);
        let placed_blocks = merge.placed_blocks.as_ref()?;
        let edits = blocks.iter().rev().filter_map(|&index| {
            let block = placed_blocks.blocks.get(index)?;

            side_edit(
                block,
                (merge.version(side), block.side(side)),
                &text.snapshot,
            )
        });

        self.edit_result(edits.collect(), cx)
    }

    pub(super) fn take(&mut self, side: MergeSide, block: usize, cx: &mut Cx<Self>) {
        let replaced_text = self.take_blocks(side, &[block], cx);
        if let Some(merge) = self.shown_merge_mut(cx) {
            merge.refused.retain(|(index, _)| *index != block);
            merge.choose(side, replaced_text);
        }
        self.publish_merged_text(cx);
        self.set_current(block, cx);
    }

    /// Берёт со стороны `side` все конфликты файла.
    pub(super) fn take_all(&mut self, side: MergeSide, cx: &mut Cx<Self>) {
        let Some(merge) = self.shown_merge_mut(cx) else {
            return;
        };
        merge.refused.clear();
        let conflicts = merge.conflicts();
        let replaced_text = self.take_blocks(side, &conflicts, cx);
        if let Some(merge) = self.shown_merge_mut(cx) {
            merge.choose(side, replaced_text);
        }
        self.publish_merged_text(cx);
    }

    pub(super) fn refuse(&mut self, side: MergeSide, block: usize, cx: &mut Cx<Self>) {
        if let Some(merge) = self.shown_merge_mut(cx) {
            merge.refused.insert((block, side == MergeSide::Theirs));
            merge.takes_deletion &= merge.missing_side != Some(side);
            (merge.is_chosen, merge.is_choice_undone) = (true, false);
            merge.replaced_text = None;
        }
        self.set_current(block, cx);
        self.publish_merged_text(cx);
    }

    fn set_current(&mut self, block: usize, cx: &mut Cx<Self>) {
        if let Some(window) = self.merge.get_mut(&(), cx) {
            let conflicts = (window.files[window.shown_index].merge.as_ref())
                .map(FileMerge::conflicts)
                .unwrap_or_default();
            if let Some(index) = conflicts.iter().position(|it| *it == block) {
                window.current = index;
            }
        }
    }

    pub(super) fn show_file(&mut self, index: usize, cx: &mut Cx<Self>) {
        if let Some(window) = self.merge.get_mut(&(), cx) {
            (window.shown_index, window.current) = (index, 0);
            window.starts_at_last = false;
        }
        self.show_merge_file(cx);
        self.show_conflict(0, cx);
    }

    /// Ставит курсор на конфликт показанного файла с этим номером.
    fn show_conflict(&mut self, index: usize, cx: &mut Cx<Self>) {
        let Some((_, file)) = self.shown_merge() else {
            return;
        };
        let line = file.merge.as_ref().and_then(|merge| {
            let block = *merge.conflicts().get(index)?;
            let blocks = match &merge.placed_blocks {
                Some(placed_blocks) => &placed_blocks.blocks,
                None => &merge.initial_blocks,
            };

            Some(blocks[block].lines.start)
        });
        let (path, Some(line)) = (file.path.clone(), line) else {
            return;
        };
        if let Some(window) = self.merge.get_mut(&(), cx) {
            window.current = index;
        }
        cx.send(TextsMsg::MoveCaret {
            path,
            at: (line, 0).into(),
            cause: JumpCause::NoHistory,
        });
    }

    /// F7 и Shift+F7: следующий или прошлый конфликт, за последним - следующий нерешённый файл.
    pub(super) fn step_conflict(&mut self, step: isize, cx: &mut Cx<Self>) {
        let Some((window, file)) = self.shown_merge() else {
            return;
        };
        let count = file
            .merge
            .as_ref()
            .map_or(0, |merge| merge.conflicts().len());
        let next = window.current.checked_add_signed(step);
        if let Some(index) = next.filter(|index| *index < count) {
            return self.show_conflict(index, cx);
        }
        match self.neighbour_file(step) {
            Some(index) => {
                self.show_file(index, cx);
                if let Some(window) = self.merge.get_mut(&(), cx) {
                    window.starts_at_last = step < 0;
                }
                let merge = self.shown_merge().and_then(|(_, file)| file.merge.as_ref());
                let count = merge.map_or(0, |merge| merge.conflicts().len());
                if step < 0 && count > 1 {
                    self.show_conflict(count - 1, cx);
                }
            }
            None if count > 0 => {
                self.show_conflict(if step > 0 { 0 } else { count - 1 }, cx);
            }
            None => {}
        }
    }

    /// Соседний по кругу файл, который ещё не решён.
    fn neighbour_file(&self, step: isize) -> Option<usize> {
        let window = self.merge.get(&())?;
        let count = window.files.len() as isize;
        let other_indexes = (1..count).map(|distance| {
            (window.shown_index as isize + step * distance).rem_euclid(count) as usize
        });

        { other_indexes }.find(|index| !window.files[*index].is_solved)
    }

    pub(super) fn can_finish(&self) -> bool {
        let Some((window, file)) = self.shown_merge() else {
            return false;
        };
        let is_placed = |merge: &&FileMerge| merge.placed_blocks.is_some();
        let merge = file.merge.as_ref().filter(is_placed);

        !file.is_solved
            && window.finishing.is_none()
            && merge.is_some_and(|merge| merge.open_conflicts().is_empty())
    }

    /// "Готово": записывает результат, а когда он на диске, отмечает файл решённым.
    pub(super) fn finish_file(&mut self, cx: &mut Cx<Self>) {
        if !self.can_finish() {
            return;
        }
        let Some((_, file)) = self.shown_merge() else {
            return;
        };
        let (name, path) = (file.name.clone(), file.path.clone());
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        let (revision, is_dirty) = (text.revision(), text.is_dirty);
        if let Some(window) = self.merge.get_mut(&(), cx) {
            window.finishing = Some((name, revision));
        }
        match is_dirty {
            true => cx.send(TextsMsg::Save {
                paths: vec![path],
                overwrite: Overwrite::default(),
            }),
            false => self.result_saved(cx),
        }
    }

    /// Текст результата сменился: записан ли он после "Готово". Показан может быть уже другой файл.
    pub(super) fn result_saved(&mut self, cx: &mut Cx<Self>) {
        let finishing = self.merge.get(&()).and_then(|window| {
            let (name, revision) = window.finishing.as_ref()?;
            let file = window.files.iter().find(|file| file.name == *name)?;

            Some((file, *revision))
        });
        let Some((file, revision)) = finishing else {
            return;
        };
        let Some(text) = cx.read::<Text>(&file.path) else {
            // Вкладку закрыли, не записав.
            if let Some(window) = self.merge.get_mut(&(), cx) {
                window.finishing = None;
            }
            return;
        };
        if text.revision() != revision {
            // После "Готово" текст правили: его надо решить заново.
            if let Some(window) = self.merge.get_mut(&(), cx) {
                window.finishing = None;
            }
            return;
        }
        if text.is_dirty {
            return;
        }
        let name = file.name.clone();
        let takes_deletion = file.merge.as_ref().is_some_and(|it| it.takes_deletion);
        let is_deleted = takes_deletion && text.snapshot.text().is_empty();
        let command = match is_deleted {
            true => commands::remove([&name]),
            false => commands::stage([&name]),
        };
        let write = GitWrite::new(move |system, root, observer| {
            let toplevel = system.ask_git(root, &queries::toplevel(), LOCAL_TIMEOUT)?;

            system.git_for_user(&toplevel, &command, observer)
        });
        if let Some(window) = self.merge.get_mut(&(), cx) {
            window.finishing = None;
        }
        cx.ask::<Vcs>(write.changing_files(), SOLVED, move |reply| {
            DiffsMsg::Solved(name.clone(), reply)
        });
    }

    /// Файл отмечен решённым: следом идёт ближайший нерешённый, а после последнего - сообщение
    /// слияния.
    pub(super) fn handle_solve_result(
        &mut self,
        name: RepoPath,
        reply: Reply<WriteResult>,
        cx: &mut Cx<Self>,
    ) {
        match reply {
            Reply::Answered(Ok(UserResult::Done { .. })) => {}
            Reply::Answered(Ok(UserResult::Refused { log, .. })) => {
                let failure = Failure::new(UiText::IndexNotChanged, log);

                return cx.tell_failure(UiText::MergeTitle, failure);
            }
            Reply::Answered(Err(error)) => {
                return cx.tell_failure(UiText::MergeTitle, error.of(UiText::IndexNotChanged));
            }
            _ => return,
        }
        self.mark_solved(|file| file.name == name, cx);
    }

    fn mark_solved(&mut self, is_solved: impl Fn(&MergeFile) -> bool, cx: &mut Cx<Self>) {
        let Some(window) = self.merge.get(&()) else {
            return;
        };
        let is_new = |file: &MergeFile| !file.is_solved && is_solved(file);
        if !window.files.iter().any(is_new) {
            return;
        }
        if let Some(window) = self.merge.get_mut(&(), cx) {
            for file in &mut window.files {
                file.is_solved |= is_solved(file);
            }
        }
        let Some((_, file)) = self.shown_merge() else {
            return;
        };
        if !file.is_solved {
            return;
        }
        match self.neighbour_file(1) {
            Some(index) => self.show_file(index, cx),
            None => {
                self.close_merge(cx);
                cx.tell_done(UiText::MergeTitle, UiText::ConflictsSolved);
                cx.send(ChangesMsg::ShowMessage);
            }
        }
    }

    /// Состояния файлов сменились: конфликты могли решить в терминале, а слияние - прервать.
    pub(super) fn sync_merge_files(&mut self, cx: &mut Cx<Self>) {
        if self.merge.get(&()).is_none() {
            return;
        }
        let repository = cx.read::<Repository>(&());
        let files = cx.read::<ChangedFiles>(&()).cloned().unwrap_or_default();
        let has_conflict = |file: &MergeFile| {
            (files.iter()).any(|it| it.path == file.name && it.status == GitStatus::Conflict)
        };
        if repository.is_none_or(|repository| repository.operation.is_none()) {
            let is_over =
                (self.merge.get(&())).is_some_and(|window| !window.files.iter().any(has_conflict));
            if is_over {
                return self.close_merge(cx);
            }
        }
        self.mark_solved(|file| !has_conflict(file), cx);
    }
}

impl FileMerge {
    fn is_synced(&self, text: &Snapshot) -> bool {
        (self.placed_blocks.as_ref())
            .is_some_and(|placed_blocks| placed_blocks.revision == text.revision())
    }
}
