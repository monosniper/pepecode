//! Окошко под кнопкой ветки: действия с ветками и сами ветки, локальные и с сервера. Enter
//! переключает на выбранную, стрелка вправо открывает её меню.

mod rows;
mod views;

use std::time::Instant;

use pepe_lib::{
    infra::process::LOCAL_TIMEOUT,
    vcs::{merge_requests::GIT_NETWORK_TIMEOUT, remotes::RemoteBranch},
};
use pepe_ui::{
    draw::{
        DrawList, FieldLayout, PixelRect, UiStyle,
        parts::{BranchesSpot, BranchesView, FindSpot, FinderSpot, Painter},
    },
    keys::Mods,
    text::{Phrase, UiText, t},
};
use rows::{BranchAction, branches_anchor, rows};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    Vcs,
    msg::{BranchBase, BranchChange, ListedBranch, RemoteAction, VcsMsg},
    output_or_none,
    view::{BranchLabel, OpenedRequest},
};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        input::{Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction, PointerCapture},
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, HeldModifiers, KeyHandling, OpenCause,
            Place, PlaceView, Point, Project, Rect, Window, WorkRank,
        },
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    layout::view::WINDOW_BACKGROUND,
    status::msg::StatusMsg,
    system::{ClipboardRead, GitOutput},
    widget::{
        concat_actions,
        field::{self, Field, FieldOutcome},
        list::{List, Rows},
        with_measuring_pen,
    },
};

pub(super) const BRANCHES_AREA: AreaKey = AreaKey {
    component: crate::exec::ComponentId::Vcs,
    area: AreaId::InputLine,
};

const KNOWN_BRANCHES: RequestSlot = RequestSlot::new("known");
const REMOTE_BRANCHES: RequestSlot = RequestSlot::new("served");

const OWN_ACTIONS: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::GitBranches,
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListAccept,
];
const ACTIONS: &[KeyAction] =
    &concat_actions::<{ OWN_ACTIONS.len() + field::ACTS.len() }>(&[OWN_ACTIONS, field::ACTS]);

/// Строка окошка.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    /// Действие и его надпись.
    Action(BranchAction, String),
    /// Черта между действиями и ветками.
    Separator,
    Title(String),
    Branch(ListedBranch),
    /// Сколько веток сервера не показано.
    More(String),
}

/// Зачем выбирают ветку.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    Switch,
    /// Слить её в текущую.
    Merge,
}

/// Открытое окошко веток.
pub(super) struct Branches {
    purpose: Purpose,
    cause: OpenCause,
    /// Номер окошка: по нему прочитанное из буфера обмена попадает в то окошко, что его просило.
    number: u64,
    field: Field,
    list: List,
    rows: Vec<Row>,
    /// Сколько веток подходит под набранное и сколько всего.
    counts: (usize, usize),
}

impl Vcs {
    /// Открывает окошко по действию `cause`, а открытое закрывает. В окне просмотра его нет: ветку
    /// там не сменить. Нет его и пока идёт переключение.
    pub(super) fn toggle_branches(&mut self, cause: OpenCause, cx: &mut Cx<Self>) {
        if self.branches.remove(&(), cx).is_some()
            || !self.has_project()
            || self.branch_switch.is_some()
        {
            return;
        }
        self.opened_count += 1;
        let popup = Branches {
            purpose: Purpose::Switch,
            cause,
            number: self.opened_count,
            field: Field::new(""),
            list: List::new(0),
            rows: Vec::new(),
            counts: (0, 0),
        };
        self.branches.insert((), popup, cx);
        cx.focus(BRANCHES_AREA);
        self.update_rows(false, cx);
        self.read_remote_branches(cx);
        self.ask_local_branches(cx);
    }

