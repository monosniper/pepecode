//! Маршрутизация к всплывающим спискам: свёртка дополнения, копирование путей.

use crate::chrome::notice::msg::NoticeMsg;
use std::path::PathBuf;

use crate::{
    app::App,
    chrome::menu::{Menu, actions::PathForm},
    text::Phrase,
};

impl App {
    /// Список дополнения без вариантов закрывается; ждущий ответ сервера ещё может его открыть.
    pub(crate) fn fold_completion(&mut self) {
        if self.parts.popup.menu().is_some_and(Menu::completing) {
            self.within(|parts| &mut parts.popup, |popup, fx| popup.close(false, fx));
        }
    }

    /// Пути `paths` в виде `form` - в буфер обмена, по строке на путь.
    pub(crate) fn copy_paths(&mut self, paths: &[PathBuf], form: PathForm) {
        let (true, false) = (self.parts.board.ready(), paths.is_empty()) else {
            return;
        };
        let root = self.parts.files.tree().root();
        let lines: Vec<String> = paths.iter().map(|path| form.of(path, root)).collect();
        self.parts.board.copy(lines.join("\n"));
        self.send(NoticeMsg::Done(
            Phrase::CopiedText(&lines.join(", ")).to_string(),
        ));
    }
}
