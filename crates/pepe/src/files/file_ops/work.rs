//! Работа `FileOps`: строка имени и окошки по вопросам, потоки работы с диском и их итоги -
//! запись отмены, дерево, тексты, строка статуса.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use crate::app::Answer;
use crate::app::ask::{Pending, Ticket};
use crate::app::{Component, Cx, Fact, Fx, Layers, Part};
use crate::chrome::busy::msg::BackgroundWork;
use crate::chrome::busy::msg::BusyMsg;
use crate::chrome::notice::msg::NoticeMsg;
use crate::chrome::popup::Popup;
use crate::chrome::popup::modal::{self, BOTH, GO, REPLACE, SKIP};
use crate::chrome::popup::msg::{PopupAnswer, PopupMsg};
use crate::editor::texts::msg::{How, TextsMsg};
use crate::files::file_ops::msg::{FileOpsAnswer, FileOpsMsg};
use crate::files::file_ops::naming::{name, refusal, stem};
use crate::files::file_ops::{Asked, FileOps};
use crate::files::msg::FilesMsg;
use crate::infra::guard::NOTICE;
use crate::infra::util;
use crate::paint::Focus;
use crate::search::prompt::Prompt;
use crate::search::prompt::msg::{PromptAnswer, PromptKind, PromptMsg};
use crate::text::{Phrase, Text, t};
use pepe_lib::files::file_moves::{check, plan, transfer_one};
use pepe_lib::files::file_undo::{Record, about, mark, run};
use pepe_lib::files::{
    file_moves::{CollisionPolicy, Job, Transfer},
    file_undo::{FileOpResult, Step, UndoOutcome},
};
use pepe_ui::keys::Act;

/// Потоки в трассе.
const CREATE_THREAD: &str = "создание";
const CHECK_THREAD: &str = "проверка мест";
const TRANSFER_THREAD: &str = "перенос";
const TRASH_THREAD: &str = "корзина";
const UNDO_THREAD: &str = "отмена";

/// Что даёт Ctrl+Z в дереве.
enum Undo {
    /// Отмена или повтор уже идут.
    Busy,
    /// Нечего отменять или повторять.
    Empty,
    /// Шаг уносит в корзину папку с несохранёнными правками в файле с этим именем.
    Dirty(PathBuf),
    /// Запись, которую делать.
    Run(Record),
}

impl FileOps {
    /// Строка имени: нового в каталоге `target` (`folder` - папки) или нового имени `target`
    /// (`rename` - имя и папка ли это; без расширения выделено). Прежняя строка имени снята.
    fn ask_name(
        &mut self,
        target: PathBuf,
        folder: bool,
        rename: Option<(String, bool)>,
        fx: &mut Fx<Self>,
    ) {
        if let Some(ticket) = self.prompt() {
            self.asked.take(ticket);
            fx.to(PromptMsg::Close(ticket));
        }
        (self.target, self.folder, self.error) = (target, folder, None);
        self.renaming = rename.is_some();
        let (kind, text, select) = match rename {
            Some((name, dir)) => {
                let select = Some((0, stem(&name, dir)));
                (PromptKind::Rename, name, select)
            }
            None => (PromptKind::Create, String::new(), None),
        };
        let (ticket, asker) = fx.ask::<Prompt>();
        self.asked.wait(ticket, Asked::Name);
        fx.to(PromptMsg::Ask {
            kind,
            text,
            select,
            replace: None,
            close_on_submit: false,
            asker,
        });
    }

    /// Убрать `path` (имя `name`, папка ли `dir`) в корзину: с правками под ним - отказ, иначе
    /// окошко.
    fn ask_trash(&mut self, path: PathBuf, name: &str, dir: bool, fx: &mut Fx<Self>) {
        if self.dirty_under(&path) {
            return fx.to(NoticeMsg::Show(Phrase::UnsavedIn(&name).to_string()));
        }
        let question = Box::new(modal::trash(&path, dir));
        let (ticket, asker) = fx.ask::<Popup>();
        self.asked.wait(ticket, Asked::Trash(path));
        fx.to(PopupMsg::Ask {
            question,
            focus: Focus::Button(GO),
            asker,
        });
    }

    /// Под путём `path` открыт текст с правками.
    fn dirty_under(&self, path: &Path) -> bool {
        (self.dirty.iter()).any(|(open, dirty)| *dirty && open.starts_with(path))
    }

