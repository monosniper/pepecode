//! Места в файлах: курсоры, прокрутка и свёрнутое у вкладок и у файлов, которые закрыли.
//! Пишутся в сеанс проекта строками `place <место> <путь>`, встают при открытии файла.

use std::path::{Path, PathBuf};

use pepe_core::{Command, Cursor, Editor};

use crate::project::session::{Session, entry};

/// Сколько закрытых файлов проекта помнят своё место.
const PLACES: usize = 500;

/// Место в файле: курсоры (второй край выделения и курсор, главный - последним), верх области
/// местом текста и долей ряда, сдвиг вправо в ширинах символа, свёрнутые строки (первая и
/// последняя скрытая).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placement {
    carets: Vec<(Cursor, Cursor)>,
    top: (Cursor, f64),
    left: f64,
    folds: Vec<(usize, usize)>,
}

impl Placement {
    /// Место редактора `editor`; `None` - помнить нечего: начало файла или не текст.
    pub(crate) fn of(editor: &Editor) -> Option<Self> {
        let placement = Self {
            carets: editor
                .carets()
                .map(|(cursor, anchor)| (anchor, cursor))
                .collect(),
            top: editor.top_place(),
            left: editor.left(),
            // Высокие строки (оформленные докблоки) раскладываются заново при открытии.
            folds: (editor.folds().iter())
                .filter(|fold| fold.rows == 1)
                .map(|fold| (fold.head, fold.last))
                .collect(),
        };
        let start = Cursor { line: 0, column: 0 };
        let blank = placement.carets == [(start, start)]
            && placement.top == (start, 0.0)
            && placement.left == 0.0
            && placement.folds.is_empty();

        (editor.buffer().is_supported() && !blank).then_some(placement)
    }

    /// Ставит место в редактор `editor`; место за концом укороченного файла прижимается к нему.
    pub(crate) fn put(&self, editor: &mut Editor) {
        editor.apply(Command::Carets(self.carets.clone()));
        for &(head, last) in &self.folds {
            editor.apply(Command::Fold(head, last));
        }
        let (mut place, part) = self.top;
        place.line = place.line.min(editor.buffer().line_count() - 1);
        let top = editor.row_at(place) as f64 + part;
        editor.apply(Command::Scroll(top - editor.top()));
        editor.apply(Command::Shift(self.left - editor.left()));
    }

    /// Место одним словом: `курсоры;верх;доля;сдвиг;свёртки`, курсор - `строка.колонка`,
    /// пара - через `-`, списки - через `,`.
    fn word(&self) -> String {
        let at = |cursor: Cursor| format!("{}.{}", cursor.line, cursor.column);
        let carets: Vec<String> = (self.carets.iter())
            .map(|&(anchor, cursor)| format!("{}-{}", at(anchor), at(cursor)))
            .collect();
        let folds: Vec<String> = (self.folds.iter())
            .map(|(head, last)| format!("{head}-{last}"))
            .collect();
        let (top, part) = self.top;

        format!(
            "{};{};{part};{};{}",
            carets.join(","),
            at(top),
            self.left,
            folds.join(",")
        )
    }

    /// Место из слова `word`, записанного `Placement::word`.
    fn parse(word: &str) -> Option<Self> {
        let at = |text: &str| {
            let (line, column) = text.split_once('.')?;

            Some(Cursor {
                line: line.parse().ok()?,
                column: column.parse().ok()?,
            })
        };
        let fields: Vec<&str> = word.split(';').collect();
        let [carets, top, part, left, folds] = fields[..] else {
            return None;
        };
        fn items(text: &str) -> impl Iterator<Item = &str> {
            text.split(',').filter(|item| !item.is_empty())
        }
        let carets = items(carets)
            .map(|pair| {
                let (anchor, cursor) = pair.split_once('-')?;

                Some((at(anchor)?, at(cursor)?))
            })
            .collect::<Option<Vec<_>>>()?;
        let folds = items(folds)
            .map(|pair| {
                let (head, last) = pair.split_once('-')?;

                Some((head.parse().ok()?, last.parse().ok()?))
            })
            .collect::<Option<Vec<_>>>()?;
        let part: f64 = part.parse().ok()?;
        let left: f64 = left.parse().ok()?;
        let finite = part.is_finite() && left.is_finite();

        (finite && !carets.is_empty()).then_some(Self {
            carets,
            top: (at(top)?, part),
            left,
            folds,
        })
    }
}

