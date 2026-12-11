//! C18 "Git": показ текста из репозитория - `Fact::Shown` -> `Vcs` спрашивает авторов строк своим
//! потоком; переход на ветку - `VcsMsg::Prompt(Checkout)` -> строка у `Prompt` по вопросу и список
//! веток (`PromptMsg::Offer`) по ответам потоков веток и текущей ветки; Enter - ответ `Typed` ->
//! поток `git checkout` -> `Fact::Resync` (дерево перечитывается; сверка с диском `Disk` и ответы
//! серверов - мосты Т5, Т7а). Клавиши строки - старый путь `Prompt` (`legacy("клавиша")`, Т12а).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::editor::texts::msg::{How, TextsMsg};
    use crate::search::prompt::msg::PromptKind;
    use crate::vcs::msg::VcsMsg;

    /// Потоки трассы.
    const READ: &str = "открытие файла";
    const BLAME: &str = "авторы строк";
    const BRANCHES: &str = "ветки";
    const HEADS: &str = "текущая ветка";
    const CHECKOUT: &str = "переход на ветку";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("экран настроек")
    /// - legacy("указатель")
    /// - legacy("предпросмотр")
    /// - legacy("замечания")
    /// - legacy("сервер языка")
    /// - legacy("предпросмотр поиска")
    const TRACE_1: &str = r#"
- to(Files, Texts, "Open")
  - to(Texts, Panes, "Focus")
  - to(Texts, Busy, "Begin")
  - spawn(Texts, "открытие файла")
- reply(Texts, "Loaded")
  - to(Texts, Busy, "End")
  - to(Texts, Disk, "Stamp")
  - fact(Texts, "Opened")
  - to(Texts, Panes, "Put")
    - legacy("экран настроек")
    - fact(Panes, "Shown")
      - fact(Texts, "Caret")
      - spawn(Vcs, "авторы строк")
    - legacy("указатель")
    - legacy("предпросмотр")
  - legacy("замечания")
  - legacy("сервер языка")
  - legacy("предпросмотр поиска")
- reply(Vcs, "Done")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    ///   - to(Keymap, Prompt, "Key")
    ///     - ..
    /// - legacy("ответы серверов устарели")
    /// - legacy("сверка с диском")
    const TRACE_2: &str = r#"
- to(Keymap, Vcs, "Prompt")
  - to(Vcs, Prompt, "Ask")
  - to(Vcs, Prompt, "Offer")
  - to(Vcs, Busy, "Begin")
  - spawn(Vcs, "ветки")
  - spawn(Vcs, "текущая ветка")
- reply(Vcs, "Done")
  - to(Vcs, Prompt, "Offer")
- reply(Vcs, "Done")
  - to(Vcs, Prompt, "Offer")
- reply(Vcs, "Done")
  - to(Vcs, Busy, "End")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Prompt, Vcs, "Answered")
      - to(Vcs, Busy, "Begin")
      - spawn(Vcs, "переход на ветку")
- reply(Vcs, "Done")
  - to(Vcs, Busy, "End")
  - spawn(Vcs, "текущая ветка")
  - fact(Vcs, "Resync")
    - spawn(Files, "чтение каталогов")
  - legacy("ответы серверов устарели")
  - legacy("сверка с диском")
  - to(Vcs, Notice, "Done")
"#;

    /// Git-проект (`repo` известен, вопрос о git задан), не окно просмотра; `a.txt` без правок
    /// не открыт, других вкладок и места прошлого закрытия нет.
    fn shown(s: Scene) -> Scene {
        s.project(&[("a.txt", "а\nб\n")]).git()
    }

    /// Git-проект, вопрос о git задан, одна вкладка без правок, дерево - корень; `origin` нет.
    fn branch(s: Scene) -> Scene {
        s.project(&[("a.txt", "а\n")]).git().open("a.txt")
    }

    fn open(h: &mut Harness) {
        let path = h.path("a.txt");
        let how = How::default();
        h.send(
            Part::Files,
            TextsMsg::Open {
                path,
                at: None,
                how,
            },
        );
        h.run(Part::Texts, READ);
    }

    fn blamed(h: &mut Harness) {
        open(h);
        h.run(Part::Vcs, BLAME);
    }

    fn checkout(h: &mut Harness) {
        h.send(Part::Keymap, VcsMsg::Prompt(PromptKind::Checkout));
        h.run(Part::Vcs, HEADS);
        h.run(Part::Vcs, BRANCHES);
        h.key("Enter");
        h.run(Part::Vcs, CHECKOUT);
    }

    #[test]
    fn trace_1() {
        scenario!(C18, scene: shown, steps: blamed).expect_trace(TRACE_1);
    }

    #[test]
    fn trace_2() {
        scenario!(C18, scene: branch, steps: checkout).expect_trace(TRACE_2);
    }

    /// Авторов спросили заново, пока прежний ответ шёл: прежний отброшен.
    #[test]
    fn authors_of_an_older_question_are_dropped() {
        let late = |h: &mut Harness| {
            open(h);
            let held = h.hold(Part::Vcs, BLAME);
            h.send(Part::Keymap, VcsMsg::ToggleBlame);
            h.late_reply(held);
        };
        scenario!(C18, scene: shown, steps: late);
    }

    /// `Vcs` упал на ответе об авторах: по повтору `Shown` авторы спрошены заново, копии сошлись.
    #[test]
    fn panic_on_the_authors_asks_them_again_and_copies_agree() {
        let fall = |h: &mut Harness| {
            open(h);
            h.panic_in(Part::Vcs, Step::Msg("Done"));
            h.run(Part::Vcs, BLAME);
            assert!(h.jobs().iter().any(|job| job.name == BLAME));
        };
        scenario!(C18, scene: shown, steps: fall).copies_agree();
    }
}
