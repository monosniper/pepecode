//! Сохранённые ответы очередей работ. Ответ годится, пока не сменилась версия того, от чего он
//! зависит.

use std::{collections::BTreeMap, path::PathBuf};

use super::{ProcessQueue, SubscriptionId, WorkQueue};
use crate::system::{
    FileColors, FoundPointers, GitAnswer, ProjectMatches, ServerReply, StatusAnswer,
};

/// Какие сохранённые ответы устарели.
#[derive(Clone, Debug, PartialEq)]
pub enum Invalidation {
    Nothing,
    File(PathBuf),
    All,
}

/// От чего зависит ответ.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DependsOn {
    /// Ответ не устаревает: он о коммите, а тот не меняется.
    Nothing,
    File(PathBuf),
    Project,
}

type Version = (u64, u64);
type CacheKey = (String, DependsOn, Version);

/// Сколько ответов помнит очередь работ, если тип ответа не задаёт своего предела.
const DEFAULT_CACHE_LIMIT: usize = 256;

/// Сохранённые ответы: на каждый вопрос - только о новейшей версии. Когда их больше предела,
/// выбрасывается тот, что дольше всех не нужен.
pub(super) struct Cache<V> {
    entries: BTreeMap<CacheKey, (V, u64)>,
    use_counter: u64,
}

impl<V: Clone> Cache<V> {
    pub(super) fn get(&mut self, key: &CacheKey) -> Option<V> {
        self.use_counter += 1;
        let (value, last_used) = self.entries.get_mut(key)?;
        *last_used = self.use_counter;

        Some(value.clone())
    }

    pub(super) fn put(&mut self, key: CacheKey, value: V, limit: usize) {
        self.use_counter += 1;
        // Версии только растут, и прежние ответы уже никто не спросит, а токены и структура большого
        // файла занимают мегабайты.
        let (question, depends_on, _) = &key;
        let oldest_key = (question.clone(), depends_on.clone(), Version::default());
        let outdated_keys: Vec<CacheKey> = (self.entries.range(oldest_key..key.clone()))
            .map(|(outdated_key, _)| outdated_key.clone())
            .collect();
        for outdated_key in outdated_keys {
            self.entries.remove(&outdated_key);
        }
        self.entries.insert(key, (value, self.use_counter));
        if self.entries.len() > limit {
            let least_used = self
                .entries
                .iter()
                .min_by_key(|(_, (_, last_used))| *last_used);
            if let Some(key) = least_used.map(|(key, _)| key.clone()) {
                self.entries.remove(&key);
            }
        }
    }
}

/// Ответы одной очереди работ и версии того, от чего они зависят.
pub struct AnswerCache<V> {
    pub(super) cache: Cache<V>,
    global_version: u64,
    project_version: u64,
    file_versions: BTreeMap<PathBuf, u64>,
}

impl<V> Default for AnswerCache<V> {
    fn default() -> Self {
        AnswerCache {
            cache: Cache {
                entries: BTreeMap::new(),
                use_counter: 0,
            },
            global_version: 0,
            project_version: 0,
            file_versions: BTreeMap::new(),
        }
    }
}

impl<V> AnswerCache<V> {
    pub(super) fn version(&self, depends_on: &DependsOn) -> Version {
        match depends_on {
            DependsOn::Nothing => Version::default(),
            DependsOn::File(path) => (
                self.global_version,
                self.file_versions.get(path).copied().unwrap_or(0),
            ),
            DependsOn::Project => (self.global_version, self.project_version),
        }
    }

    fn invalidate(&mut self, invalidation: Invalidation) {
        match invalidation {
            Invalidation::Nothing => {}
            Invalidation::File(path) => {
                *self.file_versions.entry(path).or_default() += 1;
                self.project_version += 1;
            }
            Invalidation::All => self.global_version += 1,
        }
    }
}

/// Сохранённые ответы всех очередей работ по типу ответа. Ответы процесса живут, пока жива его
/// подписка.
#[derive(Default)]
pub struct AnswerCaches {
    pub(super) processes: BTreeMap<SubscriptionId, AnswerCache<ServerReply>>,
    colors: AnswerCache<FileColors>,
    project_matches: AnswerCache<ProjectMatches>,
    git: AnswerCache<GitAnswer>,
    statuses: AnswerCache<StatusAnswer>,
    lfs_pointers: AnswerCache<FoundPointers>,
}

