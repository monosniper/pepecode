//! Разбор текста: копии открытых текстов, что известно о них из подсветки и токенов сервера,
//! разбор у потоков подсветки, цвета кусков кода файлов без вкладки; вход - сообщения и факты.

use crate::app::ask::Never;
use crate::app::{Cx, Fact, Fx, Keep, Reply};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use crate::chrome::popup::msg::PopupMsg;
use crate::editor::texts::msg::Held;
use crate::infra::answers::Shared;
use crate::lang::{
    parse::{msg::ParseMsg, text_analysis::TextFacts},
    syntax::{Colors, Language, pieces},
};
use crate::search::msg::SearchMsg;

/// Поток цветов файлов для кусков их кода в трассе.
const PIECES_THREAD: &str = "цвета файлов";

pub(crate) mod facts;
pub(crate) mod msg;
pub(crate) mod semantic_tokens;
pub(crate) mod text_analysis;

#[derive(Debug, Default)]
pub(crate) struct Parse {
    /// Копии открытых текстов (`Opened`, `Edited`, `Resynced`).
    docs: HashMap<PathBuf, Held>,
    /// Показанные тексты - копия `Shown`: с клавишами и в другой панели.
    shown: (Option<PathBuf>, Option<PathBuf>),
    /// Номер текста, который разбирает поток подсветки файла: следующий разбор - после ответа.
    asked: HashMap<PathBuf, u64>,
    /// Что известно о тексте открытых файлов из подсветки и сервера.
    text_facts: HashMap<PathBuf, TextFacts>,
    /// Цвета файлов на диске для кусков их кода, известные своим потокам цветов.
    pieces: Shared<Arc<Colors>>,
}

impl Parse {
    /// Что известно о тексте файла `path`.
    pub(crate) fn text_facts(&self, path: &Path) -> Option<&TextFacts> {
        self.text_facts.get(path)
    }

    /// Поставлены грамматики: подсветка готовит грамматики заново, тексты подсвечиваются
    /// снова; известные цвета кусков забыты (их файлы разбирались без новых грамматик).
    fn restart(&mut self, fx: &mut Fx<Self>) {
        self.pieces.lock().clear();
        crate::lang::syntax::forget_grammars();
        self.asked.clear();
        let paths: Vec<PathBuf> = self.docs.keys().cloned().collect();
        for path in paths {
            self.highlight(&path, fx);
        }
    }

    /// Вкладки файла `path` больше нет: копия и всё известное о его тексте забываются.
    fn forget_file(&mut self, path: &Path) {
        self.docs.remove(path);
        self.asked.remove(path);
        self.text_facts.remove(path);
    }
}

impl Parse {
    /// Цвета кускам кода файлов `files`: файла без включённого языка - нет; из подсветки
    /// открытого текста - сразу, если куски из открытых текстов (`from_tabs`) или в тексте нет
    /// правок; остальные - своим потоком с диска, по ответу на каждый файл.
    fn color(&mut self, files: Vec<PathBuf>, from_tabs: bool, cx: &Cx, fx: &mut Fx<Self>) {
        let mut seen = HashSet::new();
        let mut asks = Vec::new();
        for file in files.into_iter().filter(|file| seen.insert(file.clone())) {
            let enabled = |language: &Language| cx.settings.languages[language.module()];
            let Some(language) = Language::of(&file).filter(enabled) else {
                continue;
            };
            let clean = (self.docs.get(&file)).is_some_and(|held| !held.doc.dirty);
            let known = (self.text_facts(&file).filter(|_| from_tabs || clean))
                .and_then(|facts| facts.plain.clone());
            match known {
                Some(colors) => colored(file, colors, fx),
                None => asks.push((file, language)),
            }
        }
        if asks.is_empty() {
            return;
        }
        let known = self.pieces.clone();
        let job = move |reply: Reply<Parse>| {
            pieces::colors_of(asks, &known, |path, colors| {
                reply.send(ParseMsg::FileColored(path, colors));
            });
            reply.end();
        };
        let lost = ParseMsg::Color {
            files: Vec::new(),
            from_tabs,
        };
        fx.stream(PIECES_THREAD, job, lost, Keep::Detach);
    }
}

/// Цвета строк файла `path` готовы: куски его кода в списке поиска по проекту и в списке мест
/// перекрашиваются.
fn colored(path: PathBuf, colors: Arc<Colors>, fx: &mut Fx<Parse>) {
    fx.to(SearchMsg::Colored {
        path: path.clone(),
        colors: Arc::clone(&colors),
    });
    fx.to(PopupMsg::Recolor { path, colors });
}

impl crate::app::Component for Parse {
    const PART: crate::app::Part = crate::app::Part::Parse;
    type Msg = ParseMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            ParseMsg::Highlighted(path, revision, colored) => {
                self.colored(path, revision, colored, fx);
            }
            ParseMsg::Tokens(path, revision, tokens) => self.tokens(path, revision, tokens, fx),
            ParseMsg::Restart => self.restart(fx),
            ParseMsg::Color { files, from_tabs } => self.color(files, from_tabs, cx, fx),
            ParseMsg::FileColored(path, colors) => colored(path, colors, fx),
            ParseMsg::Answered(..) => {}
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
            // Язык и разбор нового пути - по разрыву `Edited` от `Texts`.
            Fact::Moved(old, _) => {
                for path in crate::infra::util::under(self.docs.keys(), old) {
                    self.forget_file(&path);
                }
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
