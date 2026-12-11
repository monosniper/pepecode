//! Фоновая работа: что идёт (подписи в строке статуса), с какого времени и кадр знака работы.

use crate::app::ask::{By, Never};
use std::time::{Duration, Instant};

use crate::app::{Fact, Fx, clock};
use crate::text::Phrase;
use msg::BackgroundWork;
use msg::BusyMsg;

pub(crate) mod msg;

/// Время одного кадра вращающегося знака работы.
const SPIN: Duration = Duration::from_millis(120);

#[derive(Debug, Default)]
pub(crate) struct Busy {
    /// Работа, которая идёт сейчас, время её начала и заказчик: первая показана в строке
    /// статуса.
    work: Vec<(BackgroundWork, Instant, By)>,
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
            self.since = Some(clock());
        }
    }

    pub(crate) fn spin_drawn(&mut self, frame: Option<usize>) {
        self.drawn_spinner_frame = frame;
    }

    /// Время, с которого идёт работа.
    pub(crate) fn since(&self) -> Option<Instant> {
        self.since
    }

    fn begin(&mut self, work: BackgroundWork, by: By) {
        self.work.push((work, clock(), by));
        self.mark_start();
    }

    /// Кончилась одна работа `work` заказчика `by`.
    fn end(&mut self, work: BackgroundWork, by: By) {
        let at = (self.work.iter()).position(|&(known, _, of)| known == work && of == by);
        if let Some(at) = at {
            self.work.remove(at);
        }
        self.mark_start();
    }

    /// Заказчик `part` сброшен: его работы гаснут; `true` - такие шли.
    fn drop_by(&mut self, part: crate::app::Part) -> bool {
        let before = self.work.len();
        (self.work).retain(|(_, _, by)| !by.is(part));
        self.mark_start();

        self.work.len() != before
    }

    /// Закончилась одна работа `work` любого заказчика (событие потока старого пути); `false` -
    /// такой не шло.
    pub(crate) fn finish(&mut self, work: BackgroundWork) -> bool {
        let at = self.work.iter().position(|&(known, ..)| known == work);
        let finished = at.map(|at| self.work.remove(at)).is_some();
        self.mark_start();

        finished
    }

    /// Работа `work` заказчика `by` идёт (`on`) или нет; идущая сохраняет время начала.
    fn set(&mut self, work: BackgroundWork, on: bool, by: By) {
        let known = |&(known, _, of): &(BackgroundWork, Instant, By)| known == work && of == by;
        match on {
            true if !self.work.iter().any(known) => self.begin(work, by),
            true => {}
            false => self.work.retain(|item| !known(item)),
        }
        self.mark_start();
    }

    pub(crate) fn has(&self, work: BackgroundWork) -> bool {
        self.work.iter().any(|&(known, ..)| known == work)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.work.is_empty()
    }

    /// Работа для строки статуса и сколько секунд она идёт.
    pub(crate) fn shown(&self) -> Option<(BackgroundWork, u64)> {
        let &(work, since, _) = self.work.first()?;

        Some((work, clock().saturating_duration_since(since).as_secs()))
    }

    /// Сколько секунд идёт работа `work`.
    pub(crate) fn spent(&self, work: BackgroundWork) -> u64 {
        let since = self.work.iter().find(|&&(known, ..)| known == work);

        since.map_or(0, |(_, since, _)| {
            clock().saturating_duration_since(*since).as_secs()
        })
    }

    /// Открывается файл: клавиши правки ждут его вкладку, а не правят прежнюю.
    pub(crate) fn opening(&self) -> bool {
        self.has(BackgroundWork::Opening)
    }

    /// Кадр вращающегося знака фоновой работы и время следующего кадра.
    pub(crate) fn spinner_frame(&self) -> Option<(usize, Instant)> {
        self.spinner_at(clock())
    }

    /// Кадр знака в момент `now` и время следующего кадра.
    fn spinner_at(&self, now: Instant) -> Option<(usize, Instant)> {
        let since = self.since().filter(|_| !self.is_empty())?;
        let frame = (now.saturating_duration_since(since).as_millis() / SPIN.as_millis()) as u32;

        Some((frame as usize, since + SPIN * (frame + 1)))
    }
}

impl Busy {
    fn receive(&mut self, message: BusyMsg, fx: &mut Fx<Busy>) {
        match message {
            BusyMsg::Begin { work, by } => self.begin(work, by),
            BusyMsg::End { work, by } => self.end(work, by),
            BusyMsg::Set { work, on, by } => self.set(work, on, by),
        }
        fx.redraw();
    }
}

