//! Замечания и проверки: копии открытых текстов, замечания серверов и своих проверок,
//! сведённые и подчёркнутые, подсказка замечания под указателем, очередь и сроки проверок;
//! вход - факты.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use crate::app::ask::Never;
use crate::app::{Cx, Fact, Fx};
use crate::editor::texts::msg::{Doc, Held};
use crate::lang::{
    diag::{
        checks::{Checks, Target},
        problems::{Problem, ProblemLines, Problems, Tip, Underlines},
    },
    syntax::follow,
};
use crate::viewers::ViewKind;

pub(crate) mod checks;
pub(crate) mod fixes;
mod msg;
pub(crate) mod problems;

#[derive(Debug, Default)]
pub(crate) struct Diag {
    /// Копии открытых текстов (`Opened`, `Edited`, `Resynced`).
    docs: HashMap<PathBuf, Held>,
    /// Замечания своих проверок и очередь проверок.
    checks: Checks,
    /// Замечания от серверов и своих проверок, сведённые и подчёркнутые.
    problems: Problems,
}

impl Diag {
    /// Подчёркивания замечаний и их начала в тексте файла `path`.
    pub(crate) fn underlined(&self, path: &Path) -> Option<&(Underlines, ProblemLines)> {
        self.problems.underlined.get(path)
    }

    /// Файлы с замечаниями для отметок в дереве.
    pub(crate) fn flagged(&self) -> Arc<Vec<(PathBuf, bool)>> {
        Arc::clone(&self.problems.flagged)
    }

    /// Текст замечания под указателем.
    pub(crate) fn problem_tip(&self) -> Option<&Tip> {
        self.problems.tip.as_ref()
    }

    /// Проект сменился: замечания своих проверок и отметки проверенного забываются.
    pub(crate) fn forget_checks(&mut self) {
        self.checks.checked.clear();
        self.checks.seen.clear();
    }

    /// Проверки сменились: их замечания соберутся заново.
    pub(crate) fn forget_checked(&mut self) {
        self.checks.checked.clear();
    }

    /// Файл `path` переехал: замечания проверок прежнего пути снимаются.
    pub(crate) fn forget_checked_file(&mut self, path: &Path) {
        self.checks.checked.remove(path);
    }

    /// Сервер с номером запуска `id` остановлен: отдаются файлы его замечаний.
    pub(crate) fn forget_server(&mut self, id: u64) -> HashMap<PathBuf, Vec<Problem>> {
        self.problems.served.remove(&id).unwrap_or_default()
    }

    /// Все серверы остановлены: их замечания забываются.
    pub(crate) fn unserve_all(&mut self) {
        self.problems.served.clear();
    }

    /// Вкладки файла `path` больше нет: копия и подчёркивания забываются. Замечания своих
    /// проверок остаются: они о файле на диске.
    pub(crate) fn forget_file(&mut self, path: &Path) {
        self.docs.remove(path);
        self.problems.underlined.remove(path);
    }

    /// Текст `doc` открыт или сменился правками `changes`: замечания едут за правками, проверка -
    /// когда набор затихнет.
    fn changed(&mut self, doc: &Doc, changes: &[pepe_core::Change], cx: &Cx, fx: &mut Fx<Self>) {
        let was = self.docs.get(&doc.path).map(|held| held.doc.revision);
        let held = follow::keep(&mut self.docs, doc, changes);
        if !ViewKind::of(&doc.path).edits_text() {
            return;
        }
        let moves = (was.and_then(|was| held.since(was))).map_or_else(Vec::new, <[_]>::to_vec);
        let path = &doc.path;
        let problems = (self.problems.served.values()).any(|files| files.contains_key(path))
            || self.checks.checked.contains_key(path);
        if problems && !moves.is_empty() {
            let path = path.to_owned();
            // мост: Т10
            fx.legacy("замечания едут", move |app| {
                app.follow_problems(&path, &moves)
            });
        }
        if doc.supported {
            self.check_soon(&cx.settings.checks, path, cx.now);
        }
    }

    /// Текст `path` закрыт: замечания сервера о нём и копия забыты.
    fn closed(&mut self, path: &Path, fx: &mut Fx<Self>) {
        self.problems_closed(path);
        self.forget_file(path);
        fx.redraw();
    }
}

/// Имя срока в трассе.
const CHECK_DEADLINE: &str = "проверка";

impl crate::app::Component for Diag {
    const PART: crate::app::Part = crate::app::Part::Diag;
    type Msg = crate::app::Silent<Self>;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut Cx, _: &mut Fx<Self>) {
        msg.never()
    }

    /// Копии текстов; закрытый текст: замечания сервера о нём сняты; клавиша гасит подсказку
    /// замечания.
    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            Fact::Opened(doc) => self.changed(doc, &[], cx, fx),
            Fact::Edited { doc, changes } => self.changed(doc, changes, cx, fx),
            Fact::Resynced(state) => {
                let (gone, fresh) = follow::resync(&mut self.docs, state);
                for path in gone {
                    self.closed(&path, fx);
                }
                for (doc, _) in fresh {
                    self.changed(doc, &[], cx, fx);
                }
            }
            Fact::Closed { path, .. } => self.closed(path, fx),
            // Записанный файл проверяется, когда набор затихнет.
            Fact::Saved { path, clean, .. } => {
                follow::saved(&mut self.docs, path, *clean);
                self.check_soon(&cx.settings.checks, path, cx.now);
            }
            Fact::Acted {
                input: crate::app::InputKind::Key,
            } => self.problems.tip = None,
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    /// Проверка после набора.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        (self.checks.due.values())
            .map(|&at| (at, CHECK_DEADLINE))
            .min_by_key(|&(at, _)| at)
    }

    fn on_deadline(&mut self, now: Instant, _: &mut Cx, fx: &mut Fx<Self>) {
        let (due, _) = self.checks.take_due(now);
        let targets: Vec<Target> = (due.into_iter())
            .filter_map(|path| {
                let doc = &self.docs.get(&path)?.doc;
                let text = doc.dirty.then(|| doc.snapshot.clone());

                Some(Target { path, text })
            })
            .collect();
        if !targets.is_empty() {
            // мост: Т10
            fx.legacy("проверка", move |app| {
                app.run_checks(targets, false)
            });
        }
    }

    /// Копии текстов забыты (`Resynced` вернёт копии); замечания и очередь проверок остаются.
    fn reset_after_panic(&mut self) {
        self.docs.clear();
    }
}

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    #[test]
    fn reset_after_panic_on_edited_keeps_the_problems_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Diag, Step::Fact("Edited"));
            h.key("B");
            h.run_all();
        };
        let scene = |s: Scene| s.project(&[("a.rs", "fn a() {}\n")]).open("a.rs");
        scenario!(Diag, scene: scene, steps: fall).copies_agree();
    }
}
