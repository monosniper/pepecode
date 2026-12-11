//! Подсказки: копии открытых текстов, подсказка у слова под указателем, подсказка
//! параметров, докблоки и подсказки в коде, фразы дополнения, структура файлов для крошек;
//! вход - факты.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Instant,
};

use crate::app::ask::Never;
use crate::app::{Cx, Fact, Fx};
use crate::editor::texts::msg::{Caret, CaretCause, Doc, Held};
use crate::lang::{
    hints::{
        completion::PhraseCache,
        crumbs::FileSymbols,
        hover::{HoverState, Info, WordSpan},
        known::Known,
        signature::{Call, SignatureAnchor},
    },
    syntax::follow,
};
use crate::viewers::ViewKind;

pub(crate) mod completion;
pub(crate) mod crumbs;
pub(crate) mod docblock;
pub(crate) mod docs;
pub(crate) mod hover;
pub(crate) mod inlays;
pub(crate) mod known;
mod msg;
pub(crate) mod signature;

#[derive(Debug, Default)]
pub(crate) struct Hints {
    /// Копии открытых текстов (`Opened`, `Edited`, `Resynced`).
    docs: HashMap<PathBuf, Held>,
    /// Докблоки и подсказки в коде открытых файлов.
    known: HashMap<PathBuf, Known>,
    /// Подсказка у слова под указателем: когда показать и что показано.
    hint: HoverState,
    /// Кэш фраз дополнения.
    phrasing: PhraseCache,
    /// Подсказка параметров у курсора.
    signature: Option<SignatureAnchor>,
    /// Структура открытых файлов от серверов: хлебные крошки.
    symbols: HashMap<PathBuf, FileSymbols>,
}

impl Hints {
    /// Показанная подсказка о слове.
    pub(crate) fn hint_info(&self) -> Option<&Info> {
        self.hint.info.as_ref()
    }

    /// Слово подсказки: показанной или ещё ждущей своей задержки.
    pub(crate) fn hint_word(&self) -> Option<WordSpan> {
        (self.hint.info.as_ref())
            .map(|info| info.word)
            .or(self.hint.hovered_word)
    }

    /// Вкладки файла `path` больше нет: копия, докблоки, подсказки в коде, подсказка
    /// параметров и структура файла забываются.
    pub(crate) fn forget_file(&mut self, path: &Path) {
        self.docs.remove(path);
        self.known.remove(path);
        self.signature.take_if(|shown| shown.file == path);
        self.symbols.remove(path);
    }

    /// Текст `doc` открыт или сменился правками `changes`: подсказки в коде едут за правками и
    /// спрашиваются заново.
    fn changed(&mut self, doc: &Doc, changes: &[pepe_core::Change], fx: &mut Fx<Self>) {
        let held = follow::keep(&mut self.docs, doc, changes);
        if !ViewKind::of(&doc.path).edits_text() {
            return;
        }
        let known = self.known.entry(doc.path.clone()).or_default();
        let inlays = !known.inlays.list.is_empty();
        known.follow(held);
        if inlays {
            let path = doc.path.clone();
            // мост: Т9в
            fx.legacy("подсказки в коде едут", move |app| {
                if let Some(index) = app.parts.panes.index_of(&path) {
                    app.show_inlays(index);
                }
            });
        }
    }

    /// Курсор показанного текста сменился: видна подсказка параметров его файла - вопрос
    /// серверу заново (не при прокрутке: курсор на месте); набор - дополнение и знак вызова
    /// языка текста, стирание - открытое дополнение сужается.
    fn caret_moved(&self, caret: &Caret, fx: &mut Fx<Self>) {
        let signed = (self.signature.as_ref()).is_some_and(|shown| shown.file == caret.path);
        let moved = signed && !matches!(caret.cause, CaretCause::Scroll);
        let typed = match &caret.cause {
            CaretCause::Typed(typed) => Some(typed.clone()),
            _ => None,
        };
        let language = (self.docs.get(&caret.path)).and_then(|held| held.doc.language);
        let call = typed.clone().flatten().filter(|_| language.is_some());
        if moved || call.is_some() {
            // мост: Т9а
            fx.legacy("подсказка параметров", move |app| {
                if moved {
                    app.ask_signature(Call::Moved);
                }
                if let Some(call) = call {
                    app.signature_typed(&call);
                }
            });
        }
        if let Some(typed) = typed {
            // мост: Т9б
            fx.legacy("дополнение", move |app| {
                app.complete(typed.as_deref())
            });
        }
    }
}

/// Имя срока в трассе.
const HOVER_DEADLINE: &str = "подсказка у слова";

impl crate::app::Component for Hints {
    const PART: crate::app::Part = crate::app::Part::Hints;
    type Msg = crate::app::Silent<Self>;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut Cx, _: &mut Fx<Self>) {
        msg.never()
    }

    /// Копии текстов; закрытый текст: известное о нём забыто; курсор - подсказка параметров
    /// и дополнение; клавиша гасит подсказку у слова.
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
            Fact::Caret(caret) => self.caret_moved(caret, fx),
            Fact::Acted {
                input: crate::app::InputKind::Key,
            } if self.hide_hover() => fx.redraw(),
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        use crate::app::{Layer, Layers};
        let layers = match self.signature_shown() {
            true => Layers::default().with(Layer::Signature),
            false => Layers::default(),
        };
        match self.overloads_shown() {
            true => layers.with(Layer::Overloads),
            false => layers,
        }
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    /// Подсказка о слове.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.hint.hover_deadline.map(|at| (at, HOVER_DEADLINE))
    }

    fn on_deadline(&mut self, now: Instant, _: &mut Cx, fx: &mut Fx<Self>) {
        if self.hint.hover_deadline.take_if(|at| *at <= now).is_some()
            && let Some(word) = self.hint.hovered_word
        {
            fx.push(crate::app::Effect::AskHover(word));
        }
    }

    /// Подсказки у слова и параметров гаснут, копии текстов забыты (`Resynced` вернёт копии);
    /// известное о тексте остаётся.
    fn reset_after_panic(&mut self) {
        (self.hint, self.signature) = (Default::default(), None);
        self.docs.clear();
    }
}

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    #[test]
    fn reset_after_panic_on_caret_drops_the_hints_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Hints, Step::Fact("Caret"));
            h.key("B");
            h.run_all();
        };
        let scene = |s: Scene| s.project(&[("a.rs", "fn a() {}\n")]).open("a.rs");
        scenario!(Hints, scene: scene, steps: fall).copies_agree();
    }
}
