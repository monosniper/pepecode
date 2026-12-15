//! Закрытие окна и вкладок с несохранёнными правками.

pub mod msg;

use std::{collections::BTreeMap, path::PathBuf};

use pepe_ui::{
    keys,
    text::{Text as Label, t},
};

use crate::{
    disk::{msg::DiskEvent, view::Writing},
    exec::{Component, Cx, Event, ExecEvent, Family, KeyRef, Part, Reply, feeds, work::Slot},
    popup::{Popup, msg::Question},
    texts::{msg::TextsMsg, view::Text},
};
use msg::GuardMsg;

/// Чего ждёт закрытие окна.
enum Quit {
    /// Конца записи: проверки заново.
    Check,
    /// Записи файлов, о которых ответили "Сохранить".
    Confirmed(Vec<PathBuf>),
}

#[derive(Default)]
pub struct Guard {
    quitting: Option<Quit>,
    /// Вкладки, которые закроются после записи, и ревизия текста, о которой ответили.
    closing: BTreeMap<PathBuf, u64>,
    /// Файлы открытого вопроса.
    asked: Option<Vec<PathBuf>>,
}

feeds! { Guard {} }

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

fn is_writing(path: &PathBuf, cx: &Cx<Guard>) -> bool {
    cx.see::<Writing>(path).is_some()
}

impl Guard {
    /// Закрывает окно: идёт запись - после неё, есть правки - с вопросом.
    fn quit(&mut self, cx: &mut Cx<Self>) {
        if cx.ids::<Writing>().next().is_some() {
            self.quitting = Some(Quit::Check);
            return;
        }
        let dirty = cx.ids::<Text>().filter(|path| is_dirty(path, cx));
        let dirty: Vec<PathBuf> = dirty.cloned().collect();
        if dirty.is_empty() {
            return cx.exit();
        }
        self.asked = Some(dirty.clone());
        cx.ask::<Popup>(question(Label::SaveBeforeQuit), ASKED, move |answer| {
            GuardMsg::QuitAnswered(dirty.clone(), answer)
        });
    }

    /// Закрывает правленые тексты: чьё нынешнее уже пишется - после записи, прочие - с вопросом.
    fn close(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        let revision = |path: &PathBuf| cx.see::<Text>(path).map(|text| text.revision());
        let written = |path: &PathBuf| cx.see::<Writing>(path).copied() == revision(path);
        let (written, asked): (Vec<_>, Vec<_>) = paths.into_iter().partition(written);
        self.close_written(written, cx);
        if asked.is_empty() {
            return;
        }
        self.asked = Some(asked.clone());
        cx.ask::<Popup>(question(Label::SaveBeforeClose), ASKED, move |answer| {
            GuardMsg::CloseAnswered(asked.clone(), answer)
        });
    }

    /// Вкладки закроются, когда нынешнее в них записано.
    fn close_written(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        for path in paths {
            if let Some(text) = cx.see::<Text>(&path) {
                self.closing.insert(path, text.revision());
            }
        }
        self.settle(cx);
    }

    /// Отложенное - по опубликованному: записано всё, о чём ответили "Сохранить", - сделано;
    /// текст правлен дальше - вкладка остаётся; правок под вопросом нет - вопрос снят.
    fn settle(&mut self, cx: &mut Cx<Self>) {
        if let Some(Quit::Confirmed(paths)) = &self.quitting
            && !paths
                .iter()
                .any(|it| is_dirty(it, cx) || is_writing(it, cx))
        {
            self.quitting = None;
            cx.exit();
        }
        self.follow(cx);
        let done = self
            .closing
            .extract_if(.., |path, _| !is_dirty(path, cx) && !is_writing(path, cx));
        let paths: Vec<PathBuf> = done.map(|(path, _)| path).collect();
        if !paths.is_empty() {
            cx.to(TextsMsg::Drop { paths });
        }
        let edited = |paths: &Vec<PathBuf>| paths.iter().any(|path| is_dirty(path, cx));
        if self.asked.as_ref().is_some_and(|paths| !edited(paths)) {
            self.asked = None;
            cx.cancel(ASKED);
        }
    }

    /// Ждущее закрытия - за своим текстом: ревизия другая или текста нет - не ждёт,
    /// переименован - ждёт под новым именем.
    fn follow(&mut self, cx: &mut Cx<Self>) {
        let same = |path: &PathBuf, revision: u64| {
            let text = cx.see::<Text>(path);

            text.is_some_and(|text| text.revision() == revision)
        };
        for (path, revision) in std::mem::take(&mut self.closing) {
            let moved = || cx.ids::<Text>().find(|path| same(path, revision)).cloned();
            let now = match same(&path, revision) {
                true => Some(path),
                false => moved(),
            };
            self.closing.extend(now.map(|path| (path, revision)));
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
            GuardMsg::QuitAnswered(paths, answer) => {
                self.asked = None;
                match answer {
                    Reply::Answered(SAVE) => {
                        let over = false;
                        self.quitting = Some(Quit::Confirmed(paths.clone()));
                        cx.to(TextsMsg::Save { paths, over });
                        self.settle(cx);
                    }
                    Reply::Answered(DROP) => cx.exit(),
                    _ => {}
                }
            }
            GuardMsg::CloseAnswered(paths, answer) => {
                self.asked = None;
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
            Event::Exec(ExecEvent::Acted(_)) => self.quitting = None,
            Event::Exec(ExecEvent::Failed(Part::Disk | Part::Texts))
            | Event::Disk(DiskEvent::Written { failed: true, .. }) => {
                self.quitting = None;
                self.closing.clear();
            }
            Event::Disk(DiskEvent::Written { failed: false, .. }) => {
                if let Some(Quit::Check) = self.quitting
                    && cx.ids::<Writing>().next().is_none()
                {
                    self.quitting = None;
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