    /// Составляет список окошка заново. `keeps_selection` - набранное не менялось, и выбранной
    /// остаётся та же строка.
    pub(super) fn update_rows(&mut self, keeps_selection: bool, cx: &mut Cx<Self>) {
        let Some(popup) = self.branches.get(&()) else {
            return;
        };
        let (rows, shown_count, total) = rows(self, popup.purpose, popup.field.text());
        let is_same = |row: &Row, other: &Row| match (row, other) {
            (Row::Branch(branch), Row::Branch(other)) => branch.name == other.name,
            _ => row == other,
        };
        let old_row = (popup.rows.get(popup.list.selected())).filter(|_| keeps_selection);
        let kept_row = old_row.and_then(|old| rows.iter().position(|row| is_same(row, old)));
        // Сначала выбрана ветка, на которую можно перейти, а без веток - действие.
        let other_branch = |row: &Row| matches!(row, Row::Branch(branch) if !branch.is_current);
        let first_choice = (rows.iter().position(other_branch))
            .or_else(|| rows.iter().position(|row| matches!(row, Row::Branch(_))));
        let selected = kept_row.or(first_choice).unwrap_or(0);
        let Some(popup) = self.branches.get_mut(&(), cx) else {
            return;
        };
        (popup.rows, popup.counts) = (rows, (shown_count, total));
        match kept_row.is_some() {
            // Список с сервера пришёл позже: прокрутка остаётся на месте.
            true => popup.list.select_without_scroll(selected),
            false => popup.list = List::new(selected),
        }
    }

    /// Спрашивает ветки удалённого, с которым обменивается текущая: сначала известные локально,
    /// затем список с сервера. Пока идёт прежнее чтение, новое не начинается: список принесёт оно.
    fn read_remote_branches(&mut self, cx: &mut Cx<Self>) {
        if std::mem::replace(&mut self.is_fetching_branches, true) {
            return;
        }
        self.has_remote_branches = false;
        let (root, remote) = (self.root.clone(), self.local_branches.remote().to_owned());
        let references = format!("refs/remotes/{remote}");
        let query = Query::new(WorkQueue::Git, move |system| {
            let arguments = ["for-each-ref", "--format=%(refname)", &references];

            GitOutput(system.git(&root, &arguments, LOCAL_TIMEOUT).ok())
        });
        let known_remote = remote.clone();
        cx.query(query.in_slot(KNOWN_BRANCHES), move |answer| {
            VcsMsg::KnownRemoteBranches(known_remote.clone(), answer)
        });
        let (root, asked_remote) = (self.root.clone(), remote.clone());
        let cache_key = format!("ls-remote {remote}");
        let query = Query::new(WorkQueue::Git, move |system| {
            // Сервер может быть недоступен: тогда остаётся список, известный локально.
            let output = system.git(
                &root,
                &["ls-remote", "--heads", &asked_remote],
                GIT_NETWORK_TIMEOUT,
            );

            GitOutput(output.ok())
        });
        let dependency = crate::exec::work::DependsOn::File(self.root.clone());
        let query = query
            .cached_for(dependency, cache_key)
            .shown(UiText::WorkBranching, WorkRank::Requested);
        cx.query(query.in_slot(REMOTE_BRANCHES), move |answer| {
            VcsMsg::RemoteBranches(remote.clone(), answer)
        });
    }

    /// Забывает ветки сервера: проект или удалённый репозиторий другой. Открытому окошку они
    /// читаются заново.
    pub(super) fn forget_remote_branches(&mut self, cx: &mut Cx<Self>) {
        cx.cancel(KNOWN_BRANCHES);
        cx.cancel(REMOTE_BRANCHES);
        self.remote_branches.clear();
        (self.is_fetching_branches, self.has_remote_branches) = (false, false);
        if self.branches.get(&()).is_some() {
            self.read_remote_branches(cx);
        }
    }

    pub(super) fn known_branches_received(
        &mut self,
        remote: &str,
        answer: Answer<GitOutput>,
        cx: &mut Cx<Self>,
    ) {
        let Some(output) = output_or_none(answer).filter(|_| !self.has_remote_branches) else {
            return;
        };
        self.remote_branches = (output.lines())
            .filter_map(|reference| RemoteBranch::of_reference(remote, reference))
            .collect();
        self.update_rows(true, cx);
    }

    pub(super) fn remote_branches_received(
        &mut self,
        remote: &str,
        answer: Answer<GitOutput>,
        cx: &mut Cx<Self>,
    ) {
        self.is_fetching_branches = false;
        let Some(output) = output_or_none(answer) else {
            return;
        };
        let names = output
            .lines()
            .filter_map(|line| line.split_once("\trefs/heads/"));
        self.remote_branches = (names.into_iter())
            .map(|(_, name)| RemoteBranch::new(remote, name))
            .collect();
        self.has_remote_branches = true;
        self.update_rows(true, cx);
    }

