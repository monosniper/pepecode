//! Общий кэш долгих ответов: языковой сервер, git, поиск по проекту. Слой, через который
//! достаётся ответ, отдаёт известный сразу тем же путём, что и свежий, а свежий - следом,
//! только если он другой. Места показа о кэше не знают.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

/// Сколько ответов помнят кэши фоновых потоков (git, поиск по проекту).
const SHARED: usize = 32;

/// О чём вопрос: о файле - ответ устаревает с правкой этого файла, о проекте - с правкой
/// любого. `question` - вид вопроса и всё, что его отличает (место, слово, искомое).
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(crate) struct Key {
    file: Option<PathBuf>,
    question: String,
}

impl Key {
    /// Вопрос о файле `file`.
    pub(crate) fn file(file: PathBuf, question: String) -> Self {
        Self {
            file: Some(file),
            question,
        }
    }

    /// Вопрос о проекте.
    pub(crate) fn project(question: String) -> Self {
        Self {
            file: None,
            question,
        }
    }
}

/// Заданный вопрос: его ключ, состояние кэша на момент вопроса и показан ли ответ из кэша.
#[derive(Debug)]
pub(crate) struct PendingQuestion {
    key: Key,
    epoch: u64,
    shown: bool,
}

impl PendingQuestion {
    /// Ответ на вопрос уже показан из кэша.
    pub(crate) fn shown(&self) -> bool {
        self.shown
    }
}

/// Ответы на вопросы, не больше `limit`; лишний вытесняет давно не нужный.
#[derive(Debug)]
pub(crate) struct Answers<V> {
    /// Ответ и когда он был нужен последний раз.
    entries: HashMap<Key, (V, u64)>,
    limit: usize,
    tick: u64,
    /// Число сбросов: ответ на вопрос, заданный до сброса, не запоминается.
    epoch: u64,
}

impl<V: Clone + PartialEq> Answers<V> {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            entries: HashMap::new(),
            limit,
            tick: 0,
            epoch: 0,
        }
    }

    /// Задаёт вопрос `key`: известный ответ (его надо показать сразу) и заданный вопрос.
    pub(crate) fn ask(&mut self, key: Key) -> (Option<V>, PendingQuestion) {
        self.tick += 1;
        let known = (self.entries.get_mut(&key)).map(|(value, used)| {
            *used = self.tick;
            value.clone()
        });
        let asking = PendingQuestion {
            key,
            epoch: self.epoch,
            shown: known.is_some(),
        };

        (known, asking)
    }

    /// Пришёл свежий ответ `fresh` на вопрос `asking`: запоминается, если с вопроса ничего
    /// не сбрасывалось. `true` - его надо показать: он отличается от показанного из кэша.
    pub(crate) fn answered(&mut self, asking: PendingQuestion, fresh: V) -> bool {
        if asking.epoch != self.epoch {
            return true;
        }
        let known = self.entries.get(&asking.key).map(|(value, _)| value);
        let show = !asking.shown || known != Some(&fresh);
        self.tick += 1;
        self.entries.insert(asking.key, (fresh, self.tick));
        if self.entries.len() > self.limit {
            let oldest = (self.entries.iter()).min_by_key(|(_, (_, used))| *used);
            if let Some(oldest) = oldest.map(|(key, _)| key.clone()) {
                self.entries.remove(&oldest);
            }
        }

        show
    }

    /// Файл `file` изменился: устаревают ответы о нём и о проекте.
    pub(crate) fn changed(&mut self, file: &Path) {
        self.epoch += 1;
        (self.entries).retain(|key, _| key.file.as_deref().is_some_and(|known| known != file));
    }

    /// Устаревает всё: ветка сменилась, изменения на диске потеряны, проект другой.
    pub(crate) fn clear(&mut self) {
        self.epoch += 1;
        self.entries.clear();
    }
}

/// Ответы, к которым обращаются фоновые потоки. Клон смотрит на те же ответы.
pub(crate) struct Shared<V>(Arc<Mutex<Answers<V>>>);

impl<V> std::fmt::Debug for Shared<V> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Shared")
    }
}

