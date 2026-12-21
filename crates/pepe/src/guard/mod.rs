//! Закрытие окна и вкладок с несохранёнными правками.

pub mod msg;
pub mod view;

use std::{collections::BTreeMap, path::PathBuf};

use pepe_ui::text::{Text as Label, t};

use crate::session::msg::SessionMsg;
use crate::{
    disk::{msg::DiskEvent, view::PendingWrite},
    exec::{
        Component, ComponentId, ComputeView, Cx, Event, ExecEvent, QuestionId, Reply, Responder,
        Service, TrackedMap, TrackingReader, ViewId, ViewTypeId, views_from_state,
        work::RequestSlot,
    },
    popup::{
        Popup,
        msg::{Ask, Choice, Picked, Question},
    },
    texts::{msg::TextsMsg, view::Text},
};
use msg::{GuardMsg, Leave};
use view::ExitPending;

/// Чего ждёт закрытие окна.
enum Quit {
    /// Конца записи: проверки заново.
    Check,
    /// Записи файлов, о которых ответили "Сохранить".
    Confirmed(Waiting),
}

/// Файлы и ревизия текста каждого, о которой ответили: по ней узнаётся переименованный.
type Waiting = BTreeMap<PathBuf, u64>;

#[derive(Default)]
pub struct Guard {
    quitting: TrackedMap<Quit>,
    /// Вкладки, которые закроются после записи.
    closing: Waiting,
    asked: Option<Asked>,
    /// Смена проекта ждёт ответа.
    leaving: Option<Leaving>,
    /// Вопрос о правках при смене проекта.
    leave_asked: Option<Asked>,
}

/// Кто спросил о смене проекта и записи каких файлов она ждёт после "Сохранить".
struct Leaving {
    asker: Responder<Guard>,
    waiting: Option<Waiting>,
}

views_from_state! { Guard {
    quitting: Quit[id: ()] => { ExitPending(id) }
} }

impl ComputeView<ExitPending> for Quit {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) {}
}

/// Место вопроса о правках.
const ASKED: RequestSlot = RequestSlot::new("unsaved");
/// Место вопроса о правках при смене проекта.
const LEAVE: RequestSlot = RequestSlot::new("leave");

/// Варианты вопроса; надпись "Сохранить" - по отмеченным строкам.
const DROP: usize = 0;
const CANCEL: usize = 1;
const SAVE: usize = 2;

/// Вопрос о правках в `files`: закрыть окно (`exit`) или вкладки.
fn question(exit: bool, files: &Waiting) -> Ask {
    let title = match exit {
        true => Label::SaveBeforeQuit,
        false => Label::SaveBeforeClose,
    };
    let row = |path: &PathBuf| (path.to_string_lossy().into_owned(), true);

    Ask::Question(Question {
        title: t(title).into(),
        text: t(Label::UnsavedWillBeLost).into(),
        checks: files.keys().map(row).collect(),
        paths: true,
        options: vec![
            Choice::danger(t(Label::DontSave)),
            Choice::new(t(Label::Cancel)),
            Choice::new(""),
        ],
        primary: SAVE,
        cancel: Some(CANCEL),
        save: Some((SAVE, exit)),
        ..Question::default()
    })
}

/// Файлы открытого вопроса.
struct Asked {
    waiting: Waiting,
    /// Ревизии его строк: по ним флажок находит свой файл и после переименования.
    rows: Vec<u64>,
}

impl Asked {
    /// Отмеченные и прочие файлы ответа.
    fn split(self, checks: &[bool]) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let on = |known: &u64| {
            self.rows
                .iter()
                .zip(checks)
                .any(|(row, &on)| on && row == known)
        };
        let (on, off): (Waiting, Waiting) = self.waiting.into_iter().partition(|(_, it)| on(it));

        (on.into_keys().collect(), off.into_keys().collect())
    }
}

fn is_dirty(path: &PathBuf, cx: &Cx<Guard>) -> bool {
    cx.read::<Text>(path).is_some_and(|text| text.dirty)
}

/// Нынешнее на диске, и ничего не пишется.
fn is_written(path: &PathBuf, cx: &Cx<Guard>) -> bool {
    !is_dirty(path, cx) && cx.read::<PendingWrite>(path).is_none()
}

fn revision(path: &PathBuf, cx: &Cx<Guard>) -> Option<u64> {
    cx.read::<Text>(path).map(|text| text.revision())
}

/// Ждущее - за своими текстами: закрытых нет, переименованные - под новым именем.
fn follow(waiting: Waiting, cx: &Cx<Guard>) -> Waiting {
    let now = |(path, known): (PathBuf, u64)| {
        let moved = || cx.ids::<Text>().find(|it| revision(it, cx) == Some(known));
        let now = match revision(&path, cx) {
            Some(_) => Some(path),
            None => moved().cloned(),
        };

        now.map(|path| (path, known))
    };

    waiting.into_iter().filter_map(now).collect()
}

