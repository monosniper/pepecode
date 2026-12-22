use pepe_ui::picture::Picture;

#[derive(Debug)]
pub enum LayoutMsg {
    Favicon(Picture),
    /// Свернуть панель файлов или вернуть свёрнутую с прежней шириной.
    TogglePanel,
    /// Вернуть свёрнутую панель файлов с прежней шириной.
    ExpandPanel,
    /// Свернуть панель файлов: так было в прошлом сеансе.
    CollapsePanel,
    /// Восстановить долю левой панели редактора из прошлого сеанса.
    SetLeftShare(f32),
}
