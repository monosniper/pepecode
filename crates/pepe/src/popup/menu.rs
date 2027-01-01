//! Меню: какие строки остались после набора и фильтров и что делают клавиши.

use std::{sync::Arc, time::Instant};

use pepe_lib::{popup::menu_label, search::fuzzy::find};
use pepe_ui::{
    draw::{Icon, parts::PopupKind},
    keys::KeyAction,
    text::{Phrase, UiText, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Popup,
    msg::{Anchor, Item, ItemIcon, LocationsHeader, MenuLabel, MenuRequest},
    view::{LocationsView, OpenMenuView, VisibleItem, page_at},
};
use crate::{
    exec::{
        Responder, ViewReader,
        view::{AreaKey, OpenCause},
    },
    widget::list::{List, Rows},
};

/// Виды использований в шапке списка мест: значок и подсказка. Вид с номером `n` скрывает бит `n`
/// или цифра `n + 1`.
pub(super) const USAGE_KINDS: [(Icon, UiText); 7] = [
    (Icon::Object, UiText::ViaThis),
    (Icon::Class, UiText::ViaSelf),
    (Icon::ClassStatic, UiText::ViaStatic),
    (Icon::ImplUp, UiText::ViaParent),
    (Icon::Import, UiText::InUseImports),
    (Icon::Eye, UiText::Reading),
    (Icon::Pencil, UiText::Writing),
];

/// Действия, которые меню выполняет само; остальные его закрывают.
pub(super) const ACTS: &[KeyAction] = &[
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListFirst,
    KeyAction::ListLast,
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::RecentForget,
    KeyAction::EditBackspace,
    KeyAction::CommonCancel,
];

/// Что происходит при выборе строки.
#[derive(Debug)]
pub(super) enum MenuPurpose {
    /// Область `area` выполняет действие строки.
    Actions {
        actions: Vec<KeyAction>,
        area: AreaKey,
    },
    Answer(Responder<Popup>),
}

/// Что должен сделать владелец меню после ввода. Строки названы номерами среди всех, а не видимых.
#[derive(Debug, PartialEq)]
pub(super) enum MenuOutcome {
    Nothing,
    Close,
    Choose { item: usize, in_other_pane: bool },
    RemoveItem(usize),
    Filter(usize),
}

#[derive(Debug)]
pub(super) struct Menu {
    pub(super) purpose: MenuPurpose,
    pub(super) cause: Option<OpenCause>,
    pub(super) anchor: Anchor,
    two_line_rows: bool,
    locations_header: Option<LocationsHeader>,
    items: Arc<[Item]>,
    typed_text: String,
    /// Незавершённый текст IME: виден за набранным, но строк ещё не отбирает.
    preedit: String,
    visible_items: Arc<[VisibleItem]>,
    list: List,
}

/// Номера букв `text`, которые совпали с набранным `typed_text`; `None` - не совпало.
fn matched_letters(text: &str, typed_text: &str) -> Option<Vec<usize>> {
    find(typed_text, text).map(|fuzzy_match| fuzzy_match.letters())
}

/// Значок пункта меню; он есть у действий git и форматирования.
fn action_icon(action: KeyAction) -> Option<Icon> {
    Some(match action {
        KeyAction::GitCommitAndPush => Icon::Send,
        KeyAction::GitAmend => Icon::Pencil,
        KeyAction::GitUndoCommit | KeyAction::GitRevertFile => Icon::Undo,
        KeyAction::CodeFormat => Icon::List,
        KeyAction::GitOpenFile => Icon::File,
        KeyAction::GitFileHistory | KeyAction::GitLinesHistory => Icon::History,
        _ => return None,
    })
}

impl Menu {
    pub(super) fn with_actions(
        (actions, enabled, labels): (Vec<KeyAction>, &[KeyAction], Vec<MenuLabel>),
        (cause, area): (OpenCause, AreaKey),
        anchor: Anchor,
    ) -> Self {
        let item = |&action: &KeyAction| {
            let (text, key) = menu_label(action, enabled.contains(&action));
            let own_label = labels.iter().find(|label| label.action == action);
            let (text, detail) = match own_label {
                Some(label) => (label.title.clone(), label.detail.clone()),
                None => (text.to_owned(), String::new()),
            };

            Item {
                text,
                is_tall: !detail.is_empty(),
                detail,
                key: Some(key),
                icon: action_icon(action).map(ItemIcon::Action),
                ..Item::default()
            }
        };
        let request = MenuRequest {
            cause: Some(cause),
            anchor,
            items: actions.iter().map(item).collect(),
            two_line_rows: false,
            locations_header: None,
        };

        Self::new(request, MenuPurpose::Actions { actions, area })
    }

    pub(super) fn new(request: MenuRequest, purpose: MenuPurpose) -> Self {
        let MenuRequest {
            cause,
            anchor,
            items,
            two_line_rows,
            locations_header,
        } = request;
        let mut menu = Menu {
            purpose,
            cause,
            anchor,
            two_line_rows,
            locations_header,
            items: items.into(),
            typed_text: String::new(),
            preedit: String::new(),
            visible_items: Arc::default(),
            list: List::default(),
        };
        menu.refilter();

        menu
    }

    /// Сколько строк меню видно сразу.
    pub(super) fn page(&self, views: &ViewReader) -> usize {
        let kind = match self.locations_header {
            Some(_) => PopupKind::Locations {
                title: "",
                name: "",
                typed_text: "",
                counter: "",
                filters: &[],
                is_wide: false,
            },
            None => PopupKind::Menu {
                is_tall: self.two_line_rows,
                tall_rows: self.tall_row_count(),
            },
        };

        page_at(&self.anchor, kind, views)
    }

    /// Сколько видимых строк выше остальных.
    fn tall_row_count(&self) -> usize {
        let items = self.visible_items.iter().map(|row| &self.items[row.item]);

        items.filter(|item| item.is_tall).count()
    }

    /// Листает ли меню колесо: видимых строк больше, чем помещается (`page`).
    pub(super) fn is_scrollable(&self, page: usize) -> bool {
        self.visible_items.len() > page
    }

    /// Выбирает строку нынешнего значения, если такая есть.
    pub(super) fn select_checked(&mut self, page: usize, now: Instant) {
        let is_checked = |visible_item: &VisibleItem| {
            self.items[visible_item.item].icon == Some(ItemIcon::Check)
        };
        if let Some(row) = self.visible_items.iter().position(is_checked) {
            self.list.select(row, self.rows(page), now);
        }
    }

    fn rows(&self, page: usize) -> Rows<'static> {
        Rows::Even {
            count: self.visible_items.len(),
            page,
        }
    }

    fn hidden_kinds(&self) -> Option<u8> {
        self.locations_header
            .as_ref()
            .and_then(|header| header.hidden_kinds)
    }

    /// Оставляет строки, в тексте которых нашлось набранное, а если его там нет - то в подписи. У
    /// строк кода текст одинаков, поэтому ищут только в подписи. Выбирается первая строка.
    fn refilter(&mut self) {
        let hidden_kinds = self.hidden_kinds().unwrap_or(0);
        let find_marks = |item: &Item| {
            let in_detail = || Some((Vec::new(), matched_letters(&item.detail, &self.typed_text)?));
            let in_text = || Some((matched_letters(&item.text, &self.typed_text)?, Vec::new()));

            match item.code {
                Some(_) => in_detail(),
                None => in_text().or_else(in_detail),
            }
        };
        let rows = self.items.iter().enumerate();
        self.visible_items = rows
            .filter(|(_, item)| item.usage_kinds & hidden_kinds == 0)
            .filter_map(|(item, row)| find_marks(row).map(|marks| VisibleItem { item, marks }))
            .collect();
        self.list = List::default();
    }

    /// Заменяет строки меню; прокрученный список стоит на месте. Выбранной остаётся строка с тем же
    /// местом в файле, а если её больше нет - строка с тем же номером.
    pub(super) fn replace_items(&mut self, items: Vec<Item>, page: usize, now: Instant) {
        let is_same_place = |(old, new): (&Item, &Item)| old.location == new.location;
        let are_same_rows =
            self.items.len() == items.len() && self.items.iter().zip(&items).all(is_same_place);
        let (row_range, old_rows) = (self.rows(page), Arc::clone(&self.visible_items));
        let list = std::mem::take(&mut self.list);
        let selected = list.selected();
        let location = (self.visible_items.get(selected))
            .and_then(|row| self.items[row.item].location.clone());
        self.items = items.into();
        self.refilter();
        let item_indices =
            |rows: &[VisibleItem]| rows.iter().map(|row| row.item).collect::<Vec<_>>();
        self.list = list;
        if are_same_rows && item_indices(&old_rows) == item_indices(&self.visible_items) {
            return;
        }
        let is_same_location =
            |visible_item: &VisibleItem| self.items[visible_item.item].location == location;
        let same_row = location
            .is_some()
            .then(|| self.visible_items.iter().position(is_same_location));
        let row = same_row.flatten().unwrap_or(selected);
        let rows = (row_range, self.rows(page));
        self.list.replace_rows(row, rows, now);
    }

    /// Скрывает использования вида `bit` или показывает их снова.
    pub(super) fn filter(&mut self, bit: usize) -> MenuOutcome {
        let hidden_kinds = self
            .locations_header
            .as_mut()
            .and_then(|header| header.hidden_kinds.as_mut());
        let Some(hidden_kinds) = hidden_kinds.filter(|_| bit < USAGE_KINDS.len()) else {
            return MenuOutcome::Nothing;
        };
        *hidden_kinds ^= 1 << bit;
        self.refilter();

        MenuOutcome::Filter(bit)
    }

    pub(super) fn compose(&mut self, preedit: String) -> MenuOutcome {
        self.preedit = preedit;

        MenuOutcome::Nothing
    }

    pub(super) fn type_text(&mut self, text: &str) -> MenuOutcome {
        self.preedit.clear();
        // В списке использований цифра переключает их вид, а не набирается.
        let kind_bit = text
            .parse::<usize>()
            .ok()
            .and_then(|digit| digit.checked_sub(1));
        if let (Some(bit), Some(_)) = (
            kind_bit.filter(|&bit| bit < USAGE_KINDS.len()),
            self.hidden_kinds(),
        ) {
            return self.filter(bit);
        }
        self.typed_text.push_str(text);
        self.refilter();

        MenuOutcome::Nothing
    }

    /// Выполняет действие клавиши. С Shift выбранное открывается в соседней панели.
    pub(super) fn act(
        &mut self,
        action: KeyAction,
        is_shift_held: bool,
        (page, now): (usize, Instant),
    ) -> MenuOutcome {
        let has_removable = self.items.iter().any(|item| item.removable);
        let selected = self
            .visible_items
            .get(self.list.selected())
            .map(|row| row.item);
        // Действие, чьё сочетание подписано у выбранной строки, выбирает её.
        let labeled_item = selected.filter(|&item| self.items[item].key == Some(action));
        match action {
            KeyAction::CommonCancel => MenuOutcome::Close,
            KeyAction::RecentForget if has_removable => {
                match selected.filter(|&item| self.items[item].removable) {
                    Some(item) => MenuOutcome::RemoveItem(item),
                    None => MenuOutcome::Nothing,
                }
            }
            _ if let Some(item) = labeled_item => MenuOutcome::Choose {
                item,
                in_other_pane: false,
            },
            KeyAction::EditBackspace if !self.typed_text.is_empty() => {
                self.typed_text.pop();
                self.refilter();

                MenuOutcome::Nothing
            }
            KeyAction::ListAccept | KeyAction::ListOpenAside => {
                selected.map_or(MenuOutcome::Nothing, |item| {
                    let in_other_pane = is_shift_held || action == KeyAction::ListOpenAside;

                    MenuOutcome::Choose {
                        item,
                        in_other_pane,
                    }
                })
            }
            _ => match self.list.step(action, self.rows(page), true, |_| false) {
                Some(row) => {
                    self.list.select(row, self.rows(page), now);

                    MenuOutcome::Nothing
                }
                None => self.unhandled_key(),
            },
        }
    }

    /// Клавиша, которой у меню нет, закрывает его. Меню, в котором после набора не осталось строк,
    /// ждёт, пока набранное исправят.
    pub(super) fn unhandled_key(&self) -> MenuOutcome {
        match self.visible_items.is_empty() {
            true => MenuOutcome::Nothing,
            false => MenuOutcome::Close,
        }
    }

    /// Номер видимой строки `row` среди всех.
    pub(super) fn item(&self, row: usize) -> Option<usize> {
        self.visible_items
            .get(row)
            .map(|visible_item| visible_item.item)
    }

    pub(super) fn wheel(
        &mut self,
        wheel: (MouseScrollDelta, TouchPhase),
        line_height: usize,
        (page, now): (usize, Instant),
    ) {
        self.list
            .wheel(wheel, line_height as f64, self.rows(page), now);
    }

    /// Верх видимой части, нарисованный в `now`.
    pub(super) fn drawn_top(&self, now: Instant) -> f64 {
        self.list.drawn_top(now)
    }

    pub(super) fn animation_end(&self, now: Instant) -> Option<Instant> {
        self.list.animation_end(now)
    }

    /// Вид меню. Серыми становятся строки, для которых `is_disabled` вернула `true`.
    pub(super) fn view(
        &self,
        mut is_disabled: impl FnMut(KeyAction, &AreaKey) -> bool,
    ) -> OpenMenuView {
        let disabled = match &self.purpose {
            MenuPurpose::Actions { actions, area } => self
                .visible_items
                .iter()
                .map(|row| is_disabled(actions[row.item], area))
                .collect(),
            MenuPurpose::Answer(_) => Vec::new(),
        };

        OpenMenuView {
            items: Arc::clone(&self.items),
            visible_items: Arc::clone(&self.visible_items),
            disabled,
            selected: self.list.selected(),
            top: self.list.top(),
            two_line_rows: self.two_line_rows,
            typed_text: format!("{}{}", self.typed_text, self.preedit),
            places: self
                .locations_header
                .as_ref()
                .map(|header| self.locations_header(header)),
        }
    }

    /// Шапка списка мест: сколько их всего, сколько видно и сколько скрыто.
    fn locations_header(&self, header: &LocationsHeader) -> LocationsView {
        let (visible_count, total) = (self.visible_items.len(), self.items.len());
        let hidden_kinds = header.hidden_kinds.unwrap_or(0);
        let hidden_items = self
            .items
            .iter()
            .filter(|item| item.usage_kinds & hidden_kinds != 0);
        let counter = match hidden_items.count() {
            _ if visible_count == total => total.to_string(),
            0 => Phrase::OfTotal {
                at: visible_count,
                total,
            }
            .to_string(),
            hidden_count => Phrase::OfTotalHidden {
                at: visible_count,
                total,
                hidden_count,
            }
            .to_string(),
        };

        LocationsView {
            title: format!("{} · {total}", t(header.title)),
            name: header.name.clone(),
            counter,
            hidden_kinds: header.hidden_kinds,
        }
    }
}

