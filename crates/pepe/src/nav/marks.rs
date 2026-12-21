//! Иерархия типов и знаки у методов (C14): строение открытых файлов от `Servers`, недостающие шаги
//! иерархии вопросами, знаки едут за правками; щелчок по знаку - переход или список мест.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::Cursor;
use pepe_lib::{
    lsp::PlacesKind,
    nav::{
        hierarchy::{HierarchyAnswer, HierarchyStep, Type},
        method_icons::{MethodLinks, shift},
    },
};
use pepe_ui::draw::TextDecorations;

use super::{Nav, msg::NavMsg};
use crate::{
    exec::{ComponentId, ComputeView, Cx, Reply, TrackingReader, work::RequestSlot},
    popup::msg::Anchor,
    servers::{
        Servers,
        msg::{HierarchyRequest, NoAnswerReason, Question, QuestionKind, ServerResponse},
        view::Outline,
    },
    system::ServerAnswer,
    texts::view::{Decorations, Journal, Text},
};

/// Знаки у методов текста и ссылка под указателем в нём.
#[derive(Default)]
pub(super) struct MethodIcons {
    pub(super) marks: Vec<MethodLinks>,
    /// Ревизия текста, к которой относятся строки знаков.
    pub(super) revision: Option<u64>,
    /// Знаки у методов и слово-ссылка; куски сравниваются по месту, поэтому меняются, только
    /// когда сменились сами знаки.
    pub(super) decor: TextDecorations,
}

impl ComputeView<Decorations> for MethodIcons {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> TextDecorations {
        self.decor.clone()
    }
}

