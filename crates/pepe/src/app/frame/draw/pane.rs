//! Слой редактора: показанная вкладка с видами, метками, окошками поиска, меню и подсказками
//! внутри редактора; предпросмотр справа.

use std::sync::Arc;

use super::{ReadOnlyOwners, Scene, Sheet};
use crate::{
    app::frame::paint_views,
    chrome::popup::{Popup, menu},
    lang::hints::hover,
    paint::{self, Painter},
    search::finders::paint_finders,
    viewers::{self, Viewers},
};
use pepe_lib::viewers::preview::Preview;

/// Редактор: под окошком поиска по проекту - вкладка, показанная до него, иначе показанная.
pub(super) fn editor(
    painter: &mut Painter,
    sheet: &mut Sheet,
    (scene, parts): (&Scene, &ReadOnlyOwners),
    (viewers, popup): (&mut Viewers, &Popup),
) {
    let (scale, area) = (sheet.scale, sheet.layout.pane);
    let (tabs, panes) = (&parts.tabs, parts.panes);
    let editor = tabs.get(panes.active()).copied();
    let grepping = scene.grepping;
    let behind = match scene.from {
        Some(index) => tabs.get(index).copied(),
        None => editor.filter(|_| !grepping),
    };
    let mut pane = sheet.pixels.canvas(area);
    let animation = (scene.animated.as_ref())
        .filter(|(path, ..)| behind.is_some_and(|editor| editor.buffer().path() == path))
        .map(|&(_, index, due)| (index, due));
    viewers.frame_drawn(animation);
    let shown_picture = behind.and_then(|editor| viewers.picture(editor.buffer().path()));
    let room = (area.width, area.height);
    let shot = shown_picture.map(|view| paint::ImageView {
        picture: &view.picture,
        zoom: view.zoom_in(room),
        frame: animation.map_or(0, |(index, _)| index),
        video: view.video.is_some(),
    });
    painter.pane(
        &mut pane,
        scale,
        (behind, &scene.other_pane_decor, shot, scene.notice.as_ref()),
        parts.caret && !grepping,
    );
    if let Some(editor) = behind {
        let path = editor.buffer().path();
        let bytes = parts.disk.bytes(path);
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
    } else if tabs.is_empty() {
        painter.empty_editor(&mut pane, scale);
    }
    // Поиск по файлу - окошком в правом верхнем углу редактора.
    let bad = parts.search.bad();
    let switches = parts.search.switches();
    if let Some(view) = (parts.prompt).findbar_view(scene.counter, bad.as_deref(), switches) {
        painter.findbar(&mut pane, scale, view);
    }
    if let Some(menu) = popup.menu().filter(|menu| !menu.window) {
        menu::paint_menu(
            painter,
            &mut pane,
            (scale, sheet.line),
            (menu, &scene.menu_off, scene.menu_at),
        );
    }
    let shown = editor.map(|editor| editor.buffer().path());
    let info = (parts.info.as_ref())
        .filter(|info| Some(info.file.as_path()) == shown && popup.menu().is_none());
    let tip = (parts.tip.as_ref()).filter(|_| popup.menu().is_none() && editor.is_some());
    hover::paint_info(painter, &mut pane, scale, (info, tip), scene.info_at);
    if let Some((label, active, hint, at)) = &scene.signature {
        painter.signature_tip(&mut pane, scale, *at, (label, active.clone()), hint);
    }
    if let Some((text, at)) = &scene.nav_hint {
        painter.point_tip(&mut pane, scale, *at, text);
    }
    paint_finders(
        painter,
        &mut pane,
        scale,
        (parts.prompt, parts.search, parts.files.tree()),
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
            off: false,
        })
        .collect();
    let at = (area.width as f64 * 0.25, area.height as f64 * 0.3);
    let view = paint::PopupView {
        at,
        scrolled: 0.0,
        rows: &rows,
        picked: step,
        look: paint::PopupKind::Menu { tall: false },
    };
    painter.set_hits_muted(true);
    painter.popup(pane, scale, view);
    painter.set_hits_muted(false);
}

/// Предпросмотр справа показанной вкладки: таблица, Markdown или SVG.
pub(super) fn preview(
    painter: &mut Painter,
    sheet: &mut Sheet,
    scene: &Scene,
    (parts, viewers): (&ReadOnlyOwners, &crate::viewers::Viewers),
) {
    let area = sheet.layout.preview;
    let Some(editor) = parts.texts.shown().filter(|_| area.width > 0) else {
        return;
    };
    let scale = sheet.scale;
    let mut aside = sheet.pixels.canvas(area);
    let ready = viewers.previewed_of(editor.buffer().path());
    match ready.and_then(|parsed| parsed.preview.clone()) {
        Some(Preview::Table(shape)) => painter.table(&mut aside, scale, editor, &shape),
        Some(Preview::Markdown(blocks)) => {
            painter.markdown(&mut aside, scale, (editor, scene.chosen), &blocks);
        }
        Some(Preview::Svg(svg)) => {
            let room = (area.width, area.height);
            let zoom = ready.and_then(|parsed| parsed.zoom);
            let shot = svg.picture.as_ref().map(|picture| paint::ImageView {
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
