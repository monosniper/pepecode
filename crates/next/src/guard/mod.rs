//! Закрытие окна и вкладок с несохранёнными правками.

pub mod msg;
pub mod view;

use std::{collections::BTreeMap, path::PathBuf};

use pepe_ui::{
    keys,
    text::{Text as Label, t},
};

use crate::{
    disk::{msg::DiskEvent, view::Writing},
    exec::{
        Component, Cx, Event, ExecEvent, Family, KeyRef, Part, Reader, Reply, Tracked, View, feeds,
        work::Slot,
    },
    popup::{Popup, msg::Question},
    texts::{msg::TextsMsg, view::Text},
};
use msg::GuardMsg;
use view::Quitting;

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
    quitting: Tracked<Quit>,
    /// Вкладки, которые закроются после записи.
    closing: Waiting,
    /// Файлы открытого вопроса.
    asked: Option<Waiting>,
}

feeds! { Guard {
    quitting: Quit[id: ()] => { Quitting(id) }
} }

impl View<Quitting> for Quit {
    fn view(&self, (): &(), _: &mut Reader) {}
}

/// Место вопроса о правках.
const ASKED: Slot = Slot::new("unsaved");

const SAVE: usize = 0;
const DROP: usize = 1;

fn question(title: Label) -> Question {
    let options = [
        keys::Act::FileSave.name(),
        t(Label::DontSave),
        t(Label::Cancel),
    ];

    Question {
        title: t(title).into(),
        options: options.map(String::from).into(),
        primary: SAVE,
        cancel: 2,
    }
}

fn is_dirty(path: &PathBuf, cx: &Cx<Guard>) -> bool {
    cx.see::<Text>(path).is_some_and(|text| text.dirty)
}

/// Нынешнее на диске, и ничего не пишется.
fn is_written(path: &PathBuf, cx: &Cx<Guard>) -> bool {
    !is_dirty(path, cx) && cx.see::<Writing>(path).is_none()
}

fn revision(path: &PathBuf, cx: &Cx<Guard>) -> Option<u64> {
    cx.see::<Text>(path).map(|text| text.revision())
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
        if cx.ids::<Writing>().next().is_some() {
            self.quitting.insert((), Quit::Check, cx);
            return;
        }
        let dirty = cx.ids::<Text>().filter(|path| is_dirty(path, cx));
        let dirty: Vec<PathBuf> = dirty.cloned().collect();
        if dirty.is_empty() {
            return cx.exit();
        }
        self.asked = Some(Self::waiting(dirty, cx));
        let question = question(Label::SaveBeforeQuit);
        cx.ask::<Popup>(question, ASKED, GuardMsg::QuitAnswered);
    }

    /// Закрывает правленые тексты: чьё нынешнее уже пишется - после записи, прочие - с вопросом.
    fn close(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        let written = |path: &PathBuf| cx.see::<Writing>(path).copied() == revision(path, cx);
        let (written, asked): (Vec<_>, Vec<_>) = paths.into_iter().partition(written);
        self.close_written(written, cx);
        if asked.is_empty() {
            return;
        }
        self.asked = Some(Self::waiting(asked, cx));
        let question = question(Label::SaveBeforeClose);
        cx.ask::<Popup>(question, ASKED, GuardMsg::CloseAnswered);
    }

    fn waiting(paths: Vec<PathBuf>, cx: &Cx<Self>) -> Waiting {
        let known = |path: PathBuf| revision(&path, cx).map(|known| (path, known));

        paths.into_iter().filter_map(known).collect()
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
                cx.exit();
            }
        }
        self.closing = follow(std::mem::take(&mut self.closing), cx);
        self.closing
            .retain(|path, known| revision(path, cx) == Some(*known));
        let done = self.closing.extract_if(.., |path, _| is_written(path, cx));
        let paths: Vec<PathBuf> = done.map(|(path, _)| path).collect();
        if !paths.is_empty() {
            cx.to(TextsMsg::Drop { paths });
        }
        let Some(asked) = &mut self.asked else {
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
    const PART: Part = Part::Guard;
    const WATCHES: &'static [Family] = &[Family::Text, Family::Writing];
    type Msg = GuardMsg;
    type Event = crate::exec::Never;

    /// Согласие - только выбор; снятый вопрос и сброс отвечающего - отказ от действия.
    fn handle(&mut self, msg: GuardMsg, cx: &mut Cx<Self>) {
        match msg {
            GuardMsg::Quit => self.quit(cx),
            GuardMsg::Close(paths) => self.close(paths, cx),
            GuardMsg::QuitAnswered(answer) => {
                let Some(waiting) = self.asked.take() else {
                    return;
                };
                match answer {
                    Reply::Answered(SAVE) => {
                        let over = false;
                        let paths: Vec<PathBuf> = waiting.into_keys().collect();
                        let waiting = Quit::Confirmed(Self::waiting(paths.clone(), cx));
                        self.quitting.insert((), waiting, cx);
                        cx.to(TextsMsg::Save { paths, over });
                        self.settle(cx);
                    }
                    Reply::Answered(DROP) => cx.exit(),
                    _ => {}
                }
            }
            GuardMsg::CloseAnswered(answer) => {
                let Some(waiting) = self.asked.take() else {
                    return;
                };
                let paths: Vec<PathBuf> = waiting.into_keys().collect();
                match answer {
                    Reply::Answered(SAVE) => {
                        let over = false;
                        let save = paths.clone();
                        cx.to(TextsMsg::Save { paths: save, over });
                        self.close_written(paths, cx);
                    }
                    Reply::Answered(DROP) => cx.to(TextsMsg::Drop { paths }),
                    _ => {}
                }
            }
        }
    }

    /// Действие пользователя отменяет отложенное закрытие окна; отказ записи и сброс того, кто
    /// пишет, - и вкладок.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::Acted(_)) => _ = self.quitting.remove(&(), cx),
            Event::Exec(ExecEvent::Failed(Part::Disk | Part::Texts))
            | Event::Disk(DiskEvent::Written {
                failure: Some(_), ..
            }) => {
                self.quitting.remove(&(), cx);
                self.closing.clear();
            }
            Event::Disk(DiskEvent::Written { failure: None, .. }) => {
                if let Some(Quit::Check) = self.quitting.get(&())
                    && cx.ids::<Writing>().next().is_none()
                {
                    self.quitting.remove(&(), cx);
                    self.quit(cx);
                }
            }
            _ => {}
        }
    }

    fn changed(&mut self, _: &KeyRef, cx: &mut Cx<Self>) {
        self.settle(cx);
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Guard::default();
    }
}
