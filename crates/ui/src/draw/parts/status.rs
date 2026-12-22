//! Строка статуса: путь файла, счётчики замечаний, сообщение, фоновая работа, пункты справа и
//! позиция курсора; строка ввода на её месте - подпись и поле.

use super::{FieldState, Painter};
use crate::draw::{Face, FieldLayout, InputView, parts::field::INLINE_FIELD_HEIGHT};

impl Painter<'_> {
    /// Поле строки ввода в строке статуса шириной `width` после подписи `label`
    /// (`size-inline-control`, утоплено, в рамке).
    pub fn status_field(&self, width: usize, label: &str) -> FieldLayout {
        super::status_field((self.style, self.fonts), width, label)
    }

    /// Строка статуса `width` на `height` с подписью `label` и полем `input` в фокусе; `hovered` -
    /// поле под указателем.
    pub fn status_prompt(
        &mut self,
        (width, height): (usize, usize),
        label: &str,
        input: InputView,
        hovered: bool,
    ) {
        let theme = &self.style.theme;
        let (chrome, muted) = (theme.chrome, theme.muted);
        self.out.fill((0.0, width as f32), 0, height, chrome);
        let top = self.style.scale.centered(Face::Caption, 0, height);
        self.write(
            Face::Caption,
            label,
            (self.scaled(Status::LEFT), top),
            muted,
        );
        let style = FieldState {
            focus: true,
            hovered,
            is_error: false,
        };
        self.field(self.status_field(width, label), input, style);
    }
}

/// Высота строки статуса при масштабе 1 (`size-statusbar`).
pub const STATUS_BAR_HEIGHT: f32 = 24.0;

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
    /// Сообщение нажимается как кнопка.
    pub notice_link: bool,
    /// Фоновая работа: кольцо хода, подпись и проценты.
    pub job: Option<WorkView<'a>>,
    /// Строка ввода: стоит следом за `text`.
    pub input: Option<InputView<'a>>,
    /// Пункты справа перед позицией: язык и сервер, кодировка, перевод строки, отступ.
    pub items: &'a [String],
    /// Номер пункта с кодировкой: кнопка без рамки.
    pub encoding: Option<usize>,
    /// Работает ли языковой сервер показанного файла: точка перед первым пунктом.
    pub server_running: bool,
    /// Позиция курсора или её замена у вкладки не с текстом.
    pub position: &'a str,
}

/// Вид сообщения в строке статуса (`pc-status-msg`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tone {
    #[default]
    Plain,
    /// Отказ и ошибка: цветом `is_error` со значком.
    Error,
    /// Сделанное: галочка цветом `success`.
    Done,
}

/// Фоновая работа в строке статуса.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkView<'a> {
    pub label: &'a str,
    /// Сделанная доля в процентах; без неё кольцо вращается.
    pub percent: Option<u64>,
    /// Кадр вращения кольца без процентов.
    pub spinner_frame: usize,
}

impl Status<'_> {
    /// Отступ текста от краёв.
    pub const LEFT: f32 = 12.0;
    /// Промежуток между пунктами.
    pub const GAP: f32 = 12.0;
    /// Поле подложки нажимаемого пункта справа от его текста.
    pub const ITEM_PAD: f32 = 6.0;
    /// Высота этой подложки.
    pub const ITEM: f32 = INLINE_FIELD_HEIGHT;
}
