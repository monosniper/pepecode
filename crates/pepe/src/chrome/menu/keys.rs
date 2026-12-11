//! Клавиши открытого всплывающего списка: быстрый поиск по строкам, выбор строки, виды мест,
//! удаление недавнего проекта; список дополнения.

use pepe_ui::keys::{Act, KeyName, Stroke};

use super::{FEW, Kind, Menu};
use crate::{
    chrome::Chrome,
    lang::completion::{Pick, pick},
};

/// Что делать после клавиши в открытом списке.
#[derive(Debug, PartialEq)]
pub(crate) enum MenuStep {
    /// Список изменился: нужен кадр.
    Redraw,
    /// Переключить вид мест с этим номером.
    ToggleUsage(usize),
    /// Убрать из недавних проект строки.
    Forget(usize),
    /// Выполнить выбранную строку; `true` - в соседней панели.
    Choose(bool),
    Close,
    /// Клавиша не о списке.
    Nothing,
}

/// Клавиша открытого списка: действие раскладки, сочетание и набранный текст.
pub(crate) struct MenuKey<'a> {
    pub(crate) act: Option<Act>,
    pub(crate) stroke: Option<Stroke>,
    pub(crate) text: Option<&'a str>,
    pub(crate) repeat: bool,
    /// Зажаты Ctrl или Alt.
    pub(crate) held: bool,
    pub(crate) shift: bool,
}

impl Chrome {
    /// Клавиша при открытом списке: стрелки выбирают строку, Enter выполняет, набранное -
    /// быстрый поиск, остальные закрывают.
    pub(crate) fn menu_key(&mut self, pressed: MenuKey) -> MenuStep {
        let Some(menu) = &mut self.menu else {
            return MenuStep::Nothing;
        };
        let MenuKey {
            act,
            stroke,
            text,
            repeat,
            held,
            shift,
        } = pressed;
        // Цифра в списке использований переключает вид мест, а не набирается.
        let digit = match stroke.map(|stroke| stroke.key) {
            Some(KeyName::Digit(digit @ 1..)) if act == Some(Act::UsagesFilter) => {
                Some(usize::from(digit - 1))
            }
            _ => None,
        };
        if menu.usages()
            && !held
            && let Some(bit) = digit
        {
            return MenuStep::ToggleUsage(bit);
        }
        // Delete в меню проекта и в меню недавнего проекта убирает проект из недавних.
        if act == Some(Act::RecentForget)
            && matches!(menu.kind, Kind::Projects(_) | Kind::Recent(_))
        {
            return match &menu.kind {
                _ if repeat => MenuStep::Nothing,
                Kind::Projects(_) => MenuStep::Forget(menu.picked),
                _ => MenuStep::Choose(false),
            };
        }
        if let Some(step) = typed(menu, act, text, held) {
            return step;
        }
        let count = menu.count();
        let moved = crate::editor::keys::pick(act, menu.picked, (count, FEW), true, |_| false);
        match act {
            // Пустой после фильтра список остальные клавиши не трогают: правят набранное или Esc.
            _ if count == 0 => MenuStep::Redraw,
            _ if let Some(picked) = moved => {
                menu.picked = picked;
                // Выбранная строка остаётся видимой.
                menu.scroll.show(menu.picked, FEW);
                MenuStep::Redraw
            }
            Some(Act::ListAccept | Act::ListOpenAside) => MenuStep::Choose(shift),
            _ => MenuStep::Close,
        }
    }

    /// Клавиша при открытом списке дополнения: действие `act`, набранное слово `word`, нажат
    /// только модификатор `modifier`. `None` - список не дополнения.
    pub(crate) fn completion_key(
        &mut self,
        act: Option<Act>,
        word: Option<&str>,
        modifier: bool,
    ) -> Option<Pick> {
        let menu = self.menu.as_mut()?;
        let Kind::Completion(completing) = &menu.kind else {
            return None;
        };
        let count = completing.items.len();
        let moved = crate::editor::keys::pick(act, menu.picked, (count, FEW), false, |_| false);
        let step = moved.map_or_else(|| pick(act, word, modifier), Pick::Step);
        if let Pick::Step(picked) = step {
            menu.picked = picked;
            menu.scroll.show(picked, FEW);
        }

        Some(step)
    }

