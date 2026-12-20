//! Действия с файлами: создание, переименование, перенос, копия, корзина, отмена. Вопросы и отказы
//! раньше работы с диском, а за сделанным идут тексты (`FileOpsEvent::Moved`) и дерево.

pub mod msg;
mod name;
pub mod view;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_lib::{
    files::{
        file_moves::{CollisionPolicy, Transfer, check, plan},
        file_ops::{act, create, moved, name as fitting, renamed, transferred_what, trash},
        file_undo::{FileOpResult, History, Record, Step, UndoOutcome, run},
    },
    infra::{guard::NOTICE, util::name as name_of},
};
use pepe_ui::{
    keys::Mods,
    text::{Phrase, Text as Label, t},
};

use crate::{
    exec::{
        Component, Cx, Family, Part, Reader, Reply, Seen, Tracked, View, feeds,
        input::{Button, Grab, Input, K, Under},
        view::{Area, AreaId, AreaRef, Held, Place, PlaceId, Point, Sign},
        work::{Answer, Lane, Query, Slot},
    },
    files::msg::FilesMsg,
    popup::{
        Popup,
        msg::{Ask, Choice, Picked, Question, Size},
    },
    status::msg::StatusMsg,
    texts::{
        msg::{How, TextsMsg},
        view::Text,
    },
    widget::field::{Field, Outcome},
    world::Pasted,
};
use msg::{FileOpsEvent, FileOpsMsg, Number};
use name::Name;
use view::{Clip, ClipView, NAME, Naming};

/// Запомненное до вставки.
struct Kept(ClipView);

#[derive(Default)]
pub struct FileOps {
    name: Tracked<Name>,
    clip: Tracked<Kept>,
    history: History,
    /// Отмена или повтор на диске: упавшая работа не сделала ничего, и запись вернётся.
    running: Option<Record>,
    /// Переносы, о занятых местах которых спрошено.
    asked: BTreeMap<u64, (Option<Number>, Transfer)>,
    /// Последний номер поля имени и переноса.
    last: u64,
}

feeds! { FileOps {
    name: Name[id: ()] => {
        Naming(id),
        Area(AreaRef { part: Part::FileOps, area: AreaId::Name }),
        Place(PlaceId { area: NAME, by: NAME }),
    }
    clip: Kept[id: ()] => { Clip(id) }
} }

impl View<Clip> for Kept {
    fn view(&self, (): &(), _: &mut Reader) -> ClipView {
        self.0.clone()
    }
}

/// Варианты вопроса о занятом месте; не выбран ни один - весь перенос отменён.
const TAKEN: [CollisionPolicy; 3] = [
    CollisionPolicy::Replace,
    CollisionPolicy::Skip,
    CollisionPolicy::Copy,
];

/// Вопрос, убрать ли `path` в корзину.
fn trashing(path: &Path, dir: bool) -> Question {
    let text = match dir {
        true => Label::TrashGoesWithContents,
        false => Label::TrashGoes,
    };
    let options = [Label::Cancel, Label::ToTrash];

    Question {
        title: t(Label::TrashQuestion).into(),
        name: name_of(path),
        text: t(text).into(),
        options: options.map(|label| Choice::new(t(label))).into(),
        primary: 1,
        cancel: Some(0),
        ..Question::default()
    }
}

/// Вопрос о первом занятом месте переноса; флажок - ответ для всех занятых.
fn taken(transfer: &Transfer) -> Question {
    let job = transfer.taken().and_then(|at| transfer.jobs.get(at));
    let left = transfer.left();
    let text = match transfer.copy {
        true => Label::TakenWhereCopied,
        false => Label::TakenWhereMoved,
    };
    let all = (left > 1).then(|| (Phrase::ForAllTaken(left).to_string(), false));

    Question {
        title: t(Label::NameTaken).into(),
        name: job.map_or_else(String::new, |job| name_of(&job.to)),
        text: t(text).into(),
        checks: all.into_iter().collect(),
        options: vec![
            Choice::danger(t(Label::Replace)),
            Choice::new(t(Label::Skip)),
            Choice::new(t(Label::KeepBoth)),
        ],
        primary: 2,
        cancel: Some(TAKEN.len()),
        warning: true,
        size: Size::Wide,
        ..Question::default()
    }
}

