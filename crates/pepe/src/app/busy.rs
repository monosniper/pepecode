//! Фоновая работа: что идёт (подписи в строке статуса), с какого времени и кадр знака работы.

use std::time::Instant;

use super::Work;

#[derive(Default)]
pub(super) struct Busy {
    /// Работа, которая идёт сейчас: первая показана в строке статуса.
    pub(super) work: Vec<Work>,
    /// С какого времени идёт работа.
    pub(super) since: Option<Instant>,
    /// Нарисованный кадр знака работы.
    pub(super) spun: Option<usize>,
}
