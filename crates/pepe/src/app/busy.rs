//! Фоновая работа: что идёт (подписи в строке статуса), с какого времени и кадр знака работы.

use std::time::Instant;

use super::Work;

#[derive(Default)]
pub(super) struct Busy {
    /// Работа, которая идёт сейчас, и время её начала: первая показана в строке статуса.
    work: Vec<(Work, Instant)>,
    /// С какого времени идёт хоть какая-то работа: по нему вращается знак.
    pub(super) since: Option<Instant>,
    /// Нарисованный кадр знака работы.
    pub(super) spun: Option<usize>,
}

impl Busy {
    pub(super) fn start(&mut self, work: Work) {
        self.work.push((work, Instant::now()));
    }

    /// Закончилась одна работа `work`; `false` - такой не шло.
    pub(super) fn finish(&mut self, work: Work) -> bool {
        let at = self.work.iter().position(|&(known, _)| known == work);
        at.map(|at| self.work.remove(at)).is_some()
    }

    /// Работа `work` идёт (`on`) или нет; идущая сохраняет время начала.
    pub(super) fn set(&mut self, work: Work, on: bool) {
        match on {
            true if !self.has(work) => self.start(work),
            true => {}
            false => self.work.retain(|&(known, _)| known != work),
        }
    }

    pub(super) fn has(&self, work: Work) -> bool {
        self.work.iter().any(|&(known, _)| known == work)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.work.is_empty()
    }

    /// Работа для строки статуса и сколько секунд она идёт.
    pub(super) fn shown(&self) -> Option<(Work, u64)> {
        let &(work, since) = self.work.first()?;

        Some((work, since.elapsed().as_secs()))
    }

    /// Сколько секунд идёт работа `work`.
    pub(super) fn spent(&self, work: Work) -> u64 {
        let since = self.work.iter().find(|&&(known, _)| known == work);

        since.map_or(0, |(_, since)| since.elapsed().as_secs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_work_keeps_its_own_start() {
        let mut busy = Busy::default();
        busy.start(Work::Indexing);
        busy.work[0].1 -= std::time::Duration::from_secs(300);
        busy.set(Work::Indexing, true);
        busy.start(Work::Saving);
        assert_eq!(busy.spent(Work::Indexing), 300);
        // Индексация уходит в конец и возвращается со своим временем.
        busy.set(Work::Indexing, false);
        busy.start(Work::Indexing);
        busy.work[1].1 -= std::time::Duration::from_secs(300);
        assert_eq!(busy.shown(), Some((Work::Saving, 0)));
        assert!(busy.finish(Work::Saving));
        assert!(!busy.finish(Work::Saving));
        assert_eq!(busy.shown(), Some((Work::Indexing, 300)));
    }
}
