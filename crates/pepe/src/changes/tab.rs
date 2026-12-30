//! Вкладка "Изменения" на месте дерева: список и под ним сообщение коммита. Ввод, рисование и что
//! под указателем.

use std::time::Instant;

use pepe_lib::editor::scroll::wheel_of;
use pepe_ui::{
    draw::{
        self, DrawList, UiStyle,
        parts::{
            ChangesFooter, ChangesLayout, ChangesSpot, CommitView, FooterContent, Painter,
            change_row_edges,
        },
    },
    keys::Mods,
    text::{Phrase, UiText, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Changes,
    msg::{ChangesMsg, PointPurpose},
    rows::{Row, kept_selection},
};
use crate::{
    exec::{
        ComponentId, ComputeView, Cx, TrackingReader, ViewReader,
        input::{
            Action, Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction,
            PointerCapture, TooltipContent, TooltipText,
        },
        view::{
            Area, AreaKey, AreaKind, AreaView, HeldModifiers, KeyHandling, OpenCause, Point, Rect,
            Stack,
        },
    },
    files::view::{PanelList, PanelListView, panel_list_area},
    popup::msg::{Anchor, PopupMsg},
    widget::{
        concat_actions,
        list::{List, Rows},
        scroll::RowScroll,
        text_box::{self, TextBox},
        with_measuring_pen,
    },
};

pub(super) const TAB: AreaKey = panel_list_area(ComponentId::Changes);

/// Действия, которые вкладка берёт в любой своей части.
const COMMIT_ACTIONS: &[KeyAction] = &[
    KeyAction::GitCommit,
    KeyAction::GitCommitAndPush,
    KeyAction::GitAmend,
    KeyAction::GitUndoCommit,
    KeyAction::CommonCancel,
    KeyAction::FocusNext,
];
const LIST_OWN_ACTIONS: &[KeyAction] = &[
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListFirst,
    KeyAction::ListLast,
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::GitStage,
    KeyAction::GitRevertFile,
    KeyAction::GitOpenFile,
    KeyAction::PathCopy,
    KeyAction::PathCopyFromRoot,
    KeyAction::PathCopyName,
];
const LIST_ACTIONS: &[KeyAction] = &concat_actions::<
    { COMMIT_ACTIONS.len() + LIST_OWN_ACTIONS.len() },
>(&[COMMIT_ACTIONS, LIST_OWN_ACTIONS]);
const HISTORY_ACTIONS: &[KeyAction] = &[KeyAction::GitMessagePrev, KeyAction::GitMessageNext];
const MESSAGE_ACTIONS: &[KeyAction] = &concat_actions::<
    { COMMIT_ACTIONS.len() + HISTORY_ACTIONS.len() + text_box::ACTIONS.len() },
>(&[COMMIT_ACTIONS, HISTORY_ACTIONS, text_box::ACTIONS]);

/// Меню стрелки у кнопки коммита.
const COMMIT_MENU: [KeyAction; 3] = [
    KeyAction::GitCommitAndPush,
    KeyAction::GitAmend,
    KeyAction::GitUndoCommit,
];

/// Часть вкладки, которой достаются клавиши.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    List,
    Message,
}

pub(super) struct Tab {
    pub(super) rows: Vec<Row>,
    pub(super) list: List,
    pub(super) part: Part,
    pub(super) message: TextBox,
    pub(super) message_scroll: RowScroll,
}

impl ComputeView<PanelList> for Tab {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PanelListView {
        PanelListView {
            label: UiText::Changes,
            count: super::file_count(&self.rows),
        }
    }
}

impl ComputeView<Area> for Tab {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        let is_message = self.part == Part::Message;

