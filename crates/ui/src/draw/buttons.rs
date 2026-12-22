//! Кнопки и переключатели частей окна: что сработает при нажатии.

/// Пункт пустого редактора проекта: действие его сочетания.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyItem {
    /// Найти файл.
    File,
    /// Поиск по проекту.
    Grep,
}

/// Кнопка окошка поиска по файлу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindButton {
    /// К предыдущему найденному.
    Previous,
    /// К следующему найденному.
    Next,
    Close,
    /// Открыть или скрыть строку замены.
    Expand,
    /// Заменить выделенное вхождение и перейти к следующему.
    Replace,
    /// Заменить все вхождения: в файле или в отмеченных файлах проекта.
    ReplaceAll,
}

/// Переключатель поиска.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchToggle {
    /// Учитывать регистр.
    Case,
    /// Только целое слово.
    Word,
    /// Регулярное выражение.
    Regex,
}

/// Кнопка масштаба картинки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomButton {
    /// Мельче.
    Out,
    /// Вписать или 100%.
    Toggle,
    /// Крупнее.
    In,
    /// Вписать.
    Fit,
}

/// Кнопка полосы над просмотром.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarButton {
    /// Открыть во внешнем плеере.
    Player,
}
