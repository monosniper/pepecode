//! Старый путь за файлами: открытое - за перенесённым путём.

use std::path::Path;

use crate::{
    app::App,
    history::msg::HistoryMsg,
    infra::util::moved,
    lang::{diag::msg::DiagMsg, hints::msg::HintsMsg, nav::msg::NavMsg, parse::msg::ParseMsg},
};

impl App {
    /// Путь `old` переехал в `new` (перенос, переименование): вкладки файлов под ним едут за
    /// путём с правками, история переходов, слежка и раскрытые папки - тоже.
    pub(crate) fn follow_move(&mut self, old: &Path, new: &Path) {
        self.send(HistoryMsg::Moved(old.to_owned(), new.to_owned()));
        self.parts.session.places_moved(old, new);
        (self.parts.files).moved(old, new, |path| moved(path, old, new));
        // Найденное в панели ведёт к новому пути.
        self.parts.prompt.hits_moved(|path| moved(path, old, new));
        for index in 0..self.parts.panes.len() {
            let path = self.parts.panes[index].to_owned();
            let Some(moved) = moved(&path, old, new) else {
                continue;
            };
            // Вид и отметка диска переезжают на новый путь, остальное о прежнем
            // забывается и для нового считается заново.
            self.parts.viewers.moved(&path, moved.clone());
            self.parts.disk.move_stamp(&path, moved.clone());
            self.parts.lsp.close_file(&path);
            self.rest();
            self.send(ParseMsg::Moved(path.clone()));
            self.send(DiagMsg::Moved(path.clone()));
            self.send(HintsMsg::Moved(path.clone()));
            self.send(NavMsg::Moved(path.clone()));
            self.parts.review.forget_lines(&path);
            self.parts.viewers.forget(&path);
            self.parts.disk.forget(&path);
            let to = moved.clone();
            let retarget = |texts: &mut crate::editor::Texts, fx: &mut _| {
                texts.retarget(&path, to, fx);
            };
            self.within(|parts| &mut parts.texts, retarget);
            self.within(
                |parts| &mut parts.panes,
                |panes, fx| panes.retarget(index, moved, fx),
            );
        }
    }
}