/// Файл с несохранёнными правками под путём `path`.
fn edited(path: &Path, cx: &Cx<FileOps>) -> bool {
    let dirty = |open: &&PathBuf| cx.see::<Text>(open).is_some_and(|text| text.dirty);

    cx.ids::<Text>()
        .filter(|open| open.starts_with(path))
        .any(|open| dirty(&open))
}

/// Отказ: в `path` несохранённые правки.
fn unsaved(path: &Path, cx: &mut Cx<FileOps>) {
    let said = Phrase::UnsavedIn(&name_of(path)).to_string();
    cx.to(StatusMsg::Show(said));
}

/// Работа с диском `job`: ни повтор, ни сброс её не снимают, окно ждёт её конца.
fn work<V: Send + 'static>(
    name: &'static str,
    job: impl FnOnce(&dyn crate::world::World) -> V + Send + 'static,
) -> Query<V> {
    Query::new(Lane::Files, job).at(Slot::new(name)).keep()
}

/// Поле имени.
impl FileOps {
    fn number(&mut self) -> u64 {
        self.last += 1;

        self.last
    }

    /// Enter: негодное имя - отказ под полем, то же имя - поле закрыто.
    fn typed(&mut self, cx: &mut Cx<Self>) {
        let Some(name) = self.name.get(&()) else {
            return;
        };
        let (number, text) = (Some(name.number), name.field.text());
        let Some(fit) = fitting(text, name.new.is_some()) else {
            let error = match text.is_empty() {
                true => t(Label::NeedName).to_owned(),
                false => Phrase::BadName(&text).to_string(),
            };
            return self.refused(number, error, cx);
        };
        match name.new {
            Some(folder) => {
                let (path, dir) = (name.target.join(fit), folder || text.ends_with('/'));
                let job = work("create", move |_| create(path, dir));
                cx.query(job, move |answer| FileOpsMsg::Done {
                    name: number,
                    answer,
                });
            }
            None => {
                let (old, new) = (name.target.clone(), name.target.with_file_name(fit));
                if new == old {
                    self.name.remove(&(), cx);
                    return;
                }
                let job = work("places", move |_| match renamed(old, new)? {
                    FileOpResult::DestinationsChecked(transfer) => Ok(transfer),
                    _ => Err(NOTICE.into()),
                });
                cx.query(job, move |answer| FileOpsMsg::Checked {
                    name: number,
                    answer,
                });
            }
        }
    }

    /// Отказ: под полем имени, которое просило, если оно открыто, иначе в строке статуса.
    fn refused(&mut self, number: Option<Number>, error: String, cx: &mut Cx<Self>) {
        match self.named(number, cx) {
            Some(name) => name.error = Some(error),
            None => cx.to(StatusMsg::Fail(error)),
        }
    }

    /// Открытое поле имени с этим номером.
    fn named(&mut self, number: Option<Number>, cx: &mut Cx<Self>) -> Option<&mut Name> {
        let same = |name: &Name| Some(name.number) == number;
        if !self.name.get(&()).is_some_and(same) {
            return None;
        }

        self.name.get_mut(&(), cx)
    }

    /// Сделанное полем имени готово: оно закрыто.
    fn close_name(&mut self, number: Option<Number>, cx: &mut Cx<Self>) {
        if self.named(number, cx).is_some() {
            self.name.remove(&(), cx);
        }
    }

    /// Правка снимает отказ под полем.
    fn edit(&mut self, cx: &mut Cx<Self>, edit: impl FnOnce(&mut Field) -> Outcome) {
        if let Some(name) = self.name.get_mut(&(), cx)
            && edit(&mut name.field) == Outcome::Edited
        {
            name.error = None;
        }
    }

