//! Замечания и проверки: копии открытых текстов, показанного и курсора, замечания серверов и
//! своих проверок, сведённые и подчёркнутые, подсказка замечания под указателем, очередь и
//! сроки проверок, быстрые исправления по билетам `Servers` и `Popup`.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_core::Cursor;

use crate::app::ask::{Never, Pending, Ticket};
use crate::app::{Cx, Fact, Fx, Part};
use crate::editor::texts::msg::{Caret, Doc, Held, TextsMsg};
use crate::lang::{
    diag::{
        checks::Checks,
        fixes::Wait,
        msg::DiagMsg,
        problems::{ProblemLines, Problems, Tip, Underlines},
    },
    syntax::{Language, follow},
};
use crate::viewers::ViewKind;
use pepe_lib::lang::diag::checks::Target;

pub(crate) mod checks;
mod fixes;
pub(crate) mod msg;
pub(crate) mod problems;

#[derive(Debug, Default)]
pub(crate) struct Diag {
    /// Копии открытых текстов (`Opened`, `Edited`, `Resynced`).
    docs: HashMap<PathBuf, Held>,
    /// Показанный текст - копия `Shown`, курсор в нём - копия `Caret`.
    shown: Option<PathBuf>,
    caret: Option<(PathBuf, u64, Cursor)>,
    /// Корень открытого проекта: его проверки - свои.
    root: Option<PathBuf>,
    /// Замечания своих проверок и очередь проверок.
    checks: Checks,
    /// Замечания от серверов и своих проверок, сведённые и подчёркнутые.
    problems: Problems,
    /// Вопросы `Servers` и `Popup` об исправлениях; последний вопрос об исправлениях у места.
    asked: Pending<Wait>,
    fixes_ticket: Option<Ticket>,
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

    /// Текст `doc` открыт или сменился правками `changes` (шаги 2, 3): замечания едут за
    /// правками, новый текст и разрыв - сведение заново; проверка - когда набор затихнет.
    fn changed(&mut self, doc: &Doc, changes: &[pepe_core::Change], cx: &Cx, fx: &mut Fx<Self>) {
        let was = self.docs.get(&doc.path).map(|held| held.doc.revision);
        let held = follow::keep(&mut self.docs, doc, changes);
        if !ViewKind::of(&doc.path).edits_text() {
            return;
        }
        let moves = (was.and_then(|was| held.since(was))).map(<[_]>::to_vec);
        let path = doc.path.as_path();
        let known = (self.problems.merged.contains_key(path))
            || (self.problems.served.values()).any(|files| files.contains_key(path))
            || self.checks.checked.contains_key(path);
        let changed = moves.as_ref().is_none_or(|moves| !moves.is_empty());
        if known && changed {
            if let Some(moves) = &moves {
                self.follow_problems(path, moves);
            }
            self.remerge_many([path]);
            fx.redraw();
        }
        if doc.supported {
            self.check_soon(&cx.settings.checks, path, cx.now);
        }
    }

    /// Текст `path` закрыт или ушёл с пути: замечания сервера о нём, копия и подчёркивания
    /// забыты; замечания своих проверок остаются - они о файле на диске.
    fn closed(&mut self, path: &Path, fx: &mut Fx<Self>) {
        self.problems_closed(path);
        self.docs.remove(path);
        self.remerge_many([path]);
        fx.redraw();
    }

    /// Проект закрывается (шаг 17): замечания его проверок и серверов забыты.
    fn closing(&mut self, fx: &mut Fx<Self>) {
        self.root = None;
        self.forget_checks();
        self.problems.served.clear();
        self.remerge_all();
        fx.redraw();
    }

    /// Открыт проект `root` (шаг 5): проверяется вся область; тот же (повтор) - ничего.
    fn project(&mut self, root: &Path, cx: &Cx, fx: &mut Fx<Self>) {
        if self.root.as_deref() == Some(root) {
            return;
        }
        self.root = Some(root.to_owned());
        self.check_scope(cx, fx);
    }

