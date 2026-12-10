//! Выделение в предпросмотре Markdown мышью и его копирование: протяжка, двойной щелчок -
//! слово, тройной - абзац; щелчок по ссылке без протяжки открывает её.

use std::{path::PathBuf, time::Instant};

use crate::paint::MarkdownSpot;
use crate::viewers::Viewers;
use crate::{app::App, editor::pointer::Clicks, viewers::preview::Preview};

/// Выделение предпросмотра справа.
#[derive(Default)]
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

impl App {
    /// Выделение в предпросмотре показанной вкладки.
    pub(crate) fn preview_chosen(&self) -> Option<(MarkdownSpot, MarkdownSpot)> {
        let (path, from, to) = self.viewers.selection.range.as_ref()?;

        (Some(path.as_path()) == self.tabs.shown_path()).then_some((*from, *to))
    }

    /// Показан ли справа предпросмотр Markdown.
    fn markdown_shown(&self) -> bool {
        let known = self
            .tabs
            .shown_path()
            .and_then(|path| self.lang.text_facts(path));

        matches!(
            known.and_then(|known| known.preview.as_ref()),
            Some(Preview::Markdown(_))
        )
    }

    /// Нажатие левой кнопки над предпросмотром Markdown: место под указателем, слово (второе
    /// нажатие подряд) или абзац (третье); с одиночного нажатия начинается протяжка. `false` -
    /// справа не Markdown.
    pub(crate) fn preview_press(&mut self) -> bool {
        let window = (self.mouse.window().x, self.mouse.window().y);
        let (true, Some(path)) = (
            self.markdown_shown(),
            self.tabs.shown_path().map(PathBuf::from),
        ) else {
            return false;
        };
        let Some(spot) = self.painter.markdown_spot(window) else {
            return false;
        };
        let link = match self.mouse.hovered_target() {
            crate::paint::Target::Link(index) => {
                self.painter.link(index).map(|link| link.url.clone())
            }
            _ => None,
        };
        let selection = &mut self.viewers.selection;
        let clicks = selection.clicks.press(Instant::now(), spot);
        let (from, to) = match clicks {
            1 => (spot, spot),
            2 => self.painter.markdown_word(spot),
            _ => self.painter.markdown_paragraph(spot),
        };
        selection.range = Some((path, from, to));
        selection.focused = true;
        selection.dragging = clicks == 1;
        selection.link = link.filter(|_| clicks == 1);
        self.redraw();

        true
    }

    /// Указатель двинулся при протяжке в предпросмотре: конец выделения идёт за ним, ссылка под
    /// нажатием уже не откроется.
    pub(crate) fn preview_drag(&mut self) {
        if !self.viewers.selection.dragging {
            return;
        }
        let window = (self.mouse.window().x, self.mouse.window().y);
        let Some(spot) = self.painter.markdown_spot(window) else {
            return;
        };
        let selection = &mut self.viewers.selection;
        if let Some((_, from, to)) = &mut selection.range
            && *to != spot
        {
            *to = spot;
            if *from != spot {
                selection.link = None;
            }
            self.redraw();
        }
    }

    /// Кнопка отпущена: протяжка кончилась; нажатие на ссылке без протяжки открывает её.
    pub(crate) fn preview_release(&mut self) {
        if let Some(url) = self.viewers.preview_released() {
            self.open_url(&url);
        }
    }

    /// Нажатие мимо предпросмотра снимает выделение в нём и забирает у него Ctrl+C.
    pub(crate) fn preview_leave(&mut self) {
        let selection = &mut self.viewers.selection;
        selection.focused = false;
        if selection.range.take().is_some() {
            self.redraw();
        }
    }

    /// Ctrl+C после нажатия в предпросмотре: выделенный в нём текст - в буфер обмена. `false` -
    /// Ctrl+C не о предпросмотре.
    pub(crate) fn preview_copy(&mut self) -> bool {
        if !self.viewers.selection.focused {
            return false;
        }
        let text = (self.preview_chosen()).map(|(from, to)| self.painter.markdown_text(from, to));
        if let (Some(clipboard), Some(text)) =
            (&self.clipboard, text.filter(|text| !text.is_empty()))
        {
            clipboard.copy(text);
        }

        true
    }
}

impl Viewers {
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
        let path = app.tabs[0].buffer().path().to_owned();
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
        app.clipboard = Some(clipboard);
        point(&mut app, "Заголовок", 0.01);
        assert!(app.preview_press());
        point(&mut app, "fn main() {}", 0.99);
        app.preview_release();
        let text = "Заголовок\n\nАбзац со ссылкой и словом.\n\nпункт\n\nfn main() {}";
        assert_eq!(chosen(&app), text);
        // Выделенное - на подложке выделения, невыделенное заглавие окна - нет.
        let list = frame(&mut app);
        let mut theme = app.chrome.settings().theme;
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
        app.clipboard.take().map(|mut clipboard| clipboard.stop());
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
        assert_eq!(app.viewers.preview_released(), url);
        // Протяжка, начатая на ссылке, - выделение.
        app.viewers.selection.clicks.reset();
        point(&mut app, "ссылкой", 0.5);
        app.preview_press();
        point(&mut app, " и словом.", 0.5);
        assert_eq!(app.viewers.preview_released(), None);
        assert!(chosen(&app).contains("кой и "), "{}", chosen(&app));
    }
}