        AreaView {
            key_handling: Some(KeyHandling {
                context: if is_message {
                    Context::Message
                } else {
                    Context::Changes
                },
                accepts_text: is_message,
                sees_unhandled: false,
            }),
            takes_focus: true,
            actions: if is_message {
                MESSAGE_ACTIONS
            } else {
                LIST_ACTIONS
            },
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl Tab {
    fn edges(&self, style: &UiStyle) -> Vec<(f64, f64)> {
        change_row_edges(style, self.rows.iter().map(Row::height))
    }

    /// Вызывает `callback` со строками списка в пикселях.
    fn with_rows<R>(
        &mut self,
        style: &UiStyle,
        list_height: usize,
        callback: impl FnOnce(&mut List, Rows) -> R,
    ) -> R {
        let edges = self.edges(style);
        let bottom = edges.last().map_or(0.0, |edges| edges.1);
        let view = list_height as f64;
        let row_height = edges.last().map_or(1.0, |(top, bottom)| bottom - top);

        callback(
            &mut self.list,
            Rows::Uneven {
                edges: &edges,
                page: (view / row_height.max(1.0)).floor().max(1.0) as usize,
                view,
                max_top: (bottom - view).max(0.0),
            },
        )
    }

    /// Видимые строки: номер, строка и верх от верха списка.
    fn visible_rows(
        &self,
        edges: &[(f64, f64)],
        list_height: usize,
        now: Instant,
    ) -> Vec<(usize, &Row, i32)> {
        let top = self.list.drawn_top(now);
        let rows = self.rows.iter().zip(edges.iter().copied()).enumerate();

        rows.filter(|(_, (_, (row_top, bottom)))| {
            *bottom > top && *row_top < top + list_height as f64
        })
        .map(|(index, (row, (row_top, _)))| (index, row, (row_top - top).round() as i32))
        .collect()
    }

    /// Заменяет строки; выбранным остаётся тот же файл или его сосед.
    pub(super) fn replace_rows(&mut self, rows: Vec<Row>) {
        let selected = kept_selection(&self.rows, self.list.selected(), &rows);
        self.rows = rows;
        self.list.select_without_scroll(selected);
    }

    pub(super) fn selected_file(&self) -> Option<&super::rows::ChangedFile> {
        self.rows.get(self.list.selected())?.file()
    }
}

/// От чего зависит нижняя часть вкладки.
struct FooterShape {
    source: String,
    is_since_point: bool,
}

impl FooterShape {
    fn layout(&self, painter: &Painter, area: draw::PixelRect, message: &str) -> ChangesLayout {
        ChangesLayout::new(painter, area, (message, &self.source, self.is_since_point))
    }
}

impl Changes {
    fn footer_shape(&self) -> FooterShape {
        FooterShape {
            source: self.source_label(),
            is_since_point: self.since_point.is_some(),
        }
    }

    fn layout(&self, painter: &Painter, area: draw::PixelRect, message: &str) -> ChangesLayout {
        self.footer_shape().layout(painter, area, message)
    }

    fn with_layout<R>(
        &self,
        views: &ViewReader,
        callback: impl FnOnce(&Painter, &ChangesLayout, &Tab, Rect) -> R,
    ) -> Option<R> {
        let tab = self.tab.get(&())?;
        let rect = views.place(&TAB)?.1.rect;

        Some(with_measuring_pen(
            views.style(),
            views.fonts(),
            |painter| {
                let layout = self.layout(painter, rect.area(), tab.message.input().text);

                callback(painter, &layout, tab, rect)
            },
        ))
    }

    /// Меняет список, зная высоту его места.
    pub(super) fn edit_list(
        &mut self,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut List, Rows, Instant),
    ) {
        let height = self.with_layout(&cx.views(), |_, layout, _, _| layout.list_height);
        let (style, now) = (cx.style(), cx.now);
        if let Some(tab) = self.tab.get_mut(&(), cx) {
            tab.with_rows(style, height.unwrap_or(0), |list, rows| {
                edit(list, rows, now)
            });
        }
    }

    /// Меняет сообщение; раскладка поля считается до правки, а после неё курсор остаётся видимым.
    pub(super) fn edit_message(
        &mut self,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut TextBox, &Painter, &draw::parts::TextBoxLayout, &mut Cx<Self>),
    ) {
        let Some(area) = cx.views().place(&TAB).map(|(_, place)| place.rect.area()) else {
            return;
        };
        let (style, fonts) = (cx.style(), cx.fonts());
        let shape = self.footer_shape();
        let Some(tab) = self.tab.get_mut(&(), cx) else {
            return;
        };
        with_measuring_pen(style, fonts, |painter| {
            let layout = shape.layout(painter, area, tab.message.text());
            edit(&mut tab.message, painter, &layout.message, cx);
            let layout = shape.layout(painter, area, tab.message.input().text);
            tab.message.show_caret(&layout.message);
        });
    }

