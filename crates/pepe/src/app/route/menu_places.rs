//! Маршрутизация к списку мест: показ, выбор, строки мест.

use std::{path::PathBuf, sync::atomic::Ordering};

use pepe_core::Cursor;

use crate::{
    app::{App, ChromeEvent},
    chrome::menu::{
        Item, Kind, Menu,
        places::{PLACE_LISTS, USAGES, place_line},
    },
    editor::layout::scale,
    lsp::language_servers::{Places, Spot},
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
        let Some(cursor) = self.tabs.shown().map(pepe_core::Editor::cursor) else {
            return;
        };
        let Some((x, y)) = self.spot(cursor) else {
            return;
        };
        let rows = self.place_rows(&places);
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
        menu.hidden = self.chrome.usages_hidden();
        self.show_menu(menu);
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
        }) = self.chrome.menu()
        else {
            return;
        };
        if *open != question {
            return;
        }
        let (method, name) = (*method, name.clone());
        let menu = self.chrome.menu();
        let picked = menu.and_then(|menu| menu.original(menu.picked));
        let picked = picked.and_then(|row| before.get(row).cloned());
        let rows = self.place_rows(&places);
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
        if let Some(menu) = self.chrome.menu_mut() {
            menu.reload(rows, kind);
            if let Some(row) = row.and_then(|row| menu.origin.iter().position(|&at| at == row)) {
                menu.picked = row;
                menu.scroll.show(row, crate::chrome::menu::FEW);
            }
        }
        self.redraw();
    }

    /// Строки списка мест: имя файла и путь файла от корня с номером строки.
    pub(crate) fn place_rows(&self, places: &[(PathBuf, Cursor)]) -> Vec<Item> {
        let root = self.files.tree().root();

        (places.iter())
            .map(|(file, place)| {
                let name = crate::infra::util::name(file);
                let path = crate::infra::util::relative(file, root)
                    .display()
                    .to_string();
                let sub = format!("{path}:{}", place.line + 1);
                Item {
                    text: name,
                    sub,
                    ..Item::default()
                }
            })
            .collect()
    }

    /// Читает в фоне строки кода мест `places` списка `id` (открытые во вкладках - из их
    /// текста): они приходят событием `PlaceLines`.
    pub(crate) fn read_places(&mut self, id: u64, places: &[(PathBuf, Cursor)], name: &str) {
        let known: Vec<Option<String>> = (places.iter())
            .map(|(file, place)| {
                let editor = &self.tabs[self.tabs.index_of(file)?];
                let buffer = editor.buffer();
                (place.line < buffer.line_count()).then(|| {
                    buffer
                        .line(place.line, 0..buffer.line_len(place.line))
                        .into_owned()
                })
            })
            .collect();
        let (places, name) = (places.to_vec(), name.chars().count());
        self.proxy.clone().spawn(move || {
            let mut files: std::collections::HashMap<PathBuf, Option<String>> = Default::default();
            let lines = (places.iter().zip(known).enumerate())
                .filter_map(|(row, ((file, place), known))| {
                    let line = match known {
                        Some(line) => line,
                        None => {
                            let text = files
                                .entry(file.clone())
                                .or_insert_with(|| crate::infra::util::read_text(file).ok());
                            text.as_deref()?.lines().nth(place.line)?.to_owned()
                        }
                    };

                    Some(place_line(row, &line, place.column, name))
                })
                .collect();

            crate::app::Event::Chrome(ChromeEvent::PlaceLines(id, lines))
        });
    }

    /// Точка редактора под местом `cursor` показанного файла: там встаёт всплывающий список.
    pub(crate) fn spot(&mut self, cursor: Cursor) -> Option<(f64, f64)> {
        let (screen, editor) = (self.screen()?, self.tabs.get(self.tabs.active())?);
        let scale = scale(screen, self.split);
        let column = editor.row_column(cursor) as f64 - editor.left();
        let cell = f64::from(self.painter.cell_width(scale));
        let x = f64::from(self.painter.gutter(editor, scale)) + column * cell;
        let y =
            (editor.row_at(cursor) as f64 - editor.top() + 1.0) * paint::line_height(scale) as f64;

        Some((x, y))
    }

    /// Скрывает или возвращает в списке использований места вида `bit` (`USAGES`); выбор
    /// помнится до закрытия редактора.
    pub(crate) fn toggle_usage(&mut self, bit: usize) {
        let Some(menu) = self.chrome.menu_mut() else {
            return;
        };
        menu.hidden ^= 1 << bit;
        menu.refilter();
        let hidden = menu.hidden;
        self.chrome.hide_usages(hidden);
        self.redraw();
    }
}
