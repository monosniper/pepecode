//! Данные кадра, собранные до отрисовки: шаги анимации, раскладка и всё, что слои берут у
//! `App`, в том порядке, в каком их собирала отрисовка.

use pepe_core::Cursor;

use super::{GripTip, Scene, Setup};
use crate::text::{Phrase, Text, t};
use crate::{
    app::frame::OtherPane,
    app::{App, component::Screen},
    chrome::{popup::modal, setup::settings_dialog},
    editor::panes,
    frame::derive::{self, layout, other_layout, scale},
    layout::view::PANEL_WIDTH,
    paint::{self, Zone},
    viewers::view,
};

impl App {
    /// Шаги анимации и раскладка перед кадром, затем данные слоёв.
    pub(super) fn scene(&mut self, screen: Screen) -> Scene {
        let now = crate::app::clock();
        let scale_now = scale(&self.parts, screen);
        let gliding = self.tick(now);
        let bar = self.bar(now);
        let drop_zone = self.drop_zone(screen);
        let branch_view = self.parts.prompt.branch_popup().then(|| {
            let (project, branch) = crate::session::heading(
                crate::app::component::Has::<crate::files::Files>::part(&self.parts),
                crate::app::component::Has::<crate::vcs::Vcs>::part(&self.parts),
            );
            let heading = paint::Heading {
                project: &project,
                branch: &branch,
                checkout: true,
            };
            let left = self.painter.branch_left(scale_now, heading);

            (left, derive::branch_lines(&self.parts))
        });
        let (drop_row, tree_ghost) = (
            (crate::app::component::Has::<crate::files::Files>::part(&self.parts)).drop_row(),
            (crate::app::component::Has::<crate::files::Files>::part(&self.parts)).tree_ghost(),
        );
        let (other_parts, other) = self.other_scene(screen);
        let len = self.parts.panes.len();
        let right = self.parts.panes.sides().right(self.parts.panes.active());
        let (own, other_span) = (
            self.parts.panes.sides().span(right, len),
            self.parts.panes.sides().span(!right, len),
        );
        let (grip, grip_tip) = self.grip();
        let (status, welcome) = (
            self.status_line(),
            crate::session::welcome::is_welcome(
                crate::app::component::Has::<crate::files::Files>::part(&self.parts),
                &self.parts.panes,
            ),
        );
        let status_input = self
            .parts
            .prompt
            .status_prompt(crate::frame::derive::setup_shown(&self.parts))
            .is_some();
        let setup = self.setup_scene();
        let busy = crate::app::component::Has::<crate::chrome::busy::Busy>::part(&self.parts);
        let steps = ((crate::app::component::Has::<crate::vcs::Vcs>::part(&self.parts)).viewing())
            .map(|step| (step, busy.steps(step)));
        let (head, authors, pdf_frame) = (
            crate::frame::derive::panel_head(&self.parts),
            (crate::app::component::Has::<crate::vcs::Vcs>::part(&self.parts))
                .authors(self.parts.texts.shown()),
            {
                let area = layout(&self.parts, screen).pane;
                let cell = self.painter.cell_width(scale_now);
                Some(pepe_lib::viewers::pdf::pdf_frame(area, scale_now, cell))
            },
        );
        // Кадр анимации картинки показанной вкладки.
        let animated = self.parts.texts.shown().and_then(|editor| {
            let path = editor.buffer().path();
            let (frame, left) = self.frame_now(path)?;

            Some((path.to_owned(), frame, crate::app::clock() + left))
        });
        let heading = crate::session::heading(
            crate::app::component::Has::<crate::files::Files>::part(&self.parts),
            crate::app::component::Has::<crate::vcs::Vcs>::part(&self.parts),
        );
        // Подсказка о слове и ошибка под указателем встают под начало слова.
        let word =
            crate::app::component::Has::<crate::lang::hints::Hints>::part(&self.parts).hint_word();
        let screen_now = crate::app::screen(&self.surface);
        let (parts, painter) = (&self.parts, &mut self.painter);
        let mut spot = |at| crate::frame::derive::spot(parts, screen_now, painter, at);
        let info_at = word.and_then(|word| {
            spot(Cursor {
                line: word.line,
                column: word.start,
            })
        });
        let told = derive::told(parts).and_then(|(text, at)| Some((text, spot(at)?)));
        let signature = derive::signature(parts)
            .and_then(|(label, active, hint, at)| Some((label, active, hint, spot(at)?)));
        let menu_at = match parts.popup.menu().map(|menu| menu.at) {
            Some(crate::chrome::popup::msg::Anchor::Text(at)) => spot(at),
            _ => None,
        };
        let (question, window_modal) = self.dialogs();
        let (grepping, modal) = (
            self.parts.prompt.grepping(),
            self.parts.prompt.listing_modal(),
        );
        let from = ((crate::app::component::Has::<crate::search::Search>::part(&self.parts))
            .grep()
            .peek
            .as_ref())
        .filter(|_| grepping)
        .and_then(|peek| peek.from.as_ref())
        .and_then(|path| self.parts.panes.index_of(path));
        let counter = derive::find_counter(&self.parts);
        // Оформление показанной вкладки и вкладки под окошком поиска по проекту.
        let shown_decor =
            (self.parts.texts.shown()).map_or_else(Default::default, |editor| self.decor(editor));
        let behind_decor = match from {
            Some(index) if index != self.parts.panes.active() => {
                self.decor(&self.parts.texts[&self.parts.panes[index]])
            }
            _ => shown_decor.clone(),
        };
        // Вкладка под окошком поиска по проекту или показанная: надпись, пилюля и полоса вида.
        let behind_path = match from {
            Some(index) => self.parts.texts.at(self.parts.panes.get(index)),
            None => self.parts.texts.shown().filter(|_| !grepping),
        }
        .map(|editor| editor.buffer().path().to_owned());
        let (viewers, disk) = (&self.parts.viewers, &self.parts.disk);
        let root = (crate::app::component::Has::<crate::files::Files>::part(&self.parts))
            .tree()
            .root();
        let behind = behind_path.as_deref();
        let notice = behind.and_then(|path| view::notice(viewers, path, disk.bytes(path)));
        let pill = behind.and_then(|path| view::info_pill(viewers, path, disk.bytes(path)));
        let bar_texts = behind.map(|path| view::bar_texts(viewers, path, root, disk.bytes(path)));
        let chosen = self.parts.viewers.preview_chosen();
        let crumbs = (!self.parts.prompt.grepping())
            .then(|| derive::crumbs(&self.parts, self.parts.panes.active()))
            .flatten();
        Scene {
            animating: gliding,
            bar,
            drop_zone,
            branch_view,
            drop_row,
            tree_ghost,
            other_parts,
            other,
            own,
            other_span,
            grip,
            grip_tip,
            status,
            welcome,
            status_input,
            setup,
            steps,
            head,
            authors,
            pdf_frame,
            animated,
            heading,
            info_at,
            nav_hint: told,
            signature,
            question,
            window_modal,
            grepping,
            modal,
            from,
            counter,
            shown_decor,
            other_pane_decor: behind_decor,
            notice,
            pill,
            bar_texts,
            chosen,
            crumbs,
            menu_off: derive::menu_off(&self.parts),
            menu_at,
        }
    }