impl AnswerCaches {
    pub(super) fn invalidate(&mut self, queue: WorkQueue, invalidation: Invalidation) {
        match queue {
            WorkQueue::Process(ProcessQueue(process)) => self
                .processes
                .entry(process)
                .or_default()
                .invalidate(invalidation),
            WorkQueue::Highlight => self.colors.invalidate(invalidation),
            WorkQueue::Search => self.project_matches.invalidate(invalidation),
            WorkQueue::Git => {
                self.git.invalidate(invalidation.clone());
                self.statuses.invalidate(invalidation.clone());
                self.lfs_pointers.invalidate(invalidation);
            }
            WorkQueue::Reads
            | WorkQueue::Writes
            | WorkQueue::GitWrites
            | WorkQueue::Rescue
            | WorkQueue::FileOps
            | WorkQueue::Programs
            | WorkQueue::Clipboard
            | WorkQueue::Keyring
            | WorkQueue::Installs
            | WorkQueue::Windows
            | WorkQueue::PdfPages => {}
        }
    }
}

/// Ответ, который очередь работ может сохранить.
pub trait CacheableAnswer: Clone + PartialEq + Send + 'static {
    const CACHE_LIMIT: usize = DEFAULT_CACHE_LIMIT;

    /// Где очередь `queue` хранит такие ответы; `None` - она их не хранит.
    fn answer_cache(caches: &mut AnswerCaches, queue: WorkQueue) -> Option<&mut AnswerCache<Self>>;

    /// Сохранять ли ответ. Отказ не сохраняется и не заменяет сохранённый ответ, который уже
    /// показан.
    fn is_cacheable(&self) -> bool {
        true
    }
}

impl CacheableAnswer for ServerReply {
    fn answer_cache(caches: &mut AnswerCaches, queue: WorkQueue) -> Option<&mut AnswerCache<Self>> {
        match queue {
            WorkQueue::Process(ProcessQueue(process)) => {
                Some(caches.processes.entry(process).or_default())
            }
            _ => None,
        }
    }

    fn is_cacheable(&self) -> bool {
        self.0.is_ok()
    }
}

impl CacheableAnswer for FileColors {
    fn answer_cache(caches: &mut AnswerCaches, queue: WorkQueue) -> Option<&mut AnswerCache<Self>> {
        (queue == WorkQueue::Highlight).then_some(&mut caches.colors)
    }
}

impl CacheableAnswer for ProjectMatches {
    const CACHE_LIMIT: usize = 32;

    fn answer_cache(caches: &mut AnswerCaches, queue: WorkQueue) -> Option<&mut AnswerCache<Self>> {
        (queue == WorkQueue::Search).then_some(&mut caches.project_matches)
    }
}

impl CacheableAnswer for GitAnswer {
    fn answer_cache(caches: &mut AnswerCaches, queue: WorkQueue) -> Option<&mut AnswerCache<Self>> {
        (queue == WorkQueue::Git).then_some(&mut caches.git)
    }

    fn is_cacheable(&self) -> bool {
        self.0.is_some()
    }
}

impl CacheableAnswer for StatusAnswer {
    fn answer_cache(caches: &mut AnswerCaches, queue: WorkQueue) -> Option<&mut AnswerCache<Self>> {
        (queue == WorkQueue::Git).then_some(&mut caches.statuses)
    }

    fn is_cacheable(&self) -> bool {
        self.0.is_some()
    }
}

impl CacheableAnswer for FoundPointers {
    fn answer_cache(caches: &mut AnswerCaches, queue: WorkQueue) -> Option<&mut AnswerCache<Self>> {
        (queue == WorkQueue::Git).then_some(&mut caches.lfs_pointers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_version_replaces_only_the_answer_to_the_same_question() {
        let mut answers = AnswerCache::<u8>::default();
        let (file, other_file) = (DependsOn::File("/a".into()), DependsOn::File("/b".into()));
        let key = |answers: &AnswerCache<u8>, question: &str, depends_on: &DependsOn| {
            let version = answers.version(depends_on);

            (question.to_owned(), depends_on.clone(), version)
        };
        for (value, (question, depends_on)) in
            (0..).zip([("слова", &file), ("слова", &other_file), ("цвета", &file)])
        {
            let key = key(&answers, question, depends_on);
            answers.cache.put(key, value, DEFAULT_CACHE_LIMIT);
        }
        for value in 3..6 {
            answers.invalidate(Invalidation::File("/a".into()));
            let key = key(&answers, "слова", &file);
            answers.cache.put(key, value, DEFAULT_CACHE_LIMIT);
        }
        let values: Vec<u8> = (answers.cache.entries.values())
            .map(|(value, _)| *value)
            .collect();
        assert_eq!(values, [5, 1, 2]);
    }
}
