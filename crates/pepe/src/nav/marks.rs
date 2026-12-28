//! Значки у методов по иерархии типов: берёт структуру открытых файлов у `Servers`, спрашивает
//! недостающие шаги иерархии и сдвигает значки за правками. Щелчок по значку открывает связанный
//! метод или список мест.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::TextPosition;
use pepe_lib::{
    lsp::LocationKind,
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
        msg::{HierarchyRequest, NoAnswerReason, QuestionKind, ServerQuestion, ServerResponse},
        view::Outline,
    },
    system::ServerAnswer,
    texts::view::{Decorations, Journal, Text, Viewport, ViewportView},
};

/// Значки у методов текста и ссылка под указателем в нём.
#[derive(Default)]
pub(super) struct MethodIcons {
    pub(super) marks: Vec<MethodLinks>,
    /// Ревизия текста, к которой относятся строки значков.
    pub(super) revision: Option<u64>,
    /// Оформление со значками и словом-ссылкой. Списки в нём сравниваются по указателю, поэтому
    /// новый список ставится, только когда значки сменились.
    pub(super) decorations: TextDecorations,
}

impl ComputeView<Decorations> for MethodIcons {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> TextDecorations {
        self.decorations.clone()
    }
}

impl Nav {
    /// Сдвигает значки текста `path` за правками. Если у текста больше нет языка, убирает их, а для
    /// закрытого текста забывает и его типы.
    pub(super) fn shift_method_icons(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            self.hierarchy.forget_file(path);
            self.outline_revisions.remove(path);
            self.icon_lines.remove(path);
            self.method_icons.remove(path, cx);
            return;
        };
        let (revision, is_parsed) = (text.revision(), text.served_as().is_some());
        let icons_revision = self
            .method_icons
            .get(path)
            .and_then(|method_icons| method_icons.revision);
        if icons_revision == Some(revision) && is_parsed {
            return;
        }
        let edits = icons_revision
            .and_then(|icons_revision| cx.read::<Journal>(path)?.changes_since(icons_revision));
        if icons_revision == Some(revision)
            && self
                .method_icons
                .get(path)
                .is_some_and(|method_icons| method_icons.marks.is_empty())
        {
            return;
        }
        let Some(method_icons) = self.method_icons.get_mut(path, cx) else {
            let method_icons = MethodIcons {
                revision: Some(revision),
                ..MethodIcons::default()
            };
            self.method_icons.insert(path.clone(), method_icons, cx);
            return;
        };
        match edits.filter(|_| is_parsed) {
            Some(edits) => shift(
                &mut method_icons.marks,
                &mut method_icons.decorations.method_icons,
                &edits,
            ),
            None if method_icons.marks.is_empty() => {}
            None => {
                (method_icons.marks, method_icons.decorations.method_icons) = Default::default()
            }
        }
        method_icons.revision = Some(revision);
    }

    /// Читает структуру текста `path` от сервера, если она не старше текста, и обновляет значки.
    pub(super) fn read_outline(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(outline) = cx.read::<Outline>(path) else {
            return;
        };
        let is_already_read = self.outline_revisions.get(path) == Some(&outline.revision);
        let is_text_newer =
            |text: &crate::texts::view::TextView| text.revision() > outline.revision;
        if is_already_read || cx.read::<Text>(path).is_none_or(is_text_newer) {
            return;
        }
        let types = outline.file_structure.types.clone();
        self.outline_revisions
            .insert(path.clone(), outline.revision);
        self.hierarchy.forget_file(path);
        self.hierarchy.files.insert(path.clone(), Some(types));
        self.update_method_icons(path, cx);
    }

    /// Текст `path` прокручен, показан или скрыт: строит значки классов, которые появились на
    /// экране.
    pub(super) fn viewport_changed(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let visible_lines = cx
            .read::<Viewport>(path)
            .and_then(ViewportView::visible_lines);
        let Some(visible_lines) = visible_lines else {
            return;
        };
        let covers_visible_lines = |lines: &Range<usize>| {
            lines.start <= visible_lines.start && visible_lines.end <= lines.end
        };
        if !self.icon_lines.get(path).is_some_and(covers_visible_lines) {
            self.update_method_icons(path, cx);
        }
    }

    /// Строит значки у методов видимых классов текста `path` по известной части иерархии и
    /// спрашивает сервер о недостающих шагах, по вопросу на шаг. У скрытого текста прежние значки
    /// остаются, пока его не покажут.
    fn update_method_icons(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            return;
        };
        let lines = cx
            .read::<Viewport>(path)
            .and_then(ViewportView::lines_around);
        let Some(lines) = lines else {
            self.icon_lines.remove(path);
            return;
        };
        let (revision, can_ask) = (
            text.revision(),
            text.served_as().is_some() && text.is_supported,
        );
        let root = super::locations::project_root(cx);
        let (mut marks, method_icons, steps) = self.hierarchy.signs(path, &lines, &root);
        self.icon_lines.insert(path.clone(), lines);
        let mut method_icons = Arc::new(method_icons);
        // Строки методов взяты из последней структуры файла, правки после неё их сдвигают.
        let outline_revision = self
            .outline_revisions
            .get(path)
            .filter(|&&outline_revision| outline_revision != revision);
        let edits = outline_revision.and_then(|&outline_revision| {
            cx.read::<Journal>(path)?.changes_since(outline_revision)
        });
        // Если журнал не помнит правок после структуры, строк методов не узнать до свежей.
        let is_lost = outline_revision.is_some() && edits.is_none();
        if let Some(edits) = edits {
            shift(&mut marks, &mut method_icons, &edits);
        }
        let current = self.method_icons.get(path);
        let is_unchanged = current.is_some_and(|current| {
            current.marks == marks && current.decorations.method_icons == method_icons
        });
        if !is_unchanged && !is_lost {
            match self.method_icons.get_mut(path, cx) {
                Some(current) => {
                    (current.marks, current.revision) = (marks, Some(revision));
                    current.decorations.method_icons = method_icons;
                }
                None => {
                    let decorations = TextDecorations {
                        method_icons,
                        ..TextDecorations::default()
                    };
                    let icons_revision = Some(revision);
                    self.method_icons.insert(
                        path.clone(),
                        MethodIcons {
                            marks,
                            revision: icons_revision,
                            decorations,
                        },
                        cx,
                    );
                }
            }
        }
        if !can_ask {
            return;
        }
        for (step, item) in self.hierarchy.mark_asked(steps) {
            let request = match (&step, item) {
                (HierarchyStep::Outline(file), _) => HierarchyRequest::Outline(file.clone()),
                (HierarchyStep::Prepare(file, position), _) => {
                    HierarchyRequest::Prepare(file.clone(), *position)
                }
                (HierarchyStep::Supers(_), Some(item)) => {
                    HierarchyRequest::Supertypes(Box::new(item))
                }
                (HierarchyStep::Subs(_), Some(item)) => HierarchyRequest::Subtypes(Box::new(item)),
                _ => continue,
            };
            let question = ServerQuestion {
                path: path.clone(),
                revision,
                kind: QuestionKind::TypeHierarchy(request),
            };
            self.hierarchy_request += 1;
            let slot =
                RequestSlot::for_file("types", Path::new(&self.hierarchy_request.to_string()));
            cx.ask::<Servers>(question, slot, move |reply| {
                NavMsg::HierarchyAnswered(step.clone(), reply)
            });
        }
    }

    pub(super) fn update_all_method_icons(&mut self, cx: &mut Cx<Self>) {
        let open_paths: Vec<PathBuf> = cx.ids::<Text>().cloned().collect();
        for path in open_paths {
            self.update_method_icons(&path, cx);
        }
    }

    /// Дополняет иерархию ответом о шаге и обновляет значки всех текстов. Если сервер отказал или
    /// сброшен, шаг спросят снова.
    pub(super) fn hierarchy_answered(
        &mut self,
        step: HierarchyStep,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        let answer = match reply {
            Reply::Answered(ServerResponse::Cached(answer) | ServerResponse::Fresh(answer)) => {
                answer
            }
            // Сервер не поддерживает иерархию: спрашивать снова нет смысла.
            Reply::Answered(ServerResponse::Refused(NoAnswerReason::Unable)) => return,
            _ => return self.hierarchy.forget_step(&step),
        };
        let hierarchy_answer = match &*answer.answer {
            ServerAnswer::TypeHierarchy(items) => HierarchyAnswer::Items(Some(items.clone())),
            ServerAnswer::Symbols(symbols) => {
                HierarchyAnswer::Outline(Arc::new(Type::all(symbols.as_deref())))
            }
            _ => return,
        };
        self.hierarchy.record_answer(step, hierarchy_answer);
        self.update_all_method_icons(cx);
    }

    /// Файлы `paths` изменились на диске; при `all` неизвестно, какие. Забывает их типы и связи
    /// иерархии и, если было что забывать, обновляет значки всех текстов.
    pub(super) fn disk_changed(&mut self, paths: &[PathBuf], all: bool, cx: &mut Cx<Self>) {
        let is_open = |path: &Path| cx.read::<Text>(&path.to_path_buf()).is_some();
        if self.hierarchy.forget_changed(paths, all, is_open) {
            self.update_all_method_icons(cx);
        }
    }

    /// Обрабатывает щелчок по значку у строки `line`: к единственному связанному методу переходит
    /// сразу, несколько показывает списком, а для интерфейса ищет реализации.
    pub(super) fn open_method_targets(&mut self, path: &PathBuf, line: usize, cx: &mut Cx<Self>) {
        let method_icons = self.method_icons.get(path);
        let mark = method_icons
            .and_then(|method_icons| method_icons.marks.iter().find(|mark| mark.line == line));
        if let Some(mark) = mark.cloned() {
            // Места взяты из последней структуры файла, поэтому передаются с её ревизией: `jump`
            // сдвинет их за правками.
            let outline_revision = |file: &PathBuf| self.outline_revisions.get(file).copied();
            let locations = (mark.targets.into_iter()).map(|(file, position)| {
                let revision = outline_revision(&file);
                (file, position, revision)
            });
            let mut locations: Vec<_> = locations.collect();
            if locations.len() == 1 {
                return Self::jump(locations.remove(0), false, cx);
            }
            if locations.is_empty() {
                return;
            }
            let kind = match mark.to_parent {
                true => LocationKind::Definition,
                false => LocationKind::Implementation,
            };
            let anchor = Anchor::Text(path.clone(), (line, 0));
            return self.open_menu(locations, (kind, mark.name, None), anchor, cx);
        }
        let decorations = cx.read::<Decorations>(&(ComponentId::Highlighting, path.clone()));
        let interface = decorations.and_then(|decorations| {
            decorations
                .interface_names
                .iter()
                .find(|name| name.line == line)
        });
        if let Some(interface_name) = interface {
            let position = TextPosition {
                line,
                column: interface_name.column,
            };
            self.find_locations(LocationKind::Implementation, Some(position), cx);
        }
    }
}