    /// Перенести или скопировать (`copy`) `paths` в папку `dir`: отказ - в строку статуса,
    /// иначе места назначения проверяются в фоне.
    fn transfer(&mut self, paths: &[PathBuf], dir: &Path, copy: bool, fx: &mut Fx<Self>) {
        match plan(paths, dir, copy) {
            Err(refusal) => fx.to(NoticeMsg::Show(refusal.into())),
            Ok(jobs) if jobs.is_empty() => {}
            Ok(jobs) => {
                let job = move || {
                    let jobs = check(jobs);
                    FileOpsMsg::Done(Ok(FileOpResult::DestinationsChecked(Transfer {
                        copy,
                        jobs,
                    })))
                };
                fx.background(CHECK_THREAD, job, lost());
            }
        }
    }

    /// Ctrl+V: скопированное ложится в папку `dir` копией, вырезанное переносится и забывается.
    fn paste(&mut self, dir: &Path, cx: &Cx, fx: &mut Fx<Self>) {
        let Some((paths, cut)) = self.clip.clone() else {
            let nothing = Phrase::NothingToPaste {
                copy: &cx.measure.key(Act::EditCopy),
                cut: &cx.measure.key(Act::EditCut),
            };
            return fx.to(NoticeMsg::Show(nothing.to_string()));
        };
        if cut {
            self.clip = None;
        }
        self.transfer(&paths, dir, !cut, fx);
    }

    /// Ctrl+Z (`back`) и Ctrl+Shift+Z: шаги записи - в фоне.
    fn undo(&mut self, back: bool, fx: &mut Fx<Self>) {
        let record = match self.pick_undo(back) {
            Undo::Busy => return fx.to(NoticeMsg::Show(t(Text::UndoBusy).into())),
            Undo::Empty => {
                let nothing = match back {
                    true => t(Text::NothingToUndo),
                    false => t(Text::NothingToRedo),
                };
                return fx.to(NoticeMsg::Show(nothing.into()));
            }
            Undo::Dirty(path) => {
                let name = util::name(&path);
                return fx.to(NoticeMsg::Show(Phrase::UnsavedIn(&name).to_string()));
            }
            Undo::Run(record) => record,
        };
        // Упавший поток не сделал ни шага: запись остаётся.
        let lost = UndoOutcome {
            what: record.what.clone(),
            back,
            effects: Vec::new(),
            inverse: Vec::new(),
            left: record.steps.clone(),
            failed: Some(NOTICE.into()),
        };
        let lost = FileOpsMsg::Done(Ok(FileOpResult::Undone(lost)));
        let job = move || FileOpsMsg::Done(Ok(FileOpResult::Undone(run(record, back))));
        fx.background(UNDO_THREAD, job, lost);
    }

    /// Запись, которую делать по Ctrl+Z (`back`) и Ctrl+Shift+Z.
    fn pick_undo(&mut self, back: bool) -> Undo {
        if self.history.busy {
            return Undo::Busy;
        }
        let stack = match back {
            true => &mut self.history.undo,
            false => &mut self.history.redo,
        };
        let Some(record) = stack.pop() else {
            return Undo::Empty;
        };
        let dirty = |path: &Path| (self.dirty.iter()).any(|(open, d)| *d && open.starts_with(path));
        let found = record.steps.iter().find_map(|step| match step {
            Step::Trash { path, .. } if dirty(path) => Some(path.clone()),
            _ => None,
        });
        if let Some(path) = found {
            stack.push(record);
            return Undo::Dirty(path);
        }
        self.history.busy = true;

        Undo::Run(record)
    }

    /// Ответ строки имени или окошка.
    fn answered(&mut self, ticket: Ticket, answer: Answer, fx: &mut Fx<Self>) {
        match answer {
            Answer::Prompt(answer) => self.named(ticket, *answer, fx),
            Answer::Popup(answer) => self.pressed(ticket, *answer, fx),
            _ => {}
        }
    }

    /// Ответ строки имени: набор снимает ошибку, Enter делает, закрытие забывает строку.
    fn named(&mut self, ticket: Ticket, answer: PromptAnswer, fx: &mut Fx<Self>) {
        match answer {
            PromptAnswer::Typing { .. } => {
                if self.asked.get(ticket).is_some() && self.error.take().is_some() {
                    fx.redraw();
                }
            }
            PromptAnswer::Typed { text, .. } => {
                if self.asked.get(ticket).is_some() {
                    self.typed(ticket, &text, fx);
                }
            }
            PromptAnswer::Dismissed => {
                self.asked.take(ticket);
                self.error = None;
            }
        }
    }

