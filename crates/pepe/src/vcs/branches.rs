//! Окошко под кнопкой ветки. В нём выбирают ветку, чтобы открыть её просмотр в новом окне
//! (`Branch`) или перейти на неё (`Checkout`); ветки origin читаются с сервера.

mod rows;
mod views;

use std::{collections::BTreeSet, time::Instant};

use pepe_lib::{infra::process::LOCAL_TIMEOUT, vcs::branch_review::GIT_NETWORK_TIMEOUT};
use pepe_ui::{
    draw::{
        DrawList, FieldLayout, PixelRect, UiStyle,
        parts::{BranchLine, BranchesSpot, BranchesView, FindSpot, FinderSpot, Painter},
    },
    keys::Mods,
    text::{Phrase, UiText, t},
};
use rows::{branches_anchor, rows};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{Vcs, msg::VcsMsg, output_or_none, view::BranchLabel};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        input::{
            Action, Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction, PointerCapture,
        },
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, HeldModifiers, KeyHandling, OpenCause,
            Place, PlaceView, Point, Project, Rect, Window, WorkIndicator,
        },
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    layout::view::WINDOW_BACKGROUND,
    status::msg::StatusMsg,
    system::{ClipboardRead, GitOutput, Review, ReviewTarget},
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

pub(super) const KNOWN_BRANCHES: RequestSlot = RequestSlot::new("known");
pub(super) const REMOTE_BRANCHES: RequestSlot = RequestSlot::new("served");
const SWITCH: RequestSlot = RequestSlot::new("switch");
const VIEW: RequestSlot = RequestSlot::new("view");
const LAUNCH: RequestSlot = RequestSlot::new("launch");

const OWN_ACTIONS: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::GitBranches,
    KeyAction::GitCheckout,
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::FindSelectFound,
];
const ACTIONS: &[KeyAction] =
    &concat_actions::<{ OWN_ACTIONS.len() + field::ACTS.len() }>(&[OWN_ACTIONS, field::ACTS]);

/// Строка окошка.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Row {
    Title(String),
    /// Ветка: `remote` - её нет локально; `matched_letters` - номера символов имени, совпавших с
    /// набранным.
    Branch {
        name: String,
        remote: bool,
        matched_letters: Vec<usize>,
    },
}

/// Открытое окошко веток.
pub(super) struct Branches {
    /// Переход на ветку, а не просмотр.
    checkout: bool,
    cause: OpenCause,
    /// Номер окошка: по нему прочитанное из буфера обмена попадает в то окошко, что его просило.
    number: u64,
    field: Field,
    list: List,
    rows: Vec<Row>,
}

impl Vcs {
    /// Открывает окошко выбора ветки (`checkout` - для перехода) по действию `cause`. Открытое
    /// окошко того же вида закрывается, другого - заменяется. В окне просмотра его открывают только
    /// клавишами: кнопка ветки там не нажимается.
    pub(super) fn toggle_branches(&mut self, cause: OpenCause, checkout: bool, cx: &mut Cx<Self>) {
        if let Some(popup) = self.branches.get(&())
            && popup.checkout == checkout
        {
            self.branches.remove(&(), cx);
            return;
        }
        if !self.has_project() {
            return;
        }
        self.opened_count += 1;
        let popup = Branches {
            checkout,
            cause,
            number: self.opened_count,
            field: Field::new(""),
            list: List::new(0),
            rows: Vec::new(),
        };
        self.branches.insert((), popup, cx);
        cx.focus(BRANCHES_AREA);
        self.update_rows(false, cx);
        self.read_remote_branches(cx);
        if checkout {
            self.ask_local_branches(cx);
        }
    }

    /// Составляет список окошка заново. `keeps_selection` - набранное не менялось, и выбранной
    /// остаётся та же ветка.
    pub(super) fn update_rows(&mut self, keeps_selection: bool, cx: &mut Cx<Self>) {
        let Some(popup) = self.branches.get(&()) else {
            return;
        };
        let rows = rows(self, popup.checkout, popup.field.text());
        let label = |row: &Row| match row {
            Row::Branch { name, .. } => Some(name.clone()),
            Row::Title(_) => None,
        };
        let selected_name = (popup.rows.get(popup.list.selected())).and_then(label);
        let kept_name = selected_name.filter(|_| keeps_selection);
        let kept_row = (kept_name.as_ref()).and_then(|selected_name| {
            rows.iter()
                .position(|row| label(row).as_ref() == Some(selected_name))
        });
        let first_branch = rows
            .iter()
            .position(|row| matches!(row, Row::Branch { .. }));
        let selected = kept_row.or(first_branch).unwrap_or(0);
        if let Some(popup) = self.branches.get_mut(&(), cx) {
            popup.rows = rows;
            match kept_name.is_some() {
                // Список с сервера пришёл позже: прокрутка остаётся на месте.
                true => popup.list.select_without_scroll(selected),
                false => popup.list = List::new(selected),
            }
        }
    }

