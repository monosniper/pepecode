//! Ход работ сервера по его уведомлениям `$/progress`.

use std::collections::HashMap;

use super::Progress;

/// Работы сервера (индексация проекта) по его уведомлениям `$/progress`.
#[derive(Debug, Default)]
pub struct ServerProgress {
    /// Сколько работ сервер начал и не закончил.
    working: usize,
    /// Первая работа сервера закончена. Вопросы ждут только её: это быстрый скан классов,
    /// без которого ответ был бы по неполному индексу. Следующие работы (полная индексация
    /// ради поиска использований) идут минутами, и вопросы их не ждут.
    pub project_indexed: bool,
    /// Доля сделанного у каждой идущей работы по её метке: работ бывает несколько сразу, и
    /// подпись показывает их среднее, а не долю той, что сообщила последней.
    shares: HashMap<String, u64>,
}

/// Что уведомление сделало с работами сервера.
#[derive(Debug, PartialEq)]
pub enum ProgressUpdate {
    /// Работа началась или закончилась.
    Changed,
    /// Ход работы: меняется только доля сделанного.
    Report,
    /// Уведомление не о работе.
    Other,
}

impl ServerProgress {
    /// Сервер занят работой.
    pub fn busy(&self) -> bool {
        self.working > 0
    }

    /// Доля сделанного всех идущих работ: среднее по работам, назвавшим свою долю.
    pub fn share(&self) -> Option<u64> {
        let count = self.shares.len() as u64;
        (count > 0).then(|| self.shares.values().sum::<u64>() / count)
    }

    /// Запоминает долю `done` работы с меткой `token` (`kind` - вид уведомления); законченная
    /// работа забывается.
    pub fn note_share(&mut self, kind: Option<&Progress>, token: String, done: Option<u64>) {
        match (kind, done) {
            (Some(Progress::End), _) => {
                self.shares.remove(&token);
            }
            (Some(_), Some(done)) => {
                self.shares.insert(token, done.min(100));
            }
            _ => {}
        }
        if self.working == 0 {
            self.shares.clear();
        }
    }

    /// Уведомление о ходе работы `progress`; `None` - уведомление не о работе.
    pub fn note(&mut self, progress: Option<Progress>) -> ProgressUpdate {
        match progress {
            Some(Progress::Begin) => self.working += 1,
            Some(Progress::End) => {
                self.working = self.working.saturating_sub(1);
                self.project_indexed = true;
            }
            Some(Progress::Report) => return ProgressUpdate::Report,
            None => return ProgressUpdate::Other,
        }

        ProgressUpdate::Changed
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn share_of_several_works_is_their_average_not_the_last_report() {
        let mut indexing = ServerProgress::default();
        let begin = Some(&Progress::Begin);
        let report = Some(&Progress::Report);
        indexing.note(Some(Progress::Begin));
        indexing.note_share(begin, "a".into(), Some(10));
        indexing.note(Some(Progress::Begin));
        indexing.note_share(begin, "b".into(), Some(90));
        assert_eq!(indexing.share(), Some(50));
        // Отчёты двух работ вперемешку не дёргают подпись туда-обратно.
        indexing.note_share(report, "a".into(), Some(20));
        assert_eq!(indexing.share(), Some(55));
        indexing.note_share(report, "b".into(), Some(91));
        assert_eq!(indexing.share(), Some(55));
        indexing.note(Some(Progress::End));
        indexing.note_share(Some(&Progress::End), "b".into(), None);
        assert_eq!(indexing.share(), Some(20));
        indexing.note(Some(Progress::End));
        indexing.note_share(Some(&Progress::End), "a".into(), None);
        assert_eq!(indexing.share(), None);
    }

    #[test]
    fn first_finished_work_ends_the_scan_later_works_only_keep_busy() {
        let mut indexing = ServerProgress::default();
        let scanning = |indexing: &ServerProgress| indexing.busy() && !indexing.project_indexed;
        let note = |indexing: &mut ServerProgress, message: Value| {
            indexing.note(crate::lsp::progress(&message).map(|(kind, _)| kind))
        };
        let work = |kind: &str| json!({"method": "$/progress", "params": {"token": 1, "value": {"kind": kind, "title": "t"}}});
        assert_eq!(note(&mut indexing, work("begin")), ProgressUpdate::Changed);
        assert!(scanning(&indexing));
        assert_eq!(note(&mut indexing, work("report")), ProgressUpdate::Report);
        let log = json!({"method": "window/logMessage"});
        assert_eq!(note(&mut indexing, log), ProgressUpdate::Other);
        assert_eq!(note(&mut indexing, work("end")), ProgressUpdate::Changed);
        assert!(!indexing.busy() && indexing.project_indexed);
        // Работа после скана: сервер занят, но вопросы не ждут.
        note(&mut indexing, work("begin"));
        assert!(indexing.busy() && !scanning(&indexing));
        note(&mut indexing, work("end"));
        note(&mut indexing, work("end"));
        assert!(!indexing.busy());
    }
}
