//! Маршрутизация к списку мест: показ, выбор, строки мест.

use std::{path::PathBuf, sync::atomic::Ordering};

use pepe_core::Cursor;

use crate::{
    app::{App, ChromeEvent},
    chrome::menu::{
        Kind, Menu,
        places::{PLACE_LISTS, place_rows, read_lines},
    },
    editor::texts::msg::{Aim, How, TextsMsg},
    frame::derive::scale,
    lsp::language_servers::Places,
    lsp::msg::Spot,
    paint,
};

impl App {
    /// Несколько мест - ответ на вопрос `question` вида `method` об имени `name`: список у
    /// точки `at`, без неё - под курсором; выбранное открывается. Строки кода мест читаются
    /// в фоне и дорисовываются по приходу.
    pub(crate) fn choose_place(
        &mut self,
        places: Vec<(PathBuf, Cursor)>,
        (method, name, question): (Places, String, u64),
        at: Spot,
    ) {
        let Some(cursor) = self.parts.texts.shown().map(pepe_core::Editor::cursor) else {
            return;
        };
        let Some((x, y)) = self.spot(cursor) else {
            return;
        };
        let rows = place_rows(&places, self.parts.files.tree().root());
        let id = PLACE_LISTS.fetch_add(1, Ordering::Relaxed);
        let (x, y) = at.unwrap_or((x, y));
        self.read_places(id, &places, &name);
        let kind = Kind::Places {
            places,
            method,
            name,
            id,
            question,
        };
        let mut menu = Menu::new((x.max(0.0), y.max(0.0)), rows, kind);
        menu.hidden = self.parts.popup.usages_hidden();
        self.within(|parts| &mut parts.popup, |popup, fx| popup.open(menu, fx));
    }

    /// Свежий ответ `places` на вопрос `question`: открытый им список получает новые места,
    /// набранное и выбранное место остаются. Закрытый список не открывается снова.
    pub(crate) fn refresh_places(&mut self, places: Vec<(PathBuf, Cursor)>, question: u64) {
        let Some(Menu {
            kind:
                Kind::Places {
                    places: before,
                    method,
                    name,
                    question: open,
                    ..
                },
            ..
        }) = self.parts.popup.menu()
        else {
            return;
        };
        if *open != question {
            return;
        }
        let (method, name) = (*method, name.clone());
        let menu = self.parts.popup.menu();
        let picked = menu.and_then(|menu| menu.original(menu.picked));
        let picked = picked.and_then(|row| before.get(row).cloned());
        let rows = place_rows(&places, self.parts.files.tree().root());
        let id = PLACE_LISTS.fetch_add(1, Ordering::Relaxed);
        self.read_places(id, &places, &name);
        let row = picked.and_then(|picked| places.iter().position(|place| *place == picked));
        let kind = Kind::Places {
            places,
            method,
            name,
            id,
            question,
        };
        self.parts.popup.reload_menu(rows, kind, row);
        self.redraw();
    }

    /// Читает в фоне строки кода мест `places` списка `id` (открытые во вкладках - из их
    /// текста): они приходят событием `PlaceLines`.
    pub(crate) fn read_places(&mut self, id: u64, places: &[(PathBuf, Cursor)], name: &str) {
        let known = self.parts.texts.known_lines(places);
        let (places, name) = (places.to_vec(), name.chars().count());
        self.proxy.clone().spawn(move || {
            crate::app::Event::Chrome(ChromeEvent::PlaceLines(
                id,
                read_lines(&places, known, name),
            ))
        });
    }

    /// Точка редактора под местом `cursor` показанного файла: там встаёт всплывающий список.
    pub(crate) fn spot(&mut self, cursor: Cursor) -> Option<(f64, f64)> {
        let (screen, editor) = (
            crate::app::screen(&self.surface)?,
            self.parts.texts.shown()?,
        );
        let scale = scale(&self.parts, screen);
        let column = editor.row_column(cursor) as f64 - editor.left();
        let cell = f64::from(self.painter.cell_width(scale));
        let x = f64::from(self.painter.gutter(editor, scale)) + column * cell;
        let y =
            (editor.row_at(cursor) as f64 - editor.top() + 1.0) * paint::line_height(scale) as f64;

        Some((x, y))
    }

    /// Место `place` файла `path`, выбранное в списке мест, открывается; `aside` - в соседней
    /// панели.
    pub(crate) fn open_place(&mut self, path: PathBuf, place: Cursor, aside: bool) {
        self.acted();
        let how = How::jump(self.records(), aside);
        let at = Some(Aim::center(place, true));
        self.send(TextsMsg::Open { path, at, how });
    }
}