    /// Варианты открытого списка дополнения файла `file` на строке `line` - для сужения по
    /// набранному, пока нет ответа сервера; список их больше не держит.
    pub(crate) fn take_completion_items(
        &mut self,
        file: &std::path::Path,
        line: usize,
    ) -> Vec<crate::lang::completion::Item> {
        match self.menu.as_mut().map(|menu| &mut menu.kind) {
            Some(Kind::Completion(completing))
                if completing.file == file && completing.line == line =>
            {
                std::mem::take(&mut completing.items)
            }
            _ => Vec::new(),
        }
    }
}

impl Chrome {
    /// Колесо над открытым списком; `true` - он сдвинулся.
    pub(crate) fn wheel_menu(&mut self, wheel: crate::editor::scroll::WheelInput) -> bool {
        let Some(menu) = &mut self.menu else {
            return false;
        };
        let count = menu.count();
        menu.scroll
            .wheel(wheel, std::time::Instant::now(), count, FEW)
    }

    /// Шаг доезда прокрутки открытого списка; `true` - ещё едет.
    pub(crate) fn step_menu(&mut self, now: std::time::Instant) -> bool {
        let Some(menu) = &mut self.menu else {
            return false;
        };
        let count = menu.count();
        menu.scroll.step(count, FEW, now)
    }

    /// Строки открытого списка - `rows` вида `kind`; выбор встаёт на строку `row` исходного
    /// порядка, если она осталась.
    pub(crate) fn reload_menu(&mut self, rows: Vec<super::Item>, kind: Kind, row: Option<usize>) {
        let Some(menu) = &mut self.menu else {
            return;
        };
        menu.reload(rows, kind);
        if let Some(row) = row.and_then(|row| menu.origin.iter().position(|&at| at == row)) {
            menu.picked = row;
            menu.scroll.show(row, FEW);
        }
    }

    /// В открытом списке использований скрыты или возвращены места вида `bit`; выбор помнится
    /// до закрытия редактора. `false` - списка нет.
    pub(crate) fn toggle_usage(&mut self, bit: usize) -> bool {
        let Some(menu) = &mut self.menu else {
            return false;
        };
        menu.hidden ^= 1 << bit;
        menu.refilter();
        self.usages_hidden = menu.hidden;

        true
    }

    #[cfg(test)]
    pub(crate) fn pick_menu_row(&mut self, row: usize) {
        if let Some(menu) = &mut self.menu {
            menu.picked = row;
        }
    }
}

/// Набранное, пока список открыт, - быстрый поиск по его строкам.
fn typed(menu: &mut Menu, act: Option<Act>, text: Option<&str>, held: bool) -> Option<MenuStep> {
    match (act, text) {
        (Some(Act::EditBackspace), _) if !menu.filter.is_empty() => {
            menu.filter.pop();
        }
        (Some(Act::CommonCancel), _) => return Some(MenuStep::Close),
        (_, Some(text)) if !held && !text.chars().any(char::is_control) => {
            menu.filter.push_str(text);
        }
        _ => return None,
    }
    menu.refilter();

    Some(MenuStep::Redraw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::menu::Item;

    fn press(act: Option<Act>, text: Option<&str>) -> MenuKey<'_> {
        MenuKey {
            act,
            stroke: None,
            text,
            repeat: false,
            held: false,
            shift: false,
        }
    }

    #[test]
    fn typing_filters_rows_delete_forgets_a_project_and_escape_closes() {
        let mut chrome = Chrome::new();
        let rows = ["alpha", "beta"].map(|name| Item::plain(name, "")).to_vec();
        let projects = vec!["/a".into(), "/b".into()];
        chrome.show_menu(Menu::new((0.0, 0.0), rows, Kind::Projects(projects)));
        assert_eq!(chrome.menu_key(press(None, Some("b"))), MenuStep::Redraw);
        assert_eq!(chrome.menu().unwrap().filter, "b");
        let delete = press(Some(Act::RecentForget), None);
        assert_eq!(chrome.menu_key(delete), MenuStep::Forget(0));
        let escape = Some(Act::CommonCancel);
        assert_eq!(chrome.menu_key(press(escape, None)), MenuStep::Close);
        chrome.drop_menu();
        assert_eq!(chrome.menu_key(press(escape, None)), MenuStep::Nothing);
    }
}
