//! Страницы PDF на месте текста вкладки: листы на `inset` с чертой вокруг, справа полоса
//! миниатюр с номерами.

use std::{collections::HashMap, sync::Arc};

use crate::picture::Picture;

/// Страницы PDF для отрисовки.
pub struct PdfPages<'a> {
    /// Верх и высота каждой страницы в пикселях.
    pub placed: &'a [(usize, usize)],
    /// Нарисованные страницы: ширина, в которую нарисована, и картинка.
    pub drawn: &'a HashMap<usize, (usize, Arc<Picture>)>,
    /// Левый край и ширина страниц.
    pub left: usize,
    pub width: usize,
    /// Прокрутка в пикселях.
    pub top: f64,
}

/// Полоса миниатюр PDF для отрисовки.
pub struct PdfStrip<'a> {
    /// Верх и высота каждой миниатюры в пикселях.
    pub placed: &'a [(usize, usize)],
    pub thumbs: &'a HashMap<usize, Arc<Picture>>,
    /// Левый край полосы, ширина миниатюр и отступ до них.
    pub left: usize,
    pub width: usize,
    pub pad: usize,
    /// Прокрутка в пикселях.
    pub top: f64,
    pub current: usize,
}
