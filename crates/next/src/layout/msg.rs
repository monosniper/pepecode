use pepe_ui::picture::Picture;

#[derive(Debug)]
pub enum LayoutMsg {
    /// Прочитан значок приложения.
    Favicon(Picture),
}
