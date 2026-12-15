//! Закрытие окна и вкладок с несохранёнными правками.

pub mod msg;

use std::path::PathBuf;

use crate::{
    disk::msg::DiskEvent,
    exec::{Component, Cx, Event, ExecEvent, Family, Part, Reply, feeds},
    panes::{msg::PanesMsg, view::Shown},
    popup::{Popup, msg::Question},
    texts::{msg::TextsMsg, view::Text},
};
use msg::GuardMsg;

/// Что делается, когда записано.
enum After {
    Quit,
    Close(PathBuf),
}

#[derive(Default)]
pub struct Guard {
    after: Option<After>,
}

feeds! { Guard {} }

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

impl Component for Guard {
    const PART: Part = Part::Guard;
    const WATCHES: &'static [Family] = &[];
    type Msg = GuardMsg;
    type Event = crate::exec::Never;

    /// Согласие - только выбор; снятый вопрос и сброс отвечающего - отказ от действия.
    fn handle(&mut self, msg: GuardMsg, cx: &mut Cx<Self>) {
        match msg {
            GuardMsg::Quit if dirty(cx).is_empty() => cx.exit(),
            GuardMsg::Quit => cx.ask::<Popup>(question(), GuardMsg::QuitAnswered),
            GuardMsg::CloseShown => {
                let Some(path) = cx.see::<Shown>(&()).and_then(|it| it.active()).cloned() else {
                    return;
                };
                if !dirty(cx).contains(&path) {
                    return cx.to(PanesMsg::Close(path));
                }
                cx.ask::<Popup>(question(), move |answer| {
                    GuardMsg::CloseAnswered(path.clone(), answer)
                });
            }
            GuardMsg::QuitAnswered(Reply::Chosen(SAVE)) => {
                self.after = Some(After::Quit);
                cx.to(TextsMsg::Save(dirty(cx)));
            }
            GuardMsg::QuitAnswered(Reply::Chosen(DROP)) => cx.exit(),
            GuardMsg::CloseAnswered(path, Reply::Chosen(SAVE)) => {
                cx.to(TextsMsg::Save(vec![path.clone()]));
                self.after = Some(After::Close(path));
            }
            GuardMsg::CloseAnswered(path, Reply::Chosen(DROP)) => cx.to(PanesMsg::Close(path)),
            GuardMsg::QuitAnswered(_) | GuardMsg::CloseAnswered(..) => {}
        }
    }

    /// Действие пользователя и отказ записи отменяют отложенное; записано всё - оно делается.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::Acted | ExecEvent::Failed(Part::Disk))
            | Event::Disk(DiskEvent::Written { failed: true }) => {
                self.after = None;
            }
            Event::Disk(DiskEvent::Written { failed: false }) => {
                let dirty = dirty(cx);
                match self.after.take() {
                    Some(After::Quit) if dirty.is_empty() => cx.exit(),
                    Some(After::Close(path)) if !dirty.contains(&path) => {
                        cx.to(PanesMsg::Close(path));
                    }
                    after => self.after = after,
                }
            }
            _ => {}
        }
    }

    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Guard::default();
    }
}
