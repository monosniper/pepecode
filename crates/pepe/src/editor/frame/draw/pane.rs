//! Слой редактора: показанная вкладка с видами, метками, окошками поиска, меню и подсказками
//! внутри редактора; предпросмотр справа.

use std::sync::Arc;

use super::{Parts, Scene, Sheet};
use crate::{
    chrome::{Chrome, menu},
    editor::frame::paint_views,
    lang::hover,
    paint::{self, Painter},
    search::{finders::paint_finders, prompt::Ask},
    viewers::{self, Viewers, preview::Preview},
};

/// Редактор: под окошком поиска по проекту - вкладка, показанная до него, иначе показанная.
pub(super) fn editor(
    painter: &mut Painter,
    sheet: &mut Sheet,
    (scene, parts): (&Scene, &Parts),
    (viewers, chrome): (&mut Viewers, &Chrome),
) {
    let (scale, area) = (sheet.scale, sheet.layout.pane);
    let tabs = parts.tabs;
    let editor = tabs.list.get(tabs.active);
    let grepping = scene.grepping;
    let behind = match scene.from {
        Some(index) => tabs.list.get(index),
        None => editor.filter(|_| !grepping),
    };
    let mut pane = sheet.pixels.canvas(area);
    let animation = (scene.animated.as_ref())
        .filter(|(path, _)| behind.is_some_and(|editor| editor.buffer().path() == path))
        .map(|(_, index)| *index);
    viewers.frame_drawn(animation);
    let shown_picture = behind.and_then(|editor| viewers.picture(editor.buffer().path()));
    let room = (area.width, area.height);
    let shot = shown_picture.map(|view| paint::Shot {
        picture: &view.picture,
        zoom: view.zoom_in(room),
        frame: animation.unwrap_or(0),
        video: view.video.is_some(),
    });
    painter.pane(
        &mut pane,
        scale,
        (behind, &scene.behind_decor, shot, scene.notice.as_ref()),
        parts.caret && !grepping,
    );
    if let Some(editor) = behind {
        let path = editor.buffer().path();
        let bytes = parts.file_ops.bytes(path);
        paint_views(
            painter,
            &mut pane,
            scale,
            (viewers, path, bytes),
            scene.pdf_frame,
        );
    }
    if let Some(pill) = &scene.pill {
        painter.view_pill(&mut pane, scale, pill);
    }
    if let Some(editor) = behind
        && scene.bar != 0
        && !grepping
    {
        painter.bar(&mut pane, scale, editor, scene.bar);
    }
    if let Some(editor) = editor.filter(|editor| editor.buffer().is_supported() && !grepping) {
        painter.marks(&mut pane, scale, editor, &scene.shown_decor);
    }
    if scene.welcome {
        let session = parts.session;
        painter.welcome(&mut pane, scale, session.recent(), session.picked());
    } else if tabs.list.is_empty() {
        painter.empty_editor(&mut pane, scale);
    }
    // Поиск по файлу - окошком в правом верхнем углу редактора: набранное и счётчик
    // найденного, без счётчика - пока пусто.
    let finding = (parts.find.prompt())
        .filter(|prompt| prompt.ask == Ask::Find)
        .map(|prompt| {
            let counter = Some(scene.counter)
                .filter(|&(_, count)| count > 0 || !prompt.field.text.is_empty());

            (prompt.field.input(), counter)
        });
    if let Some((input, counter)) = finding {
        painter.findbar(&mut pane, scale, input, counter);
    }
    if let Some(menu) = chrome.menu().filter(|menu| !menu.window) {
        menu::paint_menu(painter, &mut pane, scale, menu);
    }
    let shown = editor.map(|editor| editor.buffer().path());
    let info = (parts.lang.hint_info())
        .filter(|info| Some(info.file.as_path()) == shown && chrome.menu().is_none());
    let tip = (parts.lang.problem_tip()).filter(|_| chrome.menu().is_none() && editor.is_some());
    hover::paint_info(painter, &mut pane, scale, (info, tip), scene.info_at);
    if let Some((label, active, hint, at)) = &scene.signature {
        painter.signature_tip(&mut pane, scale, *at, (label, active.clone()), hint);
    }
    if let Some((text, at)) = &scene.told {
        painter.point_tip(&mut pane, scale, *at, text);
    }
    paint_finders(
        painter,
        &mut pane,
        scale,
        (parts.find, parts.files.tree()),
        (scene.modal, grepping),
        (editor, &scene.shown_decor, parts.caret),
    );
    if let Some((step, rows)) = &scene.steps {
        steps(painter, &mut pane, (scale, area), *step, rows);
    }
}

/// Шаги просмотра ветки: только показывают ход работы.
fn steps(
    painter: &mut Painter,
    pane: &mut paint::Canvas,
    (scale, area): (f32, paint::Area),
    step: usize,
    rows: &[(String, String)],
) {
    let rows: Vec<_> = (rows.iter())
        .map(|(text, hint)| paint::PopRow {
            text,
            sub: "",
            key: hint,
            marks: (&[], &[]),
            sign: paint::Sign::None,
            code: None,
            forget: false,
        })
        .collect();
    let at = (area.width as f64 * 0.25, area.height as f64 * 0.3);
    let view = paint::PopupView {
        at,
        scrolled: 0.0,
        rows: &rows,
        picked: step,
        look: paint::Look::Menu { tall: false },
    };
    painter.mute(true);
    painter.popup(pane, scale, view);
    painter.mute(false);
}

/// Предпросмотр справа показанной вкладки: таблица, Markdown или SVG.
pub(super) fn preview(painter: &mut Painter, sheet: &mut Sheet, scene: &Scene, parts: &Parts) {
    let tabs = parts.tabs;
    let area = sheet.layout.preview;
    let Some(editor) = tabs.list.get(tabs.active).filter(|_| area.width > 0) else {
        return;
    };
    let scale = sheet.scale;
    let mut aside = sheet.pixels.canvas(area);
    let ready = parts.lang.known(editor.buffer().path());
    match ready.and_then(|parsed| parsed.preview.clone()) {
        Some(Preview::Table(shape)) => painter.table(&mut aside, scale, editor, &shape),
        Some(Preview::Markdown(blocks)) => {
            painter.markdown(&mut aside, scale, (editor, scene.chosen), &blocks);
        }
        Some(Preview::Svg(svg)) => {
            let room = (area.width, area.height);
            let zoom = ready.and_then(|parsed| parsed.zoom);
            let shot = svg.picture.as_ref().map(|picture| paint::Shot {
                picture,
                zoom: viewers::zoom_in(picture, zoom, room),
                frame: 0,
                video: false,
            });
            painter.svg(&mut aside, scale, shot, svg.error.as_deref());
        }
        // Ещё не разобрано: пусто, без мигания чужим содержимым.
        None => painter.markdown(&mut aside, scale, (editor, None), &Arc::default()),
    }
}