    fn message_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let Some(area) = cx.views().place(&TAB).map(|(_, place)| place.rect.area()) else {
            return;
        };
        let shape = self.footer_shape();
        self.edit_message(cx, |message, painter, _, cx| {
            message.act(
                action,
                painter,
                |painter, text| shape.layout(painter, area, text).message,
                ChangesMsg::Pasted,
                cx,
            );
        });
    }

    pub(super) fn focus_part(&mut self, part: Part, cx: &mut Cx<Self>) {
        if let Some(tab) = self.tab.get_mut(&(), cx) {
            tab.part = part;
        }
    }

    fn list_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        match action {
            KeyAction::ListAccept
            | KeyAction::GitOpenFile
            | KeyAction::ListOpenAside
            | KeyAction::GitRevertFile
                if self.refuse_submodule(action, cx) => {}
            KeyAction::ListAccept => self.compare_selected(cx),
            KeyAction::GitOpenFile => self.open_selected(false, cx),
            KeyAction::ListOpenAside => self.open_selected(true, cx),
            KeyAction::GitStage => self.toggle_selected(cx),
            KeyAction::GitRevertFile => self.ask_revert(cx),
            KeyAction::PathCopy | KeyAction::PathCopyFromRoot | KeyAction::PathCopyName => {
                self.copy_path(action, cx);
            }
            _ => {
                let Some(tab) = self.tab.get(&()) else {
                    return;
                };
                let is_group: Vec<bool> = tab.rows.iter().map(|row| row.file().is_none()).collect();
                self.edit_list(cx, |list, rows, now| {
                    let target = list.step(action, rows, true, |row| is_group[row]);
                    if let Some(row) = target {
                        list.select(row, rows, now);
                        // Вместе с первым файлом группы видна её шапка.
                        if row > 0 && is_group[row - 1] {
                            list.show(row - 1, rows, now);
                            list.show(row, rows, now);
                        }
                    }
                });
            }
        }
    }

    fn act_in_tab(&mut self, action: KeyAction, spot: HitSpot, cx: &mut Cx<Self>) {
        let Some(part) = self.tab.get(&()).map(|tab| tab.part) else {
            return;
        };
        match (action, part) {
            (KeyAction::GitCommit, _) => self.commit(false, cx),
            (KeyAction::GitCommitAndPush, _) => self.commit(true, cx),
            (KeyAction::GitAmend, _) => {
                self.ask_last_commit(super::msg::LastCommitPurpose::Amend, None, cx)
            }
            (KeyAction::GitUndoCommit, _) => {
                self.ask_last_commit(super::msg::LastCommitPurpose::Undo, None, cx);
            }
            // У изменений с точки сообщения нет.
            (KeyAction::FocusNext, _) if self.since_point.is_some() => {}
            (KeyAction::FocusNext, Part::List) => self.focus_part(Part::Message, cx),
            (KeyAction::FocusNext, Part::Message) => self.focus_part(Part::List, cx),
            // Esc из сообщения возвращает к списку, а сегмент "Файлы" закрывает вкладку сразу.
            (KeyAction::CommonCancel, Part::Message) if spot == HitSpot::Keyboard => {
                self.focus_part(Part::List, cx);
            }
            (KeyAction::CommonCancel, _) => self.close(cx),
            (KeyAction::GitMessagePrev, _) => self.step_history(1, cx),
            (KeyAction::GitMessageNext, _) => self.step_history(-1, cx),
            (_, Part::List) => self.list_action(action, cx),
            (_, Part::Message) => self.message_action(action, cx),
        }
    }

    fn press(&mut self, spot: ChangesSpot, at: Point, clicks: usize, cx: &mut Cx<Self>) {
        match spot {
            ChangesSpot::Row(row) => {
                self.focus_part(Part::List, cx);
                self.edit_list(cx, |list, _, _| list.select_without_scroll(row));
                let selected = self.tab.get(&()).and_then(Tab::selected_file);
                if selected.is_some_and(|file| file.submodule.is_some()) {
                    return;
                }
                let is_aside = cx
                    .views()
                    .are_modifiers_held(pepe_lib::keymap::Gesture::Aside.mods());
                match is_aside {
                    true => self.open_selected(true, cx),
                    false => self.compare_selected(cx),
                }
            }
            ChangesSpot::RowButton(row) => self.press_row_button(row, cx),
            ChangesSpot::Message => {
                self.focus_part(Part::Message, cx);
                let is_shift_held = cx
                    .read::<HeldModifiers>(&())
                    .is_some_and(|modifiers| modifiers.has(Mods::SHIFT));
                let Some(point) = self.point_in_tab(at, cx) else {
                    return;
                };
                self.edit_message(cx, |message, painter, layout, _| {
                    message.press((painter, layout), point, (clicks, is_shift_held));
                });
                cx.capture_pointer(PointerCapture::FieldSelection);
            }
            ChangesSpot::Commit => self.commit(false, cx),
            ChangesSpot::CommitMenu => self.open_commit_menu(cx),
            ChangesSpot::Source => {
                if let Some(at) = self.button_corner(ChangesSpot::Source, cx) {
                    self.open_source_menu(at, cx);
                }
            }
            ChangesSpot::MakePoint => self.make_point(PointPurpose::Manual, cx),
            ChangesSpot::AcceptAll if self.is_changed_since_point() => {
                self.make_point(PointPurpose::Accept, cx);
            }
            ChangesSpot::RevertAll => self.ask_revert_all(cx),
            ChangesSpot::AcceptAll => {}
        }
    }

    fn point_in_tab(&self, at: Point, cx: &Cx<Self>) -> Option<(f64, f64)> {
        let rect = cx.views().place(&TAB)?.1.rect;

        Some((at.x - rect.x, at.y - rect.y))
    }

    /// Левый верхний угол кнопки `spot` в окне.
    fn button_corner(&self, spot: ChangesSpot, cx: &Cx<Self>) -> Option<Point> {
        let place = self.with_layout(&cx.views(), |painter, layout, _, rect| {
            let button = layout.button_rect(painter, spot, None)?;

            Some(Point {
                x: rect.x + f64::from(button.left),
                y: rect.y + f64::from(button.top),
            })
        });

        place.flatten()
    }

    fn open_commit_menu(&self, cx: &mut Cx<Self>) {
        let Some(point) = self.button_corner(ChangesSpot::Commit, cx) else {
            return;
        };
        cx.send(PopupMsg::Menu {
            cause: OpenCause {
                action: Action::Menu,
                spot: HitSpot::Changes(ChangesSpot::CommitMenu),
            },
            area: TAB,
            anchor: Anchor::Point(point),
            actions: COMMIT_MENU.to_vec(),
            enabled: Vec::new(),
            labels: Vec::new(),
        });
    }

    fn open_row_menu(&mut self, row: usize, at: Point, cx: &mut Cx<Self>) {
        self.focus_part(Part::List, cx);
        self.edit_list(cx, |list, _, _| list.select_without_scroll(row));
        let Some(file) = self.tab.get(&()).and_then(Tab::selected_file) else {
            return;
        };
        let has_button = file.group.button().is_some();
        let is_submodule = file.submodule.is_some();
        let is_staged = file.group == super::rows::Group::Staged;
        let actions = [
            (KeyAction::GitStage, has_button),
            (KeyAction::GitRevertFile, has_button && !is_submodule),
            (KeyAction::GitOpenFile, !is_submodule),
            (KeyAction::ListOpenAside, !is_submodule),
            (KeyAction::PathCopy, true),
            (KeyAction::PathCopyFromRoot, true),
            (KeyAction::PathCopyName, true),
        ];
        cx.send(PopupMsg::Menu {
            cause: OpenCause {
                action: Action::Menu,
                spot: HitSpot::Changes(ChangesSpot::Row(row)),
            },
            area: TAB,
            anchor: Anchor::Point(at),
            actions: (actions.into_iter())
                .filter_map(|(action, is_shown)| is_shown.then_some(action))
                .collect(),
            labels: Vec::new(),
            enabled: is_staged
                .then_some(KeyAction::GitStage)
                .into_iter()
                .collect(),
        });
    }

    pub(super) fn wheel(
        &mut self,
        at: Option<Point>,
        wheel: (MouseScrollDelta, TouchPhase),
        cx: &mut Cx<Self>,
    ) {
        let over_message = at.is_some_and(|at| {
            let is_inside = self.with_layout(&cx.views(), |_, layout, _, rect| {
                let at = (at.x - rect.x, at.y - rect.y);

                layout.message.rect.contains(at)
            });

            is_inside.unwrap_or(false)
        });
        if over_message {
            let wheel = wheel_of(wheel.0, wheel.1, cx.style().line() as f64);
            let Some(area) = cx.views().place(&TAB).map(|(_, place)| place.rect.area()) else {
                return;
            };
            let (style, fonts) = (cx.style(), cx.fonts());
            let shape = self.footer_shape();
            if let Some(tab) = self.tab.get_mut(&(), cx) {
                let rows = tab.message_scroll.wheel(wheel);
                with_measuring_pen(style, fonts, |painter| {
                    let layout = shape.layout(painter, area, tab.message.text());
                    tab.message.scroll(rows, &layout.message);
                });
            }
            return;
        }
        let line = cx.style().line() as f64;
        self.edit_list(cx, |list, rows, now| list.wheel(wheel, line, rows, now));
    }

    pub(super) fn tab_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(action, spot) => self.act_in_tab(action, spot, cx),
            Input::Text(text) => {
                self.edit_message(cx, |message, _, _, _| message.insert_typed(&text));
            }
            Input::Pointer {
                at,
                button: Button::Left,
                spot: HitSpot::Changes(spot),
                clicks,
            } => self.press(spot, at, clicks, cx),
            Input::Pointer {
                at,
                button: Button::Right,
                spot: HitSpot::Changes(ChangesSpot::Row(row) | ChangesSpot::RowButton(row)),
                ..
            } => self.open_row_menu(row, at, cx),
            Input::Drag {
                at,
                spot: HitSpot::Changes(ChangesSpot::Message),
                ..
            } => {
                if let Some(point) = self.point_in_tab(at, cx) {
                    self.edit_message(cx, |message, painter, layout, _| {
                        message.drag_selection((painter, layout), point);
                    });
                }
            }
            Input::Wheel { at, delta, phase } => self.wheel(Some(at), (delta, phase), cx),
            _ => {}
        }
    }

    pub(super) fn tab_hit_test(&self, at: Point, now: Instant, views: &ViewReader) -> HitInfo {
        let hit = self.with_layout(views, |painter, layout, tab, rect| {
            let point = (at.x - rect.x, at.y - rect.y);
            let edges = tab.edges(painter.style);
            let rows = tab.visible_rows(&edges, layout.list_height, now);
            let row = (rows.iter().rev()).find(|(_, _, top)| f64::from(*top) <= point.1);
            let view = row.map(|(_, row, _)| row.view());
            let row = row.zip(view.as_ref());
            // Ниже последней строки списка пусто.
            let is_over_row = |index: usize| {
                let bottom = edges.get(index).map_or(0.0, |edges| edges.1);

                point.1 < bottom - tab.list.drawn_top(now)
            };
            let row = row
                .map(|((index, _, top), view)| (*index, view, *top))
                .filter(|(index, ..)| is_over_row(*index));
            let spot = layout.under(painter, point, row)?;
            let shown_row = row.map(|(_, view, top)| (view, top));
            let anchor = layout.button_rect(painter, spot, shown_row).map(|button| {
                Rect::new(
                    rect.x + f64::from(button.left),
                    rect.y + f64::from(button.top),
                    button.width.into(),
                    button.height as f64,
                )
            });

            Some((spot, anchor))
        });
        let Some((spot, anchor)) = hit.flatten() else {
            return HitInfo::default();
        };
        let tooltip = self.tooltip(spot).zip(anchor);

        HitInfo {
            spot: HitSpot::Changes(spot),
            cursor_icon: match spot {
                ChangesSpot::Message => CursorIcon::Text,
                // Принимать и откатывать нечего: кнопки выключены.
                ChangesSpot::AcceptAll | ChangesSpot::RevertAll
                    if !self.is_changed_since_point() =>
                {
                    CursorIcon::Default
                }
                _ => CursorIcon::Pointer,
            },
            click_group: match spot {
                ChangesSpot::Row(row) => (1, row),
                _ => (2, 0),
            },
            tooltip: tooltip.map(|((name, action), anchor)| TooltipContent {
                text: TooltipText::Button {
                    name: t(name),
                    action,
                },
                anchor,
            }),
            ..HitInfo::default()
        }
    }

    /// Название кнопки `spot` и её действие.
    fn tooltip(&self, spot: ChangesSpot) -> Option<(UiText, Option<KeyAction>)> {
        match spot {
            ChangesSpot::RowButton(row) => Some(match self.tab.get(&())?.rows.get(row)? {
                Row::Group(group, ..) => (group.button_name(true), None),
                Row::File(file) => (file.group.button_name(false), Some(KeyAction::GitStage)),
            }),
            ChangesSpot::CommitMenu => Some((UiText::MoreCommitActions, None)),
            ChangesSpot::MakePoint => Some((UiText::MakePoint, None)),
            ChangesSpot::Source => Some((UiText::ChooseSource, None)),
            ChangesSpot::Row(_)
            | ChangesSpot::Message
            | ChangesSpot::Commit
            | ChangesSpot::AcceptAll
            | ChangesSpot::RevertAll => None,
        }
    }

    pub(super) fn tab_paint(
        &self,
        rect: Rect,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let Some(tab) = self.tab.get(&()) else {
            return;
        };
        let has_focus = (views.read::<Stack>(&())).is_some_and(|stack| stack.focused_area == TAB);
        let hovered = match views.hovered_spot(&TAB) {
            Some(HitSpot::Changes(spot)) => Some(spot),
            _ => None,
        };
        let commit_label = match self.since_point {
            Some(_) => String::new(),
            None => Phrase::CommitFiles(self.staged_count()).to_string(),
        };
        let source = self.source_label();
        let footer = ChangesFooter {
            source: &source,
            content: match self.since_point {
                Some(_) => FooterContent::Point {
                    accept: t(UiText::AcceptAll),
                    revert: t(UiText::RevertAll),
                    is_empty: !self.is_changed_since_point(),
                },
                None => FooterContent::Commit(CommitView {
                    input: tab.message.input(),
                    first_row: tab.message.first_row(),
                    placeholder: t(UiText::CommitMessage),
                    has_focus: has_focus && tab.part == Part::Message,
                    label: &commit_label,
                    can_commit: !self.is_committing && self.commit_refusal().is_none(),
                }),
            },
        };
        let fonts = views.fonts();
        let mut painter = Painter { out, style, fonts };
        let area = rect.area();
        painter.part(area, |painter| {
            let layout = self.layout(painter, area, tab.message.input().text);
            let edges = tab.edges(style);
            let rows = tab.visible_rows(&edges, layout.list_height, now);
            let rows = rows
                .into_iter()
                .map(|(index, row, top)| (index, row.view(), top));
            let selected = Some((tab.list.selected(), has_focus && tab.part == Part::List));
            layout.paint(painter, rows, (selected, hovered), &footer);
        });
    }
}