impl Nav {
    /// Знаки текста `path` едут за его правками; без языка разбора - сняты; закрытого - забыты
    /// вместе с его типами.
    pub(super) fn sync_with_text(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            self.hierarchy.forget_file(path);
            self.outlined.remove(path);
            self.decor.remove(path, cx);
            return;
        };
        let (revision, parsed) = (text.revision(), text.parsed_as().is_some());
        let at = self.decor.get(path).and_then(|signs| signs.revision);
        if at == Some(revision) && parsed {
            return;
        }
        let moves = at.and_then(|at| cx.read::<Journal>(path)?.changes_since(at));
        if at == Some(revision) && self.decor.get(path).is_some_and(|it| it.marks.is_empty()) {
            return;
        }
        let Some(signs) = self.decor.get_mut(path, cx) else {
            let signs = MethodIcons {
                revision: Some(revision),
                ..MethodIcons::default()
            };
            self.decor.insert(path.clone(), signs, cx);
            return;
        };
        match moves.filter(|_| parsed) {
            Some(moves) => shift(&mut signs.marks, &mut signs.decor.method_signs, &moves),
            None if signs.marks.is_empty() => {}
            None => (signs.marks, signs.decor.method_signs) = Default::default(),
        }
        signs.revision = Some(revision);
    }

    /// Строение текста `path` от сервера (C14 шаг 1): старше текста - отброшено; иначе о
    /// родителях и наследниках его классов спросят заново.
    pub(super) fn read_outline(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(outline) = cx.read::<Outline>(path) else {
            return;
        };
        let known = self.outlined.get(path) == Some(&outline.revision);
        let older = |text: &crate::texts::view::TextView| text.revision() > outline.revision;
        if known || cx.read::<Text>(path).is_none_or(older) {
            return;
        }
        let types = Type::all(Some(&outline.symbols));
        self.outlined.insert(path.clone(), outline.revision);
        self.hierarchy.forget_file(path);
        self.hierarchy.files.insert(path.clone(), Some(types));
        self.resolve(path, cx);
    }

    /// Знаки у методов текста `path` по известной иерархии и вопросы о недостающем (C14 шаги 2,
    /// 3): язык есть и текст поддержан - по вопросу на шаг; сервер, не готовый к иерархии,
    /// отказывает - шаг спросят снова.
    fn resolve(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            return;
        };
        let (revision, asks) = (
            text.revision(),
            text.parsed_as().is_some() && text.supported,
        );
        let root = super::places::root(cx);
        let (mut marks, signs, steps) = self.hierarchy.signs(path, &root);
        let mut signs = Arc::new(signs);
        // Строки методов - из последнего строения: правки после него их сдвигают.
        let since = self.outlined.get(path).filter(|&&it| it != revision);
        let moves = since.and_then(|&it| cx.read::<Journal>(path)?.changes_since(it));
        if let Some(moves) = moves {
            shift(&mut marks, &mut signs, &moves);
        }
        let known = self.decor.get(path);
        let same = known.is_some_and(|it| it.marks == marks && it.decor.method_signs == signs);
        if !same {
            match self.decor.get_mut(path, cx) {
                Some(known) => {
                    (known.marks, known.revision) = (marks, Some(revision));
                    known.decor.method_signs = signs;
                }
                None => {
                    let decor = TextDecorations {
                        method_signs: signs,
                        ..TextDecorations::default()
                    };
                    let at = Some(revision);
                    self.decor.insert(
                        path.clone(),
                        MethodIcons {
                            marks,
                            revision: at,
                            decor,
                        },
                        cx,
                    );
                }
            }
        }
        if !asks {
            return;
        }
        for (step, item) in self.hierarchy.mark_asked(steps) {
            let asked = match (&step, item) {
                (HierarchyStep::Outline(file), _) => HierarchyRequest::Outline(file.clone()),
                (HierarchyStep::Prepare(file, at), _) => {
                    HierarchyRequest::Prepare(file.clone(), *at)
                }
                (HierarchyStep::Supers(_), Some(item)) => {
                    HierarchyRequest::Supertypes(Box::new(item))
                }
                (HierarchyStep::Subs(_), Some(item)) => HierarchyRequest::Subtypes(Box::new(item)),
                _ => continue,
            };
            let question = Question {
                path: path.clone(),
                revision,
                kind: QuestionKind::TypeHierarchy(asked),
            };
            self.hierarchy_request += 1;
            let slot =
                RequestSlot::for_file("types", Path::new(&self.hierarchy_request.to_string()));
            cx.ask::<Servers>(question, slot, move |reply| {
                NavMsg::HierarchyAnswered(step.clone(), reply)
            });
        }
    }

    /// Знаки у методов всех текстов заново (C14 шаги 4, 5, 7).
    pub(super) fn resolve_all(&mut self, cx: &mut Cx<Self>) {
        let open: Vec<PathBuf> = cx.ids::<Text>().cloned().collect();
        for path in open {
            self.resolve(&path, cx);
        }
    }

    /// Ответ о шаге иерархии (C14 шаги 5, 6): известное дополнено, знаки всех текстов заново;
    /// отказ и сброс отвечающего - шаг спросят снова.
    pub(super) fn hierarchy_answered(
        &mut self,
        step: HierarchyStep,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        let said = match reply {
            Reply::Answered(ServerResponse::Cached(said) | ServerResponse::Fresh(said)) => said,
            // Сервер иерархии не умеет: шаг не спрашивается снова.
            Reply::Answered(ServerResponse::Refused(NoAnswerReason::Unable)) => return,
            _ => return self.hierarchy.forget_step(&step),
        };
        let said = match &*said.found {
            ServerAnswer::TypeHierarchy(items) => HierarchyAnswer::Items(Some(items.clone())),
            ServerAnswer::Symbols(symbols) => {
                HierarchyAnswer::Outline(Type::all(symbols.as_deref()))
            }
            _ => return,
        };
        self.hierarchy.record_answer(step, said);
        self.resolve_all(cx);
    }

    /// Файлы `paths` изменились на диске (`all` - какие, неизвестно) (C14 шаг 7): их типы и вся
    /// иерархия забыты, было что - знаки всех текстов заново.
    pub(super) fn disk_changed(&mut self, paths: &[PathBuf], all: bool, cx: &mut Cx<Self>) {
        let open = |path: &Path| cx.read::<Text>(&path.to_path_buf()).is_some();
        if self.hierarchy.forget_changed(paths, all, open) {
            self.resolve_all(cx);
        }
    }

    /// Нажат знак у строки `line` текста `path` (C14 шаг 8): у метода одно место - переход,
    /// несколько - список; у интерфейса - его реализации.
    pub(super) fn open_method_targets(&mut self, path: &PathBuf, line: usize, cx: &mut Cx<Self>) {
        let signs = self.decor.get(path);
        let mark = signs.and_then(|signs| signs.marks.iter().find(|mark| mark.line == line));
        if let Some(mark) = mark.cloned() {
            // Места целей - о тексте их последнего строения: правки после него их сдвигают.
            let known = |file: &PathBuf| self.outlined.get(file).copied();
            let places = (mark.targets.into_iter()).map(|(file, at)| {
                let known = known(&file);
                (file, at, known)
            });
            let mut places: Vec<_> = places.collect();
            if places.len() == 1 {
                return Self::jump(places.remove(0), false, cx);
            }
            if places.is_empty() {
                return;
            }
            let method = match mark.up {
                true => PlacesKind::Definition,
                false => PlacesKind::Implementation,
            };
            let anchor = Anchor::Text(path.clone(), (line, 0));
            return self.open_menu(places, (method, mark.name, None), anchor, cx);
        }
        let decor = cx.read::<Decorations>(&(ComponentId::Highlighting, path.clone()));
        let contract =
            decor.and_then(|decor| decor.interface_names.iter().find(|it| it.line == line));
        if let Some(place) = contract {
            let from = Cursor {
                line,
                column: place.column,
            };
            self.define(PlacesKind::Implementation, Some(from), cx);
        }
    }
}
