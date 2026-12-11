//! Порядок записи файлов и закрытия окна, вопрос о несохранённых правках при закрытии вкладок:
//! правки не теряются молча.

use crate::app::ask::{Never, Pending, Ticket};
use std::path::PathBuf;

use crate::app::{Answer, Fact, Fx};
use crate::chrome::{
    modal::{Decision, SAVE, modal_decision, unsaved},
    popup::{
        Popup,
        msg::{PopupAnswer, PopupMsg},
    },
};
use crate::editor::texts::msg::TextsMsg;
use crate::paint::Focus;
use crate::text::{Text, t};
use msg::GuardMsg;

pub(crate) mod msg;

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
    failure: Option<String>,
    /// Вкладки, которые закроются после записи их файлов.
    closing: Vec<PathBuf>,
    /// Вопросы о несохранённых правках: файлы каждого и закрывается ли окно.
    asked: Pending<(Vec<PathBuf>, bool)>,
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
    fn close_after_save(&mut self, paths: &[PathBuf]) {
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

impl Guard {
    /// Вопрос о правках текстов `paths` при их закрытии или при закрытии окна (`exit`); о тех же
    /// файлах или о закрытии окна уже спрошено - ничего: отмеченное не сбрасывается.
    fn ask_unsaved(&mut self, paths: Vec<PathBuf>, exit: bool, fx: &mut Fx<Self>) {
        let asked = |(files, quit): &(Vec<PathBuf>, bool)| exit && *quit || *files == paths;
        if self.asked.asks().any(asked) {
            return;
        }
        let (ticket, asker) = fx.ask::<Popup>();
        let question = Box::new(unsaved(exit, &paths));
        self.asked.wait(ticket, (paths, exit));
        fx.to(PopupMsg::Ask {
            question,
            focus: Focus::Button(SAVE),
            asker,
        });
    }

    /// Ответ окошка о правках: "не сохранять" закрывает все тексты вопроса (окно - сразу),
    /// "сохранить" - снятые с флажка сразу, отмеченные - после их записи (окно - после записи).
    fn answered(&mut self, ticket: Ticket, answer: Answer, fx: &mut Fx<Self>) {
        let Some((files, exit)) = self.asked.take(ticket) else {
            return;
        };
        let Answer::Popup(answer) = answer else {
            return;
        };
        let PopupAnswer::Pressed { button, checks } = *answer else {
            return;
        };
        let marked: Vec<(PathBuf, bool)> = files.into_iter().zip(checks).collect();
        let next = match modal_decision(&marked, button) {
            Decision::Cancel => return,
            Decision::Discard if exit => AfterSave::Exit,
            Decision::Save(on, _) if exit => self.quit(on),
            Decision::Discard => {
                let paths = marked.into_iter().map(|(path, _)| path).collect();
                return fx.to(TextsMsg::Drop(paths));
            }
            Decision::Save(on, off) => {
                if !off.is_empty() {
                    fx.to(TextsMsg::Drop(off));
                }
                self.close_after_save(&on);
                self.save(Some(on))
            }
        };
        // мост: Т4а
        fx.legacy("запись", move |app| app.follow(next));
    }
}

impl crate::app::Component for Guard {
    const PART: crate::app::Part = crate::app::Part::Guard;
    type Msg = GuardMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, fx: &mut Fx<Self>) {
        match msg {
            GuardMsg::Unsaved { paths, exit } => self.ask_unsaved(paths, exit, fx),
            GuardMsg::Answered(ticket, answer) => self.answered(ticket, answer, fx),
        }
    }

    /// Закрытый текст больше не ждёт записи; вопросы к сброшенному забыты.
    fn on_fact(&mut self, fact: &Fact, _: &mut crate::app::Cx, fx: &mut Fx<Self>) {
        match fact {
            // Ввод отменяет отложенное закрытие окна.
            Fact::Acted { .. } if self.acted() => fx.redraw(),
            Fact::Closed { path, .. } => self.closing.retain(|closing| closing != path),
            // Начатая правка: вкладка этого текста после записи не закрывается.
            Fact::Edited { doc, changes } if !changes.is_empty() => {
                self.closing.retain(|closing| *closing != doc.path);
            }
            Fact::Resynced(state) => self.closing.retain(|closing| state.has(closing)),
            Fact::Reset(part) => self.asked.forget(*part),
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, part: crate::app::Part) -> bool {
        self.asked.waits_on(part)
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

    /// Ожидание записи перед закрытием окна, вопросы и ждущие записи вкладки снимаются: окно
    /// и вкладки остаются открытыми.
    fn reset_after_panic(&mut self) {
        self.quitting = None;
        self.asked = Pending::default();
        self.closing.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_after_panic_on_unsaved_asks_nothing_and_keeps_the_texts() {
        use crate::app::harness::{Harness, Part, Scene, Step, scenario};
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Guard, Step::Msg("Unsaved"));
            h.key("Ctrl+W");
        };
        let h = scenario!(
            Guard,
            scene: |s: Scene| s.project(&[("a.txt", "а")]).open("a.txt").edited("a.txt", "аа"),
            steps: fall,
        );
        let guard: &Guard = h.view();
        assert!(guard.asked.asks().next().is_none());
        assert!(h.view::<Popup>().modal().is_none());
        assert_eq!(h.view::<crate::editor::Texts>().iter().count(), 1);
        h.copies_agree();
    }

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
