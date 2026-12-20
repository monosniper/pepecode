//! Поле ввода - один элемент на все места: место на холсте, отрисовка текста с выделением и
//! курсором, рамка по состоянию (`pc-field`: покой, наведение, фокус) и попадание указателя.
//! Поле само оставляет своё место в карте кадра с текстовым указателем.

use crate::draw::base::{Face, Rect};

/// Курсор поля - брусок шириной 2.
pub(crate) const CARET: f32 = 2.0;

/// Поле ввода для отрисовки: текст, курсор (`None` - поле не правится) и выделение, номера
/// символов.
#[derive(Clone, Copy)]
pub struct Input<'a> {
    pub text: &'a str,
    pub caret: Option<usize>,
    pub selection: Option<(usize, usize)>,
}

/// Рамка поля: скругление при масштабе 1 и цвет поверхности под полем (по нему - кольцо фокуса).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub radius: f32,
    pub under: u32,
}

/// Место поля на холсте.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldSpot {
    /// Где поле принимает указатель; у поля в рамке - сама рамка.
    pub rect: Rect,
    /// Левый край и ширина текста; текст стоит посередине `rect` по высоте.
    pub text: (f32, f32),
    pub face: Face,
    /// `None` - строка набора окошка без своей рамки.
    pub frame: Option<Frame>,
}

/// Граница символа `index` по границам `stops` разложенной строки; за концом - её конец.
pub(crate) fn stop(stops: &[f32], index: usize) -> f32 {
    stops
        .get(index)
        .or(stops.last())
        .copied()
        .unwrap_or_default()
}
