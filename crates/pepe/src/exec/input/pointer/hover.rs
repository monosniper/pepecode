//! Наведение: что под указателем, вид указателя, подсказка.

use super::*;

/// Наведение.
impl Exec {
    /// Перепроверка того, что под указателем: подсветка, вид указателя, подсказка. Пока указатель
    /// захвачен, входа и ухода нет, вид прежний.
    pub(in crate::exec) fn hover(&mut self) {
        let gone = |it: &CapturedPointer| !self.is_on_screen(&it.area);
        if self.pointer.captured.as_ref().is_some_and(gone) {
            self.handle_pointer_lost();
            self.run();
        }
        let held = self.pointer.captured.as_ref();
        let held = held.map(|it| (it.area.clone(), it.source));
        // Владелец отвечает, что под точкой, уже зная, держат ли его.
        let told = self
            .read::<PointerTarget>(&())
            .filter(|hot| hot.captured != held);
        if let Some(over) = told.map(|hot| hot.hovered.clone()) {
            let hot = PointerTargetView {
                hovered: over,
                captured: held.clone(),
            };
            self.publish(
                [],
                vec![(ViewId::PointerTarget(()), ViewValue::PointerTarget(hot))],
            );
        }
        let at = self.pointer.position;
        let hit = at.and_then(|at| self.area_at(at, |past| past.hover));
        let hit = hit.filter(|(area, _)| !self.is_blocked_by_overlay(area));
        let (over, under) = match hit {
            Some((area, under)) => (Some((area, under.source)), under),
            None => (None, HitInfo::default()),
        };
        let HitInfo {
            cursor,
            tooltip: tip,
            ..
        } = under;
        let place = over.clone().zip(tip.as_ref().map(|tip| &tip.text));
        let due = self.pointer.tooltip_timer.show_at(place, self.now);
        self.pointer.tooltip_at = due.filter(|at| *at > self.now);
        let grabbed = self.pointer.captured.as_ref();
        let carried = grabbed.is_some_and(|it| match it.capture {
            PointerCapture::Drag | PointerCapture::FieldSelection => false,
            PointerCapture::MoveDialog => true,
            PointerCapture::DragItem => it.moved,
        });
        let field = grabbed.is_some_and(|it| it.capture == PointerCapture::FieldSelection);
        match held {
            _ if carried => self.pointer.cursor = Cursor::Grabbing,
            Some(_) if !field => {}
            _ => self.pointer.cursor = cursor,
        }
        let free = held.is_none();
        let shown: TooltipView = tip.filter(|_| due.is_some() && self.pointer.tooltip_at.is_none());
        let hot = PointerTargetView {
            hovered: over.clone(),
            captured: held,
        };
        let own = vec![
            (ViewId::PointerTarget(()), ViewValue::PointerTarget(hot)),
            (ViewId::Tooltip(()), ViewValue::Tooltip(shown)),
        ];
        self.publish([], own);
        if free && over != self.pointer.hovered {
            let left = std::mem::replace(&mut self.pointer.hovered, over.clone());
            if let Some((area, source)) = over {
                self.push(Step::Input(area, Input::Enter(source)));
            }
            if let Some((area, source)) = left {
                self.push(Step::Input(area, Input::Leave(source)));
            }
        }
        self.run();
    }

    /// Область на экране.
    pub(super) fn is_on_screen(&self, area: &AreaRef) -> bool {
        self.read::<Stack>(&())
            .is_some_and(|stack| stack.order.contains(area))
    }
}
