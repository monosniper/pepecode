//! Выделение в предпросмотре Markdown мышью и его копирование: протяжка, двойной щелчок -
//! слово, тройной - абзац; щелчок по ссылке без протяжки открывает её.

use std::{path::PathBuf, time::Instant};

use crate::editor::pointer::Clicks;
use crate::paint::MarkdownSpot;
use crate::viewers::Viewers;

/// Выделение предпросмотра справа.
#[derive(Debug, Default)]
pub(crate) struct Selection {
    /// Файл, в предпросмотре которого выделено, начало и конец выделения.
    range: Option<(PathBuf, MarkdownSpot, MarkdownSpot)>,
    /// Ctrl+C копирует выделенное в предпросмотре: последнее нажатие было в нём.
    focused: bool,
    dragging: bool,
    /// Адрес ссылки под нажатием: отпускание без протяжки открывает её.
    link: Option<String>,
    clicks: Clicks<MarkdownSpot>,
}

impl Viewers {
    /// Выделение в предпросмотре: файл, начало и конец.
    pub(crate) fn preview_range(&self) -> Option<&(PathBuf, MarkdownSpot, MarkdownSpot)> {
        self.selection.range.as_ref()
    }

    /// Нажатие в предпросмотре на месте `spot`: которое подряд.
    pub(crate) fn preview_clicks(&mut self, spot: MarkdownSpot, now: Instant) -> usize {
        self.selection.clicks.press(now, spot)
    }

    /// Выделено от `from` до `to` в предпросмотре файла `path` нажатием номер `clicks` подряд;
    /// `link` - адрес ссылки под нажатием.
    pub(crate) fn preview_select(
        &mut self,
        (path, from, to): (PathBuf, MarkdownSpot, MarkdownSpot),
        clicks: usize,
        link: Option<String>,
    ) {
        let selection = &mut self.selection;
        selection.range = Some((path, from, to));
        selection.focused = true;
        selection.dragging = clicks == 1;
        selection.link = link.filter(|_| clicks == 1);
    }

    /// Идёт протяжка в предпросмотре.
    pub(crate) fn preview_dragging(&self) -> bool {
        self.selection.dragging
    }

    /// Конец выделения - к `spot`, ссылка под нажатием уже не откроется; `true` - сдвинулся.
    pub(crate) fn preview_drag_to(&mut self, spot: MarkdownSpot) -> bool {
        let selection = &mut self.selection;
        let Some((_, from, to)) = &mut selection.range else {
            return false;
        };
        if *to == spot {
            return false;
        }
        *to = spot;
        if *from != spot {
            selection.link = None;
        }

        true
    }

    /// Нажатие мимо предпросмотра: выделение снимается; `true` - оно было.
    pub(crate) fn preview_leave(&mut self) -> bool {
        self.selection.focused = false;

        self.selection.range.take().is_some()
    }

    /// Последнее нажатие было в предпросмотре: Ctrl+C - его.
    pub(crate) fn preview_focused(&self) -> bool {
        self.selection.focused
    }

