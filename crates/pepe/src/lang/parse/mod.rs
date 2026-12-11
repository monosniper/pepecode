//! Разбор текста: копии открытых текстов, что известно о них из подсветки и токенов сервера,
//! разбор у потоков подсветки, цвета кусков кода файлов без вкладки; вход - сообщения и факты.

use crate::app::ask::Never;
use crate::app::{Cx, Fact, Fx};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, mpsc::Sender},
    time::Instant,
};

use crate::editor::texts::msg::Held;
use crate::lang::{
    parse::{msg::ParseMsg, text_analysis::TextFacts},
    syntax::{Colors, Language, pieces},
};

pub(crate) mod facts;
pub(crate) mod msg;
pub(crate) mod semantic_tokens;
pub(crate) mod text_analysis;

#[derive(Debug)]
pub(crate) struct Parse {
    /// Копии открытых текстов (`Opened`, `Edited`, `Resynced`).
    docs: HashMap<PathBuf, Held>,
    /// Показанные тексты - копия `Shown`: с клавишами и в другой панели.
    shown: (Option<PathBuf>, Option<PathBuf>),
    /// Номер текста, который разбирает поток подсветки файла: следующий разбор - после ответа.
    asked: HashMap<PathBuf, u64>,
    /// Что известно о тексте открытых файлов из подсветки и сервера.
    text_facts: HashMap<PathBuf, TextFacts>,
    /// Очередь потока цветов файлов без вкладки для кусков их кода.
    pieces: Sender<pieces::Ask>,
}

impl Parse {
    pub(crate) fn new(pieces: Sender<pieces::Ask>) -> Self {
        Self {
            docs: HashMap::new(),
            shown: (None, None),
            asked: HashMap::new(),
            text_facts: HashMap::new(),
            pieces,
        }
    }

    /// Что известно о тексте файла `path`.
    pub(crate) fn text_facts(&self, path: &Path) -> Option<&TextFacts> {
        self.text_facts.get(path)
    }

    /// Цвета файла `path` на языке `language` для кусков его кода вне файла: из подсветки
    /// вкладки, если куски из её текста (`tab`), иначе файл с диска уходит на разбор в фон и
    /// цвета приходят событием `FileColored`.
    pub(crate) fn file_colors(
        &self,
        path: &Path,
        language: Language,
        tab: bool,
    ) -> Option<Arc<Colors>> {
        let known = (self.text_facts(path).filter(|_| tab)).and_then(|facts| facts.plain.clone());
        if known.is_none() {
            // Поток закрыт - редактор закрывается: цвета никому не нужны.
            let _ = self.pieces.send((path.to_owned(), language));
        }

        known
    }

    /// Поставлены грамматики: подсветка готовит грамматики заново, тексты подсвечиваются
    /// снова; поток цветов кусков - новый (прежний помнит грамматики, которых не было).
    fn restart(&mut self, fx: &mut Fx<Self>) {
        // мост: Т11б
        fx.legacy("цвета кусков", |app| {
            let pieces = text_analysis::piece_colorer(&app.proxy);
            app.parts.parse.repiece(pieces);
        });
        crate::lang::syntax::forget_grammars();
        self.asked.clear();
        let paths: Vec<PathBuf> = self.docs.keys().cloned().collect();
        for path in paths {
            self.highlight(&path, fx);
        }
    }

    /// Поток цветов кусков - новый `pieces`.
    pub(crate) fn repiece(&mut self, pieces: Sender<pieces::Ask>) {
        self.pieces = pieces;
    }

    /// Вкладки файла `path` больше нет: копия и всё известное о его тексте забываются.
    pub(crate) fn forget_file(&mut self, path: &Path) {
        self.docs.remove(path);
        self.asked.remove(path);
        self.text_facts.remove(path);
    }
}

impl crate::app::Component for Parse {
    const PART: crate::app::Part = crate::app::Part::Parse;
    type Msg = ParseMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            ParseMsg::Highlighted(path, revision, colored) => {
                self.colored(path, revision, colored, fx);
            }
            ParseMsg::Tokens(path, revision, tokens) => self.tokens(path, revision, tokens, fx),
            ParseMsg::Restart => self.restart(fx),
        }
    }

    /// Копии текстов и показа; закрытый текст: всё известное о нём забыто; сменились
    /// включённые языки - разбор заново.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            Fact::Opened(doc) => self.taken(doc, fx),
            Fact::Edited { doc, changes } => self.edited(doc, changes, fx),
            Fact::Resynced(state) => self.resynced(state, fx),
            Fact::Closed { path, .. } => {
                self.forget_file(path);
                fx.redraw();
            }
            Fact::Saved { path, clean, .. } => {
                crate::lang::syntax::follow::saved(&mut self.docs, path, *clean);
            }
            Fact::Shown { path, other, .. } => self.shown = (path.clone(), other.clone()),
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

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: Instant, _: &mut Cx, _: &mut Fx<Self>) {}

    /// Копии текстов и разборы забыты (`Resynced` вернёт копии, тексты разберутся заново);
    /// известное о тексте остаётся.
    fn reset_after_panic(&mut self) {
        self.docs.clear();
        self.asked.clear();
    }
}

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    #[test]
    fn reset_after_panic_on_edited_highlights_again_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Parse, Step::Fact("Edited"));
            h.key("B");
            h.run_all();
        };
        let scene = |s: Scene| s.project(&[("a.rs", "fn a() {}\n")]).open("a.rs");
        scenario!(Parse, scene: scene, steps: fall).copies_agree();
    }
}
