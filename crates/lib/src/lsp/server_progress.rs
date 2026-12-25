//! Учёт работ языкового сервера по его уведомлениям `$/progress`.

use std::collections::HashMap;

use super::Progress;

/// Работы, о которых сервер сообщил в `$/progress`, например индексация проекта.
#[derive(Debug, Default)]
pub struct ServerProgress {
    /// Сколько работ сервер начал и не закончил.
    active_count: usize,
    /// Закончена ли первая работа сервера. Это быстрый просмотр классов, без которого ответы были
    /// бы неполными, поэтому вопросы ждут её конца. Следующие работы (полная индексация для поиска
    /// использований) идут минутами, и их вопросы не ждут.
    pub project_indexed: bool,
    /// Доля сделанного у каждой идущей работы по её метке. Работ бывает несколько сразу, и подпись
    /// показывает среднее по ним, а не долю той, что сообщила о себе последней.
    shares: HashMap<String, u64>,
}

/// Что уведомление сделало с работами сервера.
#[derive(Debug, PartialEq)]
pub enum ProgressUpdate {
    /// Работа началась или закончилась.
    Changed,
    /// У работы изменилась только доля сделанного.
    Report,
    /// Уведомление о другом.
    Other,
}

impl ServerProgress {
    /// Занят ли сервер работой.
    pub fn busy(&self) -> bool {
        self.active_count > 0
    }

    /// Средняя доля сделанного по тем идущим работам, которые её назвали.
    pub fn share(&self) -> Option<u64> {
        let count = self.shares.len() as u64;
        (count > 0).then(|| self.shares.values().sum::<u64>() / count)
    }

    /// Запоминает, что работа с меткой `token` сделана на `percent` процентов; `kind` - вид
    /// уведомления. Законченную работу забывает.
    pub fn note_share(&mut self, kind: Option<&Progress>, token: String, percent: Option<u64>) {
        match (kind, percent) {
            (Some(Progress::End), _) => {
                self.shares.remove(&token);
            }
            (Some(_), Some(percent)) => {
                self.shares.insert(token, percent.min(100));
            }
            _ => {}
        }
        if self.active_count == 0 {
            self.shares.clear();
        }
    }

    /// Учитывает уведомление `progress` о ходе работы; `None` - уведомление о другом.
    pub fn note(&mut self, progress: Option<Progress>) -> ProgressUpdate {
        match progress {
            Some(Progress::Begin) => self.active_count += 1,
            Some(Progress::End) => {
                self.active_count = self.active_count.saturating_sub(1);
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
        // Чередующиеся отчёты двух работ не заставляют подпись прыгать туда и обратно.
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
        let is_scanning = |indexing: &ServerProgress| indexing.busy() && !indexing.project_indexed;
        let note = |indexing: &mut ServerProgress, message: Value| {
            indexing.note(crate::lsp::progress(&message).map(|(kind, _)| kind))
        };
        let work = |kind: &str| json!({"method": "$/progress", "params": {"token": 1, "value": {"kind": kind, "title": "t"}}});
        assert_eq!(note(&mut indexing, work("begin")), ProgressUpdate::Changed);
        assert!(is_scanning(&indexing));
        assert_eq!(note(&mut indexing, work("report")), ProgressUpdate::Report);
        let log = json!({"method": "window/logMessage"});
        assert_eq!(note(&mut indexing, log), ProgressUpdate::Other);
        assert_eq!(note(&mut indexing, work("end")), ProgressUpdate::Changed);
        assert!(!indexing.busy() && indexing.project_indexed);
        // Работа после первого просмотра: сервер занят, но вопросы её не ждут.
        note(&mut indexing, work("begin"));
        assert!(indexing.busy() && !is_scanning(&indexing));
        note(&mut indexing, work("end"));
        note(&mut indexing, work("end"));
        assert!(!indexing.busy());
    }
}