/// Места файлов из текста сеанса `text`: строки `place <место> <путь>`.
pub(crate) fn places(text: &[u8]) -> Vec<(PathBuf, Placement)> {
    (text.split(|&byte| byte == b'\n'))
        .filter_map(|line| {
            let line = line.strip_prefix(b"place ")?;
            let at = line.iter().position(|&byte| byte == b' ')?;
            let placement = Placement::parse(std::str::from_utf8(&line[..at]).ok()?)?;

            Some((
                PathBuf::from(crate::platform::os_str(&line[at + 1..])),
                placement,
            ))
        })
        .collect()
}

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
    pub(crate) fn places_moved(&mut self, old: &Path, new: &Path) {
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

/// Строки мест для сеанса: закрытые файлы, затем вкладки.
pub(crate) fn places_text(session: &Session, tabs: &[&Editor]) -> Vec<u8> {
    let open = |path: &Path| tabs.iter().any(|editor| editor.buffer().path() == path);
    let closed = (session.places.iter())
        .filter(|(path, _)| !open(path))
        .map(|(path, placement)| (path.as_path(), placement.clone()));
    let tabs =
        (tabs.iter()).filter_map(|editor| Some((editor.buffer().path(), Placement::of(editor)?)));

    (closed.chain(tabs))
        .flat_map(|(path, placement)| entry(&format!("place {}", placement.word()), path))
        .collect()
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

    use super::*;
    use crate::app::App;
    use crate::project::session::Resume;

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

    fn resume(places: Vec<(PathBuf, Placement)>, tabs: Vec<PathBuf>) -> Resume {
        Resume {
            dirs: Vec::new(),
            tabs,
            sides: Vec::new(),
            shown: None,
            other: None,
            share: None,
            hidden: false,
            encodings: Default::default(),
            wraps: Vec::new(),
            places,
        }
    }

    #[test]
    fn session_keeps_carets_scroll_and_folds_and_the_tab_gets_them_back() {
        let (mut app, _dir, path) = tab("placed.txt");
        app.parts.files.open_project(PathBuf::from("/p"));
        (app.split.project, app.parts.session.session_read) = (true, true);
        placed(&mut app);
        let kept = Placement::of(crate::app::tests::tab(&app, 0)).expect("место");
        assert_eq!(kept.carets, [(at(1, 1), at(1, 1)), (at(20, 2), at(22, 5))]);
        assert_eq!(
            (kept.top, kept.left, &kept.folds[..]),
            ((at(12, 0), 0.5), 3.0, &[(2, 4)][..])
        );
        let (_, session) = app.session_state().expect("сеанс проекта");
        let read = places(&session);
        assert_eq!(read, [(path.clone(), kept.clone())]);
        // Новый запуск: вкладка сеанса дочитывается после его прочтения и встаёт на место.
        let (mut next, _events) = crate::app::tests::headless();
        next.resume(resume(read, vec![path.clone()]));
        next.show(Buffer::open(&path).unwrap());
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
        app.remove_tab(0);
        app.show(Buffer::open(&path).unwrap());
        assert_eq!(crate::app::tests::tab(&app, 0).cursor(), at(30, 4));
        // Файл укоротили, пока вкладка была закрыта: курсор - в ближайшем месте.
        app.remove_tab(0);
        fs::write(&path, "один\nдва").unwrap();
        app.show(Buffer::open(&path).unwrap());
        assert_eq!(crate::app::tests::tab(&app, 0).cursor(), at(1, 3));
        // Курсор в начале файла не помнится: место забыто.
        crate::app::tests::tab_mut(&mut app, 0).apply(Command::Place {
            cursor: at(0, 0),
            select: false,
        });
        app.remove_tab(0);
        assert!(app.parts.session.places.is_empty());
    }

    #[test]
    fn places_of_closed_files_are_limited_and_the_session_ones_are_older() {
        let mut session = Session::default();
        let placement = Placement::parse("0.0-1.2;0.0;0;0;").expect("место");
        assert_eq!(placement.word(), "0.0-1.2;0.0;0;0;");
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