impl Guard {
    /// Закрывает окно: идёт запись - после неё, есть правки - с вопросом.
    fn quit(&mut self, cx: &mut Cx<Self>) {
        if cx.ids::<PendingWrite>().next().is_some() {
            self.quitting.insert((), Quit::Check, cx);
            return;
        }
        let dirty = cx.ids::<Text>().filter(|path| is_dirty(path, cx));
        let dirty: Vec<PathBuf> = dirty.cloned().collect();
        if dirty.is_empty() {
            return cx.send(SessionMsg::Exit);
        }
        let question = self.asked(true, dirty, cx);
        cx.ask::<Popup>(question, ASKED, GuardMsg::QuitAnswered);
    }

    /// Закрывает правленые тексты: чьё нынешнее уже пишется - после записи, прочие - с вопросом.
    fn close(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        let written = |path: &PathBuf| cx.read::<PendingWrite>(path).copied() == revision(path, cx);
        let (written, asked): (Vec<_>, Vec<_>) = paths.into_iter().partition(written);
        self.close_written(written, cx);
        if asked.is_empty() {
            return;
        }
        let question = self.asked(false, asked, cx);
        cx.ask::<Popup>(question, ASKED, GuardMsg::CloseAnswered);
    }

    /// Вопрос о файлах `paths` открывается.
    fn asked(&mut self, exit: bool, paths: Vec<PathBuf>, cx: &Cx<Self>) -> Ask {
        let waiting = Self::waiting(paths, cx);
        let question = question(exit, &waiting);
        let rows = waiting.values().copied().collect();
        self.asked = Some(Asked { waiting, rows });

        question
    }

    fn waiting(paths: Vec<PathBuf>, cx: &Cx<Self>) -> Waiting {
        let known = |path: PathBuf| revision(&path, cx).map(|known| (path, known));

        paths.into_iter().filter_map(known).collect()
    }

    /// Сменить проект: правок нет - сразу, есть - с вопросом; прежний спросивший получает отказ.
    fn leave(&mut self, asker: Responder<Guard>, cx: &mut Cx<Self>) {
        self.left(false, cx);
        let dirty = cx.ids::<Text>().filter(|path| is_dirty(path, cx));
        let dirty: Vec<PathBuf> = dirty.cloned().collect();
        if dirty.is_empty() {
            return cx.answer(asker, Reply::Answered(true));
        }
        let waiting = Self::waiting(dirty, cx);
        let question = question(false, &waiting);
        let rows = waiting.values().copied().collect();
        self.leave_asked = Some(Asked { waiting, rows });
        self.leaving = Some(Leaving {
            asker,
            waiting: None,
        });
        cx.ask::<Popup>(question, LEAVE, GuardMsg::LeaveAnswered);
    }

    /// Ответ о смене проекта; открытый вопрос о ней снят.
    fn left(&mut self, go: bool, cx: &mut Cx<Self>) {
        if self.leave_asked.take().is_some() {
            cx.cancel(LEAVE);
        }
        if let Some(Leaving { asker, .. }) = self.leaving.take() {
            cx.answer(asker, Reply::Answered(go));
        }
    }

    /// Смена проекта ждала записи - отказ.
    fn leave_failed(&mut self, cx: &mut Cx<Self>) {
        if self.leaving.as_ref().is_some_and(|it| it.waiting.is_some()) {
            self.left(false, cx);
        }
    }

    /// Вкладки закроются, когда нынешнее в них записано.
    fn close_written(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        self.closing.extend(Self::waiting(paths, cx));
        self.settle(cx);
    }

    /// Отложенное - по опубликованному: записано всё, о чём ответили "Сохранить", - сделано;
    /// текст правлен дальше - вкладка остаётся; всё под вопросом записано или закрыто - вопрос
    /// снят, а о перечитанном с диска он стоит.
    fn settle(&mut self, cx: &mut Cx<Self>) {
        let waits = matches!(self.quitting.get(&()), Some(Quit::Confirmed(_)));
        if waits && let Some(Quit::Confirmed(waiting)) = self.quitting.get_mut(&(), cx) {
            *waiting = follow(std::mem::take(waiting), cx);
            if waiting.keys().all(|path| is_written(path, cx)) {
                self.quitting.remove(&(), cx);
                cx.send(SessionMsg::Exit);
            }
        }
        if let Some(Leaving {
            waiting: Some(waiting),
            ..
        }) = &mut self.leaving
        {
            *waiting = follow(std::mem::take(waiting), cx);
            if waiting.keys().all(|path| is_written(path, cx)) {
                self.left(true, cx);
            }
        }
        if let Some(Asked { waiting: asked, .. }) = &mut self.leave_asked {
            *asked = follow(std::mem::take(asked), cx);
            if asked.keys().all(|path| !is_dirty(path, cx)) {
                self.left(true, cx);
            }
        }
        self.closing = follow(std::mem::take(&mut self.closing), cx);
        self.closing
            .retain(|path, known| revision(path, cx) == Some(*known));
        let done = self.closing.extract_if(.., |path, _| is_written(path, cx));
        let paths: Vec<PathBuf> = done.map(|(path, _)| path).collect();
        if !paths.is_empty() {
            cx.send(TextsMsg::Drop { paths });
        }
        let Some(Asked { waiting: asked, .. }) = &mut self.asked else {
            return;
        };
        *asked = follow(std::mem::take(asked), cx);
        let same = |path, known: &u64| revision(path, cx) == Some(*known);
        if asked
            .iter()
            .all(|(path, known)| same(path, known) && !is_dirty(path, cx))
        {
            self.asked = None;
            cx.cancel(ASKED);
        }
    }
}

