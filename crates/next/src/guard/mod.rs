//! Закрытие окна и вкладок с несохранёнными правками.

pub mod msg;

use std::path::PathBuf;

use crate::{
    disk::{msg::DiskEvent, view::Writing},
    exec::{Component, Cx, Event, ExecEvent, Family, Part, Reply, feeds, work::Slot},
    popup::{Popup, msg::Question},
    texts::{msg::TextsMsg, view::Text},
};
use msg::GuardMsg;

/// Отложенное до конца записи.
enum After {
    /// Закрытие окна: проверки заново.
    Recheck,
    /// Закрытие окна, на которое пользователь ответил "Сохранить".
    Confirmed,
    Close(Vec<PathBuf>),
}

#[derive(Default)]
pub struct Guard {
    after: Option<After>,
}

feeds! { Guard {} }

/// Место вопроса о правках.
const ASKED: Slot = Slot::new("правки");

const SAVE: usize = 0;
const DROP: usize = 1;

fn question() -> Question {
    Question {
        title: "Сохранить правки?".into(),
        options: ["Сохранить", "Не сохранять", "Отмена"]
            .map(String::from)
            .into(),
        primary: SAVE,
        cancel: 2,
    }
}

fn dirty(cx: &Cx<Guard>) -> Vec<PathBuf> {
    let dirty = |path: &&PathBuf| cx.see::<Text>(path).is_some_and(|text| text.dirty);

    cx.ids::<Text>().filter(dirty).cloned().collect()
}

impl Guard {
    /// Закрывает окно: идёт запись - после неё, есть правки - с вопросом.
    fn quit(&mut self, cx: &mut Cx<Self>) {
        if cx.ids::<Writing>().next().is_some() {
            self.after = Some(After::Recheck);
        } else if dirty(cx).is_empty() {
            cx.exit();
        } else {
            cx.ask::<Popup>(question(), ASKED, GuardMsg::QuitAnswered);
        }
    }

    /// Закрывает правленые тексты: пишущиеся - после записи, прочие - с вопросом.
    fn close(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        if paths.iter().any(|path| cx.see::<Writing>(path).is_some()) {
            self.after = Some(After::Close(paths));
            return;
        }
        cx.ask::<Popup>(question(), ASKED, move |answer| {
            GuardMsg::CloseAnswered(paths.clone(), answer)
        });
    }

    /// Файл записан: отложенное делается, когда пишущихся не осталось.
    fn written(&mut self, cx: &mut Cx<Self>) {
        if cx.ids::<Writing>().next().is_some() {
            return;
        }
        match self.after.take() {
            Some(After::Recheck) => self.quit(cx),
            Some(After::Confirmed) => cx.exit(),
            Some(After::Close(paths)) => cx.to(TextsMsg::Close { paths }),
            None => {}
        }
    }
}

impl Component for Guard {
    const PART: Part = Part::Guard;
    const WATCHES: &'static [Family] = &[];
    type Msg = GuardMsg;
    type Event = crate::exec::Never;

    /// Согласие - только выбор; снятый вопрос и сброс отвечающего - отказ от действия.
    fn handle(&mut self, msg: GuardMsg, cx: &mut Cx<Self>) {
        match msg {
            GuardMsg::Quit => self.quit(cx),
            GuardMsg::Close(paths) => self.close(paths, cx),
            GuardMsg::QuitAnswered(Reply::Answered(SAVE)) => {
                let (paths, over) = (dirty(cx), false);
                self.after = Some(After::Confirmed);
                cx.to(TextsMsg::Save { paths, over });
            }
            GuardMsg::QuitAnswered(Reply::Answered(DROP)) => cx.exit(),
            GuardMsg::CloseAnswered(paths, Reply::Answered(SAVE)) => {
                let over = false;
                self.after = Some(After::Close(paths.clone()));
                cx.to(TextsMsg::Save { paths, over });
            }
            GuardMsg::CloseAnswered(paths, Reply::Answered(DROP)) => {
                cx.to(TextsMsg::Drop { paths });
            }
            GuardMsg::QuitAnswered(_) | GuardMsg::CloseAnswered(..) => {}
        }
    }

    /// Действие пользователя, отказ записи и сброс пишущего отменяют отложенное.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::Acted | ExecEvent::Failed(Part::Disk))
            | Event::Disk(DiskEvent::Written { failed: true }) => {
                self.after = None;
            }
            Event::Disk(DiskEvent::Written { failed: false }) => self.written(cx),
            _ => {}
        }
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Guard::default();
    }
}
