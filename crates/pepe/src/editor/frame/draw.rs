//! Отрисовка окна целиком: данные кадра, части окна по слоям, окошки поверх.

use std::{num::NonZeroU32, sync::Arc, time::Instant};

use pepe_core::Cursor;

use super::{OtherPane, finders::paint_finders, paint_views, panel::paint_panel};
use crate::text::{Phrase, Text, t};
use crate::{
    app::{App, EMPTY, Outcome, PANEL_WIDTH},
    chrome::{menu, settings_dialog},
    editor::{
        layout::layout,
        layout::{other_layout, scale},
        panes,
    },
    files::file_moves,
    lang::hover,
    search::prompt::Ask,
    viewers,
};
use crate::{
    paint::{self, Canvas, Zone},
    viewers::preview::Preview,
};

impl App {
    pub(crate) fn draw(&mut self) -> Outcome {
        let now = Instant::now();
        // Высоты оформленных докблоков - по ширине области, в которой их вкладка показана.
        if let Some(surface) = &self.surface {
            let window = surface.window();
            let scale = scale(window, self.split);
            let width = layout(window, self.split).pane.width;
            let other = (other_layout(window, self.split).map(|parts| parts.pane.width))
                .zip(self.tabs.panes.shown_other());
            self.lay_docs(self.tabs.active, width, scale);
            if let Some((width, index)) = other {
                self.lay_docs(index, width, scale);
            }
        }
        let gliding = self.tick(now);
        let bar = self.bar(now);
        // Протягиваемая вкладка над правой половиной редактора: место новой панели.
        let target = (self.tabs.drag)
            .filter(|drag| drag.moving)
            .and_then(|drag| drag.target);
        let drop_zone = (self.surface.as_ref())
            .filter(|_| target == Some(panes::TabDrop::Split))
            .map(|surface| {
                let pane = layout(surface.window(), self.split).pane;
                let half = pane.width / 2;
                paint::Area {
                    left: pane.left + half,
                    width: pane.width - half,
                    ..pane
                }
            });
        let branch_view = self.branch_popup().then(|| self.branch_lines());
        let (drop_row, tree_ghost) = (self.drop_row(), self.tree_ghost());
        // Другая панель: её показанная вкладка с оформлением, надписью, пилюлей и полосой вида.
        let len = self.tabs.list.len();
        let right = self.tabs.panes.right(self.tabs.active);
        let other_parts = (self.surface.as_ref())
            .and_then(|surface| other_layout(surface.window(), self.split))
            .zip(self.tabs.panes.shown_other())
            .filter(|(_, index)| *index < len);
        let other_scale =
            (self.surface.as_ref()).map_or(1.0, |surface| scale(surface.window(), self.split));
        let other = other_parts.as_ref().map(|(parts, index)| {
            let path = self.tabs.list[*index].buffer().path().to_owned();
            let frame = self.pdf_frame_of(parts.pane, other_scale);
            OtherPane {
                decor: self.decor(&self.tabs.list[*index]),
                notice: self.notice_of(&path),
                pill: self.pill_of(&path),
                bar: self.bar_texts(&path),
                bytes: self.file_ops.stamps.get(&path).map(|(_, bytes)| *bytes),
                frame,
            }
        });
        let own = self.tabs.panes.span(right, len);
        let other_span = self.tabs.panes.span(!right, len);
        // Граница под указателем или та, что тянут, и подпись ширины рядом с ней.
        let grip = match self.mouse.zone {
            _ if self.mouse.pane_sizing => Some((true, paint::Grip::Drag)),
            _ if self.mouse.resizing => Some((false, paint::Grip::Drag)),
            Zone::PaneGrip => Some((true, paint::Grip::Lit)),
            Zone::Grip => Some((false, paint::Grip::Lit)),
            _ => None,
        };
        let grip_tip = match grip {
            Some((true, paint::Grip::Drag)) => self
                .left_pane_width()
                .map(|width| (format!("{width} px"), t(Text::SplitEven).to_owned())),
            Some((false, paint::Grip::Drag)) => Some((
                format!("{} px", self.split.panel.round()),
                Phrase::SplitTo(PANEL_WIDTH).to_string(),
            )),
            _ => None,
        };
        let (status, welcome) = (self.status_line(), self.is_welcome());
        let status_input = self.status_prompt().is_some();
        let setup = self.chrome.setup_place().map(|(section, row)| {
            (
                section,
                row,
                self.setup_rows(section),
                settings_dialog::settings_file(),
            )
        });
        let steps = self.review.viewing.map(|step| (step, self.steps(step)));
        let head = self.head();
        let authors = self.authors();
        let pdf_frame = self.pdf_frame();
        // Кадр анимации картинки показанной вкладки.
        let animated = self.shown_tab().and_then(|editor| {
            let path = editor.buffer().path();
            Some((path.to_owned(), self.frame_now(path)?.0))
        });
        let heading = self.heading();
        // Подсказка о слове и ошибка под указателем встают под начало слова.
        let word = (self.hint.info.as_ref())
            .map(|info| info.word)
            .or(self.hint.lingering);
        let info_at = word.and_then(|(line, column, _)| self.spot(Cursor { line, column }));
        let told = self.told_at();
        let question = (self.question()).map(|question| question.view(self.file_ops.answer_at));
        let window_modal = self.modal_view();
        // Закрытое окошко забывает, куда его сдвигали.
        if window_modal.is_none() && question.is_none() {
            self.chrome.dialog_drawn((0.0, 0.0));
        }
        let grepping = self.grepping();
        let modal = self.listing_modal();
        let from = (self.find.grep.peek.as_ref())
            .filter(|_| grepping)
            .and_then(|peek| peek.from.as_ref())
            .and_then(|path| self.tab_of(path));
        // Окошко поиска по файлу: набранное и счётчик найденного, без счётчика - пока пусто.
        let finding = (self.find.prompt.as_ref())
            .filter(|prompt| prompt.ask == Ask::Find)
            .map(|prompt| {
                let counter = Some(self.counter())
                    .filter(|&(_, count)| count > 0 || !prompt.field.text.is_empty());

                (prompt.field.input(), counter)
            });
        // Оформление показанной вкладки и вкладки под окошком поиска по проекту.
        let shown_decor = self
            .shown_tab()
            .map_or_else(Default::default, |editor| self.decor(editor));
        let behind_decor = match from {
            Some(index) if index != self.tabs.active => self.decor(&self.tabs.list[index]),
            _ => shown_decor.clone(),
        };
        // Вкладка под окошком поиска по проекту или показанная: надпись, пилюля и полоса вида.
        let behind_path = match from {
            Some(index) => self.tabs.list.get(index),
            None => self.shown_tab().filter(|_| !grepping),
        }
        .map(|editor| editor.buffer().path().to_owned());
        let notice = behind_path.as_deref().and_then(|path| self.notice_of(path));
        let pill = behind_path.as_deref().and_then(|path| self.pill_of(path));
        let bar_texts = behind_path.as_deref().map(|path| self.bar_texts(path));
        let Some(surface) = &mut self.surface else {
            return Ok(());
        };
        let maximized = surface.window().is_maximized();
        let size = surface.window().inner_size();
        let scale = scale(surface.window(), self.split);
        let layout = layout(surface.window(), self.split);
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return Ok(());
        };
        surface.resize(width, height)?;
        // Запрос кадра уходит композитору вместе с показом; после `buffer_mut` окно недоступно.
        surface.window().pre_present_notify();
        let mut frame = surface.buffer_mut()?;
        let stride = size.width as usize;
        let window_area = paint::Area {
            left: 0,
            top: 0,
            width: stride,
            height: size.height as usize,
        };
        // Карта попаданий кадра: сначала части окна, поверх них - элементы по ходу отрисовки.
        self.painter.begin();
        let mut whole = Canvas::new(&mut frame, stride, window_area);
        self.painter.regions(&mut whole, scale, &layout, maximized);
        let editor = self.tabs.list.get(self.tabs.active);
        // Под окошком поиска по проекту - вкладка, показанная до него: показанная сейчас
        // вкладка - файл предпросмотра в окошке.
        let behind = match from {
            Some(index) => self.tabs.list.get(index),
            None => editor.filter(|_| !grepping),
        };
        self.painter.flagged(Arc::clone(&self.problems.flagged));
        let mut pane = Canvas::new(&mut frame, stride, layout.pane);
        let animation = animated
            .filter(|(path, _)| behind.is_some_and(|editor| editor.buffer().path() == path))
            .map(|(_, index)| index);
        self.viewers.frame_drawn(animation);
        let shown_picture = behind.and_then(|editor| self.viewers.picture(editor.buffer().path()));
        let room = (layout.pane.width, layout.pane.height);
        let shot = shown_picture.map(|view| paint::Shot {
            picture: &view.picture,
            zoom: view.zoom_in(room),
            frame: animation.unwrap_or(0),
            video: view.video.is_some(),
        });
        self.painter.pane(
            &mut pane,
            scale,
            (behind, &behind_decor, shot, notice.as_ref()),
            self.caret && !grepping,
        );
        if let Some(editor) = behind {
            let path = editor.buffer().path();
            let bytes = self.file_ops.stamps.get(path).map(|(_, bytes)| *bytes);
            paint_views(
                &mut self.painter,
                &mut pane,
                scale,
                (&self.viewers, path, bytes),
                pdf_frame,
            );
        }
        if let Some(pill) = &pill {
            self.painter.view_pill(&mut pane, scale, pill);
        }
        if let Some(editor) = behind
            && bar != 0
            && !grepping
        {
            self.painter.bar(&mut pane, scale, editor, bar);
        }

