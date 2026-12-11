//! Слои поверх окна: затемнение под окошком поиска, граница с подписью ширины, подсказка
//! кнопки; затем окошки - настройки, ветки, меню, призраки протяжки, вопрос о файле, окошко окна.

use std::time::Instant;

use super::{ReadOnlyOwners, Scene, Sheet};
use crate::{
    chrome::{popup::Popup, popup::menu, setup::Setup, setup::settings_dialog},
    editor::pointer::Mouse,
    files::file_moves,
    paint::{self, Painter},
    search::{finders::paint_branches, prompt::msg::PromptKind},
};

/// Затемнение под окошком поиска по проекту, граница под указателем и подсказка кнопки;
/// возвращает, когда подсказке пора появиться.
pub(super) fn hints(painter: &mut Painter, sheet: &mut Sheet, scene: &Scene) -> Option<Instant> {
    let (scale, window) = (sheet.scale, sheet.window);
    let layout = &sheet.layout;
    let mut whole = sheet.pixels.canvas(window);
    if scene.grepping {
        painter.grep_scrim(&mut whole, scale, layout.pane);
    }
    if let Some((panes, grip)) = scene.grip {
        let gap = match panes {
            true => paint::pane_gap(layout),
            false => paint::panel_gap(layout),
        };
        if let Some((left, width)) = gap {
            let place = (left, width, layout.panel.top, layout.panel.height);
            let tip =
                (scene.grip_tip.as_ref()).map(|(width, hint)| (width.as_str(), hint.as_str()));
            painter.splitter(&mut whole, scale, place, grip, tip);
        }
    }

    painter.button_tip(&mut whole, scale, Instant::now())
}

/// Окошки поверх всего окна; вопрос о файле - и над настройками.
pub(super) fn modals(
    painter: &mut Painter,
    sheet: &mut Sheet,
    (scene, parts): (&Scene, &ReadOnlyOwners),
    (setup, popup, mouse): (&mut Setup, &mut Popup, &Mouse),
) {
    let (scale, window, stride) = (sheet.scale, sheet.window, sheet.pixels.stride);
    let title = sheet.layout.title.height;
    let mut whole = sheet.pixels.canvas(window);
    if let Some((section, row, rows, file, keys)) = &scene.setup {
        let body = match keys {
            Some(keys) => paint::Body::Keys(keys),
            None => paint::Body::Rows(rows),
        };
        let form = paint::Form {
            sections: &settings_dialog::SECTIONS,
            section: *section,
            body,
            pinned: 0,
            picked: *row,
            scroll: setup.setup_top() as f32,
            file,
            editing: (parts.prompt.line())
                .filter(|prompt| prompt.ask == PromptKind::Gitlab)
                .map(|prompt| prompt.field.input()),
            shift: setup.setup_shift(),
        };
        let shift = painter.form_modal(&mut whole, scale, &form);
        setup.setup_drawn(shift);
    }
    // Окошко веток - под кнопкой ветки.
    if let Some((left, lines)) = &scene.branch_view {
        let height = window.height.saturating_sub(title);
        let mut below = whole.part(0, title, stride, height);
        let branches = (*left, lines.as_slice());
        paint_branches(painter, &mut below, scale, parts.prompt, branches);
    }
    // Меню над панелью и вкладками.
    if let Some(menu) = popup.menu().filter(|menu| menu.window) {
        menu::paint_menu(
            painter,
            &mut whole,
            (scale, sheet.line),
            (menu, &scene.menu_off, scene.menu_at),
        );
    }
    if let Some((index, at)) = parts.panes.tab_animation().ghost
        && let Some(editor) = parts.tabs.get(index)
    {
        painter.tab_ghost(&mut whole, scale, editor, at);
    }
    if let Some((name, count)) = &scene.tree_ghost {
        let shift = file_moves::GHOST_SHIFT * scale;
        let at = (
            mouse.window().x as f32 + shift,
            mouse.window().y as f32 + shift,
        );
        painter.tree_ghost(&mut whole, scale, name, *count, at);
    }
    for dialog in [&scene.question, &scene.window_modal].into_iter().flatten() {
        let shift = dialog.paint(painter, &mut whole, scale, popup.dialog_shift());
        popup.dialog_drawn(shift);
    }
}
