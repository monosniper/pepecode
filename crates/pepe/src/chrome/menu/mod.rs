//! Всплывающие списки в редакторе: список, его строки, фильтр набранным, клавиши и щелчок,
//! открытие и закрытие. Меню по правой кнопке - `actions`, выбор из нескольких мест - `places`.

use std::{ffi::OsStr, path::PathBuf};

use pepe_core::Cursor;
use winit::keyboard::{Key, NamedKey};

use crate::text::{Phrase, Text, t};
use crate::{app::App, lang::completion::Completing, lsp::language_servers::Places, paint};

mod actions;
mod places;

pub(crate) use actions::{Action, TreeAction};
pub(crate) use places::PlaceLine;
use places::USAGES;

/// Что за список и к чему ведут его строки (по номеру среди всех строк).
pub(crate) enum Kind {
    /// Меню по правой кнопке.
    Actions(Vec<Action>),
    /// Места в файлах: ответ сервера на вопрос `method` об имени `name`; `id` - номер списка,
    /// по нему находят его строки кода, прочитанные в фоне.
    Places {
        places: Vec<(PathBuf, Cursor)>,
        method: Places,
        name: String,
        id: u64,
        /// Номер вопроса серверу, на который это ответ: свежий ответ на него обновляет список.
        question: u64,
    },
    /// Недавние проекты; строка за ними - выбор папки.
    Projects(Vec<PathBuf>),
    /// Меню недавнего проекта стартового экрана по правой кнопке.
    Recent(PathBuf),
    /// Меню вкладки с этим номером по правой кнопке.
    Tab(usize),
    /// Меню строки дерева файлов по правой кнопке.
    Tree(Vec<TreeAction>),
    /// Варианты дополнения.
    Completion(Completing),
    /// Меню кодировки файла: перечитать в другой или сохранить в другой.
    Encoding(PathBuf),
    /// Кодировки `list` на выбор: файл перечитывается в выбранной (`reread`) или сохраняется
    /// в ней.
    Encodings {
        path: PathBuf,
        reread: bool,
        list: Vec<pepe_core::Encoding>,
    },
    /// Действия импорта на выбор и место, о котором их спросили.
    Imports(
        crate::lang::imports::ImportsQuery,
        Vec<crate::lang::imports::Import>,
    ),
}

/// Сколько строк всплывающего списка видно сразу: длинный список листается.
pub(crate) const FEW: usize = crate::paint::POPUP_ROWS;

/// Номера символов `text`, совпавших с набранным `filter` (общий нечёткий поиск);
/// `None` - не подходит.
pub(crate) fn letters(text: &str, filter: &str) -> Option<Vec<usize>> {
    crate::search::fuzzy::find(filter, text).map(|found| found.letters())
}

/// Строка всплывающего списка.
#[derive(Clone, Default)]
pub(crate) struct Item {
    pub(crate) text: String,
    /// Путь места, пояснение варианта, подпись под пунктом.
    pub(crate) sub: String,
    /// Клавиша пункта меню.
    pub(crate) key: String,
    pub(crate) sign: Option<paint::Sign<'static>>,
    /// `text` - строка кода места: участки подсветки, найденное имя (символы) и место текста
    /// в строке файла.
    pub(crate) code: Option<(
        Vec<crate::lang::syntax::Span>,
        (usize, usize),
        crate::lang::syntax::pieces::Spot,
    )>,
    /// Виды места использования битами (`usage_kinds`); у строки без кода - ноль.
    pub(crate) kinds: u8,
    /// Недавний проект: у строки крестик "Убрать из недавних".
    pub(crate) forget: bool,
}

impl Item {
    /// Пункт меню с клавишей `key`.
    pub(crate) fn plain(text: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            key: key.into(),
            ..Self::default()
        }
    }
}

/// Всплывающий список у точки редактора.
pub(crate) struct Menu {
    pub(crate) at: (f64, f64),
    pub(crate) picked: usize,
    /// Что за список.
    pub(crate) kind: Kind,
    /// Прокрутка длинного списка.
    pub(crate) scroll: crate::editor::scroll::List,
    /// Набранное для быстрого поиска по строкам, все строки, номера видимых строк среди всех и
    /// совпавшие буквы текста и второй части каждой видимой строки.
    pub(crate) filter: String,
    pub(crate) all: Vec<Item>,
    pub(crate) origin: Vec<usize>,
    pub(crate) marks: Vec<(Vec<usize>, Vec<usize>)>,
    /// `at` - от угла окна, и список рисуется поверх всего окна (меню над панелью и
    /// вкладками), а не от угла редактора.
    pub(crate) window: bool,
    /// Пункты с подписью под текстом.
    pub(crate) tall: bool,
    /// Скрытые виды мест списка использований битами `USAGES`.
    pub(crate) hidden: u8,
}

