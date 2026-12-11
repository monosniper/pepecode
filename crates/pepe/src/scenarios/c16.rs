//! C16 "Поиск по проекту, предпросмотр, замена": Ctrl+Shift+F -> `SearchMsg::Open { Grep }` ->
//! строка у `Prompt` по вопросу (`PromptMsg::Ask`) с выделенным словом -> срок набора -> поток
//! поиска -> `GrepDone` -> цвета кусков `ParseMsg::Color` -> поток цветов -> `FileColored` ->
//! `SearchMsg::Colored`, `PopupMsg::Recolor`; предпросмотр найденного - `PanesMsg::Put` и
//! `TextsMsg::Select` открытому файлу, временная вкладка - `TextsMsg::Open { peek }`.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::editor::texts::msg::Placement;

    /// Поток поиска по проекту в трассе.
    const GREP: &str = "поиск по проекту";
    /// Поток цветов файлов в трассе.
    const COLORS: &str = "цвета файлов";

    /// Мосты (3.12): мосты C2 под показом предпросмотра - его внутренность, своих записей в
    /// протоколе у них нет.
    /// - legacy("экран настроек")
    /// - legacy("указатель")
    const TRACE: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Search, "Open")
    - to(Search, Prompt, "Ask")
- deadline(Search, "набор")
  - spawn(Search, "поиск по проекту")
- reply(Search, "GrepDone")
  - to(Search, Panes, "Put")
    - legacy("экран настроек")
    - fact(Panes, "Shown")
      - fact(Texts, "Caret")
    - legacy("указатель")
  - to(Search, Texts, "Select")
    - fact(Texts, "Caret")
  - to(Search, Parse, "Color")
    - spawn(Parse, "цвета файлов")
- reply(Parse, "FileColored")
  - to(Parse, Search, "Colored")
  - to(Parse, Popup, "Recolor")
"#;

    /// Выделено слово в первой строке показанного `.x/b.txt`.
    fn selected() -> Placement {
        let at = |column| pepe_core::Cursor { line: 0, column };
        Placement {
            carets: vec![(at(0), at(3))],
            top: (at(0), 0.0),
            left: 0.0,
            folds: Vec::new(),
        }
    }

    /// Без git и серверов: открыт `a.po` с правками (цвета кусков - с диска), показан `.x/b.txt`
    /// с выделенным словом; каталог с точкой поиск обходит - найдено одно, в `a.po`.
    fn scene(s: Scene) -> Scene {
        s.project(&[("a.po", "msgid \"foo\"\n"), (".x/b.txt", "foo\n")])
            .placement(".x/b.txt", selected())
            .open("a.po")
            .open(".x/b.txt")
            .edited("a.po", "msgid \"foo\"\n#\n")
    }

    fn typed(h: &mut Harness) {
        h.key("Ctrl+Shift+F");
        // Пауза набора до поиска.
        h.advance(std::time::Duration::from_millis(120));
    }

    fn found_and_colored(h: &mut Harness) {
        typed(h);
        h.run(Part::Search, GREP);
        h.run(Part::Parse, COLORS);
    }

    #[test]
    fn trace() {
        scenario!(C16, scene: scene, steps: found_and_colored).expect_trace(TRACE);
    }

    /// Окошко закрыто, пока поток искал: найденное отброшено.
    #[test]
    fn found_after_the_window_closed_is_dropped() {
        let closed = |h: &mut Harness| {
            typed(h);
            let held = h.hold(Part::Search, GREP);
            h.key("Esc");
            h.late_reply(held);
            // Курсор сдвинут: срок мигания - от часов машины, после сдвига он есть в обоих
            // порядках.
            h.key("Right");
        };
        scenario!(C16, scene: scene, steps: closed);
    }

    /// `Search` упал на найденном: окошко и найденное сброшены, копии сошлись.
    #[test]
    fn panic_on_grep_done_resets_search_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Search, Step::Msg("GrepDone"));
            typed(h);
            h.run(Part::Search, GREP);
            // Курсор сдвинут: срок мигания - от часов машины, после сдвига он есть в обоих
            // порядках.
            h.key("Right");
        };
        scenario!(C16, scene: scene, steps: fall).copies_agree();
    }

    /// Поток открытия файла в трассе.
    const OPEN: &str = "открытие файла";

    /// Найдено в двух не открытых файлах (`a.txt`, `b.txt`), показан `.x/c.txt` с выделенным
    /// словом.
    fn two(s: Scene) -> Scene {
        s.project(&[
            ("a.txt", "foo\n"),
            ("b.txt", "foo\n"),
            (".x/c.txt", "foo\n"),
        ])
        .placement(".x/c.txt", selected())
        .open(".x/c.txt")
    }

    /// Открытых текстов.
    fn texts(h: &Harness) -> usize {
        h.view::<crate::editor::Texts>().iter().count()
    }

    /// Предпросмотр ушёл с файла, пока тот читался: прочитанный позже не встаёт вкладкой;
    /// временная вкладка без правок закрывается со сменой строки и с окошком.
    #[test]
    fn peek_shows_only_the_file_it_still_points_at() {
        let steps = |h: &mut Harness| {
            typed(h);
            h.run(Part::Search, GREP);
            let first = h.hold(Part::Texts, OPEN);
            h.key("Down");
            h.run(Part::Texts, OPEN);
            h.late_reply(first);
            assert_eq!(texts(h), 2);
            h.key("Up");
            assert_eq!(texts(h), 1);
            let first = h.hold(Part::Texts, OPEN);
            h.key("Esc");
            h.late_reply(first);
            assert_eq!(texts(h), 1);
            // Курсор сдвинут: срок мигания - от часов машины, после сдвига он есть в обоих
            // порядках.
            h.key("Right");
        };
        scenario!(C16, scene: two, steps: steps);
    }

    /// `Search` упал при открытой временной вкладке: `Texts` закрывает её (без правок),
    /// показана вкладка, которую выберет `Panes`; копии сошлись.
    #[test]
    fn panic_in_search_closes_the_temporary_tab() {
        let fall = |h: &mut Harness| {
            typed(h);
            h.run(Part::Search, GREP);
            h.run(Part::Texts, OPEN);
            assert_eq!(texts(h), 2);
            h.panic_in(Part::Search, Step::Msg("Line"));
            h.key("Down");
            assert_eq!(texts(h), 1);
            h.key("Right");
        };
        scenario!(C16, scene: two, steps: fall).copies_agree();
    }

    /// Поток поиска упал: найденного нет, цвета не спрошены.
    #[test]
    fn fallen_grep_thread_leaves_an_empty_list() {
        let lose = |h: &mut Harness| {
            typed(h);
            h.lose(Part::Search, GREP);
            h.key("Esc");
            // Курсор сдвинут: срок мигания - от часов машины, после сдвига он есть в обоих
            // порядках.
            h.key("Right");
        };
        let h = scenario!(C16, scene: scene, steps: lose);
        assert!(h.jobs().is_empty());
    }
}