    /// Проверки или их область сменились (шаг 5): свои замечания забыты, всё сведено и вся
    /// область проверяется заново.
    fn reconfigured(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        self.forget_checks();
        self.remerge_all();
        fx.redraw();
        self.check_scope(cx, fx);
    }

    /// Включённые языки `languages` сменились: язык копий заново.
    fn relanguage(&mut self, languages: &[bool]) {
        for held in self.docs.values_mut() {
            held.doc.language = Language::of(&held.doc.path)
                .filter(|language| languages.get(language.module()).copied() == Some(true));
        }
    }

    /// Копия показанного текста и курсор в нём.
    fn shown_at(&self) -> Option<(&Held, Cursor)> {
        let path = self.shown.as_ref()?;
        let held = self.docs.get(path)?;
        let (caret, _, at) = self.caret.as_ref()?;

        (caret == path).then_some((held, *at))
    }

    /// Показан файл `file` с текстом `revision`, а курсор (если `at`) - на том же месте.
    fn still_at(&self, file: &Path, revision: u64, at: Option<Cursor>) -> bool {
        let shown = self.shown.as_deref() == Some(file)
            && (self.docs.get(file)).is_some_and(|held| held.doc.revision == revision);

        shown && at.is_none_or(|at| self.shown_at().is_some_and(|(_, caret)| caret == at))
    }

    /// Нажатие по отметке строки `line` (шаг 14): курсор встаёт к первой ошибке этой строки,
    /// строка - в середину экрана; замечаний у строки нет - ничего.
    fn mark_click(&mut self, line: usize, fx: &mut Fx<Self>) {
        let Some(held) = self.shown.as_ref().and_then(|path| self.docs.get(path)) else {
            return;
        };
        let last = held.doc.snapshot.line_count().saturating_sub(1);
        let Some(from) = self.first_problem(&held.doc.path, line, last) else {
            return;
        };
        fx.to(TextsMsg::Select {
            path: held.doc.path.clone(),
            revision: held.doc.revision,
            from,
            to: None,
            center: true,
            record: true,
            row: None,
        });
    }

    /// Указатель двинулся (шаг 15): над свободной зоной текста без подсказки отметки -
    /// замечания в месте `pointed`, если оно не за концом строки (у пустой - одна ячейка: там
    /// рисуется волна замечания к ней); иначе подсказка отметки `marked`.
    fn pointer(
        &mut self,
        (pointed, over_text): (Option<Cursor>, bool),
        marked: Option<(String, bool)>,
        at: (f64, f64),
        fx: &mut Fx<Self>,
    ) {
        let held = self.shown.as_ref().and_then(|path| self.docs.get(path));
        let tip = (pointed.zip(held))
            .filter(|_| over_text && marked.is_none())
            .and_then(|(cursor, held)| {
                let length = held.doc.snapshot.line(cursor.line).chars().count();
                if cursor.column >= length.max(1) {
                    return None;
                }
                self.problems_at(&held.doc.path, cursor)
            })
            .or(marked);
        if self.point_problem(tip, (at.0, at.1 + 4.0)) {
            fx.redraw();
        }
    }
}

/// Курсор `caret`: текст, номер текста и место.
fn spot(caret: &Caret) -> (PathBuf, u64, Cursor) {
    (caret.path.clone(), caret.revision, caret.caret)
}

/// Имя срока в трассе.
const CHECK_DEADLINE: &str = "проверка";

impl crate::app::Component for Diag {
    const PART: Part = Part::Diag;
    type Msg = DiagMsg;
    type Answer = Never;

