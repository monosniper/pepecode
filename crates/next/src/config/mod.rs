//! Настройки: какие модули языков включены.

pub mod msg;
pub mod view;

use crate::exec::{Component, Cx, Family, Part, Reader, Tracked, View, feeds};
use msg::ConfigMsg;
use view::{Language, Languages, LanguagesView};

struct Modules {
    on: LanguagesView,
}

pub struct Config {
    modules: Tracked<Modules>,
}

feeds! { Config {
    modules: Modules[id: ()] => { Languages(id) }
} }

impl View<Languages> for Modules {
    fn view(&self, (): &(), _: &mut Reader) -> LanguagesView {
        self.on.clone()
    }
}

impl Default for Config {
    fn default() -> Self {
        let on = LanguagesView::of_modules([Language::Rust, Language::Python]);

        Config {
            modules: Tracked::starting([((), Modules { on })]),
        }
    }
}

impl Component for Config {
    const PART: Part = Part::Config;
    const WATCHES: &'static [Family] = &[];
    type Msg = ConfigMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: ConfigMsg, cx: &mut Cx<Self>) {
        let ConfigMsg::Flip(language) = msg;
        if let Some(modules) = self.modules.get_mut(&(), cx) {
            modules.on = modules.on.flipped(language);
        }
    }

    /// Настройки остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Config {
            modules: std::mem::take(&mut self.modules),
        };
    }
}
