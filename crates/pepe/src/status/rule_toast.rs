//! Уведомление о правиле языка, которое добавили из строки состояния.

use pepe_lib::{config::settings::SettingsScope, lang::syntax::Language};
use pepe_ui::{
    draw::{
        Icon,
        parts::{Painter, Toast, ToastButton, ToastSpot, ToastTone, ToastsLayout},
    },
    text::{Phrase, shown},
};

use super::{msg::AddedRule, *};
use crate::{
    config::view::Style,
    exec::view::{AreaKey, Place, PlaceView, Window},
    formatting::view::FORMAT_TOAST,
    settings_screen::msg::SettingsScreenMsg,
    updates::view::UPDATE_CARD,
    vcs::view::TOASTS_AREA,
    widget::with_measuring_pen,
};

pub(super) const RULE_TOAST: AreaKey = AreaKey {
    component: ComponentId::Status,
    area: AreaId::Toasts,
};

pub(super) struct RuleToast {
    added_rule: AddedRule,
    pub(super) closes_at: Instant,
}

impl RuleToast {
    fn with<R>(&self, show: impl FnOnce(&[Toast]) -> R) -> R {
        let rule = &self.added_rule.rule;
        let language = rule.language().map_or("", Language::title);
        let mut note = format!("{} → {language}", rule.pattern);
        if let Some(pattern) = &self.added_rule.first_pattern {
            note = format!("{note}. {}", Phrase::EarlierRule(shown(pattern)));
        }
        let (icon, tone) = match self.added_rule.first_pattern {
            Some(_) => (Icon::Warning, ToastTone::Warning),
            None => (Icon::CheckCircle, ToastTone::Success),
        };
        let buttons = [ToastButton {
            label: t(UiText::OpenRules).to_owned(),
            icon: None,
        }];

        show(&[Toast {
            icon,
            tone,
            title: t(UiText::RuleAdded),
            note: &note,
            buttons: &buttons,
        }])
    }

    fn layout(&self, painter: &Painter) -> ToastsLayout {
        self.with(|toasts| ToastsLayout::new(painter, toasts))
    }
}

impl ComputeView<Area> for RuleToast {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Card)
    }
}

impl ComputeView<Place> for RuleToast {
    /// Над строкой состояния, а если в углу уже что-то стоит - над ним.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        views.read::<Style>(&());
        let Some(window) = views.read::<Window>(&()).copied() else {
            return PlaceView::default();
        };
        let mut top_of = |area: &AreaKey| {
            let place = views.place(area).map(|(_, place)| place.rect);

            place.filter(|rect| !rect.is_empty()).map(|rect| rect.y)
        };
        let bottom = [&FORMAT_TOAST, &TOASTS_AREA, &UPDATE_CARD, &STATUS_AREA]
            .into_iter()
            .find_map(&mut top_of)
            .unwrap_or(window.height);
        let corner = (window.width as f32, bottom as f32);
        let rect = with_measuring_pen(views.style(), views.fonts(), |painter| {
            self.layout(painter).place(painter, corner)
        });

        Rect::from(rect).into()
    }
}

impl Status {
    pub(super) fn show_added_rule(&mut self, added_rule: AddedRule, cx: &mut Cx<Self>) {
        let toast = RuleToast {
            added_rule,
            closes_at: cx.now + RULE_TOAST_TIME,
        };
        self.rule_toast.insert((), toast, cx);
    }

    pub(super) fn rule_toast_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        let Input::Pointer {
            button: Button::Left,
            spot: HitSpot::Toast(_, spot),
            ..
        } = input
        else {
            return;
        };
        let toast = self.rule_toast.remove(&(), cx);
        if let (ToastSpot::Button(_), Some(toast)) = (spot, toast) {
            let scope: SettingsScope = toast.added_rule.scope;
            cx.send(SettingsScreenMsg::ShowFileRules(scope));
        }
    }

    pub(super) fn rule_toast_hit_test(&self, at: Point, views: &ViewReader) -> Option<HitInfo> {
        let toast = self.rule_toast.get(&())?;
        let rect = views.place(&RULE_TOAST)?.1.rect;
        let at = (at.x - rect.x, at.y - rect.y);
        let (index, spot) = with_measuring_pen(views.style(), views.fonts(), |painter| {
            toast.layout(painter).under(at)
        })?;

        Some(spot.map_or_else(HitInfo::default, |spot| HitInfo {
            spot: HitSpot::Toast(index, spot),
            cursor_icon: CursorIcon::Pointer,
            ..HitInfo::default()
        }))
    }

    pub(super) fn rule_toast_paint(
        &self,
        rect: Rect,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let Some(toast) = self.rule_toast.get(&()) else {
            return;
        };
        let hovered = match views.hovered_spot(&RULE_TOAST) {
            Some(HitSpot::Toast(index, spot)) => Some((index, spot)),
            _ => None,
        };
        let fonts = views.fonts();
        let painter = &mut Painter { out, style, fonts };
        let area = rect.area();
        toast.with(|toasts| {
            let layout = ToastsLayout::new(painter, toasts);
            layout.paint(painter, toasts, (area.left, area.top), hovered);
        });
    }
}
