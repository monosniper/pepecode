//! Данные кадра, собранные до отрисовки: шаги анимации, раскладка и всё, что слои берут у
//! `App`, в том порядке, в каком их собирала отрисовка.

use std::time::Instant;

use pepe_core::Cursor;

use super::{GripTip, Scene, Setup};
use crate::text::{Phrase, Text, t};
use crate::{
    app::frame::OtherPane,
    app::{App, PANEL_WIDTH},
    chrome::{modal, settings_dialog},
    editor::{
        layout::{Screen, layout, other_layout, scale},
        panes,
    },
    paint::{self, Zone},
};

impl App {
    /// Шаги анимации и раскладка перед кадром, затем данные слоёв.
    pub(super) fn scene(&mut self, screen: Screen) -> Scene {
        let now = Instant::now();
        // Высоты оформленных докблоков - по ширине области, в которой их вкладка показана.
        let scale_now = scale(screen, self.split);
        let width = layout(screen, self.split).pane.width;
        let other = (other_layout(screen, self.split).map(|parts| parts.pane.width))
            .zip(self.tabs.panes().shown_other());
        self.lay_docs(self.tabs.active(), width, scale_now);
        if let Some((width, index)) = other {
            self.lay_docs(index, width, scale_now);
            self.lay_wrap(index, width, scale_now);
            self.ask_inlays(index);
        }
        // Строки переносятся по ширине области, в которой вкладка показана: под окошком поиска
        // по проекту показанная вкладка - в его предпросмотре.
        let peek = self.peek_view().map(|view| view.1);
        self.lay_wrap(self.tabs.active(), peek.unwrap_or(width), scale_now);
        self.ask_inlays(self.tabs.active());
        let gliding = self.tick(now);
        let bar = self.bar(now);
        let drop_zone = self.drop_zone(screen);
        let branch_view = self.find.branch_popup().then(|| self.branch_lines());
        let (drop_row, tree_ghost) = (self.files.drop_row(), self.files.tree_ghost());
        let (other_parts, other) = self.other_scene(screen);
        let len = self.tabs.len();
        let right = self.tabs.panes().right(self.tabs.active());
        let (own, other_span) = (
            self.tabs.panes().span(right, len),
            self.tabs.panes().span(!right, len),
        );
        let (grip, grip_tip) = self.grip();
        let (status, welcome) = (
            self.status_line(),
            crate::project::welcome::is_welcome(&self.files, &self.tabs),
        );
        let status_input = self.find.status_prompt(self.chrome.setup_shown()).is_some();
        let setup = self.setup_scene();
        let steps = (self.review.viewing()).map(|step| (step, self.busy.steps(step)));
        let (head, authors, pdf_frame) = (
            self.head(),
            crate::lang::git_facts::authors(&self.review, &self.tabs, &self.lang),
            self.pdf_frame(),
        );
        // Кадр анимации картинки показанной вкладки.
        let animated = self.tabs.shown().and_then(|editor| {
            let path = editor.buffer().path();
            let (frame, left) = self.frame_now(path)?;

            Some((path.to_owned(), frame, std::time::Instant::now() + left))
        });
        let heading = crate::project::heading(&self.files, &self.review);
        // Подсказка о слове и ошибка под указателем встают под начало слова.
        let word = self.lang.hint_word();
        let info_at = word.and_then(|(line, column, _)| self.spot(Cursor { line, column }));
        let told = self.told_at();
        let signature = self.signature_at();
        let (question, window_modal) = self.dialogs();
        let (grepping, modal) = (self.find.grepping(), self.find.listing_modal());
        let from = (self.find.grep().peek.as_ref())
            .filter(|_| grepping)
            .and_then(|peek| peek.from.as_ref())
            .and_then(|path| self.tabs.index_of(path));
        let counter = self.counter();
        // Оформление показанной вкладки и вкладки под окошком поиска по проекту.
        let shown_decor =
            (self.tabs.shown()).map_or_else(Default::default, |editor| self.decor(editor));
        let behind_decor = match from {
            Some(index) if index != self.tabs.active() => self.decor(&self.tabs[index]),
            _ => shown_decor.clone(),
        };
        // Вкладка под окошком поиска по проекту или показанная: надпись, пилюля и полоса вида.
        let behind_path = match from {
            Some(index) => self.tabs.get(index),
            None => self.tabs.shown().filter(|_| !grepping),
        }
        .map(|editor| editor.buffer().path().to_owned());
        let notice = behind_path.as_deref().and_then(|path| self.notice_of(path));
        let pill = behind_path.as_deref().and_then(|path| self.info_pill(path));
        let bar_texts = behind_path.as_deref().map(|path| self.bar_texts(path));
        let chosen = self.preview_chosen();
        let crumbs = (self.split.crumbs)
            .then(|| self.crumbs(self.tabs.active()))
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
        }
    }

    /// Протягиваемая вкладка над правой половиной редактора: место новой панели.
    fn drop_zone(&self, screen: Screen) -> Option<paint::Area> {
        let target = self
            .tabs
            .tab_drag()
            .filter(|drag| drag.moving)
            .and_then(|drag| drag.target);

        (target == Some(panes::TabDrop::Split)).then(|| {
            let pane = layout(screen, self.split).pane;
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
        let len = self.tabs.len();
        let other_parts = other_layout(screen, self.split)
            .zip(self.tabs.panes().shown_other())
            .filter(|(_, index)| *index < len);
        let other_scale = scale(screen, self.split);
        let other = other_parts.as_ref().map(|(parts, index)| {
            let path = self.tabs[*index].buffer().path().to_owned();
            let frame = self.pdf_frame_of(parts.pane, other_scale);
            OtherPane {
                decor: self.decor(&self.tabs[*index]),
                notice: self.notice_of(&path),
                pill: self.info_pill(&path),
                bar: self.bar_texts(&path),
                crumbs: self
                    .split
                    .other_crumbs
                    .then(|| self.crumbs(*index))
                    .flatten(),
                bytes: self.file_ops.bytes(&path),
                frame,
            }
        });

        (other_parts, other)
    }

    /// Граница под указателем или та, что тянут, и подпись ширины рядом с ней.
    fn grip(&self) -> (Option<(bool, paint::BorderDrag)>, Option<GripTip>) {
        let grip = match self.mouse.zone() {
            _ if self.mouse.pane_sizing() => Some((true, paint::BorderDrag::Drag)),
            _ if self.mouse.resizing() => Some((false, paint::BorderDrag::Drag)),
            Zone::PaneGrip => Some((true, paint::BorderDrag::Lit)),
            Zone::Grip => Some((false, paint::BorderDrag::Lit)),
            _ => None,
        };
        let tip = match grip {
            Some((true, paint::BorderDrag::Drag)) => self
                .left_pane_width()
                .map(|width| (format!("{width} px"), t(Text::SplitEven).to_owned())),
            Some((false, paint::BorderDrag::Drag)) => Some((
                format!("{} px", self.split.panel.round()),
                Phrase::SplitTo(PANEL_WIDTH).to_string(),
            )),
            _ => None,
        };

        (grip, tip)
    }

    fn setup_scene(&self) -> Option<Setup> {
        self.chrome.setup_place().map(|(section, row)| {
            (
                section,
                row,
                self.setup_rows(section),
                settings_dialog::settings_file(),
                self.keys_view(),
            )
        })
    }

    /// Вопрос о файле и окошко окна; закрытое окошко забывает, куда его сдвигали.
    fn dialogs(&mut self) -> (Option<modal::View>, Option<modal::View>) {
        let question = (self.question()).map(|question| question.view(self.file_ops.answer_at()));
        let window_modal = self.modal_view();
        if window_modal.is_none() && question.is_none() {
            self.chrome.dialog_drawn((0.0, 0.0));
        }

        (question, window_modal)
    }
}