        if let Some(editor) = editor.filter(|editor| editor.buffer().is_supported() && !grepping) {
            self.painter.marks(&mut pane, scale, editor, &shown_decor);
        }
        if welcome {
            self.painter.welcome(
                &mut pane,
                scale,
                self.session.recent(),
                self.session.picked(),
            );
        } else if self.tabs.list.is_empty() {
            self.painter.empty_editor(&mut pane, scale);
        }
        // Поиск по файлу - окошком в правом верхнем углу редактора.
        if let Some((input, counter)) = finding {
            self.painter.findbar(&mut pane, scale, input, counter);
        }
        if let Some(menu) = self.chrome.menu().filter(|menu| !menu.window) {
            menu::paint_menu(&mut self.painter, &mut pane, scale, menu);
        }
        let shown = editor.map(|editor| editor.buffer().path());
        let info = (self.hint.info.as_ref())
            .filter(|info| Some(info.file.as_path()) == shown && self.chrome.menu().is_none());
        let tip = (self.problems.tip.as_ref())
            .filter(|_| self.chrome.menu().is_none() && editor.is_some());
        hover::paint_info(&mut self.painter, &mut pane, scale, (info, tip), info_at);
        if let Some((text, at)) = told {
            self.painter.point_tip(&mut pane, scale, at, &text);
        }
        paint_finders(
            &mut self.painter,
            &mut pane,
            scale,
            (&self.find, self.files.tree()),
            (modal, grepping),
            (editor, &shown_decor, self.caret),
        );
        if let Some((step, rows)) = &steps {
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
            let at = (
                layout.pane.width as f64 * 0.25,
                layout.pane.height as f64 * 0.3,
            );
            let view = paint::PopupView {
                at,
                scrolled: 0.0,
                rows: &rows,
                picked: *step,
                look: paint::Look::Menu { tall: false },
            };
            // Шаги просмотра ветки только показывают ход работы.
            self.painter.mute(true);
            self.painter.popup(&mut pane, scale, view);
            self.painter.mute(false);
        }
        if let Some(editor) = editor.filter(|_| layout.preview.width > 0) {
            let mut aside = Canvas::new(&mut frame, stride, layout.preview);
            let ready = self.known.get(editor.buffer().path());
            match ready.and_then(|parsed| parsed.preview.clone()) {
                Some(Preview::Table(shape)) => {
                    self.painter.table(&mut aside, scale, editor, &shape)
                }
                Some(Preview::Markdown(blocks)) => {
                    self.painter.markdown(&mut aside, scale, editor, &blocks);
                }
                Some(Preview::Svg(svg)) => {
                    let room = (layout.preview.width, layout.preview.height);
                    let zoom = ready.and_then(|parsed| parsed.zoom);
                    let shot = svg.picture.as_ref().map(|picture| paint::Shot {
                        picture,
                        zoom: viewers::zoom_in(picture, zoom, room),
                        frame: 0,
                        video: false,
                    });
                    (self.painter).svg(&mut aside, scale, shot, svg.error.as_deref());
                }
                // Ещё не разобрано: пусто, без мигания чужим содержимым.
                None => self
                    .painter
                    .markdown(&mut aside, scale, editor, &Arc::default()),
            }
        }
        let mut title = Canvas::new(&mut frame, stride, layout.title);
        let heading = paint::Heading {
            project: &heading.0,
            branch: &heading.1,
            checkout: self.review.base.is_none(),
        };
        (self.painter).title(&mut title, scale, heading, maximized);
        let mut tabs = Canvas::new(&mut frame, stride, layout.tabs);
        let places = (
            self.tabs.active.saturating_sub(own.start),
            self.tabs.top,
            own.start,
        );
        let marked = &self.review.reviewed;
        let shown_tabs = &self.tabs.list[own.clone()];
        let ghost = self.tabs.glide.ghost.map(|(index, _)| index);
        let moved = |span: &std::ops::Range<usize>| {
            let shifts = self.tabs.glide.shifts.get(span.clone()).unwrap_or(&[]);
            let hidden = ghost.filter(|index| span.contains(index));
            (shifts, hidden.map(|index| index - span.start))
        };
        let own_moved = moved(&own);
        let focused = !self.files.browsing();
        // Подсказка вкладки под указателем - путь файла; на протяжке её нет.
        let tab_tip = match self.mouse.hot {
            paint::Target::Tab(index, false) if self.tabs.drag.is_none() => {
                let home = crate::platform::home().unwrap_or_default();
                (self.tabs.list.get(index)).map(|tab| {
                    crate::infra::util::located(
                        tab.buffer().path(),
                        self.files.tree().root(),
                        &home,
                    )
                })
            }
            _ => None,
        };
        let (tab_tip, root) = (tab_tip.as_deref(), self.files.tree().root());
        (self.painter).tabs(
            &mut tabs, scale, shown_tabs, places, focused, marked, own_moved, tab_tip, root,
        );
        if let (Some((parts, index)), Some(other)) = (&other_parts, &other) {
            let editor = &self.tabs.list[*index];
            let path = editor.buffer().path();
            let mut sheet = Canvas::new(&mut frame, stride, parts.pane);
            let room = (parts.pane.width, parts.pane.height);
            let shot = self.viewers.picture(path).map(|view| paint::Shot {
                picture: &view.picture,
                zoom: view.zoom_in(room),
                frame: 0,
                video: view.video.is_some(),
            });
            let parts_of = (Some(editor), &other.decor, shot, other.notice.as_ref());
            self.painter.other_pane(&mut sheet, scale, parts_of);
            let views = (&self.viewers, path, other.bytes);
            paint_views(
                &mut self.painter,
                &mut sheet,
                scale,
                views,
                Some(other.frame),
            );
            if let Some(pill) = &other.pill {
                self.painter.view_pill(&mut sheet, scale, pill);
            }
            let mut tabs = Canvas::new(&mut frame, stride, parts.tabs);
            let places = (
                index - other_span.start,
                self.tabs.panes.other_top,
                other_span.start,
            );
            let others = &self.tabs.list[other_span.clone()];
            let others_moved = moved(&other_span);
            (self.painter).tabs(
                &mut tabs,
                scale,
                others,
                places,
                false,
                marked,
                others_moved,
                tab_tip,
                root,
            );
        }
        if let Some(area) = drop_zone {
            let mut zone = Canvas::new(&mut frame, stride, area);
            self.painter.drop_zone(&mut zone);
        }
        if let (Some(editor), Some(blames), true) = (editor, &authors, layout.blame.width > 0) {
            let mut column = Canvas::new(&mut frame, stride, layout.blame);
            self.painter.authors(&mut column, scale, blames, editor);
        }
        paint_panel(
            &mut self.painter,
            (&mut frame, stride, &layout),
            scale,
            (&self.find, self.files.tree(), &self.file_ops),
            head.view(),
            (
                editor,
                self.files.found(),
                self.files.browsing(),
                &self.review.reviewed,
                drop_row,
            ),
        );
        let problems =
            (shown_decor.problems.iter()).fold((0, 0), |(errors, warnings), place| match place.3 {
                true => (errors + 1, warnings),
                false => (errors, warnings + 1),
            });
        let status = paint::Status {
            path: &status.path,
            problems,
            text: &status.text,
            notice: (status.notice.as_ref()).map(|(text, tone)| (text.as_str(), *tone)),
            notice_link: (status.notice.as_ref())
                .is_some_and(|(text, _)| text == crate::infra::guard::NOTICE),
            job: (status.job.as_ref()).map(|(label, percent, turn)| paint::Job {
                label,
                percent: *percent,
                turn: *turn,
            }),
            input: (self.find.prompt.as_ref())
                .filter(|_| status_input)
                .map(|prompt| prompt.field.input()),
            items: &status.items,
            served: status.served,
            position: &status.position,
        };
        let mut bottom = Canvas::new(&mut frame, stride, layout.status);
        self.painter.status(&mut bottom, scale, &status);
        let mut whole = Canvas::new(&mut frame, stride, window_area);
        let other_layout = other_parts.as_ref().map(|(parts, _)| parts);
        self.painter
            .islands(&mut whole, scale, &layout, other_layout);
        self.painter.rail(&mut whole, scale, layout.rail);
        if let (Some(parts), Some(other)) =
            (other_layout.filter(|parts| parts.bar.height > 0), &other)
        {
            let facts: Vec<&str> = other.bar.facts.iter().map(String::as_str).collect();
            let bar = paint::ViewBar {
                name: &other.bar.name,
                facts: &facts,
                aside: &other.bar.aside,
                actions: &other.bar.actions,
            };
            let mut strip = Canvas::new(&mut frame, stride, parts.bar);
            self.painter.mute(true);
            self.painter.view_bar(&mut strip, scale, &bar);
            self.painter.mute(false);
        }
        if layout.bar.height > 0
            && let Some(texts) = &bar_texts
        {
            let facts: Vec<&str> = texts.facts.iter().map(String::as_str).collect();
            let bar = paint::ViewBar {
                name: &texts.name,
                facts: &facts,
                aside: &texts.aside,
                actions: &texts.actions,
            };
            let mut strip = Canvas::new(&mut frame, stride, layout.bar);
            self.painter.view_bar(&mut strip, scale, &bar);
        }
        let mut whole = Canvas::new(&mut frame, stride, window_area);
        if grepping {
            self.painter.grep_scrim(&mut whole, scale, layout.pane);
        }
        if let Some((panes, grip)) = grip {
            let gap = match panes {
                true => paint::pane_gap(&layout),
                false => paint::panel_gap(&layout),
            };
            if let Some((left, width)) = gap {
                let place = (left, width, layout.panel.top, layout.panel.height);
                let tip = (grip_tip.as_ref()).map(|(width, hint)| (width.as_str(), hint.as_str()));
                self.painter.splitter(&mut whole, scale, place, grip, tip);
            }
        }
        self.tip_due = self.painter.button_tip(&mut whole, scale, Instant::now());
        if let Some((section, row, rows, file)) = &setup {
            let form = paint::Form {
                sections: &settings_dialog::SECTIONS,
                section: *section,
                rows,
                picked: *row,
                scroll: self.chrome.setup_top() as f32,
                file,
                editing: (self.find.prompt.as_ref())
                    .filter(|prompt| prompt.ask == Ask::Gitlab)
                    .map(|prompt| prompt.field.input()),
                shift: self.chrome.setup_shift(),
            };
            let shift = self.painter.form_modal(&mut whole, scale, &form);
            self.chrome.setup_drawn(shift);
        }
        // Окошко веток - под кнопкой ветки, поверх всего окна.
        if let Some((left, lines)) = &branch_view {
            let lines: Vec<paint::BranchLine> = (lines.iter().zip(&self.find.hits))
                .map(|((label, branch), hit)| match branch {
                    Some(current) => paint::BranchLine::Branch(label, *current, &hit.letters),
                    None => paint::BranchLine::Group(label),
                })
                .collect();
            let count = lines
                .iter()
                .filter(|line| matches!(line, paint::BranchLine::Branch(..)))
                .count();
            let counter = Phrase::Branches(count).to_string();
            let input = (self.find.prompt.as_ref()).map_or(EMPTY, |prompt| prompt.field.input());
            let view = paint::BranchesView {
                left: *left,
                input,
                lines: &lines,
                top: self.find.hits_scroll.top(),
                picked: self.find.hit,
                counter: &counter,
            };
            let height = (size.height as usize).saturating_sub(layout.title.height);
            let mut below = whole.part(0, layout.title.height, stride, height);
            self.painter.branches(&mut below, scale, view);
        }
        // Меню над панелью и вкладками - поверх всего окна.
        if let Some(menu) = self.chrome.menu().filter(|menu| menu.window) {
            menu::paint_menu(&mut self.painter, &mut whole, scale, menu);
        }
        if let Some((index, at)) = self.tabs.glide.ghost
            && let Some(editor) = self.tabs.list.get(index)
        {
            self.painter.tab_ghost(&mut whole, scale, editor, at);
        }
        if let Some((name, count)) = tree_ghost {
            let at = (self.mouse.window.x as f32, self.mouse.window.y as f32);
            let at = (
                at.0 + file_moves::GHOST_SHIFT * scale,
                at.1 + file_moves::GHOST_SHIFT * scale,
            );
            self.painter.tree_ghost(&mut whole, scale, &name, count, at);
        }
        // Вопрос о файле - поверх всего окна, и над настройками.
        if let Some(question) = &question {
            let shift = self.chrome.dialog_shift();
            let shift = question.paint(&mut self.painter, &mut whole, scale, shift);
            self.chrome.dialog_drawn(shift);
        }
        if let Some(modal) = &window_modal {
            let shift = self.chrome.dialog_shift();
            let shift = modal.paint(&mut self.painter, &mut whole, scale, shift);
            self.chrome.dialog_drawn(shift);
        }
        frame.present()?;
        // Следующий кадр нужен доезду и гаснущей полосе прокрутки.
        let moving = self.tabs.scroller.is_gliding() || self.tabs.sideways.is_gliding() || gliding;
        if moving || (1..255).contains(&bar) {
            surface.window().request_redraw();
        }

        Ok(())
    }
}
