//! Буфер обмена (служба): запись и чтение буфера ОС по вопросу, метка копии строк курсоров.

use std::time::Instant;

use crate::app::ask::Asker;
use crate::app::{Component, Cx, Fact, Fx, Layers, Part};
use crate::infra::clipboard::Clipboard;
use msg::{BoardAnswer, BoardMsg};

pub(crate) mod msg;
mod view;

/// Имя потока чтения в трассе.
const READ_THREAD: &str = "чтение буфера";

#[derive(Debug, Default)]
pub(crate) struct Board {
    clipboard: Clipboard,
    /// Вопрос о вставке ждёт потока чтения: чтения идут по одному.
    asked: Option<Asker<Board>>,
    /// Строки курсоров, скопированные без выделения: такой же текст вставляется целыми
    /// строками над строкой курсора.
    line_copy: Option<String>,
}

impl Board {
    /// Текст в буфер; пока идёт чтение - отказ: запись встала бы за ним в очередь, а
    /// вырезание стёрло бы текст раньше записи.
    fn copy(&mut self, text: String, lines: bool, asker: Asker<Board>, fx: &mut Fx<Self>) {
        if self.asked.is_some() {
            return fx.answer(asker, BoardAnswer::Refused);
        }
        self.line_copy = lines.then(|| text.clone());
        self.clipboard.copy(text);
        fx.answer(asker, BoardAnswer::Copied);
    }

    /// Чтение буфера потоком; пока идёт прежнее - отказ.
    fn paste(&mut self, asker: Asker<Board>, fx: &mut Fx<Self>) {
        if self.asked.is_some() {
            return fx.answer(asker, BoardAnswer::Refused);
        }
        self.asked = Some(asker);
        let reader = self.clipboard.reader();
        let lost = BoardMsg::Got(Err(READ_THREAD.into()));
        fx.background(READ_THREAD, move || BoardMsg::Got(reader.read()), lost);
    }

    /// Поток чтения ответил: ждущему - текст или отказ; ждущего нет (сброшен) - отброшено.
    fn got(&mut self, pasted: Result<Option<String>, String>, fx: &mut Fx<Self>) {
        let Some(asker) = self.asked.take() else {
            return;
        };
        match pasted {
            Ok(text) => {
                let line = text.is_some() && text == self.line_copy;
                fx.answer(asker, BoardAnswer::Pasted { text, line });
            }
            Err(error) => {
                log!("буфер обмена не прочитан: {error}");
                fx.answer(asker, BoardAnswer::Refused);
            }
        }
    }
}

impl Component for Board {
    const PART: Part = Part::Board;
    type Msg = BoardMsg;
    type Answer = BoardAnswer;

    fn handle(&mut self, msg: Self::Msg, _: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            BoardMsg::Copy { text, lines, asker } => self.copy(text, lines, asker, fx),
            BoardMsg::Paste { asker } => self.paste(asker, fx),
            BoardMsg::Got(pasted) => self.got(pasted, fx),
        }
    }

    /// Сброшенный спрашивающий: его вопрос о вставке забыт, ответ потока отбрасывается.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, _: &mut Fx<Self>) {
        if let Fact::Reset(part) = fact
            && (self.asked.as_ref()).is_some_and(|asker| asker.is_from(*part))
        {
            self.asked = None;
        }
    }

    fn layers(&self) -> Layers {
        Layers::default()
    }

    fn waits_on(&self, _: Part) -> bool {
        false
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: Instant, _: &mut Cx, _: &mut Fx<Self>) {}

    /// Вопрос о вставке забыт (спрашивающий забудет свой билет на `Reset(Board)`); буфер и
    /// метка копии строк остаются.
    fn reset_after_panic(&mut self) {
        self.asked = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::harness::{Harness, Scene, Step, scenario};

    /// `Board` упал на ответе потока чтения: вопрос о вставке забыт, буфер цел, вставка не
    /// встала, а следующая идёт.
    #[test]
    fn reset_after_panic_on_got_forgets_the_paste_and_keeps_the_buffer() {
        let scene = |s: Scene| {
            (s.project(&[("a.txt", "текст")]))
                .open("a.txt")
                .clipboard("буфер")
        };
        let fall = |h: &mut Harness| {
            h.key("Ctrl+V");
            h.panic_in(Part::Board, Step::Msg("Got"));
            h.run(Part::Board, READ_THREAD);
            h.key("Ctrl+V");
            h.run(Part::Board, READ_THREAD);
        };
        let h = scenario!(Board, scene: scene, steps: fall);
        assert!(!h.view::<Board>().busy());
        assert_eq!(h.view::<Board>().text(), Some("буфер"));
        let texts = h.view::<crate::editor::Texts>();
        let text = texts
            .iter()
            .next()
            .map(|editor| editor.buffer().snapshot().text());
        assert_eq!(text.as_deref(), Some("буфертекст"));
        h.copies_agree();
    }
}