    /// Протягиваемая вкладка над правой половиной редактора: место новой панели.
    fn drop_zone(&self, screen: Screen) -> Option<paint::Area> {
        let target = self
            .parts
            .panes
            .tab_drag()
            .filter(|drag| drag.moving)
            .and_then(|drag| drag.target);

        (target == Some(panes::TabDrop::Split)).then(|| {
            let pane = layout(&self.parts, screen).pane;
            let half = pane.width / 2;
            paint::Area {
                left: pane.left + half,
                width: pane.width - half,
                ..pane
            }
        })
    }

    /// Другая панель: её раскладка и показанная вкладка с оформлением, надписью, пилюлей и
    /// полосой вида.
    fn other_scene(
        &mut self,
        screen: Screen,
    ) -> (Option<(paint::Layout, usize)>, Option<OtherPane>) {
        let len = self.parts.panes.len();
        let other_parts = other_layout(&self.parts, screen)
            .zip(self.parts.panes.sides().shown_other())
            .filter(|(_, index)| *index < len);
        let other_scale = scale(&self.parts, screen);
        let other = other_parts.as_ref().map(|(parts, index)| {
            let path = self.parts.panes[*index].to_owned();
            let cell = self.painter.cell_width(other_scale);
            let frame = pepe_lib::viewers::pdf::pdf_frame(parts.pane, other_scale, cell);
            let (viewers, bytes) = (&self.parts.viewers, self.parts.disk.bytes(&path));
            OtherPane {
                decor: self.decor(&self.parts.texts[&self.parts.panes[*index]]),
                notice: view::notice(viewers, &path, bytes),
                pill: view::info_pill(viewers, &path, bytes),
                bar: view::bar_texts(
                    viewers,
                    &path,
                    (crate::app::component::Has::<crate::files::Files>::part(&self.parts))
                        .tree()
                        .root(),
                    bytes,
                ),
                crumbs: derive::crumbs(&self.parts, *index),
                bytes,
                frame,
            }
        });

        (other_parts, other)
    }

