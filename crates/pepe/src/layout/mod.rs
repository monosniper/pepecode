//! Раскладка окна, хранимое: ширина панели файлов и ширина её возврата, ширина колонки авторов,
//! доля предпросмотра, масштаб интерфейса, открыт ли проект. Все узнают о смене фактом `Laid`;
//! части окна из неё выводит кадр (`frame::derive`).

use std::time::Instant;

use crate::app::{Component, Cx, Fact, Fx, Layers, Part, ask::PartAnswer};
use crate::paint;
use msg::{LayoutMsg, Sizing, Split};
use view::PANEL_WIDTH;

pub(crate) mod msg;
pub(crate) mod view;

/// Наименьшая ширина панели файлов, до которой её сужают мышью.
const PANEL_MIN: f32 = 120.0;
/// Ширина колонки авторов по умолчанию и пределы, в которых её тянут мышью.
const BLAME: f32 = 160.0;
const BLAME_MIN: f32 = 80.0;
const BLAME_MAX: f32 = 600.0;
/// Доля предпросмотра по умолчанию и пределы, в которых её тянут мышью.
const SHARE: f32 = 0.5;
const SHARE_MIN: f32 = 0.15;
const SHARE_MAX: f32 = 0.85;

#[derive(Debug)]
pub(crate) struct Layout {
    split: Split,
    /// Ширина, которую спрятанная панель файлов вернёт при показе.
    restore: f32,
}

impl Layout {
    /// Панель файлов спрятана до проекта, масштаб интерфейса - `zoom`.
    pub(crate) fn new(zoom: f32) -> Self {
        Layout {
            split: Split {
                panel: 0.0,
                project: false,
                zoom,
                blame_width: BLAME,
                share: SHARE,
            },
            restore: PANEL_WIDTH,
        }
    }

    /// Новая раскладка `split`: сменилась - факт и кадр.
    fn lay(&mut self, split: Split, fx: &mut Fx<Self>) {
        if split == self.split {
            return;
        }
        self.split = split;
        fx.fact(Fact::Laid(split));
        fx.redraw();
    }

    /// Граница `sizing` идёт к точке `at`: панель - до половины окна, колонка авторов и доля
    /// предпросмотра - в своих пределах.
    fn pull(&mut self, sizing: Sizing, at: f64, cx: &Cx, fx: &mut Fx<Self>) {
        let (mut split, scale) = (self.split, cx.geometry.scale);
        match sizing {
            Sizing::Panel => {
                let half = cx.screen.width as f32 / scale as f32 / 2.0;
                let width = paint::panel_width(at, scale as f32);
                split.panel = width.min(half).max(PANEL_MIN);
            }
            Sizing::Blame => split.blame_width = ((at / scale) as f32).clamp(BLAME_MIN, BLAME_MAX),
            Sizing::Preview => {
                let Some(preview) = cx.geometry.preview else {
                    return;
                };
                let (left, right) = (cx.geometry.pane.0.left, preview.right());
                let share = (f64::from(right) - at) / f64::from(right - left).max(1.0);
                split.share = (share as f32).clamp(SHARE_MIN, SHARE_MAX);
            }
        }
        self.lay(split, fx);
    }

    fn reset_size(&mut self, sizing: Sizing, fx: &mut Fx<Self>) {
        let mut split = self.split;
        match sizing {
            Sizing::Panel => split.panel = PANEL_WIDTH,
            Sizing::Blame => split.blame_width = BLAME,
            Sizing::Preview => split.share = SHARE,
        }
        self.lay(split, fx);
    }

    fn flip_panel(&mut self, fx: &mut Fx<Self>) {
        let mut split = self.split;
        match split.panel == 0.0 {
            true => split.panel = self.restore,
            false => self.restore = std::mem::take(&mut split.panel),
        }
        self.lay(split, fx);
    }

    fn show_panel(&mut self, fx: &mut Fx<Self>) {
        if self.split.panel == 0.0 {
            let split = Split {
                panel: self.restore,
                ..self.split
            };
            self.lay(split, fx);
        }
    }
}

impl Component for Layout {
    const PART: Part = Part::Layout;
    type Msg = LayoutMsg;
    type Answer = PartAnswer;

    fn handle(&mut self, msg: LayoutMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            LayoutMsg::Pull { sizing, at } => self.pull(sizing, at, cx, fx),
            LayoutMsg::ResetSize(sizing) => self.reset_size(sizing, fx),
            LayoutMsg::FlipPanel => self.flip_panel(fx),
            LayoutMsg::ShowPanel => self.show_panel(fx),
            LayoutMsg::Keep { asker } => {
                let hidden = (self.split.panel == 0.0).then_some(b"hidden\n".to_vec());
                fx.answer(asker, PartAnswer::Part(hidden.unwrap_or_default()));
            }
            LayoutMsg::Answered(..) => {}
        }
    }

    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            Fact::Configured(settings, diff) if diff.zoom => {
                let split = Split {
                    zoom: settings.zoom,
                    ..self.split
                };
                self.lay(split, fx);
            }
            Fact::ProjectOpened(_) => {
                let split = Split {
                    project: true,
                    ..self.split
                };
                self.lay(split, fx);
            }
            _ => {}
        }
    }

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: Instant, _: &mut Cx, _: &mut Fx<Self>) {}

    fn layers(&self) -> Layers {
        Layers::default()
    }

    fn waits_on(&self, _: Part) -> bool {
        false
    }

    /// Переходного нет: хранимое остаётся.
    fn reset_after_panic(&mut self) {}

    fn replay(&self, fx: &mut Fx<Self>) {
        fx.fact(Fact::Laid(self.split));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::harness::{Harness, Part, Scene, Source, Step, scenario};

    /// Проект открыт: панель файлов показана.
    fn scene(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")])
    }

    /// Граница панели у точки 409 окна: панель шириной 400 (зазор у границы - 9).
    fn pull(h: &mut Harness) {
        let at = 409.0;
        h.send(
            Part::Mouse,
            LayoutMsg::Pull {
                sizing: Sizing::Panel,
                at,
            },
        );
    }

    #[test]
    fn pulled_border_is_laid_and_the_hidden_panel_comes_back_as_wide() {
        let steps = |h: &mut Harness| {
            pull(h);
            h.send(Source::Loop, LayoutMsg::FlipPanel);
            h.send(Source::Loop, LayoutMsg::ShowPanel);
        };
        let h = scenario!(Layout, scene: scene, steps: steps);
        h.expect_trace(
            r#"
- to(Mouse, Layout, "Pull")
  - fact(Layout, "Laid")
- to(Цикл, Layout, "FlipPanel")
  - fact(Layout, "Laid")
- to(Цикл, Layout, "ShowPanel")
  - fact(Layout, "Laid")
"#,
        );
        let layout: &Layout = h.view();
        assert_eq!((layout.split().panel, layout.restore()), (400.0, 400.0));
    }

    #[test]
    fn reset_after_panic_keeps_the_split_and_lays_it_again() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Layout, Step::Msg("Pull"));
            pull(h);
        };
        let h = scenario!(Layout, scene: scene, steps: fall);
        h.expect_trace(
            r#"
- to(Mouse, Layout, "Pull")
  - panic(Layout)
    - fact(Исполнитель, "Reset")
    - fact(Texts, "Resynced")
    - fact(Panes, "Shown")
    - fact(Layout, "Laid")
    - fact(Config, "Configured")
    - fact(Files, "ProjectOpened")
"#,
        );
        assert_eq!(h.view::<Layout>().split().panel, PANEL_WIDTH);
    }
}