    fn handle(&mut self, msg: DiagMsg, _: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            DiagMsg::Diagnosed {
                server,
                file,
                problems,
            } => {
                self.diagnosed(server, &file, problems);
                fx.redraw();
            }
            DiagMsg::ServerGone { id } => {
                let files = self.problems.served.remove(&id).unwrap_or_default();
                self.remerge_many(files.keys().map(PathBuf::as_path));
                fx.redraw();
            }
            DiagMsg::Checked(results) => {
                let touched = self.checked(results);
                self.remerge_many(touched.iter().map(PathBuf::as_path));
                if !touched.is_empty() {
                    fx.redraw();
                }
                self.next_check(fx);
            }
            DiagMsg::OfferFixes => self.offer_fixes(fx),
            DiagMsg::MarkClick(line) => self.mark_click(line, fx),
            DiagMsg::Pointer {
                pointed,
                over_text,
                marked,
                at,
            } => self.pointer((pointed, over_text), marked, at, fx),
            DiagMsg::Answered(ticket, answer) => self.answered(ticket, answer, fx),
        }
    }

    /// Копии текстов, показа и курсора; закрытый текст: замечания сервера о нём сняты; клавиша
    /// гасит подсказку замечания; проверки и проект - заново; сброшенный - его билеты забыты.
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
                self.caret = (state.caret.as_ref()).map(spot);
            }
            Fact::Closed { path, .. } => self.closed(path, fx),
            // Файл ушёл с пути: замечания и проверки старого пути сняты.
            Fact::Moved(old, _) => {
                let known = self.docs.keys().chain(self.checks.checked.keys());
                for path in crate::infra::util::under(known, old) {
                    self.checks.checked.remove(&path);
                    self.closed(&path, fx);
                }
            }
            // Записанный файл проверяется, когда набор затихнет.
            Fact::Saved { path, clean, .. } => {
                follow::saved(&mut self.docs, path, *clean);
                self.check_soon(&cx.settings.checks, path, cx.now);
            }
            // Чужие перемены на диске: проверки изменённых файлов или всей области.
            Fact::DiskChanged(batch, lost) if *lost || !batch.foreign.is_empty() => {
                self.disk_changed(&batch.foreign, batch.scope, cx, fx);
            }
            Fact::Shown { path, .. } => self.shown = path.clone(),
            Fact::Caret(caret) => self.caret = Some(spot(caret)),
            Fact::Acted {
                input: crate::app::InputKind::Key,
            } => self.problems.tip = None,
            Fact::Configured(settings, diff) => {
                if diff.languages {
                    self.relanguage(&settings.languages);
                }
                if diff.checks {
                    self.reconfigured(cx, fx);
                }
            }
            Fact::ProjectClosing => self.closing(fx),
            Fact::ProjectOpened(root) => self.project(root, cx, fx),
            Fact::Reset(part) => self.asked.forget(*part),
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, part: Part) -> bool {
        self.asked.waits_on(part)
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    /// Проверка после набора.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        (self.checks.due.values())
            .map(|&at| (at, CHECK_DEADLINE))
            .min_by_key(|&(at, _)| at)
    }

    /// Затихший набор (шаг 4): затихшие файлы - заданием очереди проверок, правленые - по копии.
    fn on_deadline(&mut self, now: Instant, cx: &mut Cx, fx: &mut Fx<Self>) {
        let (due, _) = self.checks.take_due(now);
        let targets: Vec<Target> = (due.into_iter())
            .filter_map(|path| {
                let doc = &self.docs.get(&path)?.doc;
                let text = doc.dirty.then(|| doc.snapshot.clone());

                Some(Target { path, text })
            })
            .collect();
        if !targets.is_empty() {
            self.run_checks((targets, false), cx, fx);
        }
    }

    /// Копии текстов, показа и курсора забыты (`Resynced`, `Shown` вернут их), билеты и
    /// подсказка замечания - тоже; замечания и очередь проверок остаются.
    fn reset_after_panic(&mut self) {
        self.docs.clear();
        (self.shown, self.caret) = (None, None);
        (self.asked, self.fixes_ticket) = (Pending::default(), None);
        self.problems.tip = None;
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