    /// Граница под указателем или та, что тянут, и подпись ширины рядом с ней.
    fn grip(&self) -> (Option<(bool, paint::BorderDrag)>, Option<GripTip>) {
        let grip = match self.parts.mouse.zone() {
            _ if self.parts.mouse.pane_sizing() => Some((true, paint::BorderDrag::Drag)),
            _ if self.parts.mouse.resizing() => Some((false, paint::BorderDrag::Drag)),
            Zone::PaneGrip => Some((true, paint::BorderDrag::Lit)),
            Zone::Grip => Some((false, paint::BorderDrag::Lit)),
            _ => None,
        };
        let tip = match grip {
            Some((true, paint::BorderDrag::Drag)) => crate::app::screen(&self.surface)
                .and_then(|at| derive::left_pane_width(&self.parts, at))
                .map(|width| (format!("{width} px"), t(Text::SplitEven).to_owned())),
            Some((false, paint::BorderDrag::Drag)) => Some((
                format!(
                    "{} px",
                    (crate::app::component::Has::<crate::layout::Layout>::part(&self.parts))
                        .split()
                        .panel
                        .round()
                ),
                Phrase::SplitTo(PANEL_WIDTH).to_string(),
            )),
            _ => None,
        };

        (grip, tip)
    }

    fn setup_scene(&self) -> Option<Setup> {
        let setup = crate::app::component::Has::<crate::chrome::setup::Setup>::part(&self.parts);
        crate::frame::derive::setup_place(&self.parts).map(|(section, row, top)| Setup {
            section,
            row,
            rows: crate::frame::derive::setup_rows(&self.parts, &self.painter, section),
            file: settings_dialog::settings_file(),
            keys: setup.keys_view(self.parts.config.settings()),
            top: top as f32,
            shift: setup.setup_shift(),
        })
    }

    /// Вопрос о файле и окошко окна; закрытое окошко забывает, куда его сдвигали.
    fn dialogs(&mut self) -> (Option<modal::View>, Option<modal::View>) {
        let question =
            (self.parts.disk.question()).map(|question| question.view(self.parts.disk.answer_at()));
        let window_modal = (self.parts.popup).modal_view(
            (crate::app::component::Has::<crate::files::Files>::part(&self.parts))
                .tree()
                .root(),
        );
        if window_modal.is_none() && question.is_none() {
            self.parts.popup.dialog_drawn((0.0, 0.0));
        }

        (question, window_modal)
    }
}
