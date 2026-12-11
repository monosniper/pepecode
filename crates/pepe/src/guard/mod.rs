//! Порядок записи файлов и закрытия окна, вопрос о несохранённых правках при закрытии вкладок и
//! окна: правки не теряются молча. Держит копию `dirty` открытых текстов (факты `Texts`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::app::ask::{Never, Pending, Ticket};
use crate::app::{Answer, Cx, Fact, Fx, Layers, Part};
use crate::chrome::{
    notice::msg::NoticeMsg,
    popup::modal::{Decision, SAVE, modal_decision, unsaved},
    popup::{
        Popup,
        msg::{PopupAnswer, PopupMsg},
    },
};
use crate::editor::texts::msg::{Doc, TextsMsg};
use crate::paint::Focus;
use crate::session::msg::SessionMsg;
use crate::text::{Text, t};
use msg::{GuardMsg, Scope};

pub(crate) mod msg;

const CLOSING: &str = t(Text::WindowClosesAfterSave);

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
    /// Открытые тексты - копии `Doc`: правки (`dirty`) решают закрытие после записи.
    docs: BTreeMap<PathBuf, Doc>,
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
    /// Отказ последней записи.
    pub(crate) fn failure(&self) -> Option<&String> {
        self.failure.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn failed(&mut self, failure: String) {
        self.failure = Some(failure);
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
    /// Закрыть окно: идёт запись - после неё (строка статуса); правок нет - выход; иначе вопрос
    /// о текстах с правками, если о закрытии окна ещё не спрошено.
    fn close(&mut self, fx: &mut Fx<Self>) {
        if self.saving {
            if self.quitting.is_none() {
                self.quitting = Some(QuitWait::Check);
                fx.redraw();
            }
            return;
        }
        let dirty: Vec<PathBuf> = (self.docs.values())
            .filter(|doc| doc.dirty)
            .map(|doc| doc.path.clone())
            .collect();
        match dirty.is_empty() {
            true => leave(fx),
            false => self.ask_unsaved(dirty, true, fx),
        }
    }

    /// Запись файлов `scope` с правками: записи идут по одной, запрос во время записи ждёт её
    /// конца, слитый с прочими отложенными.
    fn save(&mut self, scope: Scope, fx: &mut Fx<Self>) {
        if self.saving {
            self.pending_save = Some(match self.pending_save.take() {
                Some(before) => merge(before, scope),
                None => scope,
            });
            return;
        }
        self.saving = true;
        fx.to(TextsMsg::Write(scope));
    }

    /// Запись кончилась, отказ - `failure`. Ждавшие записи вкладки без правок (копия уже после
    /// `Saved`) закрываются; после отказа окно и вкладки остаются, отложенная запись не идёт в
    /// обход отказа; иначе - отложенная запись или выход, который её ждал.
    fn written(&mut self, failure: Option<String>, fx: &mut Fx<Self>) {
        self.saving = false;
        if failure.is_some() {
            self.quitting = None;
            self.pending_save = None;
            self.closing.clear();
        }
        let (clean, waiting): (Vec<PathBuf>, Vec<PathBuf>) = std::mem::take(&mut self.closing)
            .into_iter()
            .partition(|path| self.docs.get(path).is_some_and(|doc| !doc.dirty));
        self.closing = waiting;
        if !clean.is_empty() {
            fx.to(TextsMsg::Drop(clean));
        }
        self.failure = failure;
        fx.redraw();
        if let Some(scope) = self.pending_save.take() {
            return self.save(scope, fx);
        }
        match self.quitting.take() {
            Some(QuitWait::Check) => self.close(fx),
            Some(QuitWait::Confirmed) => leave(fx),
            None => {}
        }
    }

    /// Ответ окошка: записать `save` и закрыть окно; пустой список - закрыть сразу.
    fn quit(&mut self, save: Vec<PathBuf>, fx: &mut Fx<Self>) {
        if save.is_empty() {
            return leave(fx);
        }
        self.quitting = Some(QuitWait::Confirmed);
        self.save(Some(save), fx);
    }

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
        match modal_decision(&marked, button) {
            Decision::Cancel => {}
            Decision::Discard if exit => leave(fx),
            Decision::Save(on, _) if exit => self.quit(on, fx),
            Decision::Discard => {
                let paths = marked.into_iter().map(|(path, _)| path).collect();
                fx.to(TextsMsg::Drop(paths));
            }
            Decision::Save(on, off) => {
                if !off.is_empty() {
                    fx.to(TextsMsg::Drop(off));
                }
                self.closing.extend(on.iter().cloned());
                self.save(Some(on), fx);
            }
        }
    }

    /// Вопросы о текстах, правок в которых не осталось (записаны, закрыты), сняты: окошко -
    /// `PopupMsg::Dismiss`.
    fn settle(&mut self, fx: &mut Fx<Self>) {
        let dirty = |path: &PathBuf| self.docs.get(path).is_some_and(|doc| doc.dirty);
        while let Some(ticket) = self.asked.find(|(files, _)| !files.iter().any(dirty)) {
            self.asked.take(ticket);
            fx.to(PopupMsg::Dismiss(ticket));
        }
    }

    /// Копии открытых текстов по факту `fact`.
    fn copy(&mut self, fact: &Fact) {
        match fact {
            Fact::Opened(doc) | Fact::Edited { doc, .. } => {
                self.docs.insert(doc.path.clone(), doc.clone());
            }
            Fact::Saved { path, clean, .. } => {
                if let Some(doc) = self.docs.get_mut(path) {
                    doc.dirty = !clean;
                }
            }
            Fact::Closed { path, .. } => {
                self.docs.remove(path);
            }
            Fact::Moved(old, new) => {
                self.docs.retain(|path, _| !path.starts_with(old));
                for closing in &mut self.closing {
                    if let Some(moved) = crate::infra::util::moved(closing, old, new) {
                        *closing = moved;
                    }
                }
            }
            Fact::Resynced(state) => {
                self.docs = (state.docs.iter())
                    .map(|doc| (doc.path.clone(), doc.clone()))
                    .collect();
            }
            _ => {}
        }
    }
}

