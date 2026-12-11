//! Переходы и иерархия: копии открытых текстов, иерархия типов от сервера и знаки у методов
//! по ней, ссылка под указателем с Ctrl, подсказка о переходе, номер показанного ответа о
//! местах; вход - факты.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Instant,
};

use crate::app::ask::Never;
use crate::app::{Cx, Fact, Fx};
use crate::editor::texts::msg::{Doc, Held};
use crate::lang::{
    hints::hover::WordSpan,
    nav::code_nav::{Definitions, marks::Marks},
    syntax::{Language, follow},
};
use crate::viewers::ViewKind;

pub(crate) mod code_nav;
mod msg;

#[derive(Debug, Default)]
pub(crate) struct Nav {
    /// Копии открытых текстов (`Opened`, `Edited`, `Resynced`).
    docs: HashMap<PathBuf, Held>,
    /// Показанные тексты - копия `Shown`: с клавишами и в другой панели.
    shown: (Option<PathBuf>, Option<PathBuf>),
    /// Переходы к определениям: ссылка под указателем с Ctrl, интерфейсы, место списка мест.
    defs: Definitions,
    /// Знаки у методов открытых файлов.
    marks: HashMap<PathBuf, Marks>,
}

impl Nav {
    /// Знаки у методов файла `path`.
    pub(crate) fn marks(&self, path: &Path) -> Option<&Marks> {
        self.marks.get(path)
    }

    /// Ссылка под указателем с Ctrl: файл и слово.
    pub(crate) fn link(&self) -> Option<(&PathBuf, WordSpan)> {
        self.defs.link.as_ref().map(|(file, word)| (file, *word))
    }

    /// Файлы, о типах которых известно от серверов.
    pub(crate) fn declared_files(&self) -> Vec<PathBuf> {
        self.defs.hierarchy.files.keys().cloned().collect()
    }

    /// Сервер остановлен: вопросы об иерархии типов без ответа забываются.
    pub(crate) fn forget_server(&mut self) {
        self.defs.hierarchy.forget_unanswered();
    }

    /// Все серверы остановлены: иерархия типов забывается.
    pub(crate) fn unserve_all(&mut self) {
        self.defs.hierarchy = Default::default();
    }

    /// Вкладки файла `path` больше нет: копия, его типы и знаки забываются.
    pub(crate) fn forget_file(&mut self, path: &Path) {
        self.docs.remove(path);
        self.defs.hierarchy.forget_file(path);
        self.marks.remove(path);
    }

    /// Текст `doc` открыт или сменился правками `changes`: знаки у методов едут за правками;
    /// без языка разбора - сняты.
    fn changed(&mut self, doc: &Doc, changes: &[pepe_core::Change], fx: &mut Fx<Self>) {
        let held = follow::keep(&mut self.docs, doc, changes);
        if !ViewKind::of(&doc.path).edits_text() {
            return;
        }
        let marks = self.marks.entry(doc.path.clone()).or_default();
        marks.follow(held);
        if held.doc.parsed_as().is_none() {
            self.unmark(&doc.path, fx);
        }
    }

    /// Знаки у методов файла `path` сняты; были у показанного - кадр.
    fn unmark(&mut self, path: &Path, fx: &mut Fx<Self>) {
        let had = (self.marks.get_mut(path)).is_some_and(Marks::forget);
        let shows = self.shown.0.as_deref() == Some(path) || self.shown.1.as_deref() == Some(path);
        if had && shows {
            fx.redraw();
        }
    }

    /// Включённые языки сменились: язык копий заново, знаки файлов без языка разбора сняты.
    fn relanguage(&mut self, languages: &[bool], fx: &mut Fx<Self>) {
        for held in self.docs.values_mut() {
            held.doc.language = Language::of(&held.doc.path)
                .filter(|language| languages.get(language.module()).copied() == Some(true));
        }
        let bare: Vec<PathBuf> = (self.docs.values())
            .filter(|held| held.doc.parsed_as().is_none())
            .map(|held| held.doc.path.clone())
            .collect();
        for path in bare {
            self.unmark(&path, fx);
        }
    }
}

/// Имя срока в трассе.
const NAV_HINT_DEADLINE: &str = "подсказка о переходе";

impl crate::app::Component for Nav {
    const PART: crate::app::Part = crate::app::Part::Nav;
    type Msg = crate::app::Silent<Self>;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut Cx, _: &mut Fx<Self>) {
        msg.never()
    }

    /// Копии текстов и показа; закрытый текст: его типы и знаки забыты; клавиша гасит
    /// подсказку о переходе.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            Fact::Opened(doc) => self.changed(doc, &[], fx),
            Fact::Edited { doc, changes } => self.changed(doc, changes, fx),
            Fact::Resynced(state) => {
                let (gone, fresh) = follow::resync(&mut self.docs, state);
                for path in gone {
                    self.forget_file(&path);
                    fx.redraw();
                }
                for (doc, _) in fresh {
                    self.changed(doc, &[], fx);
                }
            }
            Fact::Closed { path, .. } => {
                self.forget_file(path);
                fx.redraw();
            }
            Fact::Saved { path, clean, .. } => follow::saved(&mut self.docs, path, *clean),
            Fact::Shown { path, other, .. } => self.shown = (path.clone(), other.clone()),
            Fact::Acted {
                input: crate::app::InputKind::Key,
            } if self.hide_nav_hint() => fx.redraw(),
            Fact::Configured(settings, diff) if diff.languages => {
                self.relanguage(&settings.languages, fx);
            }
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    /// Конец подсказки о переходе.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        (self.defs.nav_hint.as_ref()).map(|told| (told.until, NAV_HINT_DEADLINE))
    }

    fn on_deadline(&mut self, now: Instant, _: &mut Cx, fx: &mut Fx<Self>) {
        if (self.defs.nav_hint.as_ref()).is_some_and(|told| told.until <= now) {
            self.defs.nav_hint = None;
            fx.redraw();
        }
    }

    /// Подсказка о переходе гаснет, копии текстов забыты (`Resynced` вернёт копии);
    /// иерархия и знаки остаются.
    fn reset_after_panic(&mut self) {
        self.defs.nav_hint = None;
        self.docs.clear();
    }
}

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    #[test]
    fn reset_after_panic_on_edited_keeps_the_marks_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Nav, Step::Fact("Edited"));
            h.key("B");
            h.run_all();
        };
        let scene = |s: Scene| s.project(&[("a.rs", "fn a() {}\n")]).open("a.rs");
        scenario!(Nav, scene: scene, steps: fall).copies_agree();
    }
}
