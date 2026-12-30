//! Окошко у кнопки коммита: в индексе лежит сдвиг подмодуля, и в коммит он мог попасть случайно.

use std::path::Path;

use pepe_lib::{editor::scroll::wheel_of, vcs::submodules::short_hash};
use pepe_ui::{
    draw::{
        self, DrawList, UiStyle,
        parts::{
            ChangesLayout, CommitGuard, CommitGuardButton, CommitGuardLayout, Painter, WindowBody,
            shown_shift_count,
        },
    },
    git_status::GitStatus,
    text::{Phrase, UiText, t},
};

use super::{
    Changes,
    index::path_command,
    msg::{ChangesMsg, CommitRequest},
    tab::{Part, TAB},
};
use crate::{
    exec::{
        ComponentId, ComputeView, Cx, Reply, TrackingReader, ViewReader,
        input::{Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction},
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, KeyHandling, Place, PlaceView, Point, Rect,
            Window,
        },
        work::RequestSlot,
    },
    status::msg::StatusMsg,
    system::UserResult,
    vcs::{
        Vcs,
        msg::{GitWrite, WriteResult},
    },
    widget::scroll::BodyScroll,
};

pub(super) const GUARD: AreaKey = AreaKey {
    component: ComponentId::Changes,
    area: AreaId::CommitGuard,
};

const UNSTAGE: RequestSlot = RequestSlot::new("unstage submodules");

const ACTIONS: &[KeyAction] = &[
    KeyAction::ListAccept,
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ButtonPress,
    KeyAction::ChoicePrev,
    KeyAction::ChoiceNext,
    KeyAction::FocusPrev,
    KeyAction::FocusNext,
    KeyAction::CommonCancel,
];

/// Отступ окошка от края окна, а у открытой вкладки - от её края, и от черты над полем коммита при
/// масштабе 1.
const LEFT: f32 = 12.0;
const TAB_LEFT: f32 = 6.0;
const BOTTOM_GAP: f32 = 2.0;
/// Насколько окошко выше низа окна, если вкладка "Изменения" закрыта.
const BOTTOM: f32 = 150.0;

/// Сдвинутый в индексе подмодуль: путь и коммиты, записанный и новый.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct StagedShift {
    path: String,
    old: String,
    new: String,
}

/// Открытое окошко.
pub(super) struct Guard {
    /// Коммит, который ждёт ответа.
    request: CommitRequest,
    shifts: Vec<StagedShift>,
    focus: CommitGuardButton,
    scroll: BodyScroll,
}

impl Guard {
    fn with_view<R>(&self, callback: impl FnOnce(&CommitGuard) -> R) -> R {
        let shown_count = shown_shift_count(self.shifts.len());
        let shift_text = |shift: &StagedShift| {
            let (old, new) = (short_hash(&shift.old), short_hash(&shift.new));

            (shift.path.clone(), format!("{old} → {new}"))
        };
        let shifts: Vec<_> = self.shifts[..shown_count].iter().map(shift_text).collect();
        let rest = match self.shifts.len() - shown_count {
            0 => String::new(),
            count => Phrase::AndMore(count).to_string(),
        };
        let (text, note, unstage) = match &self.shifts[..] {
            [shift] => (
                UiText::SubmoduleGuardText,
                (t(UiText::SubmoduleAfterPull), short_hash(&shift.new)),
                UiText::UnstageSubmodule,
            ),
            _ => (
                UiText::SubmodulesGuardText,
                (t(UiText::SubmodulesAfterPull), ""),
                UiText::UnstageSubmodules,
            ),
        };

        callback(&CommitGuard {
            title: t(UiText::SubmoduleGuardTitle),
            text: t(text),
            shifts: &shifts,
            rest: &rest,
            note,
            labels: [t(UiText::Dismiss), t(UiText::CommitWithShift), t(unstage)],
            focus: self.focus,
            scroll_top: self.scroll.top(),
        })
    }