    /// Enter в строке имени с набранным `text`: создать или переименовать в фоне; негодное имя -
    /// ошибка под полем, то же имя - строка закрыта.
    fn typed(&mut self, ticket: Ticket, text: &str, fx: &mut Fx<Self>) {
        let rename = self.renaming;
        let Some(name) = name(text, !rename) else {
            self.error = Some(match text.is_empty() {
                true => t(Text::NeedName).into(),
                false => Phrase::BadName(&text).to_string(),
            });
            return fx.redraw();
        };
        if !rename {
            let (path, dir) = (self.target.join(name), self.folder || text.ends_with('/'));
            return fx.background(CREATE_THREAD, move || create(path, dir), lost());
        }
        let (old, new) = (self.target.clone(), self.target.with_file_name(name));
        if new == old {
            self.asked.take(ticket);
            return fx.to(PromptMsg::Close(ticket));
        }
        let job = move || FileOpsMsg::Done(renamed(old, new));
        fx.background(CHECK_THREAD, job, lost());
    }

    /// Нажата кнопка окошка корзины или занятого места; окошко снято без ответа - вопрос забыт.
    fn pressed(&mut self, ticket: Ticket, answer: PopupAnswer, fx: &mut Fx<Self>) {
        let Some(asked) = self.asked.take(ticket) else {
            return;
        };
        let PopupAnswer::Pressed { button, checks } = answer else {
            return;
        };
        match asked {
            Asked::Trash(path) if button == GO => {
                fx.background(TRASH_THREAD, move || trash(path), lost())
            }
            Asked::Taken(mut transfer) => {
                let take = match button {
                    REPLACE => CollisionPolicy::Replace,
                    SKIP => CollisionPolicy::Skip,
                    BOTH => CollisionPolicy::Copy,
                    // Esc отменяет весь перенос.
                    _ => return,
                };
                transfer.answer(take, checks.first() == Some(&true));
                self.proceed(transfer, fx);
            }
            Asked::Trash(_) | Asked::Name => {}
        }
    }

    /// Места проверены или о занятом ответили: следующий вопрос о занятом месте, без вопросов -
    /// перенос в фоне.
    fn proceed(&mut self, transfer: Transfer, fx: &mut Fx<Self>) {
        if transfer.taken().is_some() {
            let question = Box::new(modal::taken(&transfer));
            let (ticket, asker) = fx.ask::<Popup>();
            self.asked.wait(ticket, Asked::Taken(transfer));
            return fx.to(PopupMsg::Ask {
                question,
                focus: Focus::Button(BOTH),
                asker,
            });
        }
        let work = match transfer.copy {
            true => BackgroundWork::Copying,
            false => BackgroundWork::Moving,
        };
        self.moving = Some(work);
        let by = fx.by();
        fx.to(BusyMsg::Begin { work, by });
        fx.background(TRANSFER_THREAD, move || moved(transfer), lost());
    }

    /// Работа с диском кончилась: итог - дереву, текстам и отмене; отказ - под полем имени или в
    /// строку статуса.
    fn done(&mut self, done: Result<FileOpResult, String>, fx: &mut Fx<Self>) {
        let transferred = matches!(done, Ok(FileOpResult::Transferred { .. }) | Err(_));
        if let Some(work) = self.moving.take_if(|_| transferred) {
            let by = fx.by();
            fx.to(BusyMsg::End { work, by });
        }
        match done {
            Ok(FileOpResult::DestinationsChecked(transfer)) => self.proceed(transfer, fx),
            Ok(FileOpResult::Undone(ran)) => self.undone(ran, fx),
            Ok(done) => self.made(done, fx),
            Err(error) => self.refused(error, fx),
        }
        fx.redraw();
    }

