//! Подсказки в коде: вопрос о видимых строках показанных текстов с запасом в страницу, ответ на
//! него; до нового ответа подсказки едут за правками.

use std::{
    collections::BTreeSet,
    ops::Range,
    path::{Path, PathBuf},
};

use pepe_core::{Cursor, Inlay};
use pepe_lib::{hints::inlays::inlay, lang::syntax::follow::moved};

use super::{Hints, msg::HintsMsg, view::InlaidView};
use crate::{
    config::view::{InlaySetting, Language, Languages, ToolCommands},
    exec::{Cx, Reply, work::RequestSlot},
    panes::view::ShownFiles,
    servers::{
        Servers,
        msg::{Kind, Question, Told, Why},
    },
    system::ServerAnswer,
    texts::view::{Journal, Text, Viewport},
};

/// Подсказки текста и номер текста их мест.
pub(super) struct Known {
    revision: u64,
    list: Vec<Inlay>,
}

/// О каких строках какого текста спрошено и ждёт ли вопрос ответа.
#[derive(Default)]
pub(super) struct Asking {
    asked: Option<(u64, Range<usize>)>,
    waits: bool,
}

impl Known {
    pub(super) fn view(&self) -> InlaidView {
        InlaidView {
            revision: self.revision,
            list: self.list.as_slice().into(),
        }
    }
}

fn slot(path: &Path) -> RequestSlot {
    RequestSlot::for_file("inlays", path)
}

/// Видимые строки текста.
fn seen(cx: &Cx<Hints>, path: &PathBuf) -> Option<Range<usize>> {
    let rows = &cx.read::<Viewport>(path)?.rows;
    let (first, last) = (rows.first()?, rows.last()?);

    Some(first.line..last.line + 1)
}

impl Hints {
    /// Подсказки в коде включены: о видимых строках показанных текстов с запасом в страницу, если
    /// о них для нынешнего текста не спрошено и вопрос о файле не ждёт ответа, - вопрос серверам.
    pub(super) fn ask_inlays(&mut self, cx: &mut Cx<Self>) {
        if !cx.read::<InlaySetting>(&()).is_some_and(|on| *on) {
            return;
        }
        let shown = cx.read::<ShownFiles>(&()).map(|shown| shown.shown.clone());
        for path in shown.into_iter().flatten().flatten() {
            let Some(text) = cx.read::<Text>(&path).filter(|text| text.supported) else {
                continue;
            };
            let Some(language) = text.parsed_as() else {
                continue;
            };
            let (revision, count) = (text.revision(), text.snapshot.line_count());
            let Some(lines) = seen(cx, &path) else {
                continue;
            };
            if self.unserved.contains(&language) {
                continue;
            }
            let covered = |(at, asked): &(u64, Range<usize>)| {
                *at == revision && asked.start <= lines.start && lines.end <= asked.end
            };
            let asking = self.asking.entry(path.clone()).or_default();
            if asking.waits || asking.asked.as_ref().is_some_and(covered) {
                continue;
            }
            let page = lines.len().max(1);
            let lines = lines.start.saturating_sub(page)..(lines.end + page).min(count);
            let question = Question {
                path: path.clone(),
                revision,
                kind: Kind::Inlays(lines.clone()),
            };
            (asking.waits, asking.asked) = (true, Some((revision, lines.clone())));
            let asked = (path.clone(), lines, language);
            cx.ask::<Servers>(question, slot(&path), move |answer| {
                HintsMsg::Inlaid(asked.clone(), answer)
            });
        }
    }

    /// Ответ о подсказках строк `lines`: о нынешнем тексте - его подсказки сменяют прежние в этих
    /// строках; о прежнем - вопрос заново.
    pub(super) fn inlays_answered(
        &mut self,
        (path, lines, language): (PathBuf, Range<usize>, Language),
        reply: Reply<Told>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(told) = reply else {
            return;
        };
        let Some(asking) = self.asking.get_mut(&path) else {
            return;
        };
        asking.waits = false;
        let said = match told {
            Told::Cached(said) | Told::Fresh(said) => said,
            Told::Refused(Why::NoServer) => {
                self.unserved.insert(language);

                return;
            }
            Told::Refused(Why::NotReady | Why::Stale | Why::Died) => {
                asking.asked = None;

                return;
            }
            Told::Refused(_) => return,
        };
        let ServerAnswer::Inlays(hints) = &*said.found else {
            return;
        };
        let text = cx
            .read::<Text>(&path)
            .filter(|text| text.revision() == said.revision);
        let Some(text) = text else {
            asking.asked = None;

            return self.ask_inlays(cx);
        };
        let (revision, snapshot) = (text.revision(), text.snapshot.clone());
        let fresh = (hints.0.iter().cloned()).filter_map(|hint| inlay(&snapshot, hint));
        if self.inlaid.get(&path).is_none() {
            let list = Vec::new();
            self.inlaid
                .insert(path.clone(), Known { revision, list }, cx);
        }
        let Some(known) = self.inlaid.get_mut(&path, cx) else {
            return;
        };
        let list = &mut known.list;
        list.retain(|inlay| !lines.contains(&inlay.at.line));
        list.extend(fresh.filter(|inlay| lines.contains(&inlay.at.line)));
        list.sort_by_key(|inlay| inlay.at);
    }

    /// Текст сменился: подсказки едут за правками, место внутри заменённого уходит; закрыт -
    /// забыты.
    pub(super) fn inlays_follow(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            cx.cancel(slot(path));
            self.asking.remove(path);
            self.inlaid.remove(path, cx);

            return;
        };
        let revision = text.revision();
        let Some(from) = self.inlaid.get(path).map(|known| known.revision) else {
            return;
        };
        if from == revision {
            return;
        }
        let moves = cx
            .read::<Journal>(path)
            .and_then(|journal| journal.since(from));
        let Some(known) = self.inlaid.get_mut(path, cx) else {
            return;
        };
        known.revision = revision;
        let Some(moves) = moves else {
            known.list.clear();

            return;
        };
        known.list.retain_mut(|inlay| {
            let at = (inlay.at.line, inlay.at.column);
            let ((line, column), kept) = moved(at, &moves, |spot| spot.chars);
            inlay.at = Cursor { line, column };

            kept
        });
    }

    /// Подсказки в коде включены или выключены: известные забыты; включённые спросятся.
    pub(super) fn inlays_switched(&mut self, cx: &mut Cx<Self>) {
        for path in std::mem::take(&mut self.asking).into_keys() {
            cx.cancel(slot(&path));
        }
        for path in self.inlaid.ids() {
            self.inlaid.remove(&path, cx);
        }
        self.ask_inlays(cx);
    }

    /// Серверы или языки в настройках другие: о текстах языков без сервера спрашивают снова.
    pub(super) fn served_again(&mut self, cx: &mut Cx<Self>) {
        let served = (
            cx.read::<ToolCommands>(&()).cloned(),
            cx.read::<Languages>(&()).cloned(),
        );
        if self.served.replace(served).as_ref() != self.served.as_ref() {
            self.unserved = BTreeSet::new();
            self.ask_inlays(cx);
        }
    }
}
