//! Учёт работ языкового сервера по его уведомлениям `$/progress`.

use std::collections::HashMap;

use super::Progress;

/// Работы, о которых сервер сообщил в `$/progress`, например индексация проекта.
#[derive(Debug, Default)]
pub struct ServerProgress {
    /// Начатые и не законченные работы: метка и доля сделанного, если сервер её назвал. Работ
    /// бывает несколько сразу, и подпись показывает среднее по ним, а не долю той, что сообщила о
    /// себе последней.
    works: HashMap<String, Option<u64>>,
    /// Закончена ли первая работа сервера. Это быстрый просмотр классов, без которого ответы были
    /// бы неполными, поэтому вопросы ждут её конца. Следующие работы (полная индексация для поиска
    /// использований) идут минутами, и их вопросы не ждут.
    pub project_indexed: bool,
}

/// Что уведомление сделало с работами сервера.
#[derive(Debug, PartialEq)]
pub enum ProgressUpdate {
    /// Работа началась или закончилась.
    Changed,
    /// У работы изменилась только доля сделанного.
    Report,
}

impl ServerProgress {
    /// Занят ли сервер работой.
    pub fn busy(&self) -> bool {
        !self.works.is_empty()
    }

    /// Средняя доля сделанного по тем идущим работам, которые её назвали.
    pub fn share(&self) -> Option<u64> {
        let shares: Vec<u64> = self.works.values().flatten().copied().collect();

        (!shares.is_empty()).then(|| shares.iter().sum::<u64>() / shares.len() as u64)
    }

    /// Учитывает уведомление `progress` о работе с меткой `token`, которая сделана на `percent`
    /// процентов. Работа с незнакомой меткой счёта остальных не сбивает.
    pub fn note(
        &mut self,
        progress: Progress,
        token: String,
        percent: Option<u64>,
    ) -> ProgressUpdate {
        let percent = percent.map(|percent| percent.min(100));
        match progress {
            Progress::Begin => _ = self.works.insert(token, percent),
            Progress::End => {
                self.works.remove(&token);
                self.project_indexed = true;
            }
            Progress::Report => {
                if let Some(share) = self.works.get_mut(&token) {
                    *share = percent.or(*share);
                }

                return ProgressUpdate::Report;
            }
        }

        ProgressUpdate::Changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_of_several_works_is_their_average_not_the_last_report() {
        let mut indexing = ServerProgress::default();
        indexing.note(Progress::Begin, "a".into(), Some(10));
        indexing.note(Progress::Begin, "b".into(), Some(90));
        assert_eq!(indexing.share(), Some(50));
        // Чередующиеся отчёты двух работ не заставляют подпись прыгать туда и обратно.
        indexing.note(Progress::Report, "a".into(), Some(20));
        assert_eq!(indexing.share(), Some(55));
        indexing.note(Progress::Report, "b".into(), Some(91));
        assert_eq!(indexing.share(), Some(55));
        indexing.note(Progress::Report, "b".into(), None);
        assert_eq!(indexing.share(), Some(55), "доля не названа - прежняя");
        indexing.note(Progress::End, "b".into(), None);
        assert_eq!(indexing.share(), Some(20));
        indexing.note(Progress::End, "a".into(), None);
        assert_eq!(indexing.share(), None);
    }

    #[test]
    fn first_finished_work_ends_the_scan_later_works_only_keep_busy() {
        let mut indexing = ServerProgress::default();
        let is_scanning = |indexing: &ServerProgress| indexing.busy() && !indexing.project_indexed;
        let note =
            |indexing: &mut ServerProgress, progress| indexing.note(progress, "1".into(), None);
        assert_eq!(
            note(&mut indexing, Progress::Begin),
            ProgressUpdate::Changed
        );
        assert!(is_scanning(&indexing));
        assert_eq!(
            note(&mut indexing, Progress::Report),
            ProgressUpdate::Report
        );
        assert_eq!(note(&mut indexing, Progress::End), ProgressUpdate::Changed);
        assert!(!indexing.busy() && indexing.project_indexed);
        // Работа после первого просмотра: сервер занят, но вопросы её не ждут.
        note(&mut indexing, Progress::Begin);
        assert!(indexing.busy() && !is_scanning(&indexing));
        note(&mut indexing, Progress::End);
        note(&mut indexing, Progress::End);
        assert!(!indexing.busy());
    }

    /// Повторное начало той же работы и конец чужой не меняют числа идущих.
    #[test]
    fn works_are_told_apart_by_their_tokens() {
        let mut indexing = ServerProgress::default();
        indexing.note(Progress::Begin, "a".into(), Some(40));
        indexing.note(Progress::End, "b".into(), None);
        indexing.note(Progress::Report, "b".into(), Some(90));
        assert!(indexing.busy());
        assert_eq!(indexing.share(), Some(40));
        indexing.note(Progress::Begin, "a".into(), None);
        indexing.note(Progress::End, "a".into(), None);
        assert!(!indexing.busy());
    }
}