impl Component for Guard {
    const ID: ComponentId = ComponentId::UnsavedChanges;
    const WATCHES: &'static [ViewTypeId] = &[ViewTypeId::Text, ViewTypeId::PendingWrite];
    type Msg = GuardMsg;
    type Event = crate::exec::Never;

    /// Согласие - только выбор; снятый вопрос и сброс отвечающего - отказ от действия.
    fn handle(&mut self, msg: GuardMsg, cx: &mut Cx<Self>) {
        match msg {
            GuardMsg::Quit => self.quit(cx),
            GuardMsg::Close(paths) => self.close(paths, cx),
            GuardMsg::QuitAnswered(answer) => {
                let Some(asked) = self.asked.take() else {
                    return;
                };
                match answer {
                    Reply::Answered(Picked::Option {
                        option: SAVE,
                        checks,
                    }) => {
                        let (paths, _) = asked.split(&checks);
                        let waiting = Quit::Confirmed(Self::waiting(paths.clone(), cx));
                        self.quitting.insert((), waiting, cx);
                        cx.send(TextsMsg::SaveAnswered(paths));
                        self.settle(cx);
                    }
                    Reply::Answered(Picked::Option { option: DROP, .. }) => {
                        cx.send(SessionMsg::Exit)
                    }
                    _ => {}
                }
            }
            GuardMsg::Leave(asker) => self.leave(asker, cx),
            GuardMsg::LeaveAnswered(answer) => {
                let Some(asked) = self.leave_asked.take() else {
                    return;
                };
                match answer {
                    Reply::Answered(Picked::Option {
                        option: SAVE,
                        checks,
                    }) => {
                        let (paths, _) = asked.split(&checks);
                        if let Some(leaving) = &mut self.leaving {
                            leaving.waiting = Some(Self::waiting(paths.clone(), cx));
                        }
                        cx.send(TextsMsg::SaveAnswered(paths));
                        self.settle(cx);
                    }
                    Reply::Answered(Picked::Option { option: DROP, .. }) => self.left(true, cx),
                    _ => self.left(false, cx),
                }
            }
            GuardMsg::Withdrawn(id) => {
                if self.leaving.as_ref().is_some_and(|it| it.asker.id() == id) {
                    self.leaving = None;
                    self.left(false, cx);
                }
            }
            GuardMsg::CloseAnswered(answer) => {
                let Some(asked) = self.asked.take() else {
                    return;
                };
                match answer {
                    Reply::Answered(Picked::Option {
                        option: SAVE,
                        checks,
                    }) => {
                        let (save, paths) = asked.split(&checks);
                        cx.send(TextsMsg::Drop { paths });
                        cx.send(TextsMsg::SaveAnswered(save.clone()));
                        self.close_written(save, cx);
                    }
                    Reply::Answered(Picked::Option { option: DROP, .. }) => {
                        let paths = asked.waiting.into_keys().collect();
                        cx.send(TextsMsg::Drop { paths });
                    }
                    _ => {}
                }
            }
        }
    }

    /// Действие пользователя отменяет отложенное закрытие окна; отказ записи и сброс того, кто
    /// пишет, - и вкладок.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::UserInput(_)) => {
                self.quitting.remove(&(), cx);
                self.leave_failed(cx);
            }
            Event::Exec(ExecEvent::ComponentPanicked(ComponentId::Disk | ComponentId::Texts))
            | Event::Disk(DiskEvent::Written {
                failure: Some(_), ..
            }) => {
                self.quitting.remove(&(), cx);
                self.closing.clear();
                self.leave_failed(cx);
            }
            Event::Disk(DiskEvent::Written { failure: None, .. }) => {
                if let Some(Quit::Check) = self.quitting.get(&())
                    && cx.ids::<PendingWrite>().next().is_none()
                {
                    self.quitting.remove(&(), cx);
                    self.quit(cx);
                }
            }
            _ => {}
        }
    }

    fn changed(&mut self, _: &ViewId, cx: &mut Cx<Self>) {
        self.settle(cx);
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Guard::default();
    }
}

/// Смена проекта спрашивает `Guard`: несохранённое не теряется молча.
impl Service for Guard {
    type Question = Leave;
    type Reply = bool;

    fn question_msg(_: Leave, asker: Responder<Guard>) -> GuardMsg {
        GuardMsg::Leave(asker)
    }

    fn withdrawn_msg(id: QuestionId) -> GuardMsg {
        GuardMsg::Withdrawn(id)
    }
}
