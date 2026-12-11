//! Прокрутка текста: доезды вдоль и вбок, текст, который они листают, колесо и тачпад над
//! текстом, видимость и угасание полосы прокрутки.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::{Command, Editor};

use super::Texts;
use super::msg::CaretCause;
use crate::app::{Cx, Fx};
use crate::editor::scroll::WheelInput;

impl Texts {
    /// Текст `path`, показанный в одной из панелей, сдвигается вбок на `columns` символов: не
    /// левее начала строк и не правее конца самой длинной строки при ширине его области.
    pub(super) fn slide(&mut self, path: &Path, columns: f64, cx: &mut Cx, fx: &mut Fx<Self>) {
        let shown = self.shown.as_deref() == Some(path);
        let pane = match shown {
            true => Some(cx.geometry.pane.0),
            false => cx
                .geometry
                .pane
                .1
                .filter(|_| self.other.as_deref() == Some(path)),
        };
        let Some(pane) = pane.filter(|_| cx.screen.width > 0) else {
            return;
        };
        let scale = cx.geometry.scale as f32;
        let cell = cx.measure.cell_width(scale);
        let Some(editor) = self.get_mut(path) else {
            return;
        };
        let width = (pane.right() - pane.left) as usize;
        let visible = crate::paint::text_columns(width, scale, cell, editor);
        let longest = editor.buffer().longest_line() as f64;
        let shift = crate::editor::commands::slide(columns, editor.left(), longest - visible);
        if !editor.apply(Command::Shift(shift)) {
            return;
        }
        if shown {
            self.tell_caret(CaretCause::Scroll, cx, fx);
        }
        fx.redraw();
    }

    /// Время последней прокрутки; `None` - полоса прокрутки погасла.
    pub(crate) fn scrolled(&self) -> Option<Instant> {
        self.scrolled
    }

    /// Идёт доезд прокрутки текста.
    pub(crate) fn gliding(&self) -> bool {
        self.scroller.is_animating() || self.horizontal_scroller.is_animating()
    }

    /// Доезды прокрутки листают показанный текст другой панели `rolled` (`None` - текст с
    /// клавишами); доезд, начатый в другом тексте, прерывается.
    pub(crate) fn set_scroll_target(&mut self, rolled: Option<&Path>) {
        if self.scroll_target.as_deref() != rolled {
            self.scroller.stop();
            self.horizontal_scroller.stop();
            self.scroll_target = rolled.map(Path::to_owned);
        }
    }

    /// Текст, который листают доезды: показанный другой панели или с клавишами.
    pub(crate) fn rolled(&mut self) -> Option<PathBuf> {
        // Доезды листают текст, который начали листать; его панель закрылась - доезды стоят.
        if self.scroll_target.is_some() && self.scroll_target != self.other {
            self.set_scroll_target(None);
        }

        self.scroll_target.clone().or(self.shown.clone())
    }

    /// Шаг доездов прокрутки к `now`: вбок на столько колонок, сколько даёт `slide` (`room` -
    /// сколько колонок текста `rolled` за краем), вниз - по строкам. Затем время прокрутки
    /// показанного текста для полосы: она видна, пока её держит указатель (`held`), и гаснет
    /// через `BAR_HOLD`; `alpha` - непрозрачность полосы при этом времени.
    pub(crate) fn glide(
        &mut self,
        now: Instant,
        (rolled, room): (Option<&Path>, Option<f64>),
        (held, text): (bool, bool),
        alpha: impl Fn(bool, Option<Duration>) -> u32,
    ) {
        let mut editor = rolled.and_then(|rolled| {
            (self.list.iter_mut()).find(|editor| editor.buffer().path() == rolled)
        });
        self.horizontal_scroller.animate(now, |columns| {
            let (Some(editor), Some(room)) = (editor.as_deref_mut(), room) else {
                return false;
            };
            let shift = crate::editor::commands::slide(columns, editor.left(), room);

            editor.apply(Command::Shift(shift))
        });
        self.scroller.animate(now, |lines| {
            (editor.as_deref_mut()).is_some_and(|editor| editor.apply(Command::Scroll(lines)))
        });
        let top = self.shown().map(Editor::top);
        if let Some(top) = top
            && std::mem::replace(&mut self.seen_top, top) != top
        {
            self.scrolled = Some(now);
        }
        if top.is_none() || alpha(held, self.scrolled.map(|at| now - at)) == 0 {
            self.scrolled = None;
        }
        // Полоса начинает гаснуть через `BAR_HOLD` после прокрутки, если её не держит указатель;
        // кадры угасания просит сам кадр.
        self.fade_due = (self.scrolled)
            .filter(|_| text && !held)
            .map(|at| at + crate::app::frame::BAR_HOLD)
            .filter(|&at| at > now);
    }

    /// Текст доезжает на `shift` строк, начиная с `now`.
    pub(crate) fn glide_by(&mut self, shift: f64, now: Instant) {
        self.scroller.push(shift, now);
    }

    /// Колесо мыши над текстом: `along` строк вдоль, `across` вбок; с `sideways` (Shift) всё
    /// вбок. `true` - текст поехал.
    pub(crate) fn wheel_lines(
        &mut self,
        across: f32,
        along: f32,
        sideways: bool,
        now: Instant,
    ) -> bool {
        let lines = crate::editor::scroll::WHEEL_LINES;
        let (across, along) = match sideways {
            true => (across + along, 0.0),
            false => (across, along),
        };
        if along != 0.0 {
            self.glide_by(-f64::from(along) * lines, now);
        }
        if across != 0.0 {
            self.glide_across(-f64::from(across) * lines, now);
        }

        along != 0.0 || across != 0.0
    }

    /// Текст доезжает вбок на `shift` колонок, начиная с `now`.
    pub(crate) fn glide_across(&mut self, shift: f64, now: Instant) {
        self.horizontal_scroller.push(shift, now);
    }

    /// Доезд текста останавливается.
    pub(crate) fn stop_glide(&mut self) {
        self.scroller.stop();
    }

    /// Доезд текста вбок останавливается.
    pub(crate) fn stop_glide_across(&mut self) {
        self.horizontal_scroller.stop();
    }

    /// Полосу прокрутки тронули к `now`: она видна и угасает от этого времени.
    pub(crate) fn bar_touched(&mut self, now: Instant) {
        self.scrolled = Some(now);
    }

    /// Пальцы на тачпаде над текстом `path` к `now`; `true` - текст сдвинулся.
    pub(crate) fn wheel_text(&mut self, path: &Path, wheel: WheelInput, now: Instant) -> bool {
        let Some(editor) = (self.list.iter_mut()).find(|editor| editor.buffer().path() == path)
        else {
            return false;
        };
        let scroll = |lines| editor.apply(Command::Scroll(lines));

        self.scroller.feed(wheel, now, scroll)
    }
}
