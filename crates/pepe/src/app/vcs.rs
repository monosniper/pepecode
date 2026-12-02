//! Git в окне редактора: чья строка под курсором.

use std::{path::Path, process::Command as Process, sync::Arc, thread, time::SystemTime};

use super::{App, Event};
use crate::git::{self, Blame};

impl App {
    /// Спрашивает у git в фоновом потоке, кто менял строки файла вкладки `index`; ответ приходит
    /// событием `Blamed`. Файл вне репозитория остаётся без подписей.
    pub(super) fn blame(&self, index: usize) {
        let buffer = self.tabs[index].buffer();
        if !self.blaming || !buffer.is_supported() {
            return;
        }
        let (path, proxy) = (buffer.path().to_owned(), self.proxy.clone());
        thread::spawn(move || {
            let blamed = run(&path, &["blame", "--porcelain", "--"]).unwrap_or_default();
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Blamed(path, git::blame(&blamed)));
        });
    }

    /// Ответ git о строках файла `path`.
    pub(super) fn blamed(&mut self, path: std::path::PathBuf, lines: Vec<Option<Blame>>) {
        if self.tab_of(&path).is_some() {
            self.blames.insert(path, Arc::new(lines));
            self.redraw();
        }
    }

    /// Подпись строки под курсором: кто и когда менял её последним. Её нет у файла
    /// с несохранёнными правками: номера строк в нём уже не те, что знает git.
    pub(super) fn note(&self) -> Option<(usize, String)> {
        let editor = self
            .tabs
            .get(self.active)
            .filter(|editor| !editor.is_dirty())?;
        let line = editor.cursor().line;
        let blame = self
            .blames
            .get(editor.buffer().path())?
            .get(line)?
            .as_ref()?;
        let ago = git::ago(blame.time, SystemTime::now());

        Some((line, format!("{}, {ago} · {}", blame.author, blame.summary)))
    }
}

/// Запускает `git` с аргументами `arguments` и именем файла `path` в каталоге этого файла.
/// `None` - git не запустился или отказал: файл вне репозитория, git не установлен.
fn run(path: &Path, arguments: &[&str]) -> Option<String> {
    let (directory, name) = (path.parent()?, path.file_name()?);
    let output = Process::new("git")
        .arg("-C")
        .arg(directory)
        .args(arguments)
        .arg(name)
        .output();
    let output = output.ok().filter(|output| output.status.success())?;

    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}
