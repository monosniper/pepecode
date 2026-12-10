//! Слои вокруг редактора: заголовок и вкладки, другая панель, колонка авторов, панель файлов,
//! строка статуса, края частей окна и полосы просмотра.

use std::ops::Range;

use super::{ReadOnlyOwners, Scene, Sheet};
use crate::{
    editor::{frame::paint_views, pointer::Mouse},
    files::panel_view::paint_panel,
    paint::{self, Painter},
    viewers::{BarTexts, Viewers},
};

/// Заголовок, вкладки своей панели, другая панель с её вкладками, место броска вкладки и
/// колонка авторов строк.
pub(super) fn tabs(
    painter: &mut Painter,
    sheet: &mut Sheet,
    (scene, parts): (&Scene, &ReadOnlyOwners),
    (viewers, mouse): (&Viewers, &Mouse),
) {
    let (scale, tabs, files) = (sheet.scale, parts.tabs, parts.files);
    let (title_area, tabs_area) = (sheet.layout.title, sheet.layout.tabs);
    let mut title = sheet.pixels.canvas(title_area);
    let heading = paint::Heading {
        project: &scene.heading.0,
        branch: &scene.heading.1,
        checkout: parts.review.base().is_none(),
    };
    painter.title(&mut title, scale, heading, sheet.maximized);
    let own = &scene.own;
    let mut strip = sheet.pixels.canvas(tabs_area);
    let places = (tabs.active.saturating_sub(own.start), tabs.top, own.start);
    let marked = parts.review.reviewed();
    let ghost = tabs.tab_animation.ghost.map(|(index, _)| index);
    let moved = |span: &Range<usize>| {
        let shifts = tabs.tab_animation.shifts.get(span.clone()).unwrap_or(&[]);
        let hidden = ghost.filter(|index| span.contains(index));
        (shifts, hidden.map(|index| index - span.start))
    };
    let focused = !files.browsing();
    // Подсказка вкладки под указателем - путь файла; на протяжке её нет.
    let tab_tip = match mouse.hovered_target() {
        paint::Target::Tab(index, false) if tabs.drag.is_none() => {
            let home = crate::platform::home().unwrap_or_default();
            (tabs.list.get(index)).map(|tab| {
                crate::infra::util::located(tab.buffer().path(), files.tree().root(), &home)
            })
        }
        _ => None,
    };
    let (tab_tip, root) = (tab_tip.as_deref(), files.tree().root());
    let shown_tabs = &tabs.list[own.clone()];
    painter.tabs(
        &mut strip,
        scale,
        shown_tabs,
        places,
        focused,
        marked,
        moved(own),
        tab_tip,
        root,
    );
    if let (Some((layout, index)), Some(other)) = (&scene.other_parts, &scene.other) {
        let editor = &tabs.list[*index];
        let path = editor.buffer().path();
        let mut pane = sheet.pixels.canvas(layout.pane);
        let room = (layout.pane.width, layout.pane.height);
        let shot = viewers.picture(path).map(|view| paint::ImageView {
            picture: &view.picture,
            zoom: view.zoom_in(room),
            frame: 0,
            video: view.video.is_some(),
        });
        let parts_of = (Some(editor), &other.decor, shot, other.notice.as_ref());
        painter.other_pane(&mut pane, scale, parts_of);
        let views = (viewers, path, other.bytes);
        paint_views(painter, &mut pane, scale, views, Some(other.frame));
        if let Some(pill) = &other.pill {
            painter.view_pill(&mut pane, scale, pill);
        }
        let span = &scene.other_span;
        let mut strip = sheet.pixels.canvas(layout.tabs);
        let places = (index - span.start, tabs.panes.other_top, span.start);
        let others = &tabs.list[span.clone()];
        painter.tabs(
            &mut strip,
            scale,
            others,
            places,
            false,
            marked,
            moved(span),
            tab_tip,
            root,
        );
    }
    if let Some(area) = scene.drop_zone {
        painter.drop_zone(&mut sheet.pixels.canvas(area));
    }
    let blame = sheet.layout.blame;
    if let (Some(editor), Some(blames), true) =
        (tabs.list.get(tabs.active), &scene.authors, blame.width > 0)
    {
        painter.authors(&mut sheet.pixels.canvas(blame), scale, blames, editor);
    }
}