#[cfg(test)]
mod tests {
    use pepe_lib::nav::locations::usage_kinds;

    use super::*;
    use crate::{exec::view::Point, layout::view::WINDOW_BACKGROUND};

    /// Каждому биту `usage_kinds` отвечает своя кнопка отбора.
    #[test]
    fn every_kind_of_usage_has_its_button() {
        let kinds = [
            usage_kinds("$this->", " = 1;"),
            usage_kinds("self::", ";"),
            usage_kinds("static::", ";"),
            usage_kinds("parent::", ";"),
            usage_kinds("use ", ";"),
        ];
        let all_kinds = kinds.iter().fold(0, |all, kinds| all | kinds);
        assert_eq!(u32::from(all_kinds), (1 << USAGE_KINDS.len()) - 1);
    }

    fn items(count: usize, detail: &str) -> Vec<Item> {
        let item = |line| Item {
            detail: detail.into(),
            location: Some(("/p/a".into(), line)),
            ..Item::default()
        };

        (0..count).map(item).collect()
    }

    /// Прокрученный список стоит на месте, сменился ли у строк только вид или их самих стало другое
    /// число. Выбранная строка, которую было видно, видна и дальше.
    #[test]
    #[expect(clippy::disallowed_methods, reason = "часы тестов")]
    fn new_rows_do_not_move_the_list() {
        let (now, page) = (Instant::now(), 5);
        let request = MenuRequest {
            cause: None,
            anchor: Anchor::Point(Point { x: 0.0, y: 0.0 }),
            items: items(40, "а"),
            two_line_rows: false,
            locations_header: None,
        };
        let purpose = MenuPurpose::Actions {
            actions: Vec::new(),
            area: WINDOW_BACKGROUND,
        };
        let mut menu = Menu::new(request, purpose);
        let rows = menu.rows(page);
        let notch = MouseScrollDelta::LineDelta(0.0, -5.0);
        menu.list.wheel((notch, TouchPhase::Moved), 20.0, rows, now);
        let top = menu.list.top();
        assert!(top > 0.0);
        menu.replace_items(items(40, "б"), page, now);
        assert_eq!((menu.list.top(), menu.list.selected()), (top, 0));
        menu.replace_items(items(39, "б"), page, now);
        assert_eq!((menu.list.top(), menu.list.selected()), (top, 0));
        // Место строк за концом короткого списка - его конец.
        menu.replace_items(items(page + 2, "б"), page, now);
        assert_eq!((menu.list.top(), menu.list.selected()), (2.0, 0));

        menu.list.select(page + 1, menu.rows(page), now);
        let mut later_items = items(40, "б");
        later_items.rotate_right(20);
        menu.replace_items(later_items, page, now);
        let (top, selected) = (menu.list.top(), menu.list.selected());
        assert_eq!(selected, page + 21, "то же место в файле");
        assert!((top..top + page as f64).contains(&(selected as f64)));
    }
}
