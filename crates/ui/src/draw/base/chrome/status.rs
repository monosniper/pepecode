//! Строка статуса: путь файла, счётчики замечаний, сообщение, фоновая работа, строка ввода,
//! пункты справа и позиция курсора.

use crate::draw::base::*;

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
