//! Проверки кодировки вкладки: сохранить в другой (ответ на вопрос о знаке, которого нет в
//! кодировке файла), перечитать файл в другой (с правками - после вопроса).

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;

    use crate::app::App;
    use crate::app::Event;
    use crate::app::harness::{Harness, Part, Scene, scenario};
    use crate::chrome::{notice::Notice, popup::Popup};
    use crate::editor::Texts;
    use crate::files::disk::msg::DiskMsg;
    use pepe_core::Buffer;
    use pepe_core::Command;
    use pepe_core::Encoding;

    /// Текст, кодировку которого `chardetng` узнаёт по байтам.
    pub(crate) const SAMPLE: &str = "Съешь же ещё этих мягких французских булок";

    fn cp1251() -> Encoding {
        Encoding::named("windows-1251").unwrap()
    }

    /// Окно с вкладкой файла `name` с байтами `bytes` во временной папке.
    fn with_file(
        name: &str,
        bytes: &[u8],
    ) -> (
        crate::infra::util::TempDir,
        App,
        std::sync::mpsc::Receiver<Event>,
    ) {
        let dir = crate::infra::util::TempDir::new("encodings");
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        let (mut app, events) = crate::app::tests::headless();
        let editor = pepe_core::Editor::new(Buffer::open(&path).unwrap());
        crate::app::tests::add_tab(&mut app, editor);

        (dir, app, events)
    }

    /// Байты текста `text` в кодировке `encoding`.
    pub(crate) fn encoded(text: &str, encoding: Encoding) -> Vec<u8> {
        let dir = crate::infra::util::TempDir::new("encoded");
        let path = dir.join("text");
        fs::write(&path, text).unwrap();
        let mut editor = pepe_core::Editor::new(Buffer::open(&path).unwrap());
        editor.apply(Command::Encode(encoding));
        let mut bytes = Vec::new();
        editor.snapshot().write_to(&mut bytes).unwrap();

        bytes
    }

    #[test]
    fn sign_outside_the_encoding_asks_and_utf8_saves_it() {
        let text = SAMPLE;
        let bytes = encoded(text, cp1251());
        let (dir, mut app, events) = with_file("a.txt", &bytes);
        let path = dir.join("a.txt");
        assert_eq!(
            app.parts.texts[&app.parts.panes[0]].buffer().encoding(),
            cp1251()
        );
        crate::app::tests::opened(&mut app, 0);
        app.parts
            .texts
            .apply(app.parts.panes.get(0), Command::Type("✓".into()));
        crate::app::tests::edited(&mut app, 0);
        crate::app::tests::save(&mut app, &events, vec![path.clone()]);
        assert_eq!(fs::read(&path).unwrap(), bytes, "файл не тронут");
        assert!(app.parts.texts[&app.parts.panes[0]].is_dirty());
        let title = crate::app::tests::modal(&app).map(|view| view.title);
        assert_eq!(title.as_deref(), Some("Знака \"✓\" нет в windows-1251"));
        let go = crate::paint::ModalSpot::Button(crate::chrome::popup::modal::GO);
        crate::app::tests::modal_press(&mut app, go);
        crate::app::tests::written(&mut app, &events);
        assert_eq!(fs::read_to_string(&path).unwrap(), format!("✓{text}"));
        assert!(!app.parts.texts[&app.parts.panes[0]].is_dirty());
    }

    /// Меню кодировки показанного текста, "перечитать в", строка кодировки `to` от отмеченной
    /// `from`.
    fn reread_in(h: &mut Harness, from: Encoding, to: Encoding) {
        h.send(Part::Mouse, DiskMsg::EncodingMenu);
        h.key("Enter");
        let at = |wanted| Encoding::readable().position(|encoding| encoding == wanted);
        let (from, to) = (at(from).unwrap(), at(to).unwrap());
        for _ in from..to {
            h.key("Down");
        }
        for _ in to..from {
            h.key("Up");
        }
        h.key("Enter");
    }

    /// Текст и кодировка показанного текста, есть ли правки.
    fn shown(h: &Harness) -> (String, Encoding, bool) {
        let editor = h.view::<Texts>().iter().next().expect("текст");
        let buffer = editor.buffer();
        (
            buffer.snapshot().text(),
            buffer.encoding(),
            editor.is_dirty(),
        )
    }

    /// Файл `a.txt` переписан в windows-1251, у текста правки: "перечитать в" спрашивает о
    /// правках, ответ "перечитать" - текст файла в выбранной; байты не в UTF-8 - отказ в строке
    /// статуса, текст остаётся.
    #[test]
    fn reread_asks_about_edits_and_takes_the_file_in_the_chosen_encoding() {
        let steps = |h: &mut Harness| {
            fs::write(h.path("a.txt"), encoded(SAMPLE, cp1251())).unwrap();
            reread_in(h, Encoding::UTF8, cp1251());
            let title = h.view::<Popup>().modal().map(|modal| modal.title.clone());
            assert_eq!(title.as_deref(), Some("Перечитать в windows-1251?"));
            h.key("Enter");
            h.run(Part::Disk, "перечитать файл");
        };
        let mut h = scenario!(
            Disk,
            scene: |s: Scene| s.project(&[("a.txt", "x")]).open("a.txt").edited("a.txt", "xy"),
            steps: steps,
        );
        assert_eq!(shown(&h), (SAMPLE.to_owned(), cp1251(), false));
        reread_in(&mut h, cp1251(), Encoding::UTF8);
        h.run(Part::Disk, "перечитать файл");
        let refused = h.view::<Notice>().text().unwrap_or_default();
        assert!(refused.ends_with("не читается в UTF-8"), "{refused}");
        assert_eq!(shown(&h), (SAMPLE.to_owned(), cp1251(), false));
        h.copies_agree();
    }
}
