//! C27 "Мышь": цикл шлёт `MouseMsg` со слоями, `Mouse` разбирает нажатие по карте прошлого кадра
//! и сетке текста (`Cx.measure`) и шлёт сообщения владельцам по строкам таблицы. Нажатие в
//! тексте - `PanesMsg::Focus`, `TextsMsg::Press` (Т21а); протяжки - их владельцам
//! (`TextsMsg::DragTo`, `Thumb`, шаг у края - срок `Mouse`, Т21б); колесо и строки вне текста -
//! старый путь (`legacy("мышь")`, Т21г, Т21в).

#[cfg(test)]
mod tests {
    use crate::app::harness::{
        Button, Harness, Mods, Order, Part, Scene, Step, Target, WheelInput, Zone, scenario,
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

    /// Нажатие в тексте и протяжка на несколько строк вниз: выделение от места нажатия до
    /// указателя; отпускание кончает протяжку.
    fn pull_down(h: &mut Harness) {
        let (x, y) = h.spot(Target::Text);
        h.press((x, y), Button::Left, Mods::NONE);
        h.pointer((x + 30.0, y + 70.0));
        h.release((x + 30.0, y + 70.0));
    }

    /// Протяжка за нижний край текста: пока указатель там, текст едет вниз, выделение - за
    /// ним.
    fn pull_beyond(h: &mut Harness) {
        let (x, y) = h.spot(Target::Text);
        h.press((x, y), Button::Left, Mods::NONE);
        h.pointer((x, 799.0));
        h.advance(std::time::Duration::from_millis(200));
        h.release((x, 799.0));
    }

    /// Нажатие на полосе прокрутки ниже ползунка и протяжка вниз: ползунок берётся серединой,
    /// текст едет за ним.
    fn pull_thumb(h: &mut Harness) {
        let (x, y) = h.spot(Target::Scrollbar);
        h.press((x, y), Button::Left, Mods::NONE);
        h.pointer((x, y + 100.0));
    }

    #[test]
    fn pull_in_the_text_selects_up_to_the_pointer() {
        let h = scenario!(C27, scene: shown, steps: pull_down);
        let editor = h.view::<Texts>().shown().expect("показан текст");
        let (start, end) = editor.selection().expect("выделено протяжкой");
        assert!(end.line > start.line, "{start:?} {end:?}");
        assert!(!h.view::<Mouse>().dragging());
    }

    #[test]
    fn pull_beyond_the_bottom_scrolls_and_selects_along() {
        let h = scenario!(C27, scene: shown, steps: pull_beyond);
        let editor = h.view::<Texts>().shown().expect("показан текст");
        let (_, end) = editor.selection().expect("выделено протяжкой");
        assert!(editor.top() > 0.0);
        assert!(end.line as f64 > editor.top(), "{end:?} {}", editor.top());
    }

    #[test]
    fn thumb_follows_the_pointer_and_is_dropped_on_release() {
        let h = scenario!(C27, scene: shown, steps: pull_thumb);
        let texts = h.view::<Texts>();
        assert!(texts.thumb_held());
        let top = texts.shown().expect("показан текст").top();
        assert!(top > 0.0);
        let release = |h: &mut Harness| {
            pull_thumb(h);
            let (x, y) = h.spot(Target::Scrollbar);
            h.release((x, y));
        };
        let h = scenario!(C27, scene: shown, steps: release);
        assert!(!h.view::<Texts>().thumb_held());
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

    /// Нажатие в тексте панели без клавиш: клавиши ей и курсор на место нажатия - с первого раза;
    /// протяжка от него выделяет.
    #[test]
    fn press_in_the_text_of_the_other_pane_places_the_caret_at_once() {
        for order in [Order::Forward, Order::Reverse] {
            let text = "одно слово\n".repeat(100);
            let mut h = (Scene::new())
                .project(&[("a.txt", text.as_str()), ("b.txt", text.as_str())])
                .session("tab <проект>/a.txt\ntab <проект>/b.txt\n")
                .build(order);
            h.key("Alt+Shift+Right");
            h.key("Ctrl+1");
            let at = h.spot(Target::Zone(Zone::Other));
            h.press(at, Button::Left, Mods::NONE);
            h.pointer((at.0, at.1 + 40.0));
            h.release((at.0, at.1 + 40.0));
            let seen = h.observed();
            let carets = &(seen.iter().find(|(name, _)| *name == "курсоры"))
                .expect("курсоры показанного текста")
                .1;
            // Выделение от места нажатия на две строки вниз.
            let (from, to) = carets.split_once('-').expect("протяжка выделяет");
            assert!(!from.starts_with("0:") && from != to, "{carets}");
        }
    }
}
