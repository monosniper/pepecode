//! Язык текста: подсветка и грамматики, семантические токены, докблоки, дополнение, подсказки
//! (у слова, параметров, в коде), переходы по коду, замечания и свои проверки.

use crate::app::{App, LangEvent};
pub(crate) mod checks;
pub(crate) mod code_nav;
pub(crate) mod completion;
pub(crate) mod crumbs;
pub(crate) mod docblock;
pub(crate) mod docs;
pub(crate) mod git_facts;
pub(crate) mod grammars;
pub(crate) mod hover;
pub(crate) mod imports;
pub(crate) mod inlays;
pub(crate) mod problems;
pub(crate) mod semantic_tokens;
pub(crate) mod signature;
mod state;
pub(crate) mod syntax;
pub(crate) mod text_analysis;

pub(crate) use state::Lang;

impl App {
    /// Событие языка текста: проверки, подсказка, подсветка, родители и наследники, предпросмотр.
    pub(crate) fn on_lang(&mut self, event: LangEvent) {
        match event {
            LangEvent::Checked(checked) => self.checked(checked),
            LangEvent::HoverReady(id, info) => {
                if self.lang.hover_ready(id, info) {
                    self.redraw();
                }
            }
            LangEvent::Highlighted(path, revision, colored) => {
                self.colored(path, revision, colored)
            }
            LangEvent::ParentFound(file, name, parent) => self.parent_found(file, name, parent),
            LangEvent::HeirsFound(file, class, heirs) => self.heirs_found(file, class, heirs),
            LangEvent::Preview(path, ready) => self.previewed(path, ready),
        }
    }
}
