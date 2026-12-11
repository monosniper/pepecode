//! C22 "Вкладка "Клавиши"": клавиши вкладки - `Keymap` -> `SetupMsg::Key` (строки слоёв `Keys`,
//! `KeysRecording`), щелчки - `SetupMsg::Click`; назначенное - `ConfigMsg::Store` и запись
//! настроек очередью `Disk`; сброс всех - окошко `PopupMsg::Ask` с ответом `Setup`; поле поиска и
//! буфер - вопросы `Board`. Экран открывают клавиши старого пути (Т15в); получатели новых настроек -
//! мост Т15б. Щелчки обвязке недоступны до Т21а: их шлёт `send` от имени `Mouse`.

#[cfg(test)]
mod tests {
    use crate::app::harness::{
        Act, Harness, KeySpot, ModalSpot, Part, Scene, Spot, Step, scenario,
    };
    use crate::chrome::popup::msg::PopupMsg;
    use crate::chrome::setup::msg::SetupMsg;

    /// Поток записи файла настроек (очередь `Disk`) в трассе.
    const WRITE: &str = "запись настроек";
    /// Поток чтения буфера обмена.
    const READ: &str = "чтение буфера";
    /// Кнопка "Сбросить" окошка сброса сочетаний.
    const RESET: usize = 0;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("применить настройки")
    const TRACE_1: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Setup, "Key")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Setup, "Key")
    - to(Setup, Config, "Store")
      - to(Config, Disk, "WriteSettings")
        - to(Disk, Busy, "Begin")
        - spawn(Disk, "запись настроек")
    - to(Setup, Notice, "Done")
- reply(Disk, "SettingsDone")
  - to(Disk, Busy, "End")
  - to(Disk, Config, "Answered")
    - paint(Config, "Settings")
    - fact(Config, "Configured")
    - legacy("применить настройки")
"#;

    const TRACE_2: &str = r#"
- to(Mouse, Setup, "Click")
  - to(Setup, Popup, "Ask")
- to(Mouse, Popup, "ModalPress")
  - to(Popup, Setup, "Answered")
    - to(Setup, Config, "Store")
      - to(Config, Disk, "WriteSettings")
        - to(Disk, Busy, "Begin")
        - spawn(Disk, "запись настроек")