    /// Сделано на диске: запись отмены, дерево и тексты следуют за диском.
    fn made(&mut self, done: FileOpResult, fx: &mut Fx<Self>) {
        match done {
            FileOpResult::Created(path, dir, undo) => {
                log!("создан {}", path.display());
                let what = act(Text::ActCreating, &path);
                self.history.record(what, undo);
                self.close_name(fx);
                fx.to(FilesMsg::Reread(path.clone()));
                fx.to(FilesMsg::Choose(vec![path.clone()]));
                if !dir {
                    let how = How::default();
                    fx.to(TextsMsg::Open {
                        path,
                        at: None,
                        how,
                    });
                }
            }
            FileOpResult::Transferred {
                copy,
                pairs,
                failed,
                undo,
            } => {
                self.history.record(transferred_what(copy, &pairs), undo);
                self.transferred(copy, pairs, fx);
                match failed.is_empty() {
                    true => self.close_name(fx),
                    false => self.refused(failed.join("; "), fx),
                }
            }
            FileOpResult::Trashed(path, undo) => {
                log!("убран в корзину {}", path.display());
                self.history.record(act(Text::ActDeleting, &path), undo);
                // Текст, в котором за время удаления появились правки, остаётся: он больше
                // нигде не лежит.
                fx.to(TextsMsg::DropClean {
                    under: path.clone(),
                });
                fx.to(FilesMsg::Reread(path));
            }
            FileOpResult::DestinationsChecked(_) | FileOpResult::Undone(_) => {}
        }
    }

    /// Пути `pairs` скопированы (`copy`) или перенесены: открытое переезжает за путями, дерево
    /// перечитывает каталоги и выбирает новые пути.
    fn transferred(&mut self, copy: bool, pairs: Vec<(PathBuf, PathBuf)>, fx: &mut Fx<Self>) {
        for (old, new) in &pairs {
            match copy {
                true => log!("скопирован {} в {}", old.display(), new.display()),
                false => {
                    log!("перенесён {} в {}", old.display(), new.display());
                    fx.fact(Fact::Moved(old.clone(), new.clone()));
                    fx.to(FilesMsg::Reread(old.clone()));
                }
            }
            fx.to(FilesMsg::Reread(new.clone()));
        }
        let chosen: Vec<PathBuf> = pairs.into_iter().map(|(_, new)| new).collect();
        if !chosen.is_empty() {
            fx.to(FilesMsg::Choose(chosen));
        }
    }

    /// Отмена или повтор сделаны на диске: дерево и тексты следуют за каждым шагом, обратные
    /// шаги ложатся в другую историю, несделанные остаются.
    fn undone(&mut self, ran: UndoOutcome, fx: &mut Fx<Self>) {
        for effect in ran.effects {
            self.made(effect, fx);
        }
        let (what, back) = (ran.what, ran.back);
        self.history.busy = false;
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
        match ran.failed {
            Some(reason) => {
                let reason = &reason;
                let what = &what;
                fx.to(NoticeMsg::Fail(
                    Phrase::NotDone { back, what, reason }.to_string(),
                ));
            }
            None => fx.to(NoticeMsg::Show(
                Phrase::Done { back, what: &what }.to_string(),
            )),
        }
    }

    /// Сделанное строкой имени готово: строка закрыта, если она ещё открыта.
    fn close_name(&mut self, fx: &mut Fx<Self>) {
        if let Some(ticket) = self.prompt() {
            self.asked.take(ticket);
            self.error = None;
            fx.to(PromptMsg::Close(ticket));
        }
    }

    /// Отказ: под строкой имени, если она открыта, иначе - в строке статуса.
    fn refused(&mut self, error: String, fx: &mut Fx<Self>) {
        match self.prompt() {
            Some(_) => self.error = Some(error),
            None => fx.to(NoticeMsg::Fail(error)),
        }
    }
}

impl Component for FileOps {
    const PART: Part = Part::FileOps;
    type Msg = FileOpsMsg;
    type Answer = FileOpsAnswer;

    fn handle(&mut self, msg: FileOpsMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            FileOpsMsg::AskCreate { base, folder } => self.ask_name(base, folder, None, fx),
            FileOpsMsg::AskRename { path, name, dir } => {
                self.ask_name(path, false, Some((name, dir)), fx)
            }
            FileOpsMsg::AskTrash { path, name, dir } => self.ask_trash(path, &name, dir, fx),
            FileOpsMsg::Transfer { paths, dir, copy } => self.transfer(&paths, &dir, copy, fx),
            FileOpsMsg::Clip { paths, cut } => self.clip(paths, cut, cx, fx),
            FileOpsMsg::Paste { dir } => self.paste(&dir, cx, fx),
            FileOpsMsg::Undo { back } => self.undo(back, fx),
            FileOpsMsg::Done(done) => self.done(done, fx),
            FileOpsMsg::Clipped { asker } => {
                fx.answer(asker, FileOpsAnswer::Clipped(self.clipped()));
            }
            FileOpsMsg::Answered(ticket, answer) => self.answered(ticket, answer, fx),
        }
    }

    /// Копия открытых текстов; сброшенный `Prompt` или `Popup` - их вопросы забыты.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, _: &mut Fx<Self>) {
        self.copy(fact);
        if let Fact::Reset(part) = fact {
            self.forget(*part);
        }
    }

    fn layers(&self) -> Layers {
        Layers::default()
    }

    fn waits_on(&self, part: Part) -> bool {
        self.asked.waits_on(part)
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    fn next_deadline(&self) -> Option<(std::time::Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: std::time::Instant, _: &mut Cx, _: &mut Fx<Self>) {}

    /// Строка имени, окошки и знак переноса забываются (их снимают `Prompt`, `Popup` и `Busy`);
    /// вырезанное, отмена и копия текстов остаются.
    fn reset_after_panic(&mut self) {
        (self.error, self.moving) = (None, None);
        self.asked = Pending::default();
    }
}

