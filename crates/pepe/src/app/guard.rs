const UNSAVED: &str =
    "есть несохранённые правки: Ctrl+S - сохранить, закрыть ещё раз - выйти без сохранения";
const CLOSING: &str = "окно закроется, когда файл запишется";

/// Что делать после запроса закрыть окно или конца записи файла.
#[derive(Debug, PartialEq)]
pub(super) enum Next {
    Stay,
    /// Начать запись файла.
    Save,
    Exit,
}

/// Запись файла и закрытие окна: следит, чтобы правки не терялись молча.
#[derive(Default)]
pub(super) struct Guard {
    /// Идёт запись файла.
    saving: bool,
    /// За время записи запрошено ещё одно сохранение.
    resave: bool,
    /// Окно закроется, как только завершится запись.
    quitting: bool,
    /// Показано предупреждение о несохранённых правках.
    warned: bool,
    /// Ошибка последней записи.
    pub(super) failure: Option<String>,
}

impl Guard {
    /// Запрос сохранения: записи идут по одной, повторный запрос ждёт конца текущей.
    pub(super) fn save(&mut self) -> Next {
        if std::mem::replace(&mut self.saving, true) {
            self.resave = true;

            Next::Stay
        } else {
            Next::Save
        }
    }

    /// Конец записи с ошибкой `failure`; `dirty` - остались ли несохранённые правки.
    pub(super) fn saved(&mut self, failure: Option<String>, dirty: bool) -> Next {
        self.saving = false;
        if failure.is_some() {
            // После отказа записи закрытие снова начинается с предупреждения.
            (self.quitting, self.warned) = (false, false);
            // Повторное сохранение, нажатое до отказа, не пишет в обход него.
            self.resave = false;
        }
        self.failure = failure;
        // Правок не осталось - предупреждать не о чем.
        self.warned &= dirty;
        if std::mem::take(&mut self.resave) {
            self.save()
        } else if std::mem::take(&mut self.quitting) {
            self.close(dirty)
        } else {
            Next::Stay
        }
    }

    /// Запрос закрыть окно: идущая запись дожидается, первое закрытие с правками только
    /// предупреждает.
    pub(super) fn close(&mut self, dirty: bool) -> Next {
        if self.saving {
            self.quitting = true;
        } else if dirty && !self.warned {
            self.warned = true;
        } else {
            return Next::Exit;
        }

        Next::Stay
    }

    /// Действие пользователя: предупреждение гаснет, отложенное закрытие отменяется.
    /// Возвращает, изменилась ли строка статуса.
    pub(super) fn acted(&mut self) -> bool {
        std::mem::take(&mut self.warned) | std::mem::take(&mut self.quitting)
    }

    /// Сообщение, которое занимает строку статуса целиком.
    pub(super) fn notice(&self) -> Option<&'static str> {
        if self.quitting {
            Some(CLOSING)
        } else if self.warned {
            Some(UNSAVED)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure() -> Option<String> {
        Some("отказ".into())
    }

    #[test]
    fn close_warns_once_about_unsaved_edits() {
        let mut guard = Guard::default();

        assert_eq!(guard.close(false), Next::Exit);
        assert_eq!(guard.close(true), Next::Stay);
        assert_eq!(guard.notice(), Some(UNSAVED));
        assert_eq!(guard.close(true), Next::Exit);
        // Действие между закрытиями возвращает предупреждение.
        let mut guard = Guard::default();
        guard.close(true);
        assert!(guard.acted());
        assert_eq!(guard.notice(), None);
        assert_eq!(guard.close(true), Next::Stay);
    }

    #[test]
    fn saves_run_one_at_a_time() {
        let mut guard = Guard::default();

        assert_eq!(guard.save(), Next::Save);
        assert_eq!(guard.save(), Next::Stay);
        assert_eq!(guard.save(), Next::Stay);
        assert_eq!(guard.saved(None, true), Next::Save);
        assert_eq!(guard.saved(None, false), Next::Stay);
        assert_eq!(guard.save(), Next::Save);
    }

    #[test]
    fn close_waits_for_a_running_save() {
        let mut guard = Guard::default();
        guard.save();

        assert_eq!(guard.close(true), Next::Stay);
        assert_eq!(guard.notice(), Some(CLOSING));
        assert_eq!(guard.close(true), Next::Stay);
        assert_eq!(guard.saved(None, false), Next::Exit);
        // Закрыть, сохранить по подсказке: после удачной записи предупреждение гаснет,
        // а во время ожидания закрытия показано именно ожидание.
        let mut guard = Guard::default();
        guard.close(true);
        guard.save();
        assert_eq!(guard.saved(None, false), Next::Stay);
        assert_eq!(guard.notice(), None);
        guard.close(true);
        guard.close(true);
        guard.save();
        guard.close(true);
        assert_eq!(guard.notice(), Some(CLOSING));
        // Правки, сделанные после снимка, не теряются: вместо выхода - предупреждение.
        let mut guard = Guard::default();
        guard.save();
        guard.close(true);
        assert_eq!(guard.saved(None, true), Next::Stay);
        assert_eq!(guard.notice(), Some(UNSAVED));
        // Повторный Ctrl+S перед закрытием: выход только после второй записи.
        let mut guard = Guard::default();
        guard.save();
        guard.save();
        guard.close(true);
        assert_eq!(guard.saved(None, true), Next::Save);
        assert_eq!(guard.saved(None, false), Next::Exit);
        // Действие пользователя отменяет отложенное закрытие.
        let mut guard = Guard::default();
        guard.save();
        guard.close(true);
        assert!(guard.acted());
        assert_eq!(guard.saved(None, false), Next::Stay);
    }

    #[test]
    fn failed_save_never_lets_the_window_close_silently() {
        // Закрыть, сохранить по подсказке, отказ записи: следующее закрытие предупреждает заново.
        let mut guard = Guard::default();
        guard.close(true);
        guard.save();
        assert_eq!(guard.saved(failure(), true), Next::Stay);
        assert_eq!(guard.close(true), Next::Stay);
        assert_eq!(guard.notice(), Some(UNSAVED));
        // Закрытие во время записи, отказ: окно остаётся, предупреждение впереди.
        let mut guard = Guard::default();
        guard.save();
        guard.close(true);
        assert_eq!(guard.saved(failure(), true), Next::Stay);
        assert_eq!(guard.notice(), None);
        assert_eq!(guard.failure, failure());
        assert_eq!(guard.close(true), Next::Stay);
        // Старая ошибка не заслоняет предупреждение и гаснет после удачной записи.
        assert_eq!(guard.notice(), Some(UNSAVED));
        guard.save();
        guard.saved(None, false);
        assert_eq!(guard.failure, None);
    }
}
