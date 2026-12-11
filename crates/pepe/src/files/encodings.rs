//! Кодировка вкладки: меню у её имени в строке статуса, перечитать файл в другой кодировке
//! (`reread`, с правками - после вопроса), сохранить в другой (`save_in`: и ответ на вопрос
//! о знаке, которого нет в кодировке файла).

#[cfg(test)]
pub(crate) mod tests {
    use std::{fs, time::Duration};

    use crate::app::App;
    use crate::app::Event;
    use crate::app::FileEvent;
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
        app.parts.panes.push(
            app.parts
                .texts
                .push(pepe_core::Editor::new(Buffer::open(&path).unwrap())),
        );

        (dir, app, events)
    }

    /// Ждёт события записи и отдаёт итог окну.
    fn take_saved(app: &mut App, events: &std::sync::mpsc::Receiver<Event>) {
        loop {
            match events.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::File(FileEvent::Saved(saved)) => {
                    let failure = app.saved(saved);
                    app.parts.guard.saved(failure, app.parts.texts.any_dirty());
                    return;
                }
                Event::File(FileEvent::StampRead(path, stamp)) => {
                    app.parts.file_ops.stamp_read(path, stamp)
                }
                _ => {}
            }
        }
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
        app.parts
            .texts
            .apply(app.parts.panes.get(0), Command::Type("✓".into()));
        app.save_files(vec![path.clone()]);
        take_saved(&mut app, &events);
        assert_eq!(fs::read(&path).unwrap(), bytes, "файл не тронут");
        assert!(app.parts.texts[&app.parts.panes[0]].is_dirty());
        let title = app.modal_view().map(|view| view.title);
        assert_eq!(title.as_deref(), Some("Знака \"✓\" нет в windows-1251"));
        app.save_in(path.clone(), Encoding::UTF8);
        take_saved(&mut app, &events);
        assert_eq!(fs::read_to_string(&path).unwrap(), format!("✓{text}"));
        assert!(!app.parts.texts[&app.parts.panes[0]].is_dirty());
    }

    /// Ждёт перечитанный текст и отдаёт его окну; отказ - текстом.
    fn take_reread(app: &mut App, events: &std::sync::mpsc::Receiver<Event>) -> Option<String> {
        loop {
            match events.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::File(FileEvent::Restored(Ok(buffer), state, stamp)) => {
                    app.reloaded(buffer, state, stamp, true);
                    return None;
                }
                Event::File(FileEvent::Restored(Err(error), ..)) => return Some(error),
                _ => {}
            }
        }
    }

    #[test]
    fn reread_asks_about_edits_and_takes_the_file_in_the_chosen_encoding() {
        let text = SAMPLE;
        let bytes = encoded(text, cp1251());
        let (dir, mut app, events) = with_file("a.txt", &bytes);
        let path = dir.join("a.txt");
        let koi8 = Encoding::named("KOI8-R").unwrap();
        app.parts
            .texts
            .apply(app.parts.panes.get(0), Command::Type("!".into()));
        app.reread_in(path.clone(), koi8);
        let title = app.modal_view().map(|view| view.title);
        assert_eq!(title.as_deref(), Some("Перечитать в KOI8-R?"));
        app.reread(path.clone(), koi8);
        assert_eq!(take_reread(&mut app, &events), None);
        let buffer = app.parts.texts[&app.parts.panes[0]].buffer();
        let line = buffer.line(0, 0..buffer.line_len(0)).into_owned();
        assert_eq!(buffer.encoding(), koi8);
        assert_eq!(pepe_core::decode(&bytes, Some(koi8)).unwrap().0, line);
        assert!(!app.parts.texts[&app.parts.panes[0]].is_dirty());
        app.reread_in(path.clone(), Encoding::UTF8);
        let refused = take_reread(&mut app, &events).unwrap();
        assert!(refused.ends_with("не читается в UTF-8"), "{refused}");
        assert_eq!(
            app.parts.texts[&app.parts.panes[0]].buffer().encoding(),
            koi8
        );
    }
}