/// Имя срока в трассе.
const SPIN_DEADLINE: &str = "кадр знака работы";

impl crate::app::Component for Busy {
    const PART: crate::app::Part = crate::app::Part::Busy;
    type Msg = BusyMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        self.receive(msg, fx);
    }

    /// Сброшенный заказчик: его работы гаснут.
    fn on_fact(&mut self, fact: &Fact, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        if let Fact::Reset(part) = fact
            && self.drop_by(*part)
        {
            fx.redraw();
        }
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    /// Смена кадра знака после нарисованного: знак вращается, пока идёт работа.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        let since = self.since.filter(|_| !self.is_empty())?;
        let drawn = self.drawn_spinner_frame.map_or(0, |frame| frame + 1);

        Some((since + SPIN * drawn as u32, SPIN_DEADLINE))
    }

    fn on_deadline(&mut self, now: Instant, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        self.drawn_spinner_frame = self.spinner_at(now).map(|(frame, _)| frame);
        fx.redraw();
    }

    /// Идущая работа - чужая: её подписи снимают заказчики и события фоновых потоков.
    fn reset_after_panic(&mut self) {
        self.drawn_spinner_frame = None;
    }
}

/// Кадры знака фоновой работы и время одного кадра.
const SPINNER: [char; 4] = ['|', '/', '-', '\\'];

impl Busy {
    /// Строки окна с шагами подготовки просмотра: пройденные, идущий `step` и предстоящие.
    pub(crate) fn steps(&self, step: usize) -> Vec<(String, String)> {
        let spent = self.spent(BackgroundWork::Viewing);
        let sign = SPINNER[self.spinner_frame().map_or(0, |(frame, _)| frame) % SPINNER.len()];
        let rows = crate::vcs::branch_review::STEPS
            .iter()
            .enumerate()
            .map(|(index, text)| match index.cmp(&step) {
                std::cmp::Ordering::Less => (format!("+ {text}"), String::new()),
                std::cmp::Ordering::Equal => (
                    format!("{sign} {text}…"),
                    Phrase::Seconds(&spent).to_string(),
                ),
                std::cmp::Ordering::Greater => (format!("  {text}"), String::new()),
            });

        rows.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    /// Работу снимает только её заказчик; снятая и начатая заново встаёт в конец.
    #[test]
    fn works_end_only_by_their_own_customer() {
        let steps = |h: &mut Harness| {
            let (servers, need) = (h.by(Part::Servers), h.by(Part::Need));
            let (indexing, saving) = (BackgroundWork::Indexing, BackgroundWork::Saving);
            let set = |on, by| BusyMsg::Set {
                work: indexing,
                on,
                by,
            };
            h.send(Part::Servers, set(true, servers));
            h.send(Part::Servers, set(true, servers));
            h.send(
                Part::Need,
                BusyMsg::Begin {
                    work: saving,
                    by: need,
                },
            );
            h.send(Part::Servers, set(false, servers));
            h.send(Part::Servers, set(true, servers));
            assert_eq!(h.view::<Busy>().shown().map(|(work, _)| work), Some(saving));
            h.send(
                Part::Servers,
                BusyMsg::End {
                    work: saving,
                    by: servers,
                },
            );
            assert_eq!(h.view::<Busy>().shown().map(|(work, _)| work), Some(saving));
            h.send(
                Part::Need,
                BusyMsg::End {
                    work: saving,
                    by: need,
                },
            );
            assert_eq!(
                h.view::<Busy>().shown().map(|(work, _)| work),
                Some(indexing)
            );
            h.send(Part::Servers, set(false, servers));
        };
        let h = scenario!(Busy, scene: |s: Scene| s, steps: steps);
        assert!(h.view::<Busy>().is_empty());
    }

    /// `Busy` упал на начале работы: знаков нет, работы идут, их `End` игнорируется.
    #[test]
    fn reset_after_panic_on_begin_keeps_the_works() {
        let fall = |h: &mut Harness| {
            let by = h.by(Part::Texts);
            h.panic_in(Part::Busy, Step::Msg("Begin"));
            h.send(
                Part::Texts,
                BusyMsg::Begin {
                    work: BackgroundWork::Opening,
                    by,
                },
            );
            let by = h.by(Part::Texts);
            h.send(
                Part::Texts,
                BusyMsg::End {
                    work: BackgroundWork::Opening,
                    by,
                },
            );
        };
        let h = scenario!(Busy, scene: |s: Scene| s, steps: fall);
        assert_eq!(h.view::<Busy>().shown(), None);
        h.copies_agree();
    }
}