impl Menu {
    /// Список вида `kind` со строками `rows` у точки `at`.
    pub(crate) fn new(at: (f64, f64), rows: Vec<Item>, kind: Kind) -> Self {
        Self {
            at,
            picked: 0,
            origin: (0..rows.len()).collect(),
            marks: vec![(Vec::new(), Vec::new()); rows.len()],
            all: rows,
            kind,
            scroll: crate::editor::scroll::List::default(),
            filter: String::new(),
            window: false,
            tall: false,
            hidden: 0,
        }
    }

    /// Тот же список, но у точки `at` от угла окна, поверх панели и вкладок.
    fn over_window(self) -> Self {
        Self {
            window: true,
            ..self
        }
    }

    /// Число видимых строк.
    pub(crate) fn count(&self) -> usize {
        self.origin.len()
    }

    pub(crate) fn completing(&self) -> bool {
        matches!(self.kind, Kind::Completion(_))
    }

    /// Список использований: у него есть переключатель скрытия обращений через сам объект.
    fn usages(&self) -> bool {
        matches!(
            self.kind,
            Kind::Places {
                method: Places::References,
                ..
            }
        )
    }

    /// Набранное или переключатель изменились: остаются подходящие строки (общий нечёткий
    /// поиск по тексту, а без совпадения - по второй части), их порядок прежний; совпавшие
    /// буквы запоминаются.
    pub(crate) fn refilter(&mut self) {
        (self.origin, self.marks) = (Vec::new(), Vec::new());
        for (index, row) in self.all.iter().enumerate() {
            if row.kinds & self.hidden != 0 {
                continue;
            }
            let marks = match row.code.is_some() {
                // В строке кода имя одно и то же у всех мест: набранное ищется в пути.
                true => letters(&row.sub, &self.filter).map(|marks| (Vec::new(), marks)),
                false => (letters(&row.text, &self.filter).map(|marks| (marks, Vec::new())))
                    .or_else(|| letters(&row.sub, &self.filter).map(|marks| (Vec::new(), marks))),
            };
            if let Some(marks) = marks {
                self.origin.push(index);
                self.marks.push(marks);
            }
        }
        self.picked = 0;
        self.scroll.reset();
    }

    /// Номер строки `row` видимого списка среди всех строк; `None` - такой строки нет.
    fn original(&self, row: usize) -> Option<usize> {
        self.origin.get(row).copied()
    }

    /// Строки `rows` вида `kind` вместо прежних: набранное остаётся, выбор - на том же
    /// месте или на последней строке.
    fn reload(&mut self, rows: Vec<Item>, kind: Kind) {
        let picked = self.picked;
        (self.all, self.kind) = (rows, kind);
        self.refilter();
        self.picked = picked.min(self.count().saturating_sub(1));
        self.scroll.show(self.picked, FEW);
    }

    /// Вид списка для отрисовки и попадания указателя: отдаётся в `use`.
    pub(crate) fn view<R>(&self, using: impl FnOnce(&paint::PopupView) -> R) -> R {
        let rows: Vec<paint::PopRow> = (self.origin.iter().zip(&self.marks))
            .map(|(&index, marks)| {
                let item = &self.all[index];
                paint::PopRow {
                    text: &item.text,
                    sub: &item.sub,
                    key: &item.key,
                    marks: (&marks.0, &marks.1),
                    sign: match &self.kind {
                        Kind::Places { places, .. } => {
                            let file = places.get(index).and_then(|(file, _)| file.file_name());
                            paint::Sign::File(file.and_then(OsStr::to_str).unwrap_or_default())
                        }
                        _ => item.sign.unwrap_or(paint::Sign::None),
                    },
                    code: (item.code.as_ref())
                        .map(|(colors, found, _)| (colors.as_slice(), *found)),
                    forget: item.forget,
                }
            })
            .collect();
        let (title, counter, summary);
        let filters: Vec<(paint::Icon, &str, bool)> = match self.usages() {
            true => (USAGES.iter().enumerate())
                .map(|(bit, &(sign, tip))| (sign, tip, self.hidden & 1 << bit != 0))
                .collect(),
            false => Vec::new(),
        };
        let look = match &self.kind {
            Kind::Places { method, name, .. } => {
                title = format!(
                    "{} · {}",
                    match method {
                        Places::Definition => t(Text::Definitions),
                        Places::Implementation => t(Text::Implementations),
                        Places::References => t(Text::Usages),
                    },
                    self.all.len()
                );
                let hidden = (self.all.iter())
                    .filter(|item| item.kinds & self.hidden != 0)
                    .count();
                counter = match (self.count() == self.all.len(), hidden) {
                    (true, _) => self.all.len().to_string(),
                    (false, 0) => Phrase::OfTotal {
                        at: self.count(),
                        total: self.all.len(),
                    }
                    .to_string(),
                    (false, _) => Phrase::OfTotalHidden {
                        at: self.count(),
                        total: self.all.len(),
                        hidden,
                    }
                    .to_string(),
                };
                paint::PopupKind::Places {
                    title: &title,
                    name,
                    typed: &self.filter,
                    counter: &counter,
                    filters: &filters,
                    wide: self.all.iter().any(|item| item.code.is_some()),
                }
            }
            Kind::Completion(completing) => {
                summary = completing.summary();
                paint::PopupKind::Completion { summary: &summary }
            }
            _ => paint::PopupKind::Menu { tall: self.tall },
        };
        let view = paint::PopupView {
            at: self.at,
            scrolled: self.scroll.top(),
            rows: &rows,
            picked: self.picked,
            look,
        };

        using(&view)
    }
}

