//! Настройки: какие модули языков включены.

pub mod msg;
pub mod view;

use std::sync::Arc;

use pepe_lib::{
    config::settings::{Settings, code_size},
    keymap::Bindings,
};

use crate::{
    exec::{Component, Cx, Family, Part, Reader, Tracked, View, feeds, view::Window},
    status::msg::StatusMsg,
};
use msg::ConfigMsg;
use pepe_ui::{
    draw::{Look, Scale},
    keys::Labels,
    paint::FONT_SIZE,
    text::Phrase,
};
use view::{Keymap, Language, Languages, LanguagesView, Style, Wraps};

struct Modules {
    on: LanguagesView,
}

/// Применённые настройки.
struct Taste {
    settings: Settings,
    keymap: Arc<Bindings>,
    /// Подписи сочетаний.
    keys: Labels,
}

impl From<Settings> for Taste {
    fn from(settings: Settings) -> Self {
        Taste {
            keymap: Arc::new(settings.keymap.clone()),
            keys: settings.keymap.labels(),
            settings,
        }
    }
}

impl Taste {
    /// Размер кода на `step` пунктов другой; без шага - как у интерфейса. `None` - упор в предел.
    fn code_size(&self, step: Option<i32>) -> Option<f32> {
        let usual = (self.settings.zoom * FONT_SIZE).round();
        let now = self.settings.code_size();
        let size = step.map_or(usual, |step| code_size(now, step));

        (step.is_none() || size != now.round()).then_some(size)
    }
}

pub struct Config {
    modules: Tracked<Modules>,
    taste: Tracked<Taste>,
}

feeds! { Config {
    modules: Modules[id: ()] => { Languages(id) }
    taste: Taste[id: ()] => { Style(id), Wraps(id), Keymap(id) }
} }

impl View<Languages> for Modules {
    fn view(&self, (): &(), _: &mut Reader) -> LanguagesView {
        self.on.clone()
    }
}

impl View<Style> for Taste {
    fn view(&self, (): &(), seen: &mut Reader) -> Arc<Look> {
        let window = seen.see::<Window>(&()).map_or(1.0, |window| window.scale);

        Arc::new(Look {
            theme: self.settings.theme,
            scale: Scale {
                ui: window as f32 * self.settings.zoom,
                code: self.settings.code_zoom(),
            },
            keys: self.keys.clone(),
        })
    }
}

impl View<Wraps> for Taste {
    fn view(&self, (): &(), _: &mut Reader) -> bool {
        self.settings.wrap
    }
}

impl View<Keymap> for Taste {
    fn view(&self, (): &(), _: &mut Reader) -> Arc<Bindings> {
        Arc::clone(&self.keymap)
    }
}

impl Default for Config {
    fn default() -> Self {
        let on = LanguagesView::of_modules([Language::Rust, Language::Python]);

        Config {
            modules: Tracked::starting([((), Modules { on })]),
            taste: Tracked::starting([((), Taste::from(Settings::default()))]),
        }
    }
}

impl Component for Config {
    const PART: Part = Part::Config;
    const WATCHES: &'static [Family] = &[];
    type Msg = ConfigMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: ConfigMsg, cx: &mut Cx<Self>) {
        match msg {
            ConfigMsg::Flip(language) => {
                if let Some(modules) = self.modules.get_mut(&(), cx) {
                    modules.on = modules.on.flipped(language);
                }
            }
            ConfigMsg::CodeSize { step } => {
                let size = self.taste.get(&()).and_then(|it| it.code_size(step));
                if let Some((size, taste)) = size.zip(self.taste.get_mut(&(), cx)) {
                    taste.settings.code_size = Some(size);
                    cx.to(StatusMsg::Show(Phrase::CodeSizeIs(&size).to_string()));
                }
            }
            ConfigMsg::Settings(settings) => {
                if let Some(modules) = self.modules.get_mut(&(), cx) {
                    modules.on = LanguagesView::of_settings(&settings.languages);
                }
                if let Some(taste) = self.taste.get_mut(&(), cx) {
                    *taste = Taste::from(*settings);
                }
            }
        }
    }

    /// Настройки остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Config {
            modules: std::mem::take(&mut self.modules),
            taste: std::mem::take(&mut self.taste),
        };
    }
}