    /// Раскладывает окошко над полем коммита, а без открытой вкладки - у низа окна.
    fn with_layout<R>(
        &self,
        views: &ViewReader,
        callback: impl FnOnce(&mut Painter, &CommitGuard, &CommitGuardLayout) -> R,
    ) -> R {
        let window = views.read::<Window>(&());
        let window = window.map_or(Rect::default(), |window| {
            Rect::new(0.0, 0.0, window.width, window.height)
        });
        let window: draw::PixelRect = window.area();
        let tab_rect = views.place(&TAB).map(|(_, place)| place.rect.area());
        let mut out = DrawList::default();
        let mut painter = Painter {
            out: &mut out,
            style: views.style(),
            fonts: views.fonts(),
        };
        let ui = views.style().scale.ui;
        let left = LEFT * ui;
        let corner = match tab_rect.filter(|rect| rect.width > 0) {
            Some(rect) => {
                let tab_layout = ChangesLayout::new(&painter, rect, ("", "", false));
                let bottom = (rect.top + tab_layout.list_height) as i32;

                (
                    rect.left as f32 + TAB_LEFT * ui,
                    bottom - (BOTTOM_GAP * ui) as i32,
                )
            }
            None => (left, window.height as i32 - (BOTTOM * ui) as i32),
        };

        self.with_view(|view| {
            let layout = CommitGuardLayout::new(&painter, view, corner, window);

            callback(&mut painter, view, &layout)
        })
    }
}

impl ComputeView<Area> for Guard {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Modal,
                accepts_text: false,
                sees_unhandled: false,
            }),
            actions: ACTIONS,
            ..AreaView::without_keys(AreaKind::Overlay {
                closes_on_outside_click: true,
                click_through: false,
            })
        }
    }
}

impl ComputeView<Place> for Guard {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        views.read::<Window>(&());
        views.place(&TAB);
        let rect = self.with_layout(&views.views(), |_, _, layout| layout.rect);

        Rect::new(
            rect.left.into(),
            rect.top.into(),
            rect.width.into(),
            rect.height as f64,
        )
        .into()
    }
}

impl Changes {
    /// Подмодули, чей сдвиг лежит в индексе. Новый и убранный подмодули сдвигом не считаются.
    fn staged_shifts(&self) -> Vec<StagedShift> {
        let entries = self.repository.as_ref().map(|it| &it.entries);
        let entries = entries.into_iter().flat_map(|entries| entries.iter());
        let shifts = entries.filter(|entry| entry.staged == Some(GitStatus::Modified));

        shifts
            .filter_map(|entry| {
                let commits = entry.commits.as_ref()?;
                let (old, new) = (commits.head.clone()?, commits.index.clone()?);

                (old != new).then(|| StagedShift {
                    path: entry.path.clone(),
                    old,
                    new,
                })
            })
            .collect()
    }

    /// Начинает коммит, а если в индексе сдвиг подмодуля - сначала спрашивает о нём.
    pub(super) fn commit_guarded(&mut self, request: CommitRequest, cx: &mut Cx<Self>) {
        let shifts = self.staged_shifts();
        if shifts.is_empty() {
            return self.start_commit(request, cx);
        }
        if self.is_committing {
            return;
        }
        let guard = Guard {
            request,
            shifts,
            focus: CommitGuardButton::Unstage,
            scroll: BodyScroll::default(),
        };
        self.guard.insert((), guard, cx);
    }

    /// Индекс сменился: окошко говорит о том, что в нём сейчас, а без сдвигов закрывается.
    pub(super) fn sync_guard(&mut self, cx: &mut Cx<Self>) {
        let shifts = self.staged_shifts();
        match self.guard.get(&()) {
            Some(_) if shifts.is_empty() => _ = self.guard.remove(&(), cx),
            Some(guard) if guard.shifts != shifts => {
                if let Some(guard) = self.guard.get_mut(&(), cx) {
                    guard.shifts = shifts;
                }
            }
            _ => {}
        }
    }

    fn press_guard(&mut self, button: CommitGuardButton, cx: &mut Cx<Self>) {
        let Some(guard) = self.guard.remove(&(), cx) else {
            return;
        };
        match button {
            CommitGuardButton::Cancel => {}
            CommitGuardButton::Commit => self.start_commit(guard.request, cx),
            CommitGuardButton::Unstage => self.unstage_shifts(&guard.shifts, cx),
        }
    }

    fn unstage_shifts(&mut self, shifts: &[StagedShift], cx: &mut Cx<Self>) {
        let Some(root) = self.toplevel() else {
            return;
        };
        let input: String = (shifts.iter())
            .flat_map(|shift| [shift.path.as_str(), "\0"])
            .collect();
        let command = path_command("reset", &["-q"]);
        let write = GitWrite::new(move |system, _, observer| {
            system.git_for_user(Path::new(&root), &command, Some(&input), observer)
        });
        self.focus_part(Part::List, cx);
        cx.ask::<Vcs>(write, UNSTAGE, ChangesMsg::SubmodulesUnstaged);
    }

