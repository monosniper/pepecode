//! Порядок записи файлов и закрытия окна: правки не теряются молча.

use crate::app::ask::Never;
use std::path::PathBuf;

use crate::text::{Text, t};

const CLOSING: &str = t(Text::WindowClosesAfterSave);

/// Какие файлы писать: `None` - все с несохранёнными правками.
pub(crate) type Scope = Option<Vec<PathBuf>>;

/// Что делать после запроса закрыть окно или конца записи файла.
#[derive(Debug, PartialEq)]
pub(crate) enum AfterSave {
    Stay,
    /// Начать запись файлов с несохранёнными правками.
    Save(Scope),
    /// Спросить о несохранённых правках.
    Ask,
    Exit,
}

/// Чего ждёт закрытие окна.
#[derive(Debug, PartialEq)]
enum QuitWait {
    /// Закрыть просили во время записи: после неё правки проверяются заново.
    Check,
    /// Выбор сделан в окошке: окно закрывается после удачной записи.
    Confirmed,
}

/// Запись файла и закрытие окна: следит, чтобы правки не терялись молча.
#[derive(Debug, Default)]
pub(crate) struct Guard {
    /// Идёт запись файла.
    saving: bool,
    /// За время записи запрошено ещё одно сохранение.
    pending_save: Option<Scope>,
    /// Окно закроется, как только завершится запись.
    quitting: Option<QuitWait>,
    /// Ошибка последней записи.
    pub(super) failure: Option<String>,
    /// Поток, пишущий файлы.
    writer: Option<std::thread::JoinHandle<()>>,
    /// Вкладки, которые закроются после записи их файлов.
    closing: Vec<PathBuf>,
}

/// Два запроса записи в один: все файлы поглощают любой список, списки сливаются.
fn merge(before: Scope, after: Scope) -> Scope {
    let (mut before, after) = (before?, after?);
    for path in after {
        if !before.contains(&path) {
            before.push(path);
        }
    }

    Some(before)
}

impl Guard {
    /// Вкладки файлов `paths` закроются, когда их файлы запишутся.
    pub(crate) fn close_after_save(&mut self, paths: &[PathBuf]) {
        self.closing.extend(paths.iter().cloned());
    }

    /// Вкладки, ждущие записи, чтобы закрыться.
    pub(crate) fn take_closing(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.closing)
    }

    /// Вкладки `paths` закроются после записи.
    pub(crate) fn close_after(&mut self, paths: Vec<PathBuf>) {
        self.closing = paths;
    }

    /// Вкладки, ждавшие записи, больше не ждут: начата правка.
    pub(crate) fn clear_closing(&mut self) {
        self.closing.clear();
    }

    /// Запись файлов идёт в потоке `writer`.
    pub(crate) fn writing(&mut self, writer: std::thread::JoinHandle<()>) {
        self.writer = Some(writer);
    }

    /// Выход ждёт конца записи.
    pub(crate) fn join_writer(&mut self) {
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }

    /// Отказ последней записи.
    pub(crate) fn failure(&self) -> Option<&String> {
        self.failure.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn failed(&mut self, failure: String) {
        self.failure = Some(failure);
    }

    /// Запрос сохранения: записи идут по одной, повторный запрос ждёт конца текущей.
    pub(crate) fn save(&mut self, only: Scope) -> AfterSave {
        if !std::mem::replace(&mut self.saving, true) {
            return AfterSave::Save(only);
        }
        self.pending_save = Some(match self.pending_save.take() {
            Some(before) => merge(before, only),
            None => only,
        });

        AfterSave::Stay
    }

    /// Конец записи с ошибкой `failure`; `dirty` - остались ли несохранённые правки.
    pub(crate) fn saved(&mut self, failure: Option<String>, dirty: bool) -> AfterSave {
        self.saving = false;
        if failure.is_some() {
            // После отказа записи окно не закрывается, отложенное сохранение не пишет в обход
            // отказа.
            self.quitting = None;
            self.pending_save = None;
        }
        self.failure = failure;
        if let Some(only) = self.pending_save.take() {
            self.save(only)
        } else {
            match self.quitting.take() {
                Some(QuitWait::Check) => self.close(dirty),
                Some(QuitWait::Confirmed) => AfterSave::Exit,
                None => AfterSave::Stay,
            }
        }
    }

    /// Запрос закрыть окно: идущая запись дожидается, правки - вопрос.
    pub(crate) fn close(&mut self, dirty: bool) -> AfterSave {
        if self.saving {
            self.quitting.get_or_insert(QuitWait::Check);
            AfterSave::Stay
        } else if dirty {
            AfterSave::Ask
        } else {
            AfterSave::Exit
        }
    }

    /// Ответ окошка: записать `save` и закрыть окно; пустой список - закрыть сразу.
    pub(crate) fn quit(&mut self, save: Vec<PathBuf>) -> AfterSave {
        if save.is_empty() {
            return AfterSave::Exit;
        }
        self.quitting = Some(QuitWait::Confirmed);

        self.save(Some(save))
    }

    /// Действие пользователя: отложенное закрытие отменяется. Возвращает, изменилась ли строка
    /// статуса.
    pub(crate) fn acted(&mut self) -> bool {
        self.quitting.take().is_some()
    }

    /// Сообщение, которое занимает строку статуса целиком.
    pub(crate) fn notice(&self) -> Option<&'static str> {
        self.quitting.as_ref().map(|_| CLOSING)
    }
}