    /// Спрашивает ветки origin: сначала известные локально, затем список с сервера. Пока идёт
    /// прежнее чтение, новое не начинается: список принесёт оно.
    fn read_remote_branches(&mut self, cx: &mut Cx<Self>) {
        if std::mem::replace(&mut self.is_fetching_branches, true) {
            return;
        }
        self.has_remote_branches = false;
        let root = self.root.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            let arguments = [
                "for-each-ref",
                "--format=%(refname:short)",
                "refs/remotes/origin",
            ];

            GitOutput(system.git(&root, &arguments, LOCAL_TIMEOUT).ok())
        });
        cx.query(query.in_slot(KNOWN_BRANCHES), VcsMsg::KnownRemoteBranches);
        let root = self.root.clone();
        let cache_key = "ls-remote".to_owned();
        let query = Query::new(WorkQueue::Git, move |system| {
            // Сервер может быть недоступен: тогда остаётся список, известный локально.
            let output = system.git(
                &root,
                &["ls-remote", "--heads", "origin"],
                GIT_NETWORK_TIMEOUT,
            );

            GitOutput(output.ok())
        });
        let dependency = crate::exec::work::DependsOn::File(self.root.clone());
        let query = query
            .cached_for(dependency, cache_key)
            .indicator(WorkIndicator::LoadingBranches);
        cx.query(query.in_slot(REMOTE_BRANCHES), VcsMsg::RemoteBranches);
    }

    pub(super) fn known_branches_received(&mut self, answer: Answer<GitOutput>, cx: &mut Cx<Self>) {
        let Some(output) = output_or_none(answer).filter(|_| !self.has_remote_branches) else {
            return;
        };
        let names = output
            .lines()
            .filter_map(|name| name.strip_prefix("origin/"));
        let names = names.filter(|name| *name != "HEAD").map(str::to_owned);
        self.remote_branches = names.collect();
        self.update_rows(true, cx);
    }

    pub(super) fn remote_branches_received(
        &mut self,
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
        self.remote_branches = names.map(|(_, name)| name.to_owned()).collect();
        self.has_remote_branches = true;
        self.update_rows(true, cx);
    }

    /// Сколько в окошке строк и сколько видно сразу.
    fn list_rows(&self, cx: &Cx<Self>) -> Rows<'static> {
        let count = self.branches.get(&()).map_or(0, |popup| popup.rows.len());
        let views = cx.views();
        let visible_rows =
            branches_anchor(&views)
                .zip(self.branches.get(&()))
                .map_or(1, |(anchor, popup)| {
                    with_measuring_pen(cx.style(), cx.fonts(), |painter| {
                        popup.layout(painter, anchor).rows()
                    })
                });

        Rows::Even {
            count,
            page: visible_rows,
        }
    }

    /// Исполняет действие, вызванное из места `spot`.
    fn branch_action(&mut self, action: KeyAction, spot: HitSpot, cx: &mut Cx<Self>) {
        let Some(popup) = self.branches.get(&()) else {
            return;
        };
        let (rows, now, number) = (self.list_rows(cx), cx.now, popup.number);
        match action {
            KeyAction::CommonCancel => _ = self.branches.remove(&(), cx),
            // Окошко другого вида считается открытым этим действием, а не прежним.
            KeyAction::GitBranches | KeyAction::GitCheckout => {
                let cause = OpenCause {
                    action: Action::Key(action),
                    spot,
                };
                self.toggle_branches(cause, action == KeyAction::GitCheckout, cx);
            }
            KeyAction::ListAccept | KeyAction::ListOpenAside | KeyAction::FindSelectFound => {
                self.submit(cx)
            }
            _ => {
                if let Some(row) = popup
                    .list
                    .step(action, rows, false, |row| popup.is_title(row))
                {
                    if let Some(popup) = self.branches.get_mut(&(), cx)
                        && row != popup.list.selected()
                    {
                        popup.list.select(row, rows, now);
                    }
                    return;
                }
                self.edit_field(cx, |field, cx| {
                    field.act_with_clipboard(
                        action,
                        move |pasted| VcsMsg::Pasted(number, pasted),
                        cx,
                    )
                });
            }
        }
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
        if self
            .branches
            .get(&())
            .is_some_and(|popup| popup.field.text() != old_text)
        {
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
            Ok(_) => {}
            Err(error) => cx.send(StatusMsg::Fail(Phrase::Clipboard(&error).to_string())),
        }
    }

    /// Enter закрывает окошко и открывает просмотр выбранной (если её нет - набранной) ветки либо
    /// переходит на выбранную.
    fn submit(&mut self, cx: &mut Cx<Self>) {
        let Some(popup) = self.branches.remove(&(), cx) else {
            return;
        };
        let selected = popup
            .selected_branch()
            .map(|(name, remote)| (name.to_owned(), remote));
        match (popup.checkout, selected) {
            (true, Some((name, remote))) => self.checkout(name, remote, cx),
            (true, None) => {}
            (false, selected) => {
                let name = selected.map_or_else(|| popup.field.text().to_owned(), |it| it.0);
                self.start_review(ReviewTarget::Branch(name), cx);
            }
        }
    }

    /// Переключает проект на ветку `name`; ветку origin (`remote`) перед этим заводит локально.
    /// Если в открытых текстах есть правки - отказывает.
    fn checkout(&mut self, name: String, remote: bool, cx: &mut Cx<Self>) {
        if !pepe_lib::vcs::git::is_branch(&name) {
            return cx.send(StatusMsg::Show(Phrase::BadBranchName(&name).to_string()));
        }
        if crate::registry::edited(&cx.views()).next().is_some() {
            let save = cx.style().keys.get(KeyAction::FileSave);
            let refusal = Phrase::SaveBeforeBranch(&save).to_string();

            return cx.send(StatusMsg::Show(refusal));
        }
        let root = self.root.clone();
        let branch = name.clone();
        let query = Query::new(WorkQueue::Git, move |system| {
            system.checkout(&root, &branch, remote)
        });
        let query = query
            .must_finish()
            .indicator(WorkIndicator::SwitchingBranch)
            .in_slot(SWITCH);
        cx.query(query, move |answer| VcsMsg::Switched {
            name: name.clone(),
            answer,
        });
    }

    /// Переход на ветку кончился, успешно или нет: файлы проекта могли смениться вместе с ней.
    pub(super) fn switched(
        &mut self,
        name: &str,
        answer: Answer<Result<(), String>>,
        cx: &mut Cx<Self>,
    ) {
        self.ask_local_branches(cx);
        self.recheck_everything(cx);
        let result = match answer {
            Answer::Cached(result) | Answer::Fresh(result) => result,
            Answer::Failed => Err(pepe_lib::infra::panics::internal_error().to_owned()),
        };
        match result {
            Ok(()) => cx.send(StatusMsg::Done(Phrase::BranchIs(&name).to_string())),
            Err(error) => cx.send(StatusMsg::Fail(Phrase::NotSwitched(&error).to_string())),
        }
    }

    /// Готовит отдельный от проекта рабочий каталог с веткой или запросом на слияние; затем
    /// откроется окно с ним.
    pub(super) fn start_review(&mut self, target: ReviewTarget, cx: &mut Cx<Self>) {
        if let ReviewTarget::Branch(name) = &target
            && !pepe_lib::vcs::git::is_branch(name)
        {
            return cx.send(StatusMsg::Show(Phrase::BadBranchName(&name).to_string()));
        }
        let root = self.has_project().then(|| self.root.clone());
        let query = Query::with_progress(WorkQueue::Git, move |system, step, _| {
            system.prepare_review(root.as_deref(), &target, step)
        });
        self.steps.insert((), super::CurrentStep(0), cx);
        let query = query
            .indicator(WorkIndicator::PreparingReview)
            .in_slot(VIEW);
        cx.query_with_progress(query, VcsMsg::Step, VcsMsg::Prepared);
    }

    pub(super) fn prepared(
        &mut self,
        answer: Answer<crate::system::PreparedReview>,
        cx: &mut Cx<Self>,
    ) {
        self.steps.remove(&(), cx);
        let prepared = match answer {
            Answer::Cached(prepared) | Answer::Fresh(prepared) => prepared,
            Answer::Failed => Err(pepe_lib::infra::panics::internal_error().to_owned()),
        };
        let Review {
            worktree: root,
            base,
            label,
            kept_worktrees,
        } = match prepared {
            Ok(prepared) => prepared,
            Err(error) => return cx.send(StatusMsg::Fail(error)),
        };
        if !kept_worktrees.is_empty() {
            let paths: Vec<String> = (kept_worktrees.iter())
                .map(|path| path.display().to_string())
                .collect();
            cx.send(StatusMsg::Show(
                Phrase::ReviewsKept(&paths.join(", ")).to_string(),
            ));
        }
        let query = Query::new(WorkQueue::Programs, move |system| {
            system.open_window(&root, base.as_deref(), Some(&label))
        });
        cx.query(query.in_slot(LAUNCH), VcsMsg::Launched);
    }

    pub(super) fn launched(&mut self, answer: Answer<Result<(), String>>, cx: &mut Cx<Self>) {
        if let Answer::Cached(Err(error)) | Answer::Fresh(Err(error)) = answer {
            cx.send(StatusMsg::Fail(error));
        }
    }

    fn branch_press(&mut self, at: Point, (spot, clicks): (HitSpot, usize), cx: &mut Cx<Self>) {
        match spot {
            HitSpot::Row(row) => {
                if let Some(popup) = self.branches.get_mut(&(), cx) {
                    popup.list.select_without_scroll(row);
                }
                self.submit(cx);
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
        let (rows, now) = (self.list_rows(cx), cx.now);
        let line = cx.style().scale.size(24.0) as f64;
        if let Some(popup) = self.branches.get_mut(&(), cx) {
            popup.list.wheel(wheel, line, rows, now);
        }
    }

    pub(super) fn branch_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(action, spot) => self.branch_action(action, spot, cx),
            Input::Text(text) => self.edit_field(cx, |field, _| field.insert_typed(&text)),
            Input::Close => _ = self.branches.remove(&(), cx),
            Input::Pointer {
                at,
                button: Button::Left,
                spot,
                clicks,
            } => self.branch_press(at, (spot, clicks), cx),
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
        let list_state = (popup.list.drawn_top(now), popup.rows.len());
        let spot = with_measuring_pen(views.style(), views.fonts(), |painter| {
            popup
                .layout(painter, anchor)
                .under(painter, point, list_state, |row| popup.is_title(row))
        });

        Some(match spot {
            BranchesSpot::Line(row) => HitInfo {
                spot: HitSpot::Row(row),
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
        let is_current = |name: &str, remote: bool| {
            popup.checkout && !remote && name == self.local_branches.current_branch
        };
        let lines: Vec<BranchLine> = (popup.rows.iter())
            .map(|row| match row {
                Row::Title(title) => BranchLine::Group(title),
                Row::Branch {
                    name,
                    remote,
                    matched_letters,
                } => BranchLine::Branch(name, is_current(name, *remote), matched_letters),
            })
            .collect();
        // Недавняя ветка стоит и среди всех локальных.
        let names: BTreeSet<&str> = (popup.rows.iter())
            .filter_map(|row| match row {
                Row::Branch { name, .. } => Some(name.as_str()),
                Row::Title(_) => None,
            })
            .collect();
        let counter = Phrase::Branches(names.len()).to_string();
        let view = BranchesView {
            left: anchor.left,
            input: popup.field.input(),
            lines: &lines,
            top: popup.list.drawn_top(now),
            selected: popup.list.selected(),
            counter: &counter,
            accept: t(match popup.checkout {
                true => UiText::SwitchTo,
                false => UiText::ShowReview,
            }),
        };
        let hovered = match views.hovered_spot(&BRANCHES_AREA) {
            Some(HitSpot::Row(row)) => Some(row),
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
            popup.layout(painter, anchor).paint(painter, &view, hovered)
        });
    }

    pub(super) fn branch_deadline(&self, now: Instant) -> Option<Instant> {
        self.branches.get(&())?.list.animation_end(now)
    }
}