"#;

    /// Файл настроек с двумя изменёнными сочетаниями, открыт текст, показана вкладка "Клавиши"
    /// (выбрана первая строка - "Открыть настройки").
    fn keys(s: Scene) -> Scene {
        (s.settings("key.edit.duplicate = Alt+D\nkey.find.file = Ctrl+P\n"))
            .project(&[("a.txt", "а")])
            .open("a.txt")
            .pressed("Ctrl+Comma")
            .pressed("Tab")
    }

    /// Идёт запись сочетания на первой плашке первой строки.
    fn recording(s: Scene) -> Scene {
        keys(s).pressed("Enter").pressed("Enter")
    }

    fn setup(h: &Harness) -> &crate::chrome::setup::Setup {
        h.view()
    }

    fn tab(h: &Harness) -> &crate::chrome::setup::settings_dialog::keys::KeysTab {
        &setup(h).dialog().keys
    }

    fn settings(h: &Harness) -> &crate::config::settings::Settings {
        h.view::<crate::config::Config>().settings()
    }

    fn strokes(h: &Harness, act: Act) -> Vec<String> {
        let strokes = settings(h).keymap.strokes(act);

        strokes.iter().map(ToString::to_string).collect()
    }

    /// Строка действия `act` в списке вкладки.
    fn line(h: &Harness, act: Act) -> usize {
        let lines = setup(h).key_lines(settings(h));

        (lines.iter())
            .position(|line| line.act() == Some(act))
            .expect("строка действия")
    }

    fn click(h: &mut Harness, spot: KeySpot) {
        h.send(Part::Mouse, SetupMsg::Click(Spot::Keys(spot)));
    }

    /// Сочетание другого действия ("Подключения"), Enter - замена.
    fn record(h: &mut Harness) {
        h.key("Ctrl+Shift+Comma");
        h.key("Enter");
        h.run(Part::Disk, WRITE);
    }

    /// "Сбросить все", в окошке - "Сбросить".
    fn reset_all(h: &mut Harness) {
        click(h, KeySpot::ResetAll);
        let press = PopupMsg::ModalPress(ModalSpot::Button(RESET));
        h.send(Part::Mouse, press);
    }

    #[test]
    fn trace_1() {
        let h = scenario!(C22, scene: recording, steps: record);
        h.expect_trace(TRACE_1);
        assert_eq!(strokes(&h, Act::SettingsOpen), ["Ctrl+Shift+,"]);
        assert!(strokes(&h, Act::SettingsConnections).is_empty());
        let notice = h.view::<crate::chrome::notice::Notice>().text();
        assert_eq!(notice, Some("Ctrl+Shift+, снято с \"Подключения\""));
    }

    #[test]
    fn trace_2() {
        let h = scenario!(C22, scene: keys, steps: reset_all);
        h.expect_trace(TRACE_2);
        assert!(h.view::<crate::chrome::popup::Popup>().modal().is_none());
    }

    /// Enter - поверхность строки без записи, ещё Enter - запись; Ctrl+W при записи
    /// записывается, а не закрывает текст; Esc на пустом поиске закрывает настройки.
    #[test]
    fn recording_writes_the_stroke_and_does_not_run_it() {
        let steps = |h: &mut Harness| {
            let duplicate = line(h, Act::EditDuplicate);
            click(h, KeySpot::Row(duplicate));
            h.key("Enter");
            assert!(tab(h).popup().is_some() && !tab(h).recording());
            h.key("Enter");
            assert!(tab(h).recording());
            h.key("Ctrl+W");
            let view = setup(h).keys_view(settings(h)).expect("вкладка");
            assert_eq!(
                view.popup.expect("поверхность").main.map(|(text, _)| text),
                Some("Назначить".into())
            );
            h.key("Enter");
            h.run(Part::Disk, WRITE);
            assert!(tab(h).popup().is_none());
            h.key("Esc");
        };
        let h = scenario!(C22, scene: keys, steps: steps);
        assert_eq!(strokes(&h, Act::EditDuplicate), ["Ctrl+W"]);
        assert_eq!(h.view::<crate::editor::Texts>().iter().count(), 1);
        assert!(setup(&h).setup_place().is_none());
    }

    /// Столкновение: "Заменить" и строка о снятом; то же сочетание - "Уже назначено"; потеря
    /// фокуса прерывает запись; "+" закрывает открытую им поверхность.
    #[test]
    fn collision_offers_replace_and_writes_both_lines() {
        let verdict = |h: &Harness| {
            let view = setup(h).keys_view(settings(h)).expect("вкладка");
            let popup = view.popup.expect("поверхность");

            (
                popup.verdict.map(|verdict| verdict.text),
                popup.main.map(|(text, _)| text),
            )
        };
        let steps = |h: &mut Harness| {
            let at = line(h, Act::CodeSignature);
            click(h, KeySpot::Add(at));
            h.key("Ctrl+B");
            let replace = (
                Some("Уже у \"Перейти к определению\"".into()),
                Some("Заменить".into()),
            );
            assert_eq!(verdict(h), replace);
            h.key("Esc");
            assert!(!tab(h).recording() && tab(h).popup().is_some());
            h.key("Esc");
            assert!(tab(h).popup().is_none());
            click(h, KeySpot::Add(at));
            h.key("Ctrl+P");
            assert_eq!(verdict(h), (Some("Уже назначено".into()), None));
            h.blur();
            assert!(!tab(h).recording());
            click(h, KeySpot::Add(at));
            assert!(tab(h).popup().is_none());
            click(h, KeySpot::Add(at));
            h.key("Ctrl+B");
            click(h, KeySpot::Confirm);
            h.run(Part::Disk, WRITE);
        };
        let h = scenario!(C22, scene: keys, steps: steps);
        assert!(strokes(&h, Act::CodeDefinition).is_empty());
        assert_eq!(strokes(&h, Act::CodeSignature), ["Ctrl+P", "Ctrl+B"]);
    }

    /// Поиск по нажатию: нажатие не выполняется, находит действие; повторный щелчок и Esc
    /// выключают его, вкладка остаётся.
    #[test]
    fn search_by_press_finds_the_act_and_toggles_off() {
        let steps = |h: &mut Harness| {
            click(h, KeySpot::ByPress);
            h.key("Ctrl+W");
            h.key("Alt+D");
            let lines = setup(h).key_lines(settings(h));
            let acts: Vec<Act> = lines.iter().filter_map(|line| line.act()).collect();
            assert_eq!(acts, [Act::EditDuplicate]);
            click(h, KeySpot::ByPress);
            assert_eq!(tab(h).by_press(), None);
            click(h, KeySpot::ByPress);
            h.key("Esc");
        };
        let h = scenario!(C22, scene: keys, steps: steps);
        assert_eq!(tab(&h).by_press(), None);
        assert!(setup(&h).keys_shown());
        assert_eq!(h.view::<crate::editor::Texts>().iter().count(), 1);
    }

    /// Сброс строки - сразу; сброс всех - после окошка; крестик плашки снимает сочетание.
    #[test]
    fn reset_removes_the_line_and_reset_all_asks_first() {
        let steps = |h: &mut Harness| {
            let duplicate = line(h, Act::EditDuplicate);
            click(h, KeySpot::Reset(duplicate));
            h.run(Part::Disk, WRITE);
            assert_eq!(strokes(h, Act::EditDuplicate), ["Ctrl+D"]);
            click(h, KeySpot::ResetAll);
            assert!(h.view::<crate::chrome::popup::Popup>().modal().is_some());
            h.send(Part::Mouse, PopupMsg::ModalPress(ModalSpot::Button(RESET)));
            h.run(Part::Disk, WRITE);
            let redo = line(h, Act::EditRedo);
            click(h, KeySpot::Remove(redo, 1));
            h.run(Part::Disk, WRITE);
        };
        let h = scenario!(C22, scene: keys, steps: steps);
        assert!(!settings(&h).keymap.changed(Act::FindFile));
        assert_eq!(strokes(&h, Act::EditRedo), ["Ctrl+Shift+Z"]);
    }

    /// Tab - следующий раздел; стрелка вниз - следующая строка; Ctrl+, вкладка не берёт: оно
    /// закрывает настройки.
    #[test]
    fn tab_switches_sections_and_other_keys_go_their_way() {
        let steps = |h: &mut Harness| {
            h.key("Tab");
            let section = setup(h).setup_place().map(|(section, _)| section);
            assert_eq!(section, Some(2));
            h.key("Shift+Tab");
            let picked = |h: &Harness| tab(h).picked(&setup(h).key_lines(settings(h)));
            let first = picked(h);
            h.key("Down");
            assert_eq!(picked(h), first.map(|first| first + 1));
            h.key("Ctrl+Comma");
        };
        let h = scenario!(C22, scene: keys, steps: steps);
        assert!(setup(&h).setup_place().is_none());
    }

    /// Строки слоя `Keys` - клавиши поля поиска; Alt+1 - не его, вкладка не меняется.
    #[test]
    fn keys_layer_takes_the_field_keys() {
        let steps = |h: &mut Harness| {
            h.key("A");
            assert_eq!(tab(h).field().text, "a");
            h.key("Ctrl+A");
            h.key("Backspace");
            h.key("Alt+1");
        };
        let h = scenario!(C22, scene: keys, steps: steps);
        assert!(tab(&h).field().text.is_empty() && setup(&h).keys_shown());
    }

    /// `Setup` упал при открытом окошке сброса: `Popup` снял окошко, ответа нет.
    #[test]
    fn reset_of_setup_takes_its_question_down() {
        let steps = |h: &mut Harness| {
            click(h, KeySpot::ResetAll);
            h.panic_in(Part::Setup, Step::Msg("Click"));
            click(h, KeySpot::ByPress);
        };
        let h = scenario!(C22, scene: keys, steps: steps);
        assert!(h.view::<crate::chrome::popup::Popup>().modal().is_none());
    }

    /// Вставка в поле поиска: прочитанное встало в поле.
    #[test]
    fn paste_goes_into_the_search_field() {
        let scene = |s: Scene| keys(s).clipboard("дубл");
        let steps = |h: &mut Harness| {
            h.key("Ctrl+V");
            h.run(Part::Board, READ);
        };
        let h = scenario!(C22, scene: scene, steps: steps);
        assert_eq!(tab(&h).field().text, "дубл");
    }

    /// Ответ потока чтения буфера после сброса `Setup`, просившего вставку в поле поиска:
    /// `Board` забыл вопрос, ответ отброшен.
    #[test]
    fn paste_after_the_asker_reset_is_dropped() {
        let scene = |s: Scene| keys(s).clipboard("дубл");
        let steps = |h: &mut Harness| {
            h.key("Ctrl+V");
            let held = h.hold(Part::Board, READ);
            h.panic_in(Part::Setup, Step::Msg("Key"));
            h.key("A");
            h.late_reply(held);
        };
        let h = scenario!(C22, scene: scene, steps: steps);
        assert!(setup(&h).keys_field().is_none());
    }
}
