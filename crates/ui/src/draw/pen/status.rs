//! Строка ввода на месте строки статуса: подпись и поле.

use super::{FieldLook, Pen};
use crate::{
    draw::Face,
    draw::base::{FieldSpot, Input, Status},
};

impl Pen<'_> {
    /// Поле строки ввода в строке статуса шириной `width` после подписи `label`
    /// (`size-inline-control`, утоплено, в рамке).
    pub fn status_field(&self, width: usize, label: &str) -> FieldSpot {
        super::status_field((self.look, self.fonts), width, label)
    }

    /// Строка статуса `width` на `height` с подписью `label` и полем `input` в фокусе; `lit` -
    /// поле под указателем.
    pub fn status_prompt(
        &mut self,
        (width, height): (usize, usize),
        label: &str,
        input: Input,
        lit: bool,
    ) {
        let theme = &self.look.theme;
        let (chrome, muted) = (theme.chrome, theme.muted);
        self.out.fill((0.0, width as f32), 0, height, chrome);
        let top = self.look.scale.centered(Face::Caption, 0, height);
        self.write(Face::Caption, label, (self.ui(Status::LEFT), top), muted);
        let look = FieldLook {
            focus: true,
            lit,
            error: false,
        };
        self.field(self.status_field(width, label), input, look);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{SIZE, same};
    use super::*;
    use crate::draw::base::Target;

    #[test]
    fn prompt_is_drawn_as_by_the_painter() {
        let label = "Claude: ";
        let inputs = [
            Input {
                text: "",
                caret: Some(0),
                selection: None,
            },
            Input {
                text: "сделай так, чтобы всё работало, и объясни, почему раньше не работало",
                caret: Some(9),
                selection: Some((3, 9)),
            },
        ];
        for (input, lit) in inputs.into_iter().zip([false, true]) {
            same(
                |painter, canvas, ui| {
                    if lit {
                        painter.hover(Target::Field(0));
                    }
                    let status = Status {
                        path: "",
                        problems: (0, 0),
                        text: label,
                        notice: None,
                        notice_link: false,
                        job: None,
                        input: Some(input),
                        items: &[],
                        encoding: None,
                        served: false,
                        position: "",
                    };
                    painter.status(canvas, ui, &status);
                },
                |pen| pen.status_prompt(SIZE, label, input, lit),
            );
        }
    }
}
