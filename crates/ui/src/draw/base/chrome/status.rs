//! Строка статуса: путь файла, счётчики замечаний, сообщение, фоновая работа, строка ввода,
//! пункты справа и позиция курсора.

use crate::draw::base::{kit, *};

/// Строка статуса для отрисовки.
#[derive(Clone, Copy)]
pub struct Status<'a> {
    /// Путь показанного файла от корня проекта.
    pub path: &'a str,
    /// Ошибки и предупреждения в показанном файле.
    pub problems: (usize, usize),
    /// Подпись строки ввода или запрос разрешения.
    pub text: &'a str,
    /// Сообщение и его вид.
    pub notice: Option<(&'a str, Tone)>,
    /// Сообщение нажимается: в карте попаданий - `Target::Notice` (`Button`).
    pub notice_link: bool,
    /// Фоновая работа: кольцо хода, подпись и проценты.
    pub job: Option<Job<'a>>,
    /// Строка ввода: стоит следом за `text`.
    pub input: Option<Input<'a>>,
    /// Пункты справа перед позицией: язык и сервер, кодировка, перевод строки, отступ.
    pub items: &'a [String],
    /// Номер пункта с кодировкой: кнопка без рамки (`Target::Encoding`).
    pub encoding: Option<usize>,
    /// Работает ли языковой сервер показанного файла: точка перед первым пунктом.
    pub served: bool,
    /// Позиция курсора или её замена у вкладки не с текстом.
    pub position: &'a str,
}

/// Вид сообщения в строке статуса (`pc-status-msg`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tone {
    #[default]
    Plain,
    /// Отказ и ошибка: цветом `error` со значком.
    Error,
    /// Сделанное: галочка цветом `success`.
    Done,
}

/// Фоновая работа в строке статуса.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Job<'a> {
    pub label: &'a str,
    /// Сделанная доля в процентах; без неё кольцо вращается.
    pub percent: Option<u64>,
    /// Кадр вращения кольца без процентов.
    pub turn: usize,
}

impl Status<'_> {
    /// Отступ текста от краёв.
    pub const LEFT: f32 = 12.0;
    /// Промежуток между пунктами.
    pub const GAP: f32 = 12.0;
    /// Поле подложки нажимаемого пункта справа от его текста.
    pub const ITEM_PAD: f32 = 6.0;
    /// Высота этой подложки.
    pub const ITEM: f32 = INLINE;
}

