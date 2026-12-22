//! Шаг выбора в списках по действию раскладки.

use pepe_ui::keys::KeyAction;

/// Сдвиг в строках, который заведомо доводит список до края.
const TO_EDGE: f64 = 1e9;

/// Шаг в списке; знак - направление.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ListStep {
    Line(isize),
    Page(isize),
    Edge(isize),
}

/// Общая таблица шага всех списков: строка, страница, край.
fn step_for_action(act: Option<KeyAction>) -> Option<ListStep> {
    match act? {
        KeyAction::ListUp | KeyAction::ListExtendUp => Some(ListStep::Line(-1)),
        KeyAction::ListDown | KeyAction::ListExtendDown => Some(ListStep::Line(1)),
        KeyAction::ListPageUp => Some(ListStep::Page(-1)),
        KeyAction::ListPageDown => Some(ListStep::Page(1)),
        KeyAction::ListFirst => Some(ListStep::Edge(-1)),
        KeyAction::ListLast => Some(ListStep::Edge(1)),
        _ => None,
    }
}

/// Строки прокрутки списка без выбора действием `act`: `step` - на строку, `page` - на
/// страницу, края - к краям. `None` - действие не листает.
pub fn scroll_lines(act: Option<KeyAction>, step: f64, page: f64) -> Option<f64> {
    step_for_action(act).map(|shift| match shift {
        ListStep::Line(sign) => sign as f64 * step,
        ListStep::Page(sign) => sign as f64 * page,
        ListStep::Edge(sign) => sign as f64 * TO_EDGE,
    })
}

/// Выбор действием `act` в списке из `count` строк при `page` видимых, выбрана `selected`.
/// Строки и страницы упираются в края, а не идут по кругу; края - если `edges` (у списка под
/// строкой ввода Home и End остаются полю). Строки, для которых `skip` истинно (заголовки
/// групп), переступаются в сторону шага. `None` - действие не для списка или он пуст.
pub fn next_selected(
    act: Option<KeyAction>,
    selected: usize,
    (count, page): (usize, usize),
    edges: bool,
    skip: impl Fn(usize) -> bool,
) -> Option<usize> {
    let shift =
        step_for_action(act).filter(|shift| edges || !matches!(shift, ListStep::Edge(_)))?;
    let last = count.checked_sub(1)?;
    let (to, toward) = match shift {
        ListStep::Line(sign) => (selected.saturating_add_signed(sign), sign),
        ListStep::Page(sign) => (
            selected.saturating_add_signed(sign * page.max(1) as isize),
            sign,
        ),
        ListStep::Edge(sign) if sign < 0 => (0, 1),
        ListStep::Edge(_) => (last, -1),
    };

    Some(nearest_selectable(to.min(last), toward, last, skip))
}

/// Ближайшая к `at` строка списка до `last`, которую не нужно переступать: сначала в сторону
/// `toward`, у края - в обратную; все переступаются - `at`.
pub fn nearest_selectable(
    at: usize,
    toward: isize,
    last: usize,
    skip: impl Fn(usize) -> bool,
) -> usize {
    let free = |mut at: usize, toward: isize| loop {
        if !skip(at) {
            return Some(at);
        }
        at = at.checked_add_signed(toward).filter(|&next| next <= last)?;
    };

    free(at, toward).or_else(|| free(at, -toward)).unwrap_or(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_keys_stop_at_the_edges_page_and_step_over_skipped_rows() {
        let none = |_| false;
        let (up, down) = (Some(KeyAction::ListUp), Some(KeyAction::ListDown));
        let (home, end) = (Some(KeyAction::ListFirst), Some(KeyAction::ListLast));
        assert_eq!(next_selected(down, 9, (10, 4), true, none), Some(9));
        assert_eq!(next_selected(up, 0, (10, 4), true, none), Some(0));
        assert_eq!(
            next_selected(Some(KeyAction::ListPageDown), 3, (10, 4), true, none),
            Some(7)
        );
        assert_eq!(
            next_selected(Some(KeyAction::ListPageDown), 7, (10, 4), true, none),
            Some(9)
        );
        assert_eq!(
            next_selected(Some(KeyAction::ListPageUp), 2, (10, 4), true, none),
            Some(0)
        );
        assert_eq!(next_selected(end, 2, (10, 4), true, none), Some(9));
        assert_eq!(next_selected(home, 5, (10, 4), true, none), Some(0));
        // У списка под строкой ввода Home и End остаются полю; пустой список клавиш не берёт.
        assert_eq!(next_selected(home, 5, (10, 4), false, none), None);
        assert_eq!(next_selected(down, 0, (0, 4), true, none), None);
        assert_eq!(
            next_selected(Some(KeyAction::ListAccept), 0, (10, 4), true, none),
            None
        );
        // Заголовки 0 и 4 переступаются в сторону шага, у края - обратно.
        let title = |row| row == 0 || row == 4;
        assert_eq!(next_selected(down, 3, (10, 4), true, title), Some(5));
        assert_eq!(next_selected(up, 5, (10, 4), true, title), Some(3));
        assert_eq!(next_selected(up, 1, (10, 4), true, title), Some(1));
        assert_eq!(next_selected(home, 7, (10, 4), true, title), Some(1));
        assert_eq!(nearest_selectable(0, 1, 9, title), 1);
        assert_eq!(scroll_lines(end, 1.0, 5.0), Some(TO_EDGE));
        assert_eq!(
            scroll_lines(Some(KeyAction::ListPageUp), 1.0, 5.0),
            Some(-5.0)
        );
    }
}
