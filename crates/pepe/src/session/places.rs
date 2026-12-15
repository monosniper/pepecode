//! Места в файлах: курсоры, прокрутка и свёрнутое у вкладок и у файлов, которые закрыли.
//! Пишутся в сеанс проекта строками `place <место> <путь>`, встают при открытии файла.

use std::path::{Path, PathBuf};

use crate::session::state::Session;
pub(crate) use pepe_lib::session::places::Placement;

/// Сколько закрытых файлов проекта помнят своё место.
const PLACES: usize = 500;

impl Session {
    /// Запоминает место `placement` файла `path` последним; `None` - место забывается.
    /// Самые давние места сверх предела забываются.
    pub(crate) fn remember(&mut self, path: &Path, placement: Option<Placement>) {
        self.places.retain(|(kept, _)| kept != path);
        self.places
            .extend(placement.map(|placement| (path.to_owned(), placement)));
        let over = self.places.len().saturating_sub(PLACES);
        self.places.drain(..over);
    }

    /// Места прошлого сеанса `read` - давнее мест, запомненных до его прочтения.
    pub(crate) fn resume_places(&mut self, mut read: Vec<(PathBuf, Placement)>) {
        read.retain(|(path, _)| !self.places.iter().any(|(kept, _)| kept == path));
        read.append(&mut self.places);
        self.places = read;
        let over = self.places.len().saturating_sub(PLACES);
        self.places.drain(..over);
    }

    /// Файл или каталог `old` переехал в `new`: места файлов под ним - по новому пути.
    pub(super) fn places_moved(&mut self, old: &Path, new: &Path) {
        for (path, _) in &mut self.places {
            if let Some(moved) = crate::infra::util::moved(path, old, new) {
                *path = moved;
            }
        }
    }

    /// Открыт другой проект: места прежнего забываются.
    pub(crate) fn forget_places(&mut self) {
        self.places.clear();
    }
}