impl App {
    /// Место открытого списка под указателем.
    pub(crate) fn menu_spot(&self) -> Option<paint::PopupSpot> {
        match self.mouse.hovered_target() {
            paint::Target::Popup(spot) if self.chrome.menu.is_some() => Some(spot),
            _ => None,
        }
    }

    /// Строка открытого списка под указателем.
    pub(crate) fn menu_row(&self) -> Option<usize> {
        match self.menu_spot()? {
            paint::PopupSpot::Row(row) => Some(row),
            paint::PopupSpot::Filter(_) | paint::PopupSpot::Forget(_) | paint::PopupSpot::Name => {
                None
            }
        }
    }

    /// Указатель над открытым списком.
    pub(crate) fn over_menu(&self) -> bool {
        self.chrome.menu.is_some()
            && (self.menu_spot().is_some() || self.mouse.zone() == paint::Zone::Float)
    }

    /// Клавиша при открытом списке: стрелки выбирают строку, Enter выполняет, остальные закрывают.
    pub(crate) fn menu_key(
        &mut self,
        key: &Key,
        text: Option<&str>,
        (physical, repeat): (winit::keyboard::PhysicalKey, bool),
    ) {
        let held = self.mouse.modifiers().control_key() || self.mouse.modifiers().alt_key();
        let Some(menu) = &mut self.chrome.menu else {
            return;
        };
        // Цифра в списке использований переключает вид мест, а не набирается.
        let digit = match physical {
            winit::keyboard::PhysicalKey::Code(code) => {
                DIGITS.iter().position(|&place| place == code)
            }
            _ => None,
        };
        if menu.usages()
            && !held
            && let Some(bit) = digit
        {
            return self.toggle_usage(bit);
        }
        // Delete в меню проекта и в меню недавнего проекта убирает проект из недавних.
        if *key == Key::Named(NamedKey::Delete)
            && matches!(menu.kind, Kind::Projects(_) | Kind::Recent(_))
        {
            let picked = menu.picked;
            match &menu.kind {
                _ if repeat => {}
                Kind::Projects(_) => self.forget_menu_row(picked),
                _ => self.choose_menu(None, false),
            }
            return;
        }
        // Набранное, пока список открыт, - быстрый поиск по его строкам.
        match (key, text) {
            (Key::Named(NamedKey::Backspace), _) if !menu.filter.is_empty() => {
                menu.filter.pop();
                menu.refilter();
                return self.redraw();
            }
            (Key::Named(NamedKey::Escape), _) => return self.close_menu(),
            (_, Some(text)) if !held && !text.chars().any(char::is_control) => {
                menu.filter.push_str(text);
                menu.refilter();
                return self.redraw();
            }
            _ => {}
        }
        let count = menu.count();
        let enter = matches!(key, Key::Named(NamedKey::Enter));
        let moved = crate::editor::keys::pick(key, menu.picked, (count, FEW), true, |_| false);
        match key {
            // Пустой после фильтра список остальные клавиши не трогают: правят набранное или Esc.
            _ if count == 0 => return self.redraw(),
            _ if let Some(picked) = moved => menu.picked = picked,
            _ if enter => {
                let aside = self.mouse.modifiers().shift_key();
                self.choose_menu(None, aside);
                return;
            }
            _ => return self.close_menu(),
        }
        // Выбранная строка остаётся видимой.
        menu.scroll.show(menu.picked, FEW);
        self.redraw();
    }

