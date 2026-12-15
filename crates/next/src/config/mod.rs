//! Настройки: какие модули языков включены.

pub mod msg;
pub mod view;

use std::sync::Arc;

use pepe_lib::config::settings::Settings;

use crate::exec::{Component, Cx, Family, Part, Reader, Tracked, View, feeds, view::Window};
use msg::ConfigMsg;
use pepe_ui::{
    draw::{Look, Scale},
    keys::Labels,
    theme::Theme,
};
use view::{Language, Languages, LanguagesView, Style, Tools, ToolsView, Wraps};

struct Modules {
    on: LanguagesView,
}

/// Вид из настроек; масштаб - без масштаба окна.
struct Taste {
    theme: Theme,
    scale: Scale,
    keys: Labels,
    wrap: bool,
}

impl From<&Settings> for Taste {
    fn from(settings: &Settings) -> Self {
        Taste {
            theme: settings.theme,
            scale: Scale {
                ui: settings.zoom,
                code: settings.code_zoom(),
            },
            keys: settings.keymap.labels(),
            wrap: settings.wrap,
        }
    }
}

struct Commands(ToolsView);

impl From<&Settings> for Commands {
    fn from(settings: &Settings) -> Self {
        Commands(ToolsView {
            servers: settings.servers.to_vec().into(),
            claude: settings.claude.clone(),
        })
    }
}

pub struct Config {
    commands: Tracked<Commands>,
    modules: Tracked<Modules>,
    taste: Tracked<Taste>,
}

feeds! { Config {
    commands: Commands[id: ()] => { Tools(id) }
    modules: Modules[id: ()] => { Languages(id) }
    taste: Taste[id: ()] => { Style(id), Wraps(id) }
} }

impl View<Tools> for Commands {
    fn view(&self, (): &(), _: &mut Reader) -> ToolsView {
        self.0.clone()
    }
}

impl View<Languages> for Modules {
    fn view(&self, (): &(), _: &mut Reader) -> LanguagesView {
        self.on.clone()
    }
}

impl View<Style> for Taste {
    fn view(&self, (): &(), seen: &mut Reader) -> Arc<Look> {
        let window = seen.see::<Window>(&()).map_or(1.0, |window| window.scale);

        Arc::new(Look {
            theme: self.theme,
            scale: Scale {
                ui: window as f32 * self.scale.ui,
                ..self.scale
            },
            keys: self.keys.clone(),
        })
    }
}

impl View<Wraps> for Taste {
    fn view(&self, (): &(), _: &mut Reader) -> bool {
        self.wrap
    }
}

impl Default for Config {
    fn default() -> Self {
        let on = LanguagesView::of_modules([Language::Rust, Language::Python]);

        let settings = Settings::default();

        Config {
            commands: Tracked::starting([((), Commands::from(&settings))]),
            modules: Tracked::starting([((), Modules { on })]),
            taste: Tracked::starting([((), Taste::from(&settings))]),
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
            ConfigMsg::Settings(settings) => {
                if let Some(commands) = self.commands.get_mut(&(), cx) {
                    *commands = Commands::from(&*settings);
                }
                if let Some(modules) = self.modules.get_mut(&(), cx) {
                    modules.on = LanguagesView::of_settings(&settings.languages);
                }
                if let Some(taste) = self.taste.get_mut(&(), cx) {
                    *taste = Taste::from(&*settings);
                }
            }
        }
    }

    /// Настройки остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {
        *self = Config {
            commands: std::mem::take(&mut self.commands),
            modules: std::mem::take(&mut self.modules),
            taste: std::mem::take(&mut self.taste),
        };
    }
}
