//! C28 "Панели и раскладка": протяжка вкладки (`PanesMsg::DragTab`), границы (`LayoutMsg::Pull`
//! -> `Fact::Laid`), ряды вкладок на `Fact::Frame` у `Panes`. Указателя в обвязке нет до Т21а:
//! движение и отпускание заменяют сообщения владельцу от имени `Mouse` (трассы протокола
//! начинаются с `MouseMsg`, храповик К11); отрисовка кадра - старый путь (`legacy("кадр")`).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::editor::panes::msg::{PanesMsg, TabDragStep};
    use crate::editor::texts::msg::TextsMsg;
    use crate::layout::msg::{LayoutMsg, Sizing};

    /// Поток подсветки в трассе.
    const HIGHLIGHT: &str = "подсветка";
    /// Середина ряда вкладок по высоте и середины вкладок `a.txt` и `b.txt` по ширине: окно
    /// 1280x800, масштаб 1, панель файлов по умолчанию.
    const ROW: f64 = 59.0;
    const A: f64 = 300.0;
    const B: f64 = 430.0;

    const TRACE_1: &str = r#"
- to(Mouse, Panes, "DragTab")
- to(Mouse, Panes, "DragTab")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("кадр")
    ///   - ..
    const TRACE_2: &str = r#"
- to(Mouse, Layout, "Pull")
  - fact(Layout, "Laid")
- legacy("кадр")
  - fact(Исполнитель, "Frame")
"#;

    /// Одна панель, две вкладки `.txt`, показана `b.txt`; без git, серверов, предпросмотра;
    /// окружение проверено (знака работы нет: кадр не зависит от часов).
    fn scene(s: Scene) -> Scene {
        (s.project(&[("a.txt", "а"), ("b.txt", "б")]))
            .tools(&["git", "claude"])
            .open("a.txt")
            .open("b.txt")
    }

    /// Показанную `b.txt` тянут на место `a.txt` и отпускают.
    fn swap(h: &mut Harness) {
        let pull = TabDragStep::Pull {
            at: (A, ROW),
            from: (B, ROW),
            spot: (B as f32, ROW as f32),
        };
        h.send(Part::Mouse, PanesMsg::DragTab(pull));
        h.send(Part::Mouse, PanesMsg::DragTab(TabDragStep::Drop));
    }

    /// Граница панели файлов - к точке 400 окна, затем кадр.
    fn border(h: &mut Harness) {
        let pull = LayoutMsg::Pull {
            sizing: Sizing::Panel,
            at: 400.0,
        };
        h.send(Part::Mouse, pull);
        h.frame();
    }

    /// Набор в `.rs` ждёт подсветки; вкладку уносят в другую панель и закрывают: цвета
    /// отброшены.
    fn carried(h: &mut Harness) {
        h.key("B");
        let held = h.hold(Part::Parse, HIGHLIGHT);
        h.key("Shift+Alt+Right");
        let path = h.path("b.rs");
        h.send(Part::Guard, TextsMsg::Drop(vec![path]));
        h.late_reply(held);
    }

    fn fall(h: &mut Harness) {
        h.panic_in(Part::Panes, Step::Msg("DragTab"));
        let pull = TabDragStep::Pull {
            at: (A, ROW),
            from: (B, ROW),
            spot: (B as f32, ROW as f32),
        };
        h.send(Part::Mouse, PanesMsg::DragTab(pull));
        h.send(Part::Mouse, PanesMsg::DragTab(TabDragStep::Drop));
    }

    #[test]
    fn trace_1() {
        let h = scenario!(C28, scene: scene, steps: swap);
        h.expect_trace(TRACE_1);
        let first = h.view::<crate::editor::Panes>()[0].to_owned();
        assert_eq!(first, h.path("b.txt"));
    }

    #[test]
    fn trace_2() {
        scenario!(C28, scene: scene, steps: border).expect_trace(TRACE_2);
    }

    #[test]
    fn highlight_of_a_carried_and_closed_tab_is_dropped() {
        let scene = |s: Scene| {
            (s.project(&[("a.rs", "fn a() {}\n"), ("b.rs", "fn b() {}\n")]))
                .open("a.rs")
                .open("b.rs")
        };
        scenario!(C28, scene: scene, steps: carried);
    }

    #[test]
    fn panic_on_tab_drag_resets_panes_and_copies_agree() {
        let h = scenario!(C28, scene: scene, steps: fall);
        h.copies_agree();
        assert!(h.view::<crate::editor::Panes>().tab_drag().is_none());
    }
}
