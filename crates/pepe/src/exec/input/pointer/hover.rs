//! Наведение: определяет, что под указателем, его вид и подсказку.

use std::sync::Arc;

use super::*;
use crate::exec::input::{TooltipContent, TooltipText};

/// Подсказка с полным текстом надписи `label`.
fn full_text(label: &CutLabel) -> TooltipContent {
    TooltipContent {
        text: TooltipText::Text(Arc::clone(&label.text)),
        anchor: label.place.into(),
    }
}

impl Exec {
    /// Заново определяет, что под указателем, и обновляет подсветку, вид указателя и подсказку.
    /// Пока указатель захвачен, `Input::Enter` и `Input::Leave` не отправляются, а вид указателя не
    /// меняется.
    pub(in crate::exec) fn hover(&mut self) {
        let is_off_screen = |it: &CapturedPointer| !self.is_on_screen(&it.area);
        if self.pointer.captured.as_ref().is_some_and(is_off_screen) {
            self.handle_pointer_lost();
            self.run();
        }
        let captured = self.pointer.captured.as_ref();
        let captured = captured.map(|it| (it.area.clone(), it.spot));
        // Владелец области должен знать, что её держит указатель, раньше, чем его спросят о точке.
        let outdated_target = self
            .read::<PointerTarget>(&())
            .filter(|target| target.captured != captured);
        if let Some(hovered) = outdated_target.map(|target| target.hovered.clone()) {
            let target = PointerTargetView {
                hovered,
                captured: captured.clone(),
            };
            self.publish(
                [],
                vec![(ViewId::PointerTarget(()), ViewValue::PointerTarget(target))],
            );
        }
        let at = self.pointer.position;
        let hit = at.and_then(|at| self.area_at(at, |passes_through| passes_through.hover));
        let hit = hit.filter(|(area, _)| !self.is_blocked_by_overlay(area));
        let (hovered, hit_info) = match hit {
            Some((area, hit_info)) => (Some((area, hit_info.spot)), hit_info),
            None => (None, HitInfo::default()),
        };
        let HitInfo {
            cursor_icon,
            tooltip,
            ..
        } = hit_info;
        // Подсказку места, о котором владелец ничего не сказал, даёт сама надпись под указателем.
        let area = hovered.as_ref().map(|(area, _)| area.clone());
        self.pointer.cut_label = area.map(|area| {
            let cut_label = self.cut_label_in(&area);

            (area, cut_label)
        });
        let cut_label = self.pointer.cut_label.as_ref();
        let tooltip = tooltip.or_else(|| cut_label?.1.as_ref().map(full_text));
        let tooltip_target = hovered
            .clone()
            .zip(tooltip.as_ref().map(|tooltip| &tooltip.text));
        let show_at = self.pointer.tooltip_timer.show_at(tooltip_target, self.now);
        self.pointer.tooltip_at = show_at.filter(|at| *at > self.now);
        let captured_pointer = self.pointer.captured.as_ref();
        let is_grabbing = captured_pointer.is_some_and(|it| match it.capture {
            PointerCapture::Drag | PointerCapture::FieldSelection => false,
            PointerCapture::MoveDialog => true,
            PointerCapture::DragItem => it.is_dragged,
        });
        let is_selecting_field =
            captured_pointer.is_some_and(|it| it.capture == PointerCapture::FieldSelection);
        match captured {
            _ if is_grabbing => self.pointer.cursor_icon = CursorIcon::Grabbing,
            Some(_) if !is_selecting_field => {}
            _ => self.pointer.cursor_icon = cursor_icon,
        }
        let is_free = captured.is_none();
        let shown_tooltip: TooltipView =
            tooltip.filter(|_| show_at.is_some() && self.pointer.tooltip_at.is_none());
        let target = PointerTargetView {
            hovered: hovered.clone(),
            captured,
        };
        let exec_views = vec![
            (ViewId::PointerTarget(()), ViewValue::PointerTarget(target)),
            (ViewId::Tooltip(()), ViewValue::Tooltip(shown_tooltip)),
        ];
        self.publish([], exec_views);
        if is_free && hovered != self.pointer.hovered {
            let previous = std::mem::replace(&mut self.pointer.hovered, hovered.clone());
            if let Some((area, spot)) = hovered {
                self.push(Step::Input(area, Input::Enter(spot)));
            }
            if let Some((area, spot)) = previous {
                self.push(Step::Input(area, Input::Leave(spot)));
            }
        }
        self.run();
    }

    /// Другая ли надпись стала под указателем в нарисованном кадре.
    pub(in crate::exec) fn is_cut_label_outdated(&self) -> bool {
        let cut_label = self.pointer.cut_label.as_ref();

        cut_label.is_some_and(|(area, cut_label)| self.cut_label_in(area) != *cut_label)
    }

    /// Надпись области `area` под указателем, если показана не целиком.
    fn cut_label_in(&self, area: &AreaKey) -> Option<CutLabel> {
        let at = self.pointer.position?;
        let mut lists = self.frame.iter().rev().filter(|(it, _)| it == area);

        lists.find_map(|(_, list)| list.cut_label_at((at.x, at.y)))
    }

    pub(super) fn is_on_screen(&self, area: &AreaKey) -> bool {
        self.read::<Stack>(&())
            .is_some_and(|stack| stack.order.contains(area))
    }
}
