//! Записи отладки о программах: команда, каталог, итог и время. У git метка `git`, у остальных
//! `run`.

use std::{
    ffi::OsStr,
    path::PathBuf,
    process::{Command, ExitStatus},
    time::Instant,
};

use super::log::is_debug;
use crate::platform::shell::quoted;

/// Запущенная программа, об итоге которой напишет журнал.
pub struct ProcessLog {
    part: &'static str,
    command: String,
    directory: PathBuf,
    started_at: Instant,
}

impl ProcessLog {
    /// Начинает отсчёт времени; зовётся перед запуском. `None` - режим отладки выключен.
    pub fn start(command: &Command) -> Option<Self> {
        if !is_debug() {
            return None;
        }
        let program = command.get_program();
        let is_git = PathBuf::from(program).file_name() == Some(OsStr::new("git"));
        // Имя git уже названо меткой.
        let program = (!is_git).then_some(program);
        let words = program.into_iter().chain(command.get_args());
        let words: Vec<String> = words.map(|word| quoted(&word.to_string_lossy())).collect();
        let directory = command.get_current_dir().map(PathBuf::from);

        Some(ProcessLog {
            part: if is_git { "git" } else { "run" },
            command: words.join(" "),
            directory: directory
                .or_else(|| std::env::current_dir().ok())
                .unwrap_or_default(),
            started_at: Instant::now(),
        })
    }

    /// Программа запущена надолго: итог будет не скоро.
    pub fn is_running(&self) {
        debug_log!(self.part, "{}: работает", self.subject());
    }

    /// Программа завершилась с этим статусом.
    pub fn exited(self, status: ExitStatus) {
        let (subject, time) = (self.subject(), self.started_at.elapsed().as_millis());
        match status.code() {
            Some(code) => debug_log!(self.part, "{subject}: код {code}, {time} мс"),
            None => debug_log!(self.part, "{subject}: прервана сигналом, {time} мс"),
        }
    }

    /// Программу остановил редактор: она больше не нужна, и кода выхода никто не ждёт.
    pub fn stopped(self) {
        let time = self.started_at.elapsed().as_millis();
        debug_log!(
            self.part,
            "{}: остановлена редактором, {time} мс",
            self.subject()
        );
    }

    /// Программа не запустилась, или её итог неизвестен.
    pub fn failed(self, error: &str) {
        let time = self.started_at.elapsed().as_millis();
        debug_log!(self.part, "{}: {error}, {time} мс", self.subject());
    }

    fn subject(&self) -> String {
        format!("{} [{}]", self.command, self.directory.display())
    }
}
