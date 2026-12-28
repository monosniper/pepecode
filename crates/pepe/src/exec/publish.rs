//! Публикация: вычисляет заново изменённые виды и все, что прочли сменившееся.

use std::{
    collections::{BTreeMap, BTreeSet},
    panic::{AssertUnwindSafe, catch_unwind},
};

use pepe_ui::text;

use super::{
    ComponentCall, Event, Exec, ExecEvent,
    component::{InterruptedDelivery, Step},
    input::Input,
    panic_injection,
    published::{Dependency, PutResult, StoredView, TrackingReader, ViewId, ViewTypeId, ViewValue},
    view::{Area, AreaKey, Place, StackView},
};
use crate::registry::{CodeFontSetting, UiLanguageSetting};

/// Предел пересчётов одного вида за публикацию. Больше бывает, только если виды зависят друг от
/// друга по кругу.
const MAX_RECOMPUTES: usize = 64;

/// Какой вид что прочёл при вычислении.
#[derive(Default)]
pub(super) struct DependencyGraph {
    dependents: BTreeMap<Dependency, BTreeSet<ViewId>>,
    dependencies: BTreeMap<ViewId, Vec<Dependency>>,
}

impl DependencyGraph {
    /// Запоминает, что вид `view_id` прочёл `dependencies`. Пустой список - вида больше нет.
    fn set(&mut self, view_id: &ViewId, mut dependencies: Vec<Dependency>) {
        dependencies.sort();
        dependencies.dedup();
        if self
            .dependencies
            .get(view_id)
            .is_some_and(|old_dependencies| *old_dependencies == dependencies)
        {
            return;
        }
        for dependency in self.dependencies.remove(view_id).unwrap_or_default() {
            if let Some(dependents) = self.dependents.get_mut(&dependency) {
                dependents.remove(view_id);
                if dependents.is_empty() {
                    self.dependents.remove(&dependency);
                }
            }
        }
        for dependency in &dependencies {
            self.dependents
                .entry(dependency.clone())
                .or_default()
                .insert(view_id.clone());
        }
        if !dependencies.is_empty() {
            self.dependencies.insert(view_id.clone(), dependencies);
        }
    }

    fn dependents_of(&self, dependency: &Dependency) -> impl Iterator<Item = &ViewId> {
        self.dependents.get(dependency).into_iter().flatten()
    }
}

/// Ход одной публикации.
#[derive(Default)]
struct Publication {
    queue: BTreeSet<ViewId>,
    changed: BTreeSet<ViewId>,
    recomputes: BTreeMap<ViewId, usize>,
    stack_changed: bool,
    /// Строки ввода, на смену которым появилась другая.
    replaced_inputs: Vec<AreaKey>,
}