impl<V> Clone for Shared<V> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<V: Clone + PartialEq> Default for Shared<V> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Answers::new(SHARED))))
    }
}

impl<V: Clone + PartialEq> Shared<V> {
    /// Ответы для правки; паника другого потока их не портит: каждая правка - целиком.
    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, Answers<V>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Отвечает на вопрос `key` в фоновом потоке: известный ответ сразу уходит в `deliver`,
    /// затем `fetch` достаёт свежий (`None` - работа брошена) и он уходит туда же, если он
    /// другой.
    pub(crate) fn answer(
        &self,
        key: Key,
        fetch: impl FnOnce() -> Option<V>,
        mut deliver: impl FnMut(V),
    ) {
        let (known, asking) = self.lock().ask(key);
        if let Some(known) = known {
            deliver(known);
        }
        let Some(fresh) = fetch() else {
            return;
        };
        if self.lock().answered(asking, fresh.clone()) {
            deliver(fresh);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(answers: &mut Answers<u32>, key: &Key, fresh: u32) -> (Option<u32>, bool) {
        let (known, asking) = answers.ask(key.clone());

        (known, answers.answered(asking, fresh))
    }

    #[test]
    fn repeated_question_is_answered_at_once_and_same_fresh_answer_is_not_shown_again() {
        let mut answers = Answers::new(8);
        let key = Key::project("references a.rs 1:2".into());
        assert_eq!(asked(&mut answers, &key, 1), (None, true));
        assert_eq!(asked(&mut answers, &key, 1), (Some(1), false));
        // Фоновое обновление: другой ответ показывается и запоминается.
        assert_eq!(asked(&mut answers, &key, 2), (Some(1), true));
        assert_eq!(answers.ask(key).0, Some(2));
    }

    #[test]
    fn edit_drops_answers_about_the_file_and_the_project_but_not_about_other_files() {
        let mut answers = Answers::new(8);
        let (a, b) = (PathBuf::from("/p/a.rs"), PathBuf::from("/p/b.rs"));
        let tokens_a = Key::file(a.clone(), "tokens".into());
        let tokens_b = Key::file(b, "tokens".into());
        let usages = Key::project("references".into());
        for key in [&tokens_a, &tokens_b, &usages] {
            asked(&mut answers, key, 1);
        }
        answers.changed(&a);
        assert_eq!(answers.ask(tokens_a).0, None);
        assert_eq!(answers.ask(usages).0, None);
        assert_eq!(answers.ask(tokens_b).0, Some(1));
    }

    #[test]
    fn answer_to_a_question_asked_before_a_reset_is_shown_but_not_kept() {
        let mut answers = Answers::new(8);
        let key = Key::project("hover".into());
        asked(&mut answers, &key, 1);
        let (known, asking) = answers.ask(key.clone());
        assert_eq!(known, Some(1));
        answers.clear();
        assert!(answers.answered(asking, 1));
        assert_eq!(answers.ask(key).0, None);
    }

    #[test]
    fn answers_over_the_limit_push_out_the_longest_unused() {
        let mut answers = Answers::new(2);
        let keys: Vec<Key> = (0..3).map(|n| Key::project(n.to_string())).collect();
        asked(&mut answers, &keys[0], 0);
        asked(&mut answers, &keys[1], 1);
        answers.ask(keys[0].clone());
        asked(&mut answers, &keys[2], 2);
        assert_eq!(answers.ask(keys[1].clone()).0, None);
        assert_eq!(answers.ask(keys[0].clone()).0, Some(0));
    }

    #[test]
    fn shared_answer_comes_from_the_cache_first_and_again_only_when_it_changed() {
        let shared = Shared::default();
        let key = Key::project("ls-remote".into());
        let mut got = Vec::new();
        shared.answer(key.clone(), || Some(1), |value| got.push(value));
        shared.answer(key.clone(), || Some(1), |value| got.push(value));
        shared.answer(key.clone(), || Some(2), |value| got.push(value));
        // Брошенная работа: показан только известный ответ.
        shared.answer(key, || None, |value| got.push(value));
        assert_eq!(got, [1, 1, 1, 2, 2]);
    }
}