impl Painter {
    /// Рисует строку статуса во всю ширину окна: слева путь файла, счётчики замечаний и
    /// сообщение (при строке ввода - её подпись и поле), справа пункты и позиция курсора.
    pub fn status(&mut self, canvas: &mut Canvas, scale: f32, status: &Status) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let top = Face::Caption.centered(0, height, scale);
        let icon_top = Size::S16.top(0, height, scale);
        let (pad, gap) = (Status::LEFT * scale, Status::GAP * scale);
        let mut left = pad;
        if !status.path.is_empty() {
            left += self.write(
                canvas,
                scale,
                Face::Caption,
                status.path,
                (left, top),
                theme.dim,
            );
            left += gap;
        }
        let (errors, warnings) = status.problems;
        let counters = [
            (errors, Icon::Error, theme.error),
            (warnings, Icon::Warning, theme.warning),
        ];
        for (count, sign, color) in counters.into_iter().filter(|counter| counter.0 > 0) {
            self.icons
                .draw(canvas, scale, sign, Size::S16, (left, icon_top), color);
            left += Size::S16.width(scale) + 4.0 * scale;
            let count = count.to_string();
            left += self.write(
                canvas,
                scale,
                Face::Caption,
                count,
                (left, top),
                theme.muted,
            );
            left += gap;
        }
        if let Some((text, tone)) = status.notice {
            let start = left;
            let (sign, color, ink) = match tone {
                Tone::Plain => (None, theme.muted, theme.muted),
                Tone::Error => (Some(Icon::Error), theme.error, theme.error),
                Tone::Done => (Some(Icon::Check), theme.success, theme.muted),
            };
            if let Some(sign) = sign {
                self.icons
                    .draw(canvas, scale, sign, Size::S16, (left, icon_top), color);
                left += Size::S16.width(scale) + 6.0 * scale;
            }
            left += self.write(canvas, scale, Face::Caption, text, (left, top), ink);
            if status.notice_link {
                let place = Rect {
                    left: start,
                    top: 0,
                    width: left - start,
                    height,
                };
                self.hit(canvas, place, Target::Notice, kit::Role::Button);
            }
            left += gap;
        }
        if let Some(job) = status.job {
            // Кольцо хода 12: дорожка `fill-active`, сделанное - `ink-muted`; без процентов
            // вращается четверть кольца.
            let (radius, thick) = (5.0 * scale, 1.5 * scale);
            let center = (left + 6.0 * scale, height as f32 / 2.0);
            let track = on_frame(&theme, FILL_ACTIVE);
            canvas.ring(center, (radius, thick), (0.0, 1.0), track);
            let (from, sweep) = match job.percent {
                Some(percent) => (0.0, percent.min(100) as f32 / 100.0),
                None => ((job.turn % 12) as f32 / 12.0, 0.25),
            };
            canvas.ring(center, (radius, thick), (from, sweep), theme.muted);
            left += 12.0 * scale + 6.0 * scale;
            left += self.write(
                canvas,
                scale,
                Face::Caption,
                job.label,
                (left, top),
                theme.muted,
            );
            if let Some(percent) = job.percent {
                let mono = Face::Small.centered(0, height, scale);
                let at = (left + 4.0 * scale, mono);
                left += 4.0 * scale
                    + self.write(
                        canvas,
                        scale,
                        Face::Small,
                        format!("{percent}%"),
                        at,
                        theme.muted,
                    );
            }
            left += gap;
        }
        self.write(
            canvas,
            scale,
            Face::Caption,
            status.text,
            (left, top),
            theme.muted,
        );
        let mut right = width as f32 - pad;
        right -= self.measure(Face::Caption, status.position, scale);
        self.write(
            canvas,
            scale,
            Face::Caption,
            status.position,
            (right, top),
            theme.accent,
        );
        for (index, item) in status.items.iter().enumerate().rev() {
            let width = self.measure(Face::Caption, item, scale);
            right -= gap + width;
            let mut color = theme.muted;
            if status.encoding == Some(index) {
                let inline = size(Status::ITEM, scale);
                let ghost = kit::Ghost {
                    rect: Rect {
                        left: right - Status::ITEM_PAD * scale,
                        top: (height as i32 - inline as i32) / 2,
                        width: width + 2.0 * Status::ITEM_PAD * scale,
                        height: inline,
                    },
                    radius: 4.0,
                    surface: theme.chrome,
                    target: Target::Encoding,
                    role: kit::Role::Button,
                    disabled: false,
                };
                color = self.ghost(canvas, scale, ghost, false, theme.muted);
            }
            self.write(canvas, scale, Face::Caption, item, (right, top), color);
            // Работающий языковой сервер - зелёная точка перед первым пунктом.
            if index == 0 && status.served {
                let side = size(6.0, scale);
                let dot = right - 6.0 * scale - side as f32;
                let dot_top = (height as i32 - side as i32) / 2;
                canvas.round(
                    (dot, dot + side as f32),
                    dot_top,
                    side,
                    side as f32,
                    theme.success,
                );
            }
        }
        if let Some(input) = status.input {
            let spot = self.status_spot(width, scale, status);
            let look = kit::FieldState {
                id: 0,
                focus: true,
                error: false,
            };
            self.input_field(canvas, scale, spot, input, look);
        }
    }

    /// Поле ввода строки статуса шириной `width` на месте сообщения, после подписи
    /// `status.text` и до пунктов справа (`size-inline-control`, утоплено, в рамке).
    fn status_spot(&mut self, width: usize, scale: f32, status: &Status) -> FieldSpot {
        let (gap, pad) = (Status::GAP * scale, FIELD_PAD * scale);
        let left =
            Status::LEFT * scale + self.measure(Face::Caption, status.text, scale) + 2.0 * pad;
        let items = (status.items.iter())
            .map(|item| self.measure(Face::Caption, item, scale) + gap)
            .sum::<f32>();
        let position = self.measure(Face::Caption, status.position, scale);
        let right = width as f32 - Status::LEFT * scale - position - items - gap - pad;
        let room = (right - left).max(1.0);
        let (height, inline) = (size(STATUS, scale), size(INLINE, scale));

        FieldSpot {
            rect: Rect {
                left: left - pad,
                top: (height as i32 - inline as i32) / 2,
                width: room + 2.0 * pad,
                height: inline,
            },
            text: (left, room),
            face: Face::Mono,
            frame: Some(kit::Frame {
                radius: 4.0,
                under: self.theme.chrome,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::base::tests::whole;

    const WIDTH: usize = 400;

    #[test]
    fn status_field_of_the_pen_stands_where_the_painter_puts_it() {
        let mut painter = Painter::new();
        let fonts = crate::draw::Fonts::new();
        for ui in [1.0, 1.25, 1.5, 2.0] {
            for (label, width) in [
                ("Имя: ", WIDTH),
                ("Ссылка на запрос (Ctrl+V): ", 900),
                ("", 30),
            ] {
                let status = Status {
                    path: "",
                    problems: (0, 0),
                    text: label,
                    notice: None,
                    notice_link: false,
                    job: None,
                    input: None,
                    items: &[],
                    encoding: None,
                    served: false,
                    position: "",
                };
                let look = crate::draw::Look {
                    scale: crate::draw::Scale { ui, code: 1.0 },
                    ..crate::draw::USUAL.clone()
                };
                let own = crate::draw::pen::status_field((&look, &fonts), width, label);
                assert_eq!(own, painter.status_spot(width, ui, &status), "{label} {ui}");
            }
        }
    }

    #[test]
    fn status_line_field_shows_the_selection_and_follows_the_caret() {
        let mut painter = Painter::new();
        let text = "a".repeat(200);
        let input = Input {
            text: &text,
            caret: Some(200),
            selection: Some((190, 200)),
        };
        let items = ["ищу…".to_owned()];
        let status = Status {
            path: "",
            problems: (0, 0),
            text: "Имя: ",
            notice: None,
            notice_link: false,
            job: None,
            input: Some(input),
            items: &items,
            encoding: None,
            served: false,
            position: "",
        };
        let mut pixels = vec![0; WIDTH * 24];
        painter.status(&mut whole(&mut pixels, WIDTH), 1.0, &status);
        let spot = painter.status_spot(WIDTH, 1.0, &status);
        let (left, room) = spot.text;
        // Внутри рамки: курсор того же цвета, что и рамка в фокусе.
        let inner = spot.rect.left as usize + 2..spot.rect.right() as usize - 2;
        let columns = |color| {
            let mut columns: Vec<usize> = (pixels.iter().enumerate())
                .filter(|&(at, &pixel)| {
                    pixel == color
                        && inner.contains(&(at % WIDTH))
                        && (6..18).contains(&(at / WIDTH))
                })
                .map(|(at, _)| at % WIDTH)
                .collect();
            columns.sort_unstable();
            columns.dedup();
            columns
        };
        let caret = columns(painter.theme.cursor);
        // Курсор в конце длинного текста - у правого края поля.
        assert!(
            caret.len() == 2
                && caret[0] as f32 >= left + room - 4.0
                && caret[1] as f32 <= left + room
        );
        assert_eq!(
            painter.field_hit(1.0, spot, input, (f64::from(left + room), 12.0)),
            Some(200)
        );
        assert!(
            *caret.last().unwrap() < WIDTH - painter.measure(Face::Caption, "ищу…", 1.0) as usize
        );
        assert!(!columns(painter.theme.selection).is_empty());
    }
}