    fn pasted(&mut self, number: Number, pasted: Pasted, cx: &mut Cx<Self>) {
        match pasted {
            Ok(Some(clip)) => {
                if let Some(name) = self.named(Some(number), cx) {
                    name.field.paste(&clip.text);
                    name.error = None;
                }
            }
            Ok(None) => {}
            Err(error) => cx.to(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }
}

/// Корзина, перенос, буфер файлов, отмена.
impl FileOps {
    fn ask_trash(&mut self, path: PathBuf, dir: bool, cx: &mut Cx<Self>) {
        if edited(&path, cx) {
            return unsaved(&path, cx);
        }
        let (question, slot) = (trashing(&path, dir), Slot::of("trash", &path));
        cx.ask::<Popup>(Ask::Question(question), slot, move |answer| {
            let path = path.clone();

            FileOpsMsg::Trashing { path, answer }
        });
    }

    fn transfer(&mut self, paths: &[PathBuf], dir: &Path, copy: bool, cx: &mut Cx<Self>) {
        match plan(paths, dir, copy) {
            Err(refusal) => cx.to(StatusMsg::Show(refusal.into())),
            Ok(jobs) if jobs.is_empty() => {}
            Ok(jobs) => {
                let jobs = work("places", move |_| {
                    let jobs = check(jobs);

                    Ok(Transfer { copy, jobs })
                });
                let name = None;
                cx.query(jobs, move |answer| FileOpsMsg::Checked { name, answer });
            }
        }
    }

    fn clip(&mut self, paths: Vec<PathBuf>, cut: bool, cx: &mut Cx<Self>) {
        if paths.is_empty() {
            return;
        }
        let said = Phrase::Clipped {
            cut,
            count: paths.len(),
            paste: &cx.look().keys.get(K::EditPaste),
        };
        cx.to(StatusMsg::Show(said.to_string()));
        self.clip.insert((), Kept(ClipView { paths, cut }), cx);
    }

    /// Скопированное ложится в папку `dir` копией, вырезанное переносится и забывается.
    fn paste(&mut self, dir: &Path, cx: &mut Cx<Self>) {
        let Some(Kept(ClipView { paths, cut })) = self.clip.get(&()) else {
            let keys = &cx.look().keys;
            let said = Phrase::NothingToPaste {
                copy: &keys.get(K::EditCopy),
                cut: &keys.get(K::EditCut),
            };
            return cx.to(StatusMsg::Show(said.to_string()));
        };
        let (paths, cut) = (paths.clone(), *cut);
        if cut {
            self.clip.remove(&(), cx);
        }
        self.transfer(&paths, dir, !cut, cx);
    }

    /// Места проверены или о занятом ответили: вопрос о следующем занятом, а без вопросов -
    /// перенос. Правленого текста перенос не замещает: в корзине лёг бы файл без правок.
    fn proceed(&mut self, name: Option<Number>, transfer: Transfer, cx: &mut Cx<Self>) {
        if transfer.taken().is_some() {
            let (question, number) = (taken(&transfer), self.number());
            let slot = Slot::of("taken", Path::new(&number.to_string()));
            self.asked.insert(number, (name, transfer));
            return cx.ask::<Popup>(Ask::Question(question), slot, move |answer| {
                FileOpsMsg::Taken { number, answer }
            });
        }
        let replaced = transfer
            .jobs
            .iter()
            .filter(|job| job.take == CollisionPolicy::Replace);
        if let Some(job) = replaced.into_iter().find(|job| edited(&job.to, cx)) {
            return unsaved(&job.to, cx);
        }
        let sign = match transfer.copy {
            true => Sign::Copying,
            false => Sign::Moving,
        };
        let job = work("transfer", move |world| Ok(moved(transfer, world)));
        cx.query(job.sign(sign), move |answer| FileOpsMsg::Done {
            name,
            answer,
        });
    }

    fn answered(&mut self, number: u64, answer: Reply<Picked>, cx: &mut Cx<Self>) {
        let Some((name, mut transfer)) = self.asked.remove(&number) else {
            return;
        };
        let Reply::Answered(Picked::Option { option, checks }) = answer else {
            return;
        };
        if let Some(&take) = TAKEN.get(option) {
            transfer.answer(take, checks.first() == Some(&true));
            self.proceed(name, transfer, cx);
        }
    }

    fn undo(&mut self, back: bool, cx: &mut Cx<Self>) {
        if self.history.busy {
            return cx.to(StatusMsg::Show(t(Label::UndoBusy).into()));
        }
        let stack = match back {
            true => &mut self.history.undo,
            false => &mut self.history.redo,
        };
        let Some(record) = stack.last() else {
            let nothing = match back {
                true => Label::NothingToUndo,
                false => Label::NothingToRedo,
            };
            return cx.to(StatusMsg::Show(t(nothing).into()));
        };
        let lost = record.steps.iter().find_map(|step| match step {
            Step::Trash { path, .. } if edited(path, cx) => Some(path),
            _ => None,
        });
        if let Some(path) = lost {
            return unsaved(path, cx);
        }
        let Some(record) = stack.pop() else {
            return;
        };
        self.running = Some(record.clone());
        self.history.busy = true;
        let job = work("undo", move |world| {
            FileOpResult::Undone(run(record, back, world))
        });
        cx.query(job, move |answer| FileOpsMsg::Undone { back, answer });
    }

    /// Отмена или повтор сделаны: дерево и тексты следуют за каждым шагом, обратные шаги ложатся в
    /// другую историю, несделанные остаются.
    fn undone(&mut self, back: bool, answer: Answer<FileOpResult>, cx: &mut Cx<Self>) {
        let running = self.running.take();
        self.history.busy = false;
        let ran = match answer {
            Answer::Fresh(FileOpResult::Undone(ran)) => ran,
            _ => {
                let Some(Record { what, steps }) = running else {
                    return;
                };

                UndoOutcome {
                    what,
                    back,
                    effects: Vec::new(),
                    inverse: Vec::new(),
                    left: steps,
                    failed: Some(NOTICE.into()),
                }
            }
        };
        let what = ran.what;
        let history = &mut self.history;
        let (same, other) = match back {
            true => (&mut history.undo, &mut history.redo),
            false => (&mut history.redo, &mut history.undo),
        };
        for (stack, steps) in [(same, ran.left), (other, ran.inverse)] {
            if !steps.is_empty() {
                let what = what.clone();
                stack.push(Record { what, steps });
            }
        }
        for effect in ran.effects {
            self.made(None, effect, cx);
        }
        let what = &what;
        cx.to(match ran.failed {
            Some(reason) => {
                let reason = &reason;

                StatusMsg::Fail(Phrase::NotDone { back, what, reason }.to_string())
            }
            None => StatusMsg::Show(Phrase::Done { back, what }.to_string()),
        });
    }

    fn done(
        &mut self,
        name: Option<Number>,
        answer: Answer<Result<FileOpResult, String>>,
        cx: &mut Cx<Self>,
    ) {
        match answer {
            Answer::Fresh(Ok(done)) => self.made(name, done, cx),
            Answer::Fresh(Err(error)) => self.refused(name, error, cx),
            _ => self.refused(name, NOTICE.into(), cx),
        }
    }

    /// Сделано на диске: запись отмены, тексты и дерево - за диском.
    fn made(&mut self, name: Option<Number>, done: FileOpResult, cx: &mut Cx<Self>) {
        match done {
            FileOpResult::Created(path, dir, undo) => {
                log!("создан {}", path.display());
                self.history.record(act(Label::ActCreating, &path), undo);
                self.close_name(name, cx);
                let (changed, chosen) = (vec![path.clone()], vec![path.clone()]);
                cx.to(FilesMsg::Done { changed, chosen });
                if !dir {
                    let (at, show) = (None, true);
                    let how = How {
                        show,
                        ..How::default()
                    };
                    cx.to(TextsMsg::Open { path, at, how });
                }
            }
            FileOpResult::Transferred {
                copy,
                pairs,
                failed,
                undo,
            } => {
                self.history.record(transferred_what(copy, &pairs), undo);
                let mut changed = Vec::new();
                for (old, new) in &pairs {
                    let (from, to) = (old.display(), new.display());
                    if copy {
                        log!("скопирован {from} в {to}");
                    } else {
                        log!("перенесён {from} в {to}");
                        let (old, new) = (old.clone(), new.clone());
                        changed.push(old.clone());
                        cx.emit(FileOpsEvent::Moved { old, new });
                    }
                    changed.push(new.clone());
                }
                let chosen = pairs.into_iter().map(|(_, new)| new).collect();
                cx.to(FilesMsg::Done { changed, chosen });
                match failed.is_empty() {
                    true => self.close_name(name, cx),
                    false => self.refused(name, failed.join("; "), cx),
                }
            }
            FileOpResult::Trashed(path, undo) => {
                log!("убран в корзину {}", path.display());
                self.history.record(act(Label::ActDeleting, &path), undo);
                // Текст, в котором тем временем появились правки, остаётся: они больше нигде.
                let clean = cx.ids::<Text>().filter(|open| {
                    open.starts_with(&path) && cx.see::<Text>(open).is_some_and(|it| !it.dirty)
                });
                let paths: Vec<PathBuf> = clean.cloned().collect();
                if !paths.is_empty() {
                    cx.to(TextsMsg::Close { paths });
                }
                let (changed, chosen) = (vec![path], Vec::new());
                cx.to(FilesMsg::Done { changed, chosen });
            }
            FileOpResult::DestinationsChecked(_) | FileOpResult::Undone(_) => {}
        }
    }
}

impl Component for FileOps {
    const PART: Part = Part::FileOps;
    const WATCHES: &'static [Family] = &[];
    type Msg = FileOpsMsg;
    type Event = FileOpsEvent;

    fn handle(&mut self, msg: FileOpsMsg, cx: &mut Cx<Self>) {
        match msg {
            FileOpsMsg::Create { base, folder } => {
                let name = Name::create(self.number(), base, folder);
                self.name.insert((), name, cx);
            }
            FileOpsMsg::Rename { path, dir } => {
                let name = Name::rename(self.number(), path, dir);
                self.name.insert((), name, cx);
            }
            FileOpsMsg::Trash { path, dir } => self.ask_trash(path, dir, cx),
            FileOpsMsg::Trashing { path, answer } => {
                if !matches!(answer, Reply::Answered(Picked::Option { option: 1, .. })) {
                    return;
                }
                let job = work("trash", move |world| trash(path, world));
                let name = None;
                cx.query(job, move |answer| FileOpsMsg::Done { name, answer });
            }
            FileOpsMsg::Transfer { paths, dir, copy } => self.transfer(&paths, &dir, copy, cx),
            FileOpsMsg::Clip { paths, cut } => self.clip(paths, cut, cx),
            FileOpsMsg::Paste { dir } => self.paste(&dir, cx),
            FileOpsMsg::Undo { back } => self.undo(back, cx),
            FileOpsMsg::Checked { name, answer } => match answer {
                Answer::Fresh(Ok(transfer)) => self.proceed(name, transfer, cx),
                Answer::Fresh(Err(error)) => self.refused(name, error, cx),
                _ => self.refused(name, NOTICE.into(), cx),
            },
            FileOpsMsg::Taken { number, answer } => self.answered(number, answer, cx),
            FileOpsMsg::Done { name, answer } => self.done(name, answer, cx),
            FileOpsMsg::Undone { back, answer } => self.undone(back, answer, cx),
            FileOpsMsg::Pasted(number, pasted) => self.pasted(number, pasted, cx),
        }
    }

    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Act(K::ListAccept, _) => self.typed(cx),
            Input::Act(K::CommonCancel, _) | Input::Close => _ = self.name.remove(&(), cx),
            Input::Text(text) => self.edit(cx, |field| field.typed(&text)),
            Input::Act(act, _) => {
                let Some(name) = self.name.get_mut(&(), cx) else {
                    return;
                };
                let number = name.number;
                let pasted = move |pasted| FileOpsMsg::Pasted(number, pasted);
                if name.field.serve(act, pasted, cx) == Outcome::Edited {
                    name.error = None;
                }
            }
            Input::Pointer {
                at,
                button: Button::Left,
                clicks,
                ..
            } => {
                let extend = cx.see::<Held>(&()).is_some_and(|it| it.has(Mods::SHIFT));
                self.point(at, cx, |field, at, by| {
                    field.press(at, (clicks, extend), by);
                });
                cx.grab(Grab::Field);
            }
            Input::Drag { at, .. } => self.point(at, cx, Field::pull),
            _ => {}
        }
    }

    fn under(&self, _: &AreaId, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
        self.under_name(at, now, seen)
    }

    /// Запомненное и история остаются; поле имени и вопросы сняты. Начатое на диске доходит до
    /// конца, и его итог придёт.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = FileOps {
            clip: std::mem::take(&mut self.clip),
            history: std::mem::take(&mut self.history),
            last: self.last,
            ..FileOps::default()
        };
        self.history.busy = false;
    }
}