    /// Нажатие левой кнопки при открытом списке: строка под указателем выполняется, список
    /// закрывается. `false` - нажатие мимо списка: оно достаётся тому, что под указателем.
    pub(crate) fn menu_click(&mut self) -> bool {
        if self.surface.is_none() {
            return false;
        }
        match self.menu_spot() {
            Some(paint::PopupSpot::Filter(bit)) => {
                self.toggle_usage(bit);

                return true;
            }
            Some(paint::PopupSpot::Forget(row)) => {
                self.forget_menu_row(row);

                return true;
            }
            Some(paint::PopupSpot::Name) => return true,
            None if self.over_menu() => return true,
            _ => {}
        }
        let row = self.menu_row();
        if row.is_none() {
            self.close_menu();

            return false;
        }
        self.choose_menu(row, self.mouse.modifiers().shift_key());

        true
    }

    /// Открывает список `menu` вместо открытого; место, открывшее прежний, забывается. Ответ
    /// сервера на прежний вопрос о вариантах ещё нужен, только если новый список - тоже они.
    pub(crate) fn show_menu(&mut self, menu: Menu) {
        self.drop_menu(!menu.completing());
        self.chrome.menu = Some(menu);
        self.redraw();
    }

    /// Закрывает открытый список любым путём; место, открывшее его, забывается.
    pub(crate) fn close_menu(&mut self) {
        if self.drop_menu(true).is_some() {
            self.redraw();
        }
    }

    /// Список дополнения без вариантов закрывается; ждущий ответ сервера ещё может его открыть.
    pub(crate) fn fold_completion(&mut self) {
        if self.chrome.menu.as_ref().is_some_and(Menu::completing) {
            self.drop_menu(false);
            self.redraw();
        }
    }

    /// Выполняет строку `row` открытого списка (без неё - выбранную): клавиша, щелчок, Enter
    /// в списке дополнения. Список закрывается.
    pub(crate) fn choose_menu(&mut self, row: Option<usize>, aside: bool) {
        if let Some(menu) = self.drop_menu(true) {
            self.choose_item(menu, row, aside);
        }
    }

    /// Убирает открытый список и отдаёт его; место, открывшее его, забывается. `cancel` - ответ
    /// сервера на прежний вопрос о вариантах список уже не откроет.
    fn drop_menu(&mut self, cancel: bool) -> Option<Menu> {
        let menu = self.chrome.menu.take()?;
        let opened = match menu.completing() {
            true => crate::chrome::toggle_buttons::OpenOverlay::Completion,
            false => crate::chrome::toggle_buttons::OpenOverlay::Menu,
        };
        self.chrome.forget_opener(opened);
        if cancel && menu.completing() {
            self.lsp.cancel(|asked| {
                matches!(
                    asked,
                    crate::lsp::language_servers::PendingRequest::Complete(..)
                )
            });
        }

        Some(menu)
    }
}

/// Слой всплывающего списка `menu` над редактором.
pub(crate) fn paint_menu(
    painter: &mut paint::Painter,
    pane: &mut paint::Canvas,
    scale: f32,
    menu: &Menu,
) {
    menu.view(|view| painter.popup(pane, scale, *view));
}

/// Клавиши цифр по месту: переключатели видов мест списка использований.
const DIGITS: [winit::keyboard::KeyCode; 7] = {
    use winit::keyboard::KeyCode::*;
    [Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7]
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_letters_filter_rows_and_mark_matches() {
        let row = |text: &str, sub: &str| Item {
            text: text.into(),
            sub: sub.into(),
            ..Item::default()
        };
        let rows = vec![row("Foo.php", "a:1"), row("Bar.php", "b:2")];
        let mut menu = Menu::new((0.0, 0.0), rows, Kind::Projects(Vec::new()));
        menu.filter = "bar".into();
        menu.refilter();
        assert_eq!(menu.origin, [1]);
        assert_eq!(menu.marks[0], (vec![0, 1, 2], Vec::new()));
        assert_eq!(menu.original(1), None);
        // Без совпадения в тексте набранное ищется во второй части.
        menu.filter = "b2".into();
        menu.refilter();
        assert_eq!(menu.marks[0], (Vec::new(), vec![0, 2]));
    }
}
