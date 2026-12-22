//! Публикация: пересчёт изменённых видов и тех, кто прочёл сменившееся.

use std::{
    collections::{BTreeMap, BTreeSet},
    panic::{AssertUnwindSafe, catch_unwind},
};

use super::{
    ComponentCall, Exec,
    component::{InterruptedDelivery, Step},
    input::Input,
    panic_injection,
    published::{Dependency, PutResult, StoredView, TrackingReader, ViewId, ViewTypeId, ViewValue},
    view::{Area, AreaKey, Place, StackView},
};

/// Пересчётов одного вида за публикацию; больше - бесконечный цикл.
const MAX_RECOMPUTES: usize = 64;

/// Кто из видов что прочёл.
#[derive(Default)]
pub(super) struct DependencyGraph {
    dependents: BTreeMap<Dependency, BTreeSet<ViewId>>,
    dependencies: BTreeMap<ViewId, Vec<Dependency>>,
}

impl DependencyGraph {
    /// Вид `key` прочёл `reads`; пусто - вида нет.
    fn set(&mut self, key: &ViewId, mut reads: Vec<Dependency>) {
        reads.sort();
        reads.dedup();
        if self
            .dependencies
            .get(key)
            .is_some_and(|before| *before == reads)
        {
            return;
        }
        for read in self.dependencies.remove(key).unwrap_or_default() {
            if let Some(readers) = self.dependents.get_mut(&read) {
                readers.remove(key);
                if readers.is_empty() {
                    self.dependents.remove(&read);
                }
            }
        }
        for read in &reads {
            self.dependents
                .entry(read.clone())
                .or_default()
                .insert(key.clone());
        }
        if !reads.is_empty() {
            self.dependencies.insert(key.clone(), reads);
        }
    }

    fn dependents_of(&self, read: &Dependency) -> impl Iterator<Item = &ViewId> {
        self.dependents.get(read).into_iter().flatten()
    }
}

/// Одна публикация.
#[derive(Default)]
struct Publication {
    queue: BTreeSet<ViewId>,
    changed: BTreeSet<ViewId>,
    recomputes: BTreeMap<ViewId, usize>,
    stack_changed: bool,
    /// Строки ввода, вместо которых появилась другая.
    replaced_inputs: Vec<AreaKey>,
}

impl Exec {
    /// Публикует изменённое `touched` и своё `own`; наблюдателям - один шаг на публикацию.
    pub(super) fn publish(
        &mut self,
        touched: impl IntoIterator<Item = ViewId>,
        own: Vec<(ViewId, ViewValue)>,
    ) {
        let mut round = Publication {
            queue: touched.into_iter().collect(),
            ..Publication::default()
        };
        let mut fallen = BTreeSet::new();
        for (key, value) in own {
            self.put(&key, Some(value), &mut round);
        }
        loop {
            while let Some(key) = round.queue.pop_first() {
                let Some(component) = key.publisher() else {
                    continue;
                };
                let times = round.recomputes.entry(key.clone()).or_default();
                *times += 1;
                assert!(*times < MAX_RECOMPUTES, "круг видов у {key:?}");
                #[cfg(test)]
                {
                    *self.counts.views.entry(key.clone()).or_default() += 1;
                }
                let mut reader = TrackingReader {
                    views: self.views(),
                    dependencies: Vec::new(),
                };
                let view = catch_unwind(AssertUnwindSafe(|| {
                    panic_injection::call(component, ComponentCall::ComputeView, || {
                        self.components.compute_view(component, &key, &mut reader)
                    })
                }));
                let reads = reader.dependencies;
                match view {
                    Ok(view) => {
                        self.dependency_graph.set(&key, reads);
                        self.put(&key, view, &mut round);
                    }
                    // Прошлое опубликованное остаётся до пересчёта после сброса.
                    Err(_) => _ = fallen.insert(component),
                }
            }
            if !std::mem::take(&mut round.stack_changed) {
                break;
            }
            let (view, lines) = self.stack_view();
            round.replaced_inputs.extend(lines);
            self.put(&ViewId::Stack(()), Some(ViewValue::Stack(view)), &mut round);
        }
        if !round.changed.is_empty() {
            self.push(Step::Changed(round.changed.into_iter().collect()));
        }
        for line in round.replaced_inputs {
            self.push(Step::Input(line, Input::Close));
        }
        for component in fallen {
            self.reset_panicked(component, InterruptedDelivery::default());
        }
    }

    /// `Stack` после выбора верхнего уровня.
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

    fn put(&mut self, key: &ViewId, value: Option<ViewValue>, round: &mut Publication) {
        let put = self.published.put(key, value);
        if put == PutResult::Unchanged {
            return;
        }
        round.changed.insert(key.clone());
        round.queue.extend(
            self.dependency_graph
                .dependents_of(&Dependency::View(key.clone()))
                .cloned(),
        );
        if let ViewId::Place(id) = key {
            round.queue.extend(
                self.dependency_graph
                    .dependents_of(&Dependency::AreaPlace(id.area.clone()))
                    .cloned(),
            );
        }
        let view_type: ViewTypeId = key.view_type();
        if put == PutResult::AddedOrRemoved {
            round.queue.extend(
                self.dependency_graph
                    .dependents_of(&Dependency::ViewList(view_type))
                    .cloned(),
            );
        }
        round.stack_changed |= [Area::VIEW_TYPE, Place::VIEW_TYPE].contains(&view_type);
    }
}
