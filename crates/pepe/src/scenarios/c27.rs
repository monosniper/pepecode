//! C27 "Мышь": цикл шлёт `MouseMsg` со слоями, `Mouse` разбирает нажатие по карте прошлого кадра
//! и сетке текста (`Cx.measure`) и шлёт сообщения владельцам по строкам таблицы. Нажатие в
//! тексте - `PanesMsg::Focus`, `TextsMsg::Press` (Т21а); колесо и строки вне текста - старый путь
//! (`legacy("мышь")`, Т21г, Т21б, Т21в).

#[cfg(test)]
mod tests {
    use crate::app::harness::{
        Button, Harness, Mods, Part, Scene, Step, Target, WheelInput, Zone, scenario,
    };

    type Texts = crate::editor::Texts;
    type Mouse = crate::editor::pointer::Mouse;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("мигание")
    const TRACE_1: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Mouse, "Press")
  - to(Mouse, Panes, "Focus")
    - legacy("мигание")
  - to(Mouse, Texts, "Press")
    - to(Texts, Notice, "Clear")
    - fact(Texts, "Caret")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("мышь")
    ///   - to(Mouse, Files, "Wheel")
    const TRACE_2: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Mouse, "Wheel")
  - legacy("мышь")
    - to(Цикл, Files, "Wheel")
"#;

    /// Показан `.txt` длиннее области (середина области - на строке текста), клавиши - у
    /// дерева; строк поиска, меню, предпросмотра нет.
    fn shown(s: Scene) -> Scene {
        let text = "одно слово\n".repeat(100);
        (s.project(&[("a.txt", text.as_str())]))
            .open("a.txt")
            .tree("a.txt")
    }

    /// Дерево длиннее панели: сто файлов в корне.
    fn long(s: Scene) -> Scene {
        let names: Vec<String> = (0..100).map(|n| format!("f{n:03}.txt")).collect();
        let files: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "")).collect();
        s.project(&files)
    }

    fn click(h: &mut Harness) {
        let at = h.spot(Target::Text);
        h.press(at, Button::Left, Mods::NONE);
    }

    fn roll(h: &mut Harness) {
        let at = h.spot(Target::Zone(Zone::Panel));
        h.wheel(at, WheelInput::Push(3.0), Mods::NONE);
    }

    /// Второе нажатие в то же место выделяет слово, третье - строку.
    fn thrice(h: &mut Harness) {
        let at = h.spot(Target::Text);
        for _ in 0..3 {
            h.press(at, Button::Left, Mods::NONE);
            h.release(at);
        }
    }

    #[test]
    fn trace_1() {
        let h = scenario!(C27, scene: shown, steps: click);
        h.expect_trace(TRACE_1);
        assert!(h.view::<Mouse>().dragging());
    }

    #[test]
    fn trace_2() {
        scenario!(C27, scene: long, steps: roll).expect_trace(TRACE_2);
    }

    #[test]
    fn third_press_in_one_place_selects_the_line() {
        let h = scenario!(C27, scene: shown, steps: thrice);
        let editor = h.view::<Texts>().shown().expect("показан текст");
        let (start, end) = editor.selection().expect("выделена строка");
        assert_eq!((start.column, start.line), (0, end.line));
        assert!(end.column > 0);
    }

    /// Каталог раскрыт, пока он читался, нажали в текст; каталог свёрнут и раскрыт заново:
    /// первое чтение устарело и отброшено.
    #[test]
    fn listing_stale_after_a_press_in_the_text_is_dropped() {
        let scene = |s: Scene| {
            s.project(&[("src/a.txt", "а"), ("b.txt", "б")])
                .open("b.txt")
        };
        let steps = |h: &mut Harness| {
            h.key("Alt+1");
            h.key("Down");
            h.key("Right");
            let first = h.hold(Part::Files, "чтение каталога");
            click(h);
            h.key("Alt+1");
            h.key("Left");
            h.key("Right");
            h.run(Part::Files, "чтение каталога");
            h.late_reply(first);
        };
        scenario!(C27, scene: scene, steps: steps);
    }

    /// `Texts` упал на нажатии: сброшен, копии держателей сходятся с текстами.
    #[test]
    fn panic_on_press_resets_texts_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Texts, Step::Msg("Press"));
            click(h);
        };
        scenario!(C27, scene: shown, steps: fall).copies_agree();
    }
}
