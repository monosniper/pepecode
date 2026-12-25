//! Шаг выбора в списках по действию раскладки.

use pepe_ui::keys::KeyAction;

/// Сдвиг, которого хватит, чтобы довести любой список до края.
const TO_EDGE: f64 = 1e9;

/// Шаг в списке; знак числа задаёт направление.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ListStep {
    Line(isize),
    Page(isize),
    Edge(isize),
}

/// Какой шаг делает действие; таблица одна на все списки.
fn step_for_action(action: Option<KeyAction>) -> Option<ListStep> {
    match action? {
        KeyAction::ListUp | KeyAction::ListExtendUp => Some(ListStep::Line(-1)),
        KeyAction::ListDown | KeyAction::ListExtendDown => Some(ListStep::Line(1)),
        KeyAction::ListPageUp => Some(ListStep::Page(-1)),
        KeyAction::ListPageDown => Some(ListStep::Page(1)),
        KeyAction::ListFirst => Some(ListStep::Edge(-1)),
        KeyAction::ListLast => Some(ListStep::Edge(1)),
        _ => None,
    }
}

/// Насколько действие `action` прокручивает список без выбора: на `line_height`, на `page_height`
/// или до края. `None` - действие не прокручивает.
pub fn scroll_lines(action: Option<KeyAction>, line_height: f64, page_height: f64) -> Option<f64> {
    step_for_action(action).map(|list_step| match list_step {
        ListStep::Line(direction) => direction as f64 * line_height,
        ListStep::Page(direction) => direction as f64 * page_height,
        ListStep::Edge(direction) => direction as f64 * TO_EDGE,
    })
}

/// Новая выбранная строка после действия `action` в списке из `count` строк, где видно `page`
/// строк, а выбрана `selected`. Шаг останавливается у края, а не идёт по кругу. К краям списка
/// действие ведёт только с `has_edges`: у списка под строкой ввода Home и End остаются полю.
/// Строки, для которых верно `is_skipped` (заголовки групп), пропускаются в сторону шага. `None` -
/// действие не для списка, или список пуст.
pub fn next_selected(
    action: Option<KeyAction>,
    selected: usize,
    (count, page): (usize, usize),
    has_edges: bool,
    is_skipped: impl Fn(usize) -> bool,
) -> Option<usize> {
    let step =
        step_for_action(action).filter(|step| has_edges || !matches!(step, ListStep::Edge(_)))?;
    let last = count.checked_sub(1)?;
    let (target, search_direction) = match step {
        ListStep::Line(direction) => (selected.saturating_add_signed(direction), direction),
        ListStep::Page(direction) => (
            selected.saturating_add_signed(direction * page.max(1) as isize),
            direction,
        ),
        ListStep::Edge(direction) if direction < 0 => (0, 1),
        ListStep::Edge(_) => (last, -1),
    };

    Some(nearest_selectable(
        target.min(last),
        search_direction,
        last,
        is_skipped,
    ))
}

/// Ближайшая к `row` строка списка, которую не нужно пропускать. Поиск идёт до строки `last` в
/// сторону `direction`, а если там такой нет - в обратную; если пропускаются все строки, ответ -
/// `row`.
pub fn nearest_selectable(
    row: usize,
    direction: isize,
    last: usize,
    is_skipped: impl Fn(usize) -> bool,
) -> usize {
    let find_selectable = |mut row: usize, direction: isize| loop {
        if !is_skipped(row) {
            return Some(row);
        }
        row = row
            .checked_add_signed(direction)
            .filter(|&next| next <= last)?;
    };

    find_selectable(row, direction)
        .or_else(|| find_selectable(row, -direction))
        .unwrap_or(row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_keys_stop_at_the_edges_page_and_step_over_skipped_rows() {
        let none_skipped = |_| false;
        let (up_action, down_action) = (Some(KeyAction::ListUp), Some(KeyAction::ListDown));
        let (home, end) = (Some(KeyAction::ListFirst), Some(KeyAction::ListLast));
        assert_eq!(
            next_selected(down_action, 9, (10, 4), true, none_skipped),
            Some(9)
        );
        assert_eq!(
            next_selected(up_action, 0, (10, 4), true, none_skipped),
            Some(0)
        );
        assert_eq!(
            next_selected(
                Some(KeyAction::ListPageDown),
                3,
                (10, 4),
                true,
                none_skipped
            ),
            Some(7)
        );
        assert_eq!(
            next_selected(
                Some(KeyAction::ListPageDown),
                7,
                (10, 4),
                true,
                none_skipped
            ),
            Some(9)
        );
        assert_eq!(
            next_selected(Some(KeyAction::ListPageUp), 2, (10, 4), true, none_skipped),
            Some(0)
        );
        assert_eq!(next_selected(end, 2, (10, 4), true, none_skipped), Some(9));
        assert_eq!(next_selected(home, 5, (10, 4), true, none_skipped), Some(0));
        // У списка под строкой ввода Home и End остаются полю, а пустой список не обрабатывает ни
        // одного действия.
        assert_eq!(next_selected(home, 5, (10, 4), false, none_skipped), None);
        assert_eq!(
            next_selected(down_action, 0, (0, 4), true, none_skipped),
            None
        );
        assert_eq!(
            next_selected(Some(KeyAction::ListAccept), 0, (10, 4), true, none_skipped),
            None
        );
        // Заголовки 0 и 4 пропускаются в сторону шага, а у края - в обратную.
        let is_title = |row| row == 0 || row == 4;
        assert_eq!(
            next_selected(down_action, 3, (10, 4), true, is_title),
            Some(5)
        );
        assert_eq!(
            next_selected(up_action, 5, (10, 4), true, is_title),
            Some(3)
        );
        assert_eq!(
            next_selected(up_action, 1, (10, 4), true, is_title),
            Some(1)
        );
        assert_eq!(next_selected(home, 7, (10, 4), true, is_title), Some(1));
        assert_eq!(nearest_selectable(0, 1, 9, is_title), 1);
        assert_eq!(scroll_lines(end, 1.0, 5.0), Some(TO_EDGE));
        assert_eq!(
            scroll_lines(Some(KeyAction::ListPageUp), 1.0, 5.0),
            Some(-5.0)
        );
    }
}