impl crate::app::Component for Guard {
    const PART: crate::app::Part = crate::app::Part::Guard;
    type Msg = crate::app::Silent<Self>;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {
        msg.never()
    }

    fn on_fact(
        &mut self,
        _: &crate::app::Fact,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    fn next_deadline(&self) -> Option<(std::time::Instant, &'static str)> {
        None
    }

    fn on_deadline(
        &mut self,
        _: std::time::Instant,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
    }

    /// Ожидание записи перед закрытием окна снимается: окно остаётся открытым.
    fn reset_after_panic(&mut self) {
        self.quitting = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure() -> Option<String> {
        Some("отказ".into())
    }

    fn one(name: &str) -> Scope {
        Some(vec![PathBuf::from(name)])
    }

    #[test]
    fn close_with_unsaved_edits_asks() {
        let mut guard = Guard::default();
        assert_eq!(guard.close(false), AfterSave::Exit);
        assert_eq!(guard.close(true), AfterSave::Ask);
        assert_eq!(guard.close(true), AfterSave::Ask);
        assert_eq!(guard.notice(), None);
        // "Не сохранять" и "сохранить ничего" закрывают сразу.
        assert_eq!(guard.quit(Vec::new()), AfterSave::Exit);
    }

    #[test]
    fn saves_run_one_at_a_time() {
        let mut guard = Guard::default();
        assert_eq!(guard.save(None), AfterSave::Save(None));
        assert_eq!(guard.save(None), AfterSave::Stay);
        assert_eq!(guard.save(None), AfterSave::Stay);
        assert_eq!(guard.saved(None, true), AfterSave::Save(None));
        assert_eq!(guard.saved(None, false), AfterSave::Stay);
        assert_eq!(guard.save(None), AfterSave::Save(None));
    }

    #[test]
    fn delayed_saves_merge_their_files() {
        let mut guard = Guard::default();
        guard.save(None);
        guard.save(one("a"));
        assert_eq!(guard.saved(None, true), AfterSave::Save(one("a")));
        guard.save(one("a"));
        guard.save(one("b"));
        let both = Some(vec![PathBuf::from("a"), PathBuf::from("b")]);
        assert_eq!(guard.saved(None, true), AfterSave::Save(both));
        guard.save(one("a"));
        guard.save(None);
        assert_eq!(guard.saved(None, true), AfterSave::Save(None));
    }

    #[test]
    fn confirmed_quit_exits_after_the_save_even_with_skipped_files() {
        let mut guard = Guard::default();
        assert_eq!(guard.quit(vec!["a".into()]), AfterSave::Save(one("a")));
        assert_eq!(guard.notice(), Some(CLOSING));
        // Файл без флажка остался с правками - окно всё равно закрывается.
        assert_eq!(guard.saved(None, true), AfterSave::Exit);
        // Идущая запись: выбранные файлы ждут её, выход - после них.
        let mut guard = Guard::default();
        guard.save(None);
        assert_eq!(guard.quit(vec!["a".into()]), AfterSave::Stay);
        assert_eq!(guard.saved(None, true), AfterSave::Save(one("a")));
        assert_eq!(guard.saved(None, true), AfterSave::Exit);
        // Действие пользователя отменяет выход.
        let mut guard = Guard::default();
        guard.quit(vec!["a".into()]);
        assert!(guard.acted());
        assert_eq!(guard.saved(None, false), AfterSave::Stay);
    }

    #[test]
    fn close_waits_for_a_running_save() {
        let mut guard = Guard::default();
        guard.save(None);
        assert_eq!(guard.close(true), AfterSave::Stay);
        assert_eq!(guard.notice(), Some(CLOSING));
        assert_eq!(guard.saved(None, false), AfterSave::Exit);
        // Правки, сделанные после снимка, не теряются: вместо выхода - вопрос.
        let mut guard = Guard::default();
        guard.save(None);
        guard.close(true);
        assert_eq!(guard.saved(None, true), AfterSave::Ask);
    }

    #[test]
    fn failed_save_never_lets_the_window_close() {
        let mut guard = Guard::default();
        guard.quit(vec!["a".into()]);
        assert_eq!(guard.saved(failure(), true), AfterSave::Stay);
        assert_eq!(guard.notice(), None);
        assert_eq!(guard.failure, failure());
        let mut guard = Guard::default();
        guard.save(None);
        guard.close(true);
        guard.save(None);
        assert_eq!(guard.saved(failure(), true), AfterSave::Stay);
        // Ошибка гаснет после удачной записи.
        guard.save(None);
        guard.saved(None, false);
        assert_eq!(guard.failure, None);
    }
}