impl Exec {
    /// Вычисляет заново виды `touched_views` и публикует готовые виды исполнителя `exec_views`.
    /// Наблюдатели получают одно `changed` на всю публикацию.
    pub(super) fn publish(
        &mut self,
        touched_views: impl IntoIterator<Item = ViewId>,
        exec_views: Vec<(ViewId, ViewValue)>,
    ) {
        let mut publication = Publication {
            queue: touched_views.into_iter().collect(),
            ..Publication::default()
        };
        let mut panicked = BTreeSet::new();
        for (view_id, value) in exec_views {
            self.put(&view_id, Some(value), &mut publication);
        }
        loop {
            while let Some(view_id) = publication.queue.pop_first() {
                let Some(component) = view_id.publisher() else {
                    continue;
                };
                let recompute_count = publication.recomputes.entry(view_id.clone()).or_default();
                *recompute_count += 1;
                assert!(
                    *recompute_count < MAX_RECOMPUTES,
                    "круг видов у {view_id:?}"
                );
                #[cfg(test)]
                {
                    *self.counts.views.entry(view_id.clone()).or_default() += 1;
                }
                let mut reader = TrackingReader {
                    views: self.views(),
                    dependencies: Vec::new(),
                };
                let computed = catch_unwind(AssertUnwindSafe(|| {
                    panic_injection::call(component, ComponentCall::ComputeView, || {
                        self.components
                            .compute_view(component, &view_id, &mut reader)
                    })
                }));
                let dependencies = reader.dependencies;
                match computed {
                    Ok(value) => {
                        self.dependency_graph.set(&view_id, dependencies);
                        self.put(&view_id, value, &mut publication);
                    }
                    // До сброса компонента остаётся прежнее значение вида.
                    Err(_) => _ = panicked.insert(component),
                }
            }
            if !std::mem::take(&mut publication.stack_changed) {
                break;
            }
            let (stack_view, replaced_inputs) = self.stack_view();
            publication.replaced_inputs.extend(replaced_inputs);
            self.put(
                &ViewId::Stack(()),
                Some(ViewValue::Stack(stack_view)),
                &mut publication,
            );
        }
        if !publication.changed.is_empty() {
            self.push(Step::Changed(publication.changed.into_iter().collect()));
        }
        for input_line in publication.replaced_inputs {
            self.push(Step::Input(input_line, Input::Close));
        }
        for component in panicked {
            self.reset_panicked(component, InterruptedDelivery::default());
        }
    }

    /// Делает действующим язык из настроек; возвращает, сменился ли он.
    fn apply_ui_language(&self) -> bool {
        let choice = self.read::<UiLanguageSetting>(&()).copied();
        let language = choice
            .unwrap_or_default()
            .resolve(self.system.ui_language());

        text::set_language(language)
    }

    /// Делает действующим шрифт кода из настроек; возвращает, сменился ли он.
    fn apply_code_font(&mut self) -> bool {
        let choice = self.read::<CodeFontSetting>(&()).cloned();

        self.fonts.choose_code_font(choice.unwrap_or_default())
    }

    /// Публикует `Stack` заново после выбора ребёнка корня.
    pub(super) fn republish_stack(&mut self) {
        let (view, _) = self.stack_view();
        self.publish([], vec![(ViewId::Stack(()), ViewValue::Stack(view))]);
    }

    fn stack_view(&mut self) -> (StackView, Vec<AreaKey>) {
        let fonts = &self.fonts;
        let views = super::ViewReader {
            published: &self.published,
            fonts,
        };

        self.area_stack.recompute(&views)
    }

    fn put(&mut self, view_id: &ViewId, value: Option<ViewValue>, publication: &mut Publication) {
        let put_result = self.published.put(view_id, value);
        if put_result == PutResult::Unchanged {
            return;
        }
        publication.changed.insert(view_id.clone());
        publication.queue.extend(
            self.dependency_graph
                .dependents_of(&Dependency::View(view_id.clone()))
                .cloned(),
        );
        if let ViewId::Place(id) = view_id {
            publication.queue.extend(
                self.dependency_graph
                    .dependents_of(&Dependency::AreaPlace(id.area.clone()))
                    .cloned(),
            );
        }
        let view_type: ViewTypeId = view_id.view_type();
        if put_result == PutResult::AddedOrRemoved {
            publication.queue.extend(
                self.dependency_graph
                    .dependents_of(&Dependency::ViewList(view_type))
                    .cloned(),
            );
        }
        if *view_id == ViewId::UiLanguageSetting(()) && self.apply_ui_language() {
            publication.queue.extend(self.all_view_ids());
            self.painted_version = None;
            self.push(Step::Event(Event::Exec(ExecEvent::LanguageChanged)));
        }
        if *view_id == ViewId::CodeFontSetting(()) && self.apply_code_font() {
            publication.queue.extend(self.all_view_ids());
            self.painted_version = None;
        }
        publication.stack_changed |= [Area::VIEW_TYPE, Place::VIEW_TYPE].contains(&view_type);
    }
}
