//! Уведомление о том, что текст не отформатирован: нечем или программа вернула ошибку.

use std::time::{Duration, Instant};

use pepe_ui::{
    draw::{
        DrawList, Icon, UiStyle,
        parts::{Painter, Toast, ToastButton, ToastSpot, ToastTone, ToastsLayout},
    },
    text::{Phrase, UiText, t},
};

use super::Formatting;
use crate::{
    config::view::Style,
    exec::{
        ComponentId, ComputeView, Cx, TrackingReader, ViewReader,
        input::{Button, CursorIcon, HitInfo, HitSpot, Input},
        view::{Area, AreaId, AreaKey, AreaKind, AreaView, Place, PlaceView, Point, Rect, Window},
    },
    settings_screen::msg::SettingsScreenMsg,
    status::view::STATUS_AREA,
    texts::msg::{JumpCause, TextsMsg},
    updates::view::UPDATE_CARD,
    vcs::{
        msg::{OutputState, VcsMsg},
        view::TOASTS_AREA,
    },
    widget::with_measuring_pen,
};

pub(super) const FORMAT_TOAST: AreaKey = AreaKey {
    component: ComponentId::Formatting,
    area: AreaId::Toasts,
};

/// Сколько видно уведомление, что форматировать нечем.
pub(crate) const TOAST_TIME: Duration = Duration::from_secs(8);

/// Что делает кнопка уведомления.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum ToastAction {
    /// Открыть форматирование языка этого модуля в настройках.
    SetUp(usize),
    Close,
    /// Поставить курсор на строку.
    ToLine(std::path::PathBuf, usize),
    ShowOutput {
        title: String,
        output: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct FormatToast {
    pub(super) is_error: bool,
    pub(super) title: String,
    pub(super) note: String,
    /// Надпись кнопки и что она делает.
    pub(super) actions: Vec<(String, ToastAction)>,
    /// Когда уведомление закроется само.
    pub(super) closes_at: Option<Instant>,
}

impl FormatToast {
    fn with<R>(&self, callback: impl FnOnce(&[Toast]) -> R) -> R {
        let button = |(label, action): &(String, ToastAction)| ToastButton {
            label: label.clone(),
            icon: matches!(action, ToastAction::ShowOutput { .. }).then_some(Icon::Terminal),
        };
        let buttons: Vec<ToastButton> = self.actions.iter().map(button).collect();
        let (icon, tone) = match self.is_error {
            true => (Icon::Error, ToastTone::Error),
            false => (Icon::Warning, ToastTone::Warning),
        };

        callback(&[Toast {
            icon,
            tone,
            title: &self.title,
            note: &self.note,
            buttons: &buttons,
        }])
    }

    fn layout(&self, painter: &Painter) -> ToastsLayout {
        self.with(|toasts| ToastsLayout::new(painter, toasts))
    }
}

impl ComputeView<Area> for FormatToast {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Card)
    }
}

impl ComputeView<Place> for FormatToast {
    /// Над строкой статуса, а если в углу уже стоят плашка обновления или уведомления git - над
    /// ними.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        views.read::<Style>(&());
        let Some(window) = views.read::<Window>(&()).copied() else {
            return PlaceView::default();
        };
        let mut top_of = |area: &AreaKey| {
            let place = views.place(area).map(|(_, place)| place.rect);

            place.filter(|rect| !rect.is_empty()).map(|rect| rect.y)
        };
        let bottom = top_of(&TOASTS_AREA)
            .or_else(|| top_of(&UPDATE_CARD))
            .or_else(|| top_of(&STATUS_AREA))
            .unwrap_or(window.height);
        let corner = (window.width as f32, bottom as f32);
        let rect = with_measuring_pen(views.style(), views.fonts(), |painter| {
            self.layout(painter).place(painter, corner)
        });

        Rect::from(rect).into()
    }
}

/// Уведомление, что форматировать нечем: `what` - язык или файл, `module` - чей раздел настроек
/// открывает кнопка.
pub(super) fn nothing_formats(
    what: &str,
    reason: &str,
    module: Option<usize>,
    now: Instant,
) -> FormatToast {
    let set_up = module.map(|module| {
        (
            Phrase::SetUpFormatting(&what).to_string(),
            ToastAction::SetUp(module),
        )
    });
    let close = (t(UiText::CloseToast).to_owned(), ToastAction::Close);

    FormatToast {
        is_error: false,
        title: Phrase::NothingFormats(&what).to_string(),
        note: reason.to_owned(),
        actions: set_up.into_iter().chain([close]).collect(),
        closes_at: Some(now + TOAST_TIME),
    }
}

impl Formatting {
    pub(super) fn toast_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        let Input::Pointer {
            button: Button::Left,
            spot: HitSpot::Toast(_, spot),
            ..
        } = input
        else {
            return;
        };
        let action = match spot {
            ToastSpot::Close => Some(ToastAction::Close),
            ToastSpot::Button(button) => (self.toast.get(&()))
                .and_then(|toast| toast.actions.get(button))
                .map(|(_, action)| action.clone()),
        };
        match action {
            None => {}
            Some(ToastAction::Close) => _ = self.toast.remove(&(), cx),
            Some(ToastAction::SetUp(module)) => {
                self.toast.remove(&(), cx);
                cx.send(SettingsScreenMsg::ShowFormat(module));
            }
            Some(ToastAction::ToLine(path, line)) => {
                self.toast.remove(&(), cx);
                cx.focus(crate::exec::view::EDITOR);
                cx.send(TextsMsg::MoveCaret {
                    path,
                    at: (line, 0).into(),
                    cause: JumpCause::Jump,
                });
            }
            // Вывод только показывают: решение остаётся за уведомлением.
            Some(ToastAction::ShowOutput { title, output }) => {
                cx.send(VcsMsg::ShowOutput(OutputState {
                    title,
                    detail: String::new(),
                    lines: output.lines().map(str::to_owned).collect(),
                    note: None,
                    actions: Vec::new(),
                }));
            }
        }
    }

    pub(super) fn toast_hit_test(&self, at: Point, views: &ViewReader) -> Option<HitInfo> {
        let toast = self.toast.get(&())?;
        let rect = views.place(&FORMAT_TOAST)?.1.rect;
        let at = (at.x - rect.x, at.y - rect.y);
        let (index, spot) = with_measuring_pen(views.style(), views.fonts(), |painter| {
            toast.layout(painter).under(at)
        })?;

        Some(match spot {
            Some(spot) => HitInfo {
                spot: HitSpot::Toast(index, spot),
                cursor_icon: CursorIcon::Pointer,
                ..HitInfo::default()
            },
            None => HitInfo::default(),
        })
    }

    pub(super) fn toast_paint(
        &self,
        rect: Rect,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let Some(toast) = self.toast.get(&()) else {
            return;
        };
        let hovered = match views.hovered_spot(&FORMAT_TOAST) {
            Some(HitSpot::Toast(index, spot)) => Some((index, spot)),
            _ => None,
        };
        let fonts = views.fonts();
        let painter = &mut Painter { out, style, fonts };
        let area = rect.area();
        toast.with(|toasts| {
            ToastsLayout::new(painter, toasts).paint(
                painter,
                toasts,
                (area.left, area.top),
                hovered,
            );
        });
    }
}