/// Панель файлов и строка статуса.
pub(super) fn panel(
    painter: &mut Painter,
    sheet: &mut Sheet,
    scene: &Scene,
    parts: &ReadOnlyOwners,
) {
    let (scale, files) = (sheet.scale, parts.files);
    let editor = parts.tabs.list.get(parts.tabs.active);
    paint_panel(
        painter,
        (&mut *sheet.pixels.frame, sheet.pixels.stride, &sheet.layout),
        scale,
        (parts.find, files.tree(), parts.file_ops),
        scene.head.view(),
        (
            editor,
            files.found(),
            files.browsing(),
            parts.review.reviewed(),
            scene.drop_row,
        ),
    );
    let problems = (scene.shown_decor.problems.iter()).fold((0, 0), |(errors, warnings), place| {
        match place.3 {
            true => (errors + 1, warnings),
            false => (errors, warnings + 1),
        }
    });
    let line = &scene.status;
    let status = paint::Status {
        path: &line.path,
        problems,
        text: &line.text,
        notice: (line.notice.as_ref()).map(|(text, tone)| (text.as_str(), *tone)),
        notice_link: line.link,
        job: (line.job.as_ref()).map(|(label, percent, turn)| paint::Job {
            label,
            percent: *percent,
            turn: *turn,
        }),
        input: (parts.find.prompt())
            .filter(|_| scene.status_input)
            .map(|prompt| prompt.field.input()),
        items: &line.items,
        encoding: line.encoding,
        served: line.served,
        position: &line.position,
    };
    let area = sheet.layout.status;
    painter.status(&mut sheet.pixels.canvas(area), scale, &status);
}

/// Края частей окна, полоска у края, полосы над просмотрами и хлебные крошки под редакторами.
pub(super) fn edges(painter: &mut Painter, sheet: &mut Sheet, scene: &Scene) {
    let (scale, window) = (sheet.scale, sheet.window);
    let layout = &sheet.layout;
    let other_layout = scene.other_parts.as_ref().map(|(parts, _)| parts);
    let other = (other_layout.filter(|parts| parts.bar.height > 0)).zip(scene.other.as_ref());
    let own = (layout.bar.height > 0).then_some(layout.bar);
    // Крошки - до рамы: скругление нижних углов листа ложится поверх них.
    if let Some((parts, other)) = other
        && let Some(crumbs) = &other.crumbs
    {
        painter.set_hits_muted(true);
        painter.crumbs(&mut sheet.pixels.canvas(parts.bar), scale, crumbs);
        painter.set_hits_muted(false);
    }
    if let (Some(bar), Some(crumbs)) = (own, &scene.crumbs) {
        painter.crumbs(&mut sheet.pixels.canvas(bar), scale, crumbs);
    }
    let mut whole = sheet.pixels.canvas(window);
    painter.draw_island_frame(&mut whole, scale, layout, other_layout);
    painter.rail(&mut whole, scale, layout.rail);
    if let Some((parts, other)) = other
        && other.crumbs.is_none()
    {
        painter.set_hits_muted(true);
        view_bar(
            painter,
            &mut sheet.pixels.canvas(parts.bar),
            scale,
            &other.bar,
        );
        painter.set_hits_muted(false);
    }
    if let (Some(bar), None, Some(texts)) = (own, &scene.crumbs, &scene.bar_texts) {
        view_bar(painter, &mut sheet.pixels.canvas(bar), scale, texts);
    }
}

fn view_bar(painter: &mut Painter, strip: &mut paint::Canvas, scale: f32, texts: &BarTexts) {
    let facts: Vec<&str> = texts.details.iter().map(String::as_str).collect();
    let bar = paint::ViewBar {
        name: &texts.name,
        details: &facts,
        aside: &texts.aside,
        actions: &texts.actions,
    };
    painter.view_bar(strip, scale, &bar);
}