    pub(super) fn submodules_unstaged(&mut self, reply: Reply<WriteResult>, cx: &mut Cx<Self>) {
        match reply {
            Reply::Answered(Ok(UserResult::Done { .. })) => {
                cx.send(StatusMsg::Show(t(UiText::SubmoduleUnstaged).into()));
            }
            reply => self.index_changed(reply, cx),
        }
    }

    fn move_guard_focus(&mut self, step: isize, cx: &mut Cx<Self>) {
        if let Some(guard) = self.guard.get_mut(&(), cx) {
            let buttons = CommitGuardButton::ALL;
            let index = (guard.focus as isize + step).rem_euclid(buttons.len() as isize);
            guard.focus = buttons[index as usize];
        }
    }

    /// Прокручивает тело низкого окошка через `scroll`.
    fn scroll_guard(
        &mut self,
        cx: &mut Cx<Self>,
        scroll: impl FnOnce(&mut BodyScroll, &WindowBody),
    ) {
        let views = cx.views();
        let body = (self.guard.get(&()))
            .map(|guard| guard.with_layout(&views, |_, _, layout| layout.body.clone()));
        if let Some((guard, body)) = self.guard.get_mut(&(), cx).zip(body) {
            scroll(&mut guard.scroll, &body);
        }
    }

    pub(super) fn guard_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        let Some(focus) = self.guard.get(&()).map(|guard| guard.focus) else {
            return;
        };
        match input {
            Input::Close | Input::Action(KeyAction::CommonCancel, _) => {
                self.press_guard(CommitGuardButton::Cancel, cx);
            }
            Input::Action(KeyAction::ListAccept | KeyAction::ButtonPress, _) => {
                self.press_guard(focus, cx);
            }
            Input::Action(KeyAction::ChoicePrev | KeyAction::FocusPrev, _) => {
                self.move_guard_focus(-1, cx);
            }
            Input::Action(KeyAction::ChoiceNext | KeyAction::FocusNext, _) => {
                self.move_guard_focus(1, cx);
            }
            Input::Pointer {
                button: Button::Left,
                spot: HitSpot::CommitGuard(button),
                ..
            } => self.press_guard(button, cx),
            Input::Wheel { delta, phase, .. } => {
                let line = cx.style().line() as f32;
                let wheel = wheel_of(delta, phase, line.into());
                self.scroll_guard(cx, |scroll, body| scroll.wheel(wheel, line, body));
            }
            Input::Action(KeyAction::ListUp, _) => {
                let step = cx.style().line() as f32;
                self.scroll_guard(cx, |scroll, body| scroll.scroll_by(-step, body));
            }
            Input::Action(KeyAction::ListDown, _) => {
                let step = cx.style().line() as f32;
                self.scroll_guard(cx, |scroll, body| scroll.scroll_by(step, body));
            }
            _ => {}
        }
    }

    pub(super) fn guard_hit_test(&self, at: Point, views: &ViewReader) -> Option<HitInfo> {
        let guard = self.guard.get(&())?;
        let (button, takes_wheel) = guard.with_layout(views, |_, _, layout| {
            let point = (at.x, at.y);

            (layout.under(point), layout.body.takes_wheel(point))
        });
        let hit = button.map_or_else(HitInfo::default, |button| HitInfo {
            spot: HitSpot::CommitGuard(button),
            cursor_icon: CursorIcon::Pointer,
            ..HitInfo::default()
        });

        Some(match takes_wheel {
            true => hit,
            false => hit.with_wheel_to_text(),
        })
    }

    pub(super) fn guard_paint(&self, (style, views): (&UiStyle, &ViewReader), out: &mut DrawList) {
        let hovered = match views.hovered_spot(&GUARD) {
            Some(HitSpot::CommitGuard(button)) => Some(button),
            _ => None,
        };
        let fonts = views.fonts();
        if let Some(guard) = self.guard.get(&()) {
            guard.with_layout(views, |_, view, layout| {
                layout.paint(&mut Painter { out, style, fonts }, view, hovered);
            });
        }
    }
}