    /// Протяжка кончилась: адрес ссылки, нажатой без протяжки.
    pub(crate) fn preview_released(&mut self) -> Option<String> {
        let selection = &mut self.selection;

        std::mem::take(&mut selection.dragging)
            .then(|| selection.link.take())
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use winit::dpi::PhysicalPosition;

    use crate::app::{App, tests::with_tab};
    use crate::editor::layout::Screen;
    use crate::infra::clipboard::{Clipboard, Request};
    use crate::paint::drawn::{self, Drawn, Kind, Place};
    use crate::viewers::preview::Preview;

    const TEXT: &str = "# Заголовок\n\nАбзац со [ссылкой](https://example.org) и словом.\n\n\
                        - пункт\n\n```\nfn main() {}\n```\n";

    /// Вкладка `TEXT` с разобранным предпросмотром, кадр нарисован.
    fn shown() -> App {
        let (mut app, _events) = with_tab("select.md", TEXT);
        app.split.screen = Some(Screen {
            width: 1600,
            height: 900,
            factor: 1.0,
            maximized: false,
        });
        let path = app.parts.tabs[0].buffer().path().to_owned();
        let blocks = Arc::new(crate::markdown::blocks(TEXT));
        app.previewed(path, Preview::Markdown(blocks));
        frame(&mut app);

        app
    }

    fn frame(app: &mut App) -> Vec<Drawn> {
        for _ in 0..2 {
            app.arrange();
            app.draw_to(&mut Vec::new()).unwrap();
            app.point();
        }

        drawn::list()
    }

    /// Место нарисованной строки `text`.
    fn place(app: &mut App, text: &str) -> Place {
        let list = frame(app);

        drawn::text(&list, text)
            .unwrap_or_else(|| panic!("{text}"))
            .place
    }

    /// Указатель встаёт в точку `x` строки `text` (доля её ширины) посередине по высоте.
    fn point(app: &mut App, text: &str, x: f32) {
        let place = place(app, text);
        let at = PhysicalPosition::new(
            f64::from(place.left + place.width() * x),
            f64::from(place.top + place.bottom) / 2.0,
        );
        app.cursor_moved(at);
    }

    fn chosen(app: &App) -> String {
        let (from, to) = app.preview_chosen().unwrap();

        app.painter.markdown_text(from, to)
    }

    #[test]
    fn drag_across_blocks_selects_and_ctrl_c_copies_the_visible_text() {
        let mut app = shown();
        let (clipboard, copied) = Clipboard::headless();
        app.parts.board.attach(clipboard);
        point(&mut app, "Заголовок", 0.01);
        assert!(app.preview_press());
        point(&mut app, "fn main() {}", 0.99);
        app.preview_release();
        let text = "Заголовок\n\nАбзац со ссылкой и словом.\n\nпункт\n\nfn main() {}";
        assert_eq!(chosen(&app), text);
        // Выделенное - на подложке выделения, невыделенное заглавие окна - нет.
        let list = frame(&mut app);
        let mut theme = app.parts.chrome.settings().theme;
        let selection = *theme.color("selection").unwrap();
        let under = |text: &str| {
            let place = drawn::text(&list, text).unwrap().place;
            (list.iter()).any(|drawn| {
                drawn.kind == Kind::Rect && drawn.color == selection && drawn.place.meets(&place)
            })
        };
        assert!(under("Заголовок") && under(" и словом.") && under("fn main() {}"));
        assert!(!under("•"));
        assert!(app.preview_copy());
        app.parts.board.stop();
        let texts: Vec<String> = (copied.try_iter())
            .filter_map(|request| match request {
                Request::Copy(text) => Some(text),
                Request::Paste => None,
            })
            .collect();
        assert_eq!(texts, [text]);
        // Нажатие мимо предпросмотра снимает выделение, и Ctrl+C снова о редакторе.
        app.preview_leave();
        assert!(app.preview_chosen().is_none() && !app.preview_copy());
    }

    #[test]
    fn double_press_selects_a_word_and_triple_the_paragraph() {
        let mut app = shown();
        point(&mut app, " и словом.", 0.6);
        app.preview_press();
        app.preview_release();
        assert_eq!(chosen(&app), "");
        app.preview_press();
        assert_eq!(chosen(&app), "словом");
        app.preview_press();
        assert_eq!(chosen(&app), "Абзац со ссылкой и словом.");
    }

    #[test]
    fn press_on_a_link_opens_it_only_without_a_drag() {
        let mut app = shown();
        point(&mut app, "ссылкой", 0.5);
        app.preview_press();
        let url = Some("https://example.org".to_owned());
        assert_eq!(app.parts.viewers.preview_released(), url);
        // Протяжка, начатая на ссылке, - выделение.
        app.parts.viewers.selection.clicks.reset();
        point(&mut app, "ссылкой", 0.5);
        app.preview_press();
        point(&mut app, " и словом.", 0.5);
        assert_eq!(app.parts.viewers.preview_released(), None);
        assert!(chosen(&app).contains("кой и "), "{}", chosen(&app));
    }
}
