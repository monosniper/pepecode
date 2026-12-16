use pepe_ui::picture::Picture;

#[derive(Debug)]
pub enum LayoutMsg {
    /// Прочитан значок приложения.
    Favicon(Picture),
    /// Показанная панель файлов прячется в полоску, спрятанная возвращается прежней ширины.
    FlipPanel,
    /// Спрятанная панель файлов возвращается прежней ширины.
    ShowPanel,
}
