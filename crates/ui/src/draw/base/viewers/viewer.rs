//! Общие части вкладок просмотра: полоса над просмотром (имя, сведения, кнопки), пилюля
//! сведений в углу и надпись посреди просмотра (нетекстовый файл, ход и ошибки загрузки).

use crate::draw::base::kit::{BarButton, Icon};

/// Высота полосы над просмотром (`size-head`).
pub(crate) const VIEW_BAR: f32 = 36.0;
/// Поля полосы слева и справа, промежуток между её пунктами.
pub(crate) const BAR_LEFT: f32 = 12.0;
pub(crate) const BAR_RIGHT: f32 = 6.0;
pub(crate) const BAR_GAP: f32 = 4.0;
/// Высота кнопки полосы (`pc-btn-sm`).
pub(crate) const BUTTON: f32 = 24.0;
/// Пилюля сведений: отступ от угла просмотра.
pub(crate) const PILL_AT: f32 = 12.0;
/// Надпись посреди просмотра: промежутки до заголовка и до пояснения.
pub(crate) const BADGE_GAP: f32 = 12.0;
pub(crate) const DETAIL_GAP: f32 = 4.0;

/// Полоса над просмотром: имя файла, сведения через точку, подпись справа и кнопки
/// (значок и подпись).
pub struct ViewBar<'a> {
    pub name: &'a str,
    pub details: &'a [&'a str],
    pub aside: &'a str,
    pub actions: &'a [(BarButton, Icon, &'a str)],
}

/// Надпись посреди просмотра: значок, ошибка ли это, заголовок и пояснение.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub sign: Icon,
    pub error: bool,
    pub title: String,
    pub detail: String,
}