    /// Меняет список, зная высоту его места.
    fn edit_branch_list(&mut self, cx: &mut Cx<Self>, edit: impl FnOnce(&mut List, Rows, Instant)) {
        let views = cx.views();
        let (style, now) = (cx.style(), cx.now);
        let Some((anchor, popup)) = branches_anchor(&views).zip(self.branches.get(&())) else {
            return;
        };
        let height = with_measuring_pen(style, cx.fonts(), |painter| {
            popup.layout(painter, anchor).list_height
        });
        let edges = popup.edges(style);
        let (view, bottom) = (height as f64, edges.last().map_or(0.0, |edges| edges.1));
        let row_height = edges.last().map_or(1.0, |(top, bottom)| bottom - top);
        let rows = Rows::Uneven {
            edges: &edges,
            page: (view / row_height.max(1.0)).floor().max(1.0) as usize,
            view,
            max_top: (bottom - view).max(0.0),
        };
        if let Some(popup) = self.branches.get_mut(&(), cx) {
            edit(&mut popup.list, rows, now);
        }
    }

    fn branch_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let Some(popup) = self.branches.get(&()) else {
            return;
        };
        let number = popup.number;
        match action {
            // Выбор ветки для слияния отменяется первым.
            KeyAction::CommonCancel if popup.purpose == Purpose::Merge => {
                self.set_purpose(Purpose::Switch, cx);
            }
            KeyAction::CommonCancel | KeyAction::GitBranches => {
                _ = self.branches.remove(&(), cx);
            }
            KeyAction::ListAccept => self.submit(cx),
            KeyAction::CaretRight if self.can_open_menu() => self.open_branch_menu(cx),
            _ => {
                let is_choice: Vec<bool> = (0..popup.rows.len())
                    .map(|row| popup.is_choice(row))
                    .collect();
                let mut is_taken = false;
                self.edit_branch_list(cx, |list, rows, now| {
                    let row = list.step(action, rows, false, |row| !is_choice[row]);
                    is_taken = row.is_some();
                    if let Some(row) = row.filter(|row| *row != list.selected()) {
                        list.select(row, rows, now);
                    }
                });
                if is_taken {
                    return;
                }
                self.edit_field(cx, |field, cx| {
                    field.act_with_clipboard(
                        action,
                        move |clipboard| VcsMsg::Pasted(number, clipboard),
                        cx,
                    )
                });
            }
        }
    }

    /// Стрелка вправо открывает меню, когда курсору в поле идти дальше некуда.
    fn can_open_menu(&self) -> bool {
        self.branches.get(&()).is_some_and(|popup| {
            let input = popup.field.input();
            let is_at_end = input.caret == Some(input.text.chars().count());

            is_at_end && input.selection.is_none() && popup.selected_branch().is_some()
        })
    }

    fn set_purpose(&mut self, purpose: Purpose, cx: &mut Cx<Self>) {
        if let Some(popup) = self.branches.get_mut(&(), cx) {
            popup.purpose = purpose;
            popup.field = Field::new("");
        }
        self.update_rows(false, cx);
    }

    /// Правит поле; если набранное изменилось, список составляется заново.
    fn edit_field(
        &mut self,
        cx: &mut Cx<Self>,
        edit: impl FnOnce(&mut Field, &mut Cx<Self>) -> FieldOutcome,
    ) {
        let Some(popup) = self.branches.get_mut(&(), cx) else {
            return;
        };
        let old_text = popup.field.text().to_owned();
        edit(&mut popup.field, cx);
        if (self.branches.get(&())).is_some_and(|popup| popup.field.text() != old_text) {
            self.update_rows(false, cx);
        }
    }

    pub(super) fn text_pasted(&mut self, number: u64, clipboard: ClipboardRead, cx: &mut Cx<Self>) {
        match clipboard {
            Ok(Some(clip)) if self.branches.get(&()).is_some_and(|it| it.number == number) => {
                self.edit_field(cx, |field, _| {
                    field.paste(&clip.text);

                    FieldOutcome::Edited
                });
            }
            Ok(Some(clip)) => self.form_pasted(number, &clip.text, cx),
            Ok(None) => {}
            Err(error) => cx.send(StatusMsg::Fail(error.of(UiText::Clipboard).into())),
        }
    }

    /// Enter и щелчок: исполняют выбранную строку.
    fn submit(&mut self, cx: &mut Cx<Self>) {
        let Some(popup) = self.branches.get(&()) else {
            return;
        };
        let purpose = popup.purpose;
        match popup.rows.get(popup.list.selected()).cloned() {
            Some(Row::Action(BranchAction::Merge, _)) => {
                cx.send(StatusMsg::Show(t(UiText::MergeChoose).into()));
                self.set_purpose(Purpose::Merge, cx);
            }
            Some(Row::Action(action, _)) => {
                self.branches.remove(&(), cx);
                match action {
                    BranchAction::New => self.open_new_branch(BranchBase::Current, cx),
                    BranchAction::Fetch => self.start_remote_action(RemoteAction::Fetch, cx),
                    BranchAction::Update => self.start_remote_action(RemoteAction::Update, cx),
                    BranchAction::Push => self.start_remote_action(RemoteAction::Push, cx),
                    BranchAction::Merge => {}
                }
            }
            Some(Row::Branch(branch)) => {
                self.branches.remove(&(), cx);
                match purpose {
                    Purpose::Switch => self.start_switch(branch.name, branch.remote, cx),
                    Purpose::Merge => {
                        self.start_branch_change(BranchChange::Merge(branch), cx);
                    }
                }
            }
            Some(Row::Separator | Row::Title(_) | Row::More(_)) | None => {}
        }
    }

    /// Открывает меню выбранной ветки справа от окошка.
    fn open_branch_menu(&mut self, cx: &mut Cx<Self>) {
        let views = cx.views();
        let Some((anchor, popup)) = branches_anchor(&views).zip(self.branches.get(&())) else {
            return;
        };
        let Some(branch) = popup.selected_branch().cloned() else {
            return;
        };
        let row = popup.list.selected();
        let point = with_measuring_pen(cx.style(), cx.fonts(), |painter| {
            let layout = popup.layout(painter, anchor);
            let row_top = popup.edges(painter.style)[row].0 - popup.list.top();

            Point {
                x: f64::from(layout.rect.right()) + 4.0,
                y: anchor.top as f64 + layout.window_y(row_top),
            }
        });
        self.ask_branch_menu(branch, point, cx);
    }

    fn branch_press(&mut self, at: Point, (spot, clicks): (HitSpot, usize), cx: &mut Cx<Self>) {
        match spot {
            HitSpot::Branches(BranchesSpot::Line(row)) => {
                if let Some(popup) = self.branches.get_mut(&(), cx) {
                    popup.list.select_without_scroll(row);
                }
                self.submit(cx);
            }
            HitSpot::Branches(BranchesSpot::Menu(row)) => {
                if let Some(popup) = self.branches.get_mut(&(), cx) {
                    popup.list.select_without_scroll(row);
                }
                self.open_branch_menu(cx);
            }
            HitSpot::Finder(FinderSpot::Find(FindSpot::Field(_))) => {
                let is_shift_held = cx
                    .read::<HeldModifiers>(&())
                    .is_some_and(|modifiers| modifiers.has(Mods::SHIFT));
                self.with_field_at(at, cx, |field, pointer, font_metrics| {
                    field.press(pointer, (clicks, is_shift_held), font_metrics)
                });
                cx.capture_pointer(PointerCapture::FieldSelection);
            }
            _ => {}
        }
    }

    /// Вызывает `apply` с полем, точкой в нём и шрифтами, если окошко открыто.
    fn with_field_at(
        &mut self,
        at: Point,
        cx: &mut Cx<Self>,
        apply: impl FnOnce(
            &mut Field,
            (f64, FieldLayout),
            (&pepe_ui::draw::Fonts, pepe_ui::draw::Scale),
        ),
    ) {
        let views = cx.views();
        let Some((anchor, popup)) = branches_anchor(&views).zip(self.branches.get(&())) else {
            return;
        };
        let field_layout = with_measuring_pen(cx.style(), cx.fonts(), |painter| {
            popup.layout(painter, anchor).field(painter)
        });
        let (fonts, scale) = (cx.fonts(), cx.style().scale);
        if let Some(popup) = self.branches.get_mut(&(), cx) {
            apply(&mut popup.field, (at.x, field_layout), (fonts, scale));
        }
    }

    fn branch_wheel(&mut self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        let line = cx.style().scale.size(24.0) as f64;
        self.edit_branch_list(cx, |list, rows, now| list.wheel(wheel, line, rows, now));
    }

    pub(super) fn branch_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(action, _) => self.branch_action(action, cx),
            Input::Text(text) => self.edit_field(cx, |field, _| field.insert_typed(&text)),
            Input::Close => _ = self.branches.remove(&(), cx),
            Input::Pointer {
                at,
                button: Button::Left,
                spot,
                clicks,
            } => self.branch_press(at, (spot, clicks), cx),
            Input::Pointer {
                at,
                button: Button::Right,
                spot: HitSpot::Branches(BranchesSpot::Line(row) | BranchesSpot::Menu(row)),
                ..
            } => {
                if let Some(popup) = self.branches.get_mut(&(), cx) {
                    popup.list.select_without_scroll(row);
                }
                let branch = self.branches.get(&()).and_then(Branches::selected_branch);
                if let Some(branch) = branch.cloned() {
                    self.ask_branch_menu(branch, at, cx);
                }
            }
            Input::Drag {
                at,
                spot: HitSpot::Finder(FinderSpot::Find(FindSpot::Field(_))),
                ..
            } => self.with_field_at(at, cx, Field::drag_selection),
            Input::Wheel { delta, phase, .. } => self.branch_wheel((delta, phase), cx),
            _ => {}
        }
    }

    pub(super) fn branch_hit_test(
        &self,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let popup = self.branches.get(&())?;
        let anchor = branches_anchor(views)?;
        let point = (at.x, at.y - anchor.top as f64);
        let spot = with_measuring_pen(views.style(), views.fonts(), |painter| {
            let layout = popup.layout(painter, anchor);
            let y = layout
                .list_y(point.1)
                .map(|y| y + popup.list.drawn_top(now));
            let edges = popup.edges(painter.style);
            let row = y.and_then(|y| {
                (edges.iter()).position(|(top, bottom)| (*top..*bottom).contains(&y))
            });
            let line = row.map(|row| (row, popup.rows[row].view()));

            layout.under(
                painter,
                point,
                line.as_ref().map(|(row, line)| (*row, line)),
            )
        });

        Some(match spot {
            BranchesSpot::Line(row) | BranchesSpot::Menu(row) => HitInfo {
                spot: HitSpot::Branches(spot),
                cursor_icon: CursorIcon::Pointer,
                click_group: (1, row),
                ..HitInfo::default()
            },
            BranchesSpot::Field => HitInfo {
                spot: HitSpot::Finder(FinderSpot::Find(FindSpot::Field(0))),
                cursor_icon: CursorIcon::Text,
                click_group: (2, 0),
                ..HitInfo::default()
            },
            BranchesSpot::Background | BranchesSpot::Outside => HitInfo::default(),
        })
    }

    pub(super) fn branch_paint(
        &self,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let (Some(popup), Some(anchor)) = (self.branches.get(&()), branches_anchor(views)) else {
            return;
        };
        let (shown_count, total) = popup.counts;
        let counter = Phrase::ShownBranches { shown_count, total }.to_string();
        let is_branch = popup.selected_branch().is_some();
        let view = BranchesView {
            input: popup.field.input(),
            selected: popup.list.selected(),
            counter: &counter,
            accept: t(match (popup.purpose, is_branch) {
                (Purpose::Merge, _) => UiText::MergeAccept,
                (Purpose::Switch, true) => UiText::SwitchTo,
                (Purpose::Switch, false) => UiText::RunAction,
            }),
            menu: if is_branch {
                t(UiText::BranchActions)
            } else {
                ""
            },
        };
        let hovered = match views.hovered_spot(&BRANCHES_AREA) {
            Some(HitSpot::Branches(spot)) => Some(spot),
            _ => None,
        };
        let mut painter = Painter {
            out,
            style,
            fonts: views.fonts(),
        };
        let popup_area = PixelRect {
            top: anchor.top,
            ..anchor.area
        };
        painter.part(popup_area, |painter| {
            let layout = popup.layout(painter, anchor);
            let top = popup.list.drawn_top(now);
            let bottom = top + layout.list_height as f64;
            let visible: Vec<_> = (popup.rows.iter().zip(popup.edges(style)).enumerate())
                .filter(|(_, (_, (row_top, row_bottom)))| *row_bottom > top && *row_top < bottom)
                .map(|(index, (row, (row_top, _)))| {
                    (index, row.view(), (row_top - top).round() as i32)
                })
                .collect();
            let visible = visible
                .iter()
                .map(|(index, line, top)| (*index, line, *top));
            layout.paint(painter, &view, visible, hovered);
        });
    }

    pub(super) fn branch_deadline(&self, now: Instant) -> Option<Instant> {
        self.branches.get(&())?.list.animation_end(now)
    }
}
