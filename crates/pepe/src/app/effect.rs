//! Эффекты: что обработчик компонента просит сделать после себя - другому компоненту или
//! окну - и их исполнение.

use super::{App, component::Effects};

/// Просьба обработчика компонента.
pub(crate) enum Effect {
    /// Нужен кадр.
    Redraw,
    /// Спросить языковой сервер о слове под указателем.
    AskHover(crate::lang::hover::WordSpan),
    /// Проверить файлы после затихшего набора.
    CheckFiles(Vec<std::path::PathBuf>),
    /// Искать по проекту набранное в окошке.
    Grep,
    /// Тексты стенограмм дописаны: подсветка, предпросмотр и проверка заново.
    Retext(Vec<std::path::PathBuf>),
    /// Спросить у git состояния файлов.
    GitStatus,
    /// Пауза набора кончилась: текст файла - языковому серверу.
    SendText(std::path::PathBuf),
    /// Прочитать каталог дерева.
    ListDir(std::path::PathBuf),
    /// Проверить, не пора ли записать состояние окна и сеанса.
    Keep,
}

impl App {
    /// Исполняет один эффект; возвращает эффекты, которые вызвал он сам.
    pub(super) fn execute(&mut self, effect: Effect) -> Effects {
        match effect {
            Effect::Redraw => self.redraw(),
            Effect::AskHover(word) => self.ask_info(word),
            Effect::CheckFiles(paths) => self.check_due(paths),
            Effect::Grep => self.grep_due(),
            Effect::Retext(paths) => {
                for path in paths {
                    if let Some(index) = self.tabs.index_of(&path) {
                        self.text_changed(index);
                    }
                }
            }
            Effect::GitStatus => self.git_status(),
            Effect::SendText(path) => self.send_after_pause(&path),
            Effect::ListDir(dir) => self.list(dir, false),
            Effect::Keep => self.keep(crate::project::session::SaveTiming::Later),
        }

        Effects::default()
    }
}
