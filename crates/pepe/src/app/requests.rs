//! Маршрутизация просьб к компонентам: из представлений других компонентов собираются
//! сообщения, которые компоненту нужны целиком.

use std::path::{Path, PathBuf};

use super::App;
use crate::editor::texts::msg::TextsMsg;
use crate::{
    app::screen,
    frame::derive,
    lang::syntax::{Colors, Language},
    search::prompt::msg::PromptKind,
};

impl App {
    /// Сообщение компоненту сеанса.
    pub(crate) fn project(&mut self, message: crate::project::welcome::Project) {
        self.send(message);
    }

    /// Клавиша на стартовом экране: видно столько строк недавних, сколько входит в область
    /// редактора.
    pub(crate) fn welcome_key(&mut self, press: &crate::keymap::msg::Press) -> bool {
        let Some((area, scale)) = derive::sheet(
            &self.parts,
            screen(&self.surface),
            self.parts.panes.active(),
        ) else {
            return true;
        };
        let fit = crate::paint::welcome_fit(area.height, scale);
        let (act, repeat) = (press.act, press.repeat);
        self.project(crate::project::welcome::Project::WelcomeKey { act, repeat, fit });

        true
    }

    /// Нажатие на пункт пустого редактора `item`: то же, что его сочетание.
    pub(crate) fn empty_click(&mut self, item: crate::paint::EmptyItem) {
        match item {
            crate::paint::EmptyItem::File => self.ask(PromptKind::File),
            crate::paint::EmptyItem::Grep => self.ask(PromptKind::Grep),
        }
    }

    /// Щелчок по сообщению о внутренней ошибке: журнал открывается вкладкой.
    pub(crate) fn open_log(&mut self) {
        if let Some(state) = crate::platform::state() {
            self.acted();
            let how = crate::editor::texts::msg::How::jump(self.records(), false);
            let path = state.join("pepe.log");
            self.send(TextsMsg::Open {
                path,
                at: None,
                how,
            });
        }
    }

    /// Кускам кода файлов `files` вне файла (строки поиска по проекту, списка мест) нужны
    /// цвета разбора всего файла: из подсветки вкладки - сразу, иначе - разбора файла с диска
    /// по приходу (`file_colored`). Вкладка с правками годится, только если куски взяты из
    /// текста вкладок (`from_tabs`), а не с диска. Файл без включённого языка - без цветов.
    pub(crate) fn color_pieces(
        &mut self,
        files: impl IntoIterator<Item = PathBuf>,
        from_tabs: bool,
    ) {
        let enabled = self.parts.config.settings().languages;
        let mut seen = std::collections::HashSet::new();
        for file in files.into_iter().filter(|file| seen.insert(file.clone())) {
            let Some(language) = Language::of(&file).filter(|language| enabled[language.module()])
            else {
                continue;
            };
            let clean = (self.parts.panes.index_of(&file))
                .is_some_and(|index| !self.parts.texts[&self.parts.panes[index]].is_dirty());
            if let Some(colors) = self
                .parts
                .parse
                .file_colors(&file, language, from_tabs || clean)
            {
                self.file_colored(&file, &colors);
            }
        }
    }

    /// Цвета строк файла `file` готовы: куски его кода в строках поиска по проекту и списка
    /// мест перекрашиваются.
    pub(crate) fn file_colored(&mut self, file: &Path, colors: &Colors) {
        self.within(
            |parts| &mut parts.search,
            |search, fx| {
                if search.recolor(file, colors) {
                    fx.redraw();
                }
            },
        );
        self.within(
            |parts| &mut parts.popup,
            |popup, fx| {
                if popup.recolor(file, colors) {
                    fx.redraw();
                }
            },
        );
    }
}
