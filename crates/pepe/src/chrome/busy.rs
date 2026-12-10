//! Фоновая работа: что идёт (подписи в строке статуса), с какого времени и кадр знака работы.

use std::time::{Duration, Instant};

use crate::app::{Component, Effects, Handles};
use crate::chrome::status::BackgroundWork;

/// Время одного кадра вращающегося знака работы.
const SPIN: Duration = Duration::from_millis(120);

#[derive(Default)]
pub(crate) struct Busy {
    /// Работа, которая идёт сейчас, и время её начала: первая показана в строке статуса.
    work: Vec<(BackgroundWork, Instant)>,
    /// С какого времени идёт хоть какая-то работа: по нему вращается знак.
    pub(super) since: Option<Instant>,
    /// Нарисованный кадр знака работы.
    pub(super) drawn_spinner_frame: Option<usize>,
}

impl Busy {
    /// Работа идёт: время, с которого она идёт без перерыва, ставится при её начале; знак
    /// начинает с первого кадра.
    fn mark_start(&mut self) {
        if self.is_empty() {
            (self.since, self.drawn_spinner_frame) = (None, None);
        } else if self.since.is_none() {
            self.since = Some(Instant::now());
        }
    }

    pub(crate) fn spin_drawn(&mut self, frame: Option<usize>) {
        self.drawn_spinner_frame = frame;
    }

    /// Время, с которого идёт работа.
    pub(crate) fn since(&self) -> Option<Instant> {
        self.since
    }

    pub(crate) fn start(&mut self, work: BackgroundWork) {
        self.work.push((work, Instant::now()));
        self.mark_start();
    }

    /// Закончилась одна работа `work`; `false` - такой не шло.
    pub(crate) fn finish(&mut self, work: BackgroundWork) -> bool {
        let at = self.work.iter().position(|&(known, _)| known == work);
        let finished = at.map(|at| self.work.remove(at)).is_some();
        self.mark_start();

        finished
    }

    /// Работа `work` идёт (`on`) или нет; идущая сохраняет время начала.
    pub(crate) fn set(&mut self, work: BackgroundWork, on: bool) {
        match on {
            true if !self.has(work) => self.start(work),
            true => {}
            false => self.work.retain(|&(known, _)| known != work),
        }
        self.mark_start();
    }

    pub(crate) fn has(&self, work: BackgroundWork) -> bool {
        self.work.iter().any(|&(known, _)| known == work)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.work.is_empty()
    }

    /// Работа для строки статуса и сколько секунд она идёт.
    pub(crate) fn shown(&self) -> Option<(BackgroundWork, u64)> {
        let &(work, since) = self.work.first()?;

        Some((work, since.elapsed().as_secs()))
    }

    /// Сколько секунд идёт работа `work`.
    pub(crate) fn spent(&self, work: BackgroundWork) -> u64 {
        let since = self.work.iter().find(|&&(known, _)| known == work);

        since.map_or(0, |(_, since)| since.elapsed().as_secs())
    }

    /// Открывается файл: клавиши правки ждут его вкладку, а не правят прежнюю.
    pub(crate) fn opening(&self) -> bool {
        self.has(BackgroundWork::Opening)
    }

    /// Кадр вращающегося знака фоновой работы и время следующего кадра.
    pub(crate) fn spinner_frame(&self) -> Option<(usize, Instant)> {
        let since = self.since().filter(|_| !self.is_empty())?;
        let frame = (since.elapsed().as_millis() / SPIN.as_millis()) as u32;

        Some((frame as usize, since + SPIN * (frame + 1)))
    }
}

/// Сообщение о фоновой работе.
pub(crate) enum Work {
    /// Началась работа: её подпись стоит в строке статуса, пока не придёт её событие.
    Start(BackgroundWork),
    /// Работа идёт или нет.
    Set(BackgroundWork, bool),
}

impl Handles<Work> for Busy {
    fn handle(&mut self, message: Work, fx: &mut Effects) {
        match message {
            Work::Start(work) => self.start(work),
            Work::Set(work, on) => self.set(work, on),
        }
        fx.redraw();
    }
}

impl Component for Busy {
    fn name(&self) -> &'static str {
        "busy"
    }

    /// Смена кадра знака после нарисованного: знак вращается, пока идёт работа.
    fn next_deadline(&self) -> Option<Instant> {
        let since = self.since.filter(|_| !self.is_empty())?;
        let drawn = self.drawn_spinner_frame.map_or(0, |frame| frame + 1);

        Some(since + SPIN * drawn as u32)
    }

    fn on_deadline(&mut self, _: Instant, fx: &mut Effects) {
        self.drawn_spinner_frame = self.spinner_frame().map(|(frame, _)| frame);
        fx.redraw();
    }

    /// Идущая работа - чужая: её подписи снимают события фоновых потоков.
    fn reset_after_panic(&mut self, _: &mut Effects) {
        self.drawn_spinner_frame = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_work_keeps_its_own_start() {
        let mut busy = Busy::default();
        busy.start(BackgroundWork::Indexing);
        busy.work[0].1 -= std::time::Duration::from_secs(300);
        busy.set(BackgroundWork::Indexing, true);
        busy.start(BackgroundWork::Saving);
        assert_eq!(busy.spent(BackgroundWork::Indexing), 300);
        // Снятая и начатая заново индексация встаёт в конец с новым временем начала.
        busy.set(BackgroundWork::Indexing, false);
        busy.start(BackgroundWork::Indexing);
        assert_eq!(busy.shown(), Some((BackgroundWork::Saving, 0)));
        assert!(busy.finish(BackgroundWork::Saving));
        assert!(!busy.finish(BackgroundWork::Saving));
        assert_eq!(busy.shown(), Some((BackgroundWork::Indexing, 0)));
    }
}
