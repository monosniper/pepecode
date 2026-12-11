//! Выделение в предпросмотре Markdown мышью и его копия - вход `Viewers` по раскладке прошлого
//! кадра: протяжка, второе нажатие подряд - слово, третье - абзац; ссылка под нажатием без
//! протяжки запоминается для открытия.

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use winit::dpi::PhysicalPosition;

    use crate::app::{
        App, Event, Msg,
        tests::{opened, with_tab},
    };
    use crate::infra::clipboard::{Clipboard, Request};
    use crate::paint::drawn::{self, Drawn, Kind, Place};
    use crate::viewers::msg::ViewersMsg;

    const TEXT: &str = "# Заголовок\n\nАбзац со [ссылкой](https://example.org) и словом.\n\n\
                        - пункт\n\n```\nfn main() {}\n```\n";

    /// Вкладка `TEXT` с разобранным потоком `Viewers` предпросмотром, кадр нарисован.
    fn shown() -> App {
        let (mut app, events) = with_tab("select.md", TEXT);
        crate::app::harness::window(crate::app::component::Screen {
            width: 1600,
            height: 900,
            factor: 1.0,
            maximized: false,
        });
        opened(&mut app, 0);
        // Ответ потока разбора предпросмотра - `Viewers`.
        loop {
            let event = events.recv_timeout(Duration::from_secs(20));
            if let Event::Reply(msg @ Msg::Viewers(ViewersMsg::Previewed { .. })) =
                event.expect("разбор предпросмотра")
            {
                app.send(msg);
                break;
            }
        }
        frame(&mut app);

        app
    }

    fn frame(app: &mut App) -> Vec<Drawn> {
        for _ in 0..2 {
            app.derive();
            app.draw_to(&mut Vec::new()).unwrap();
            app.point();
        }

        drawn::list()
    }

    /// Точка окна в строке `text` (доля `x` её ширины) посередине по высоте.
    fn at(app: &mut App, text: &str, x: f32) -> (f64, f64) {
        let list = frame(app);
        let place: Place = (drawn::text(&list, text).unwrap_or_else(|| panic!("{text}"))).place;

        (
            f64::from(place.left + place.width() * x),
            f64::from(place.top + place.bottom) / 2.0,
        )
    }

    /// Нажатие в точке `x` строки `text`; `link` - ссылка кадра под ним.
    fn press(app: &mut App, text: &str, x: f32, link: Option<usize>) {
        let at = at(app, text, x);
        app.cursor_moved(PhysicalPosition::new(at.0, at.1));
        app.send(ViewersMsg::PreviewPress { at, link });
    }

    fn chosen(app: &App) -> String {
        let (from, to) = app.parts.viewers.preview_chosen().unwrap();

        app.painter.markdown_text(from, to)
    }

    #[test]
    fn drag_across_blocks_selects_and_ctrl_c_copies_the_visible_text() {
        let mut app = shown();
        let (clipboard, copied) = Clipboard::headless();
        app.parts.board.attach(clipboard);
        press(&mut app, "Заголовок", 0.01, None);
        let at = at(&mut app, "fn main() {}", 0.99);
        app.send(ViewersMsg::PreviewDrag { at });
        app.send(ViewersMsg::Release);
        let text = "Заголовок\n\nАбзац со ссылкой и словом.\n\nпункт\n\nfn main() {}";
        assert_eq!(chosen(&app), text);
        // Выделенное - на подложке выделения, невыделенное заглавие окна - нет.
        let list = frame(&mut app);
        let mut theme = app.parts.config.settings().theme;
        let selection = *theme.color("selection").unwrap();
        let under = |text: &str| {
            let place = drawn::text(&list, text).unwrap().place;
            (list.iter()).any(|drawn| {
                drawn.kind == Kind::Rect && drawn.color == selection && drawn.place.meets(&place)
            })
        };
        assert!(under("Заголовок") && under(" и словом.") && under("fn main() {}"));
        assert!(!under("•"));
        // Фокус у предпросмотра: Ctrl+C - его выделенное.
        crate::app::tests::press(&mut app, "Ctrl+C");
        app.parts.board.stop();
        let texts: Vec<String> = (copied.try_iter())
            .filter_map(|request| match request {
                Request::Copy(text) => Some(text),
                Request::Paste => None,
            })
            .collect();
        assert_eq!(texts, [text]);
        // Нажатие мимо предпросмотра снимает выделение и фокус: Ctrl+C снова о тексте.
        app.send(ViewersMsg::PreviewLeave);
        assert!(app.parts.viewers.preview_chosen().is_none());
        assert!(!app.parts.viewers.preview_selected());
    }

    #[test]
    fn double_press_selects_a_word_and_triple_the_paragraph() {
        let mut app = shown();
        press(&mut app, " и словом.", 0.6, None);
        app.send(ViewersMsg::Release);
        assert_eq!(chosen(&app), "");
        press(&mut app, " и словом.", 0.6, None);
        assert_eq!(chosen(&app), "словом");
        press(&mut app, " и словом.", 0.6, None);
        assert_eq!(chosen(&app), "Абзац со ссылкой и словом.");
    }

    #[test]
    fn press_on_a_link_keeps_it_only_without_a_drag() {
        let mut app = shown();
        let link = r#"link: Some("https://example.org")"#;
        let kept = |app: &App| format!("{:?}", app.parts.viewers).contains(link);
        press(&mut app, "ссылкой", 0.5, Some(0));
        assert!(kept(&app), "ссылка под нажатием не запомнена");
        // Протяжка, начатая на ссылке, - выделение, ссылка уже не откроется.
        let at = at(&mut app, " и словом.", 0.5);
        app.send(ViewersMsg::PreviewDrag { at });
        assert!(!kept(&app));
        app.send(ViewersMsg::Release);
        assert!(chosen(&app).contains("кой и "), "{}", chosen(&app));
    }
}