/// Выход: сеанс и окно пишет `Session`, окно закрывается.
fn leave(fx: &mut Fx<Guard>) {
    fx.to(SessionMsg::Exit);
}

impl crate::app::Component for Guard {
    const PART: Part = Part::Guard;
    type Msg = GuardMsg;
    type Answer = Never;

    /// Запрос записи гасит строку статуса (предупреждение о закрытии вкладки начнётся заново,
    /// ошибка записи видна в ней); открытых текстов нет - ничего.
    fn handle(&mut self, msg: Self::Msg, _: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            GuardMsg::Save(scope) if !self.docs.is_empty() => {
                fx.to(NoticeMsg::Clear);
                self.save(scope, fx);
            }
            GuardMsg::Save(_) => {}
            GuardMsg::Written { failure } => self.written(failure, fx),
            GuardMsg::Close => self.close(fx),
            GuardMsg::Unsaved { paths } => self.ask_unsaved(paths, false, fx),
            GuardMsg::Answered(ticket, answer) => self.answered(ticket, answer, fx),
        }
    }

    /// Копии текстов; закрытый текст больше не ждёт записи, вопрос о текстах без правок снят;
    /// вопросы к сброшенному забыты, сброшенный `Disk` записи не допишет - отложенная запись
    /// начинается заново.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, fx: &mut Fx<Self>) {
        self.copy(fact);
        if matches!(
            fact,
            Fact::Saved { .. } | Fact::Closed { .. } | Fact::Resynced(_)
        ) {
            self.settle(fx);
        }
        match fact {
            // Ввод отменяет отложенное закрытие окна.
            Fact::Acted { .. } if self.acted() => fx.redraw(),
            Fact::Closed { path, .. } => self.closing.retain(|closing| closing != path),
            // Начатая правка: вкладка этого текста после записи не закрывается.
            Fact::Edited { doc, changes } if !changes.is_empty() => {
                self.closing.retain(|closing| *closing != doc.path);
            }
            Fact::Resynced(state) => self.closing.retain(|closing| state.has(closing)),
            Fact::Reset(Part::Disk) if self.saving => {
                self.saving = false;
                if let Some(scope) = self.pending_save.take() {
                    self.save(scope, fx);
                }
            }
            Fact::Reset(part) => self.asked.forget(*part),
            _ => {}
        }
    }

    fn layers(&self) -> Layers {
        Layers::default()
    }

    fn waits_on(&self, part: Part) -> bool {
        self.asked.waits_on(part)
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    fn next_deadline(&self) -> Option<(std::time::Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: std::time::Instant, _: &mut Cx, _: &mut Fx<Self>) {}

    /// Запись больше не ждётся, отложенная запись, ожидание выхода, вопросы и ждущие записи
    /// вкладки снимаются: окно и вкладки остаются открытыми; копия `dirty` сходится повтором.
    fn reset_after_panic(&mut self) {
        self.saving = false;
        self.pending_save = None;
        self.quitting = None;
        self.asked = Pending::default();
        self.closing.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    #[test]
    fn reset_after_panic_on_unsaved_asks_nothing_and_keeps_the_texts() {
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

    fn one(path: PathBuf) -> Scope {
        Some(vec![path])
    }

    /// Две правленые вкладки.
    fn edited(s: Scene) -> Scene {
        s.project(&[("a.txt", "а"), ("b.txt", "б")])
            .open("a.txt")
            .open("b.txt")
            .edited("a.txt", "аа")
            .edited("b.txt", "бб")
    }

    /// Вопрос о закрытии вкладки открыт, её текст записан: правок нет - окошко снято
    /// (`PopupMsg::Dismiss`), вкладка остаётся.
    #[test]
    fn question_about_saved_texts_is_dismissed() {
        let steps = |h: &mut Harness| {
            h.key("Ctrl+W");
            let b = h.path("b.txt");
            h.send(Part::Disk, GuardMsg::Save(one(b)));
            h.run(Part::Disk, "запись файлов");
        };
        let h = scenario!(Guard, scene: edited, steps: steps);
        assert!(h.view::<Popup>().modal().is_none());
        assert!(h.view::<Guard>().asked.asks().next().is_none());
        assert_eq!(h.view::<crate::editor::Texts>().iter().count(), 2);
        h.copies_agree();
    }

    #[test]
    fn delayed_saves_merge_their_files() {
        let (a, b) = (PathBuf::from("a"), PathBuf::from("b"));
        assert_eq!(merge(None, one(a.clone())), None);
        assert_eq!(merge(one(a.clone()), None), None);
        assert_eq!(merge(one(a.clone()), one(a.clone())), one(a.clone()));
        assert_eq!(merge(one(a.clone()), one(b.clone())), Some(vec![a, b]));
    }

    #[test]
    fn saves_run_one_at_a_time_and_the_delayed_one_follows() {
        let steps = |h: &mut Harness| {
            h.key("Ctrl+S");
            let (a, b) = (h.path("a.txt"), h.path("b.txt"));
            h.send(Part::Disk, GuardMsg::Save(one(a)));
            h.send(Part::Disk, GuardMsg::Save(one(b)));
        };
        let mut h = scenario!(Guard, scene: edited, steps: steps);
        let guard: &Guard = h.view();
        let both = Some(vec![h.path("a.txt"), h.path("b.txt")]);
        assert!(guard.saving);
        assert_eq!(guard.pending_save, Some(both));
        // Отложенная запись идёт следом: тексты уже записаны, её задание пустое.
        h.run(Part::Disk, "запись файлов");
        let guard: &Guard = h.view();
        assert!(guard.saving && guard.pending_save.is_none());
        h.run(Part::Disk, "запись файлов");
        let guard: &Guard = h.view();
        assert!(!guard.saving && guard.failure.is_none());
    }

    #[test]
    fn failed_save_is_kept_for_the_status_line_until_a_save_succeeds() {
        let steps = |h: &mut Harness| {
            h.key("Ctrl+S");
            h.lose(Part::Disk, "запись файлов");
        };
        let mut h = scenario!(Guard, scene: edited, steps: steps);
        let guard: &Guard = h.view();
        assert!(!guard.saving && guard.failure.is_some() && guard.quitting.is_none());
        h.key("Ctrl+S");
        h.run(Part::Disk, "запись файлов");
        let guard: &Guard = h.view();
        assert_eq!(guard.failure, None);
        assert!(guard.docs.values().all(|doc| !doc.dirty));
    }

    #[test]
    fn reset_of_the_disk_ends_the_save_and_starts_the_delayed_one() {
        let steps = |h: &mut Harness| {
            h.key("Ctrl+S");
            h.key("Ctrl+S");
            h.panic_in(Part::Disk, Step::Msg("Written"));
            h.run(Part::Disk, "запись файлов");
        };
        let h = scenario!(Guard, scene: edited, steps: steps);
        let guard: &Guard = h.view();
        assert!(guard.saving && guard.pending_save.is_none());
        h.copies_agree();
    }
}
