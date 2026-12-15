//! Публикация: пересчёт видов тронутых экземпляров и тех, кто прочёл сменившееся.

use std::{
    collections::{BTreeMap, BTreeSet},
    panic::{AssertUnwindSafe, catch_unwind},
};

use super::{
    At, Exec,
    component::{Step, Torn},
    fuse,
    input::Input,
    key::{Family, KeyRef, Put, Read, Reader, Stored, Value},
    view::{Area, AreaRef, Place, StackView},
};

/// Пересчётов одного экземпляра за публикацию; больше - круг видов.
const ROUNDS: usize = 64;

/// Кто из видов что прочёл.
#[derive(Default)]
pub(super) struct Readers {
    by_read: BTreeMap<Read, BTreeSet<KeyRef>>,
    of: BTreeMap<KeyRef, Vec<Read>>,
}

impl Readers {
    /// Экземпляр `key` прочёл `reads`; пусто - экземпляра нет.
    fn set(&mut self, key: &KeyRef, mut reads: Vec<Read>) {
        reads.sort();
        reads.dedup();
        if self.of.get(key).is_some_and(|before| *before == reads) {
            return;
        }
        for read in self.of.remove(key).unwrap_or_default() {
            if let Some(readers) = self.by_read.get_mut(&read) {
                readers.remove(key);
                if readers.is_empty() {
                    self.by_read.remove(&read);
                }
            }
        }
        for read in &reads {
            self.by_read
                .entry(read.clone())
                .or_default()
                .insert(key.clone());
        }
        if !reads.is_empty() {
            self.of.insert(key.clone(), reads);
        }
    }

    fn of(&self, read: &Read) -> impl Iterator<Item = &KeyRef> {
        self.by_read.get(read).into_iter().flatten()
    }
}

/// Одна публикация.
#[derive(Default)]
struct Round {
    queue: BTreeSet<KeyRef>,
    changed: BTreeSet<KeyRef>,
    times: BTreeMap<KeyRef, usize>,
    stack: bool,
    /// Строки ввода, вместо которых появилась другая.
    lines: Vec<AreaRef>,
}

impl Exec {
    /// Публикует тронутое `touched` и своё `own`; наблюдателям - один шаг на публикацию.
    pub(super) fn publish(
        &mut self,
        touched: impl IntoIterator<Item = KeyRef>,
        own: Vec<(KeyRef, Value)>,
    ) {
        let mut round = Round {
            queue: touched.into_iter().collect(),
            ..Round::default()
        };
        let mut fallen = BTreeSet::new();
        for (key, value) in own {
            self.put(&key, Some(value), &mut round);
        }
        loop {
            while let Some(key) = round.queue.pop_first() {
                let Some(part) = key.part() else {
                    continue;
                };
                let times = round.times.entry(key.clone()).or_default();
                *times += 1;
                assert!(*times < ROUNDS, "круг видов у {key:?}");
                #[cfg(test)]
                {
                    *self.counts.views.entry(key.clone()).or_default() += 1;
                }
                let mut reader = Reader {
                    seen: self.seen(),
                    reads: Vec::new(),
                };
                let view = catch_unwind(AssertUnwindSafe(|| {
                    fuse::call(part, At::View, || self.parts.view(part, &key, &mut reader))
                }));
                let reads = reader.reads;
                match view {
                    Ok(view) => {
                        self.readers.set(&key, reads);
                        self.put(&key, view, &mut round);
                    }
                    // Прошлое опубликованное остаётся до пересчёта после сброса.
                    Err(_) => _ = fallen.insert(part),
                }
            }
            if !std::mem::take(&mut round.stack) {
                break;
            }
            let (view, lines) = self.stack_view();
            round.lines.extend(lines);
            self.put(&KeyRef::Stack(()), Some(Value::Stack(view)), &mut round);
        }
        if !round.changed.is_empty() {
            self.push(Step::Changed(round.changed.into_iter().collect()));
        }
        for line in round.lines {
            self.push(Step::Input(line, Input::Close));
        }
        for part in fallen {
            self.fall(part, Torn::default());
        }
    }

    /// `Stack` после выбора верхнего уровня.
    pub(super) fn republish_stack(&mut self) {
        let (view, _) = self.stack_view();
        self.publish([], vec![(KeyRef::Stack(()), Value::Stack(view))]);
    }

    fn stack_view(&mut self) -> (StackView, Vec<AreaRef>) {
        let fonts = self.world.fonts();
        let seen = super::Seen {
            published: &self.published,
            fonts,
        };

        self.stack_state.recompute(&seen)
    }

    fn put(&mut self, key: &KeyRef, value: Option<Value>, round: &mut Round) {
        let put = self.published.put(key, value);
        if put == Put::Same {
            return;
        }
        round.changed.insert(key.clone());
        round
            .queue
            .extend(self.readers.of(&Read::One(key.clone())).cloned());
        if let KeyRef::Place(id) = key {
            round
                .queue
                .extend(self.readers.of(&Read::Place(id.area.clone())).cloned());
        }
        let family: Family = key.family();
        if put == Put::Listed {
            round
                .queue
                .extend(self.readers.of(&Read::List(family)).cloned());
        }
        round.stack |= [Area::FAMILY, Place::FAMILY].contains(&family);
    }
}