impl Session {
    /// Место файла `path`, каким оно было при закрытии его вкладки.
    pub(crate) fn placement(&self, path: &Path) -> Option<&Placement> {
        let found = self.places.iter().find(|(kept, _)| kept == path);

        found.map(|(_, placement)| placement)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use pepe_core::Buffer;

    use pepe_core::{Command, Cursor};
    use pepe_lib::session::places::places;

    use super::*;
    use crate::app::App;
    use crate::session::msg::SessionMsg;
    use pepe_lib::session::places::entry;

    fn at(line: usize, column: usize) -> Cursor {
        Cursor { line, column }
    }

    /// Вкладка из сорока строк с двумя курсорами (у главного - выделение), свёрткой,
    /// прокруткой вниз и вправо.
    fn placed(app: &mut App) {
        app.parts
            .texts
            .apply(app.parts.panes.get(0), Command::Fold(2, 4));
        crate::app::tests::tab_mut(app, 0).apply(Command::Carets(vec![
            (at(1, 1), at(1, 1)),
            (at(20, 2), at(22, 5)),
        ]));
        app.parts
            .texts
            .apply(app.parts.panes.get(0), Command::Scroll(10.5));
        app.parts
            .texts
            .apply(app.parts.panes.get(0), Command::Shift(3.0));
    }

    /// Окно без дисплея с вкладкой файла `name` из сорока строк; файл живёт, пока жив каталог.
    fn tab(name: &str) -> (App, crate::infra::util::TempDir, PathBuf) {
        let dir = crate::infra::util::TempDir::new("places");
        let path = dir.join(name);
        let text: String = (0..40).map(|line| format!("строка {line}\n")).collect();
        fs::write(&path, text).unwrap();
        let (mut app, _events) = crate::app::tests::headless();
        crate::app::tests::add_tab(
            &mut app,
            pepe_core::Editor::new(Buffer::open(&path).unwrap()),
        );

        (app, dir, path)
    }

    #[test]
    fn session_keeps_carets_scroll_and_folds_and_the_tab_gets_them_back() {
        let (mut app, _dir, path) = tab("placed.txt");
        placed(&mut app);
        let kept = Placement::of(crate::app::tests::tab(&app, 0)).expect("место");
        assert_eq!(kept.carets, [(at(1, 1), at(1, 1)), (at(20, 2), at(22, 5))]);
        assert_eq!(
            (kept.top, kept.left, &kept.folds[..]),
            ((at(12, 0), 0.5), 3.0, &[(2, 4)][..])
        );
        // Места открытых - часть `Texts` в сеансе.
        let mut session = app.parts.texts.session_part();
        assert_eq!(places(&session), [(path.clone(), kept.clone())]);
        // Новый запуск: вкладка сеанса дочитывается после его прочтения и встаёт на место.
        session.extend(entry("tab", &path));
        let (mut next, _events) = crate::app::tests::headless();
        let read = crate::session::state::resume(PathBuf::new(), &session);
        next.send(SessionMsg::Read(Box::new(read)));
        crate::app::tests::loaded(&mut next, Buffer::open(&path).unwrap());
        let editor = &next.parts.texts[&next.parts.panes[0]];
        assert_eq!(Placement::of(editor), Some(kept));
        assert_eq!(
            (editor.cursor(), editor.selection()),
            (at(22, 5), Some((at(20, 2), at(22, 5))))
        );
        assert_eq!((editor.top(), editor.left()), (10.5, 3.0));
    }

    #[test]
    fn reopened_file_comes_back_to_its_place_clamped_to_a_shortened_file() {
        let (mut app, _dir, path) = tab("closed.txt");
        crate::app::tests::tab_mut(&mut app, 0).apply(Command::Place {
            cursor: at(30, 4),
            select: false,
        });
        app.send(crate::editor::texts::msg::TextsMsg::Drop(vec![
            path.clone(),
        ]));
        crate::app::tests::open_read(&mut app, Buffer::open(&path).unwrap());
        assert_eq!(crate::app::tests::tab(&app, 0).cursor(), at(30, 4));
        // Файл укоротили, пока вкладка была закрыта: курсор - в ближайшем месте.
        app.send(crate::editor::texts::msg::TextsMsg::Drop(vec![
            path.clone(),
        ]));
        fs::write(&path, "один\nдва").unwrap();
        crate::app::tests::open_read(&mut app, Buffer::open(&path).unwrap());
        assert_eq!(crate::app::tests::tab(&app, 0).cursor(), at(1, 3));
        // Курсор в начале файла не помнится: место забыто.
        crate::app::tests::tab_mut(&mut app, 0).apply(Command::Place {
            cursor: at(0, 0),
            select: false,
        });
        app.send(crate::editor::texts::msg::TextsMsg::Drop(vec![
            path.clone(),
        ]));
        assert!(app.parts.session.places.is_empty());
    }

    #[test]
    fn places_of_closed_files_are_limited_and_the_session_ones_are_older() {
        let mut session = Session::new(None, false);
        let placement = Placement::parse("0.0-1.2;0.0;0;0;").expect("место");
        let line = pepe_lib::session::places::place_entry(Path::new("/a"), &placement);
        assert_eq!(line, b"place 0.0-1.2;0.0;0;0; /a\n");
        for index in 0..PLACES + 2 {
            session.remember(Path::new(&format!("/p/{index}")), Some(placement.clone()));
        }
        assert_eq!(session.places.len(), PLACES);
        assert_eq!(session.places[0].0, Path::new("/p/2"));
        let read = vec![(PathBuf::from("/p/old"), placement.clone())];
        session.resume_places(read);
        // Места прошлого сеанса давнее запомненных до его прочтения: забываются первыми.
        assert_eq!(session.places.len(), PLACES);
        assert_eq!(session.places[0].0, Path::new("/p/2"));
        assert_eq!(Placement::parse("мусор"), None);
    }
}
