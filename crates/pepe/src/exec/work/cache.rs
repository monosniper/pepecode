//! Память полос: ответы по версиям того, о чём они.

use std::{collections::BTreeMap, path::PathBuf};

use super::{Lane, Process, SubId};
use crate::world::{FileColors, GitSaid, Grepped, ServerReply};

/// Что уведомление сменило для отвечающего.
#[derive(Clone, Debug, PartialEq)]
pub enum Touch {
    Nothing,
    File(PathBuf),
    All,
}

/// От чего зависит ответ.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum About {
    File(PathBuf),
    Project,
}

type Version = (u64, u64);
type CacheKey = (String, About, Version);

/// Сколько ответов помнит полоса, если их вид не говорит иного.
const LIMIT: usize = 256;

/// Ответы полосы; лишние вытесняются по давности.
pub(super) struct Cache<V> {
    entries: BTreeMap<CacheKey, (V, u64)>,
    tick: u64,
}

impl<V: Clone> Cache<V> {
    pub(super) fn get(&mut self, key: &CacheKey) -> Option<V> {
        self.tick += 1;
        let (value, used) = self.entries.get_mut(key)?;
        *used = self.tick;

        Some(value.clone())
    }

    pub(super) fn put(&mut self, key: CacheKey, value: V, limit: usize) {
        self.tick += 1;
        self.entries.insert(key, (value, self.tick));
        if self.entries.len() > limit {
            let oldest = self.entries.iter().min_by_key(|(_, (_, used))| *used);
            if let Some(key) = oldest.map(|(key, _)| key.clone()) {
                self.entries.remove(&key);
            }
        }
    }
}

/// Память полосы: ответы и версии того, что отвечающему отправлено.
pub struct Memory<V> {
    pub(super) cache: Cache<V>,
    all: u64,
    project: u64,
    files: BTreeMap<PathBuf, u64>,
}

impl<V> Default for Memory<V> {
    fn default() -> Self {
        Memory {
            cache: Cache {
                entries: BTreeMap::new(),
                tick: 0,
            },
            all: 0,
            project: 0,
            files: BTreeMap::new(),
        }
    }
}

impl<V> Memory<V> {
    pub(super) fn version(&self, about: &About) -> Version {
        match about {
            About::File(path) => (self.all, self.files.get(path).copied().unwrap_or(0)),
            About::Project => (self.all, self.project),
        }
    }

    fn touch(&mut self, touch: Touch) {
        match touch {
            Touch::Nothing => {}
            Touch::File(path) => {
                *self.files.entry(path).or_default() += 1;
                self.project += 1;
            }
            Touch::All => self.all += 1,
        }
    }
}

/// Память полос по типу ответа; у процесса - пока жива его подписка.
#[derive(Default)]
pub struct Caches {
    pub(super) server: BTreeMap<SubId, Memory<ServerReply>>,
    colors: Memory<FileColors>,
    found: Memory<Grepped>,
    git: Memory<GitSaid>,
}

impl Caches {
    pub(super) fn touch(&mut self, lane: Lane, touch: Touch) {
        match lane {
            Lane::Server(Process(server)) => self.server.entry(server).or_default().touch(touch),
            Lane::Highlight => self.colors.touch(touch),
            Lane::Search => self.found.touch(touch),
            Lane::Git => self.git.touch(touch),
            Lane::Reads
            | Lane::Writes
            | Lane::Files
            | Lane::Tools
            | Lane::Clipboard
            | Lane::Pages => {}
        }
    }
}

/// Ответ, который помнит полоса.
pub trait Cached: Clone + PartialEq + Send + 'static {
    /// Сколько таких ответов помнит полоса.
    const LIMIT: usize = LIMIT;

    /// Память полосы `lane`; `None` - эта полоса таких ответов не помнит.
    fn memory(caches: &mut Caches, lane: Lane) -> Option<&mut Memory<Self>>;

    /// Помнить ли ответ; отказ не помнится и показанного сохранённого не сменяет.
    fn lasts(&self) -> bool {
        true
    }
}

impl Cached for ServerReply {
    fn memory(caches: &mut Caches, lane: Lane) -> Option<&mut Memory<Self>> {
        match lane {
            Lane::Server(Process(server)) => Some(caches.server.entry(server).or_default()),
            _ => None,
        }
    }

    fn lasts(&self) -> bool {
        self.0.is_ok()
    }
}

impl Cached for FileColors {
    fn memory(caches: &mut Caches, lane: Lane) -> Option<&mut Memory<Self>> {
        (lane == Lane::Highlight).then_some(&mut caches.colors)
    }
}

impl Cached for Grepped {
    const LIMIT: usize = 32;

    fn memory(caches: &mut Caches, lane: Lane) -> Option<&mut Memory<Self>> {
        (lane == Lane::Search).then_some(&mut caches.found)
    }
}

impl Cached for GitSaid {
    fn memory(caches: &mut Caches, lane: Lane) -> Option<&mut Memory<Self>> {
        (lane == Lane::Git).then_some(&mut caches.git)
    }

    fn lasts(&self) -> bool {
        self.0.is_some()
    }
}
