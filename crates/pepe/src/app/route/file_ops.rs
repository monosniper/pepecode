//! Старый путь за файлами: сверка с диском по фокусу окна, открытое - за перенесённым путём.

use std::path::Path;

use crate::{app::App, infra::util::moved, vcs::Git};

impl App {
    /// Окно получило фокус: каталоги дерева и открытые файлы сверяются с диском. Так в редактор
    /// попадает сделанное вне его: в терминале или другой программой.
    pub(crate) fn sync(&mut self) {
        if self.parts.files.has_project() {
            let open = self
                .parts
                .files
                .tree()
                .nodes()
                .iter()
                .filter(|node| node.open);
            let dirs = std::iter::once(self.parts.files.tree().root().to_owned())
                .chain(open.map(|node| node.path.clone()))
                .collect();
            self.within(
                |parts| &mut parts.files,
                |files, fx| files.list_all(dirs, fx),
            );
        }
        let tabs: Vec<usize> = (0..self.parts.panes.len()).collect();
        self.recheck_all(&tabs);
        self.git(Git::Heads);
        self.git(Git::StatusSoon);
    }

    /// Путь `old` переехал в `new` (перенос, переименование): вкладки файлов под ним едут за
    /// путём с правками, история переходов, слежка и раскрытые папки - тоже.
    pub(crate) fn follow_move(&mut self, old: &Path, new: &Path) {
        self.parts.history.moved(old, new);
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
            self.parts.diag.problems_closed(&path);
            self.rest();
            self.parts.parse.forget_file(&path);
            self.parts.diag.forget_file(&path);
            self.parts.hints.forget_file(&path);
            self.parts.nav.forget_file(&path);
            self.parts.review.forget_lines(&path);
            self.parts.viewers.forget(&path);
            self.parts.disk.forget(&path);
            // Замечания проверок прежнего пути снимаются: новый путь проверяется
            // заново по `Edited` нового пути.
            self.parts.diag.forget_checked_file(&path);
            self.remap_problems(&path);
            let to = moved.clone();
            let retarget = |texts: &mut crate::editor::Texts, fx: &mut _| {
                texts.retarget(&path, to, fx);
            };
            self.within(|parts| &mut parts.texts, retarget);
            self.within(
                |parts| &mut parts.panes,
                |panes, fx| panes.retarget(index, moved, fx),
            );
            self.ask_blame(index);
            self.ask_diff(index);
        }
    }
}