/// Отказ упавшего потока.
fn lost() -> FileOpsMsg {
    FileOpsMsg::Done(Err(NOTICE.into()))
}

/// Название действия `act` над путём `path` для отмены и строки статуса.
fn act(act: Text, path: &Path) -> String {
    Phrase::Act {
        act,
        name: &util::name(path),
    }
    .to_string()
}

/// Название переноса, переименования или копирования (`copy`) пар `pairs`.
fn transferred_what(copy: bool, pairs: &[(PathBuf, PathBuf)]) -> String {
    match (copy, pairs) {
        (true, _) => about(Text::ActCopying, pairs),
        (false, [(old, new)]) if old.parent() == new.parent() => about(Text::ActRenaming, pairs),
        (false, _) => about(Text::ActMoving, pairs),
    }
}

/// Создаёт файл или папку (`dir`) `path` с недостающими каталогами над ним; занятое место -
/// отказ.
fn create(path: PathBuf, dir: bool) -> FileOpsMsg {
    let top = (path.ancestors())
        .take_while(|path| path.symlink_metadata().is_err())
        .last()
        .unwrap_or(&path)
        .to_owned();
    let made = match dir {
        // Папка на месте существующей - тоже занятое место.
        true if path.symlink_metadata().is_ok() => Err(io::ErrorKind::AlreadyExists.into()),
        true => fs::create_dir_all(&path),
        false => (path.parent().map_or(Ok(()), fs::create_dir_all))
            .and_then(|()| OpenOptions::new().write(true).create_new(true).open(&path))
            .map(|_| ()),
    };
    let made = made.map(|()| {
        let mark = mark(&top);
        FileOpResult::Created(path.clone(), dir, vec![Step::Trash { path: top, mark }])
    });

    FileOpsMsg::Done(made.map_err(|error| refusal(&path, &error)))
}

/// Переименование `old` в `new` - перенос в ту же папку; занятое имя - отказ.
fn renamed(old: PathBuf, new: PathBuf) -> Result<FileOpResult, String> {
    if new.symlink_metadata().is_ok() {
        return Err(refusal(&new, &io::ErrorKind::AlreadyExists.into()));
    }
    let jobs = vec![Job {
        from: old,
        to: new,
        take: CollisionPolicy::Free,
    }];

    Ok(FileOpResult::DestinationsChecked(Transfer {
        copy: false,
        jobs,
    }))
}

/// Убирает `path` в корзину.
fn trash(path: PathBuf) -> FileOpsMsg {
    let trashed = crate::platform::trash(&path).map(|id| {
        let undo = id.map(|id| Step::Restore {
            path: path.clone(),
            id,
        });
        FileOpResult::Trashed(path, undo.into_iter().collect())
    });

    FileOpsMsg::Done(trashed)
}

/// Переносит или копирует пути `transfer`; шаги отмены - в обратном порядке.
fn moved(transfer: Transfer) -> FileOpsMsg {
    let Transfer { copy, jobs } = transfer;
    let (mut pairs, mut failed, mut undo) = (Vec::new(), Vec::new(), Vec::new());
    for job in &jobs {
        match transfer_one(job, copy, &mut undo) {
            Ok(Some(to)) => pairs.push((job.from.clone(), to)),
            Ok(None) => {}
            Err(error) => failed.push(error),
        }
    }
    undo.reverse();

    FileOpsMsg::Done(Ok(FileOpResult::Transferred {
        copy,
        pairs,
        failed,
        undo,
    }))
}
