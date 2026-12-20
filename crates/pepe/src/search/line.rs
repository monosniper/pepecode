//! Открытая строка: поля, переключатели, искомое и то, что под ней; её виды.

use std::sync::Arc;

use pepe_core::{BadPattern, Flags, Query};
use pepe_ui::{
    draw::{Input, hits::SearchToggle},
    text::Phrase,
};

use super::{
    Find,
    files::Files,
    grep::Grep,
    paint,
    view::{Kind, Prompt, PromptView, RowsView},
};
use crate::{
    exec::{
        Reader, View,
        input::{Context, K},
        view::{Area, AreaKind, AreaView, Keys, Origin, Place, PlaceView},
    },
    panes::view::{Islands, Shown},
    widget::{
        field::{self, Field},
        joined,
    },
};

pub(super) struct Line {
    /// Которая это строка с начала работы: прочитанное из буфера - той, что просила.
    pub(super) number: u64,
    origin: Origin,
    pub(super) query: Field,
    /// Поле замены, если открыто.
    pub(super) with: Option<Field>,
    /// Клавиши строки - у поля замены.
    pub(super) on_replace: bool,
    pub(super) flags: Flags,
    /// Искомое; `None` - искать нечего.
    pub(super) wanted: Option<Arc<Query>>,
    pub(super) bad: Option<BadPattern>,
    pub(super) of: Of,
}

/// Что ищет строка и что под ней.
pub(super) enum Of {
    Find(Find),
    File(Files),
    Grep(Box<Grep>),
}

/// Действия обеих строк с переключателями и полем замены, кроме действий поля.
const SWITCHES: &[K] = &[
    K::CommonCancel,
    K::ListUp,
    K::ListDown,
    K::ListAccept,
    K::ListOpenAside,
    K::FindSelectFound,
    K::FocusNext,
    K::FocusPrev,
    K::FindCase,
    K::FindWord,
    K::FindRegex,
];
const FIND: &[K] = &[K::FindInFile, K::ReplaceInFile, K::FindNext, K::FindPrev];
const PAGES: &[K] = &[K::ListPageUp, K::ListPageDown];
const GREP: &[K] = &[K::FindProject, K::ReplaceProject];
const FILE: &[K] = &[
    K::CommonCancel,
    K::FindFile,
    K::ListUp,
    K::ListDown,
    K::ListAccept,
    K::ListOpenAside,
    K::FindSelectFound,
];
const FIND_ACTS: &[K] =
    &joined::<{ FIND.len() + SWITCHES.len() + field::ACTS.len() }>(&[FIND, SWITCHES, field::ACTS]);
const GREP_ACTS: &[K] =
    &joined::<{ GREP.len() + PAGES.len() + SWITCHES.len() + field::ACTS.len() }>(&[
        GREP,
        PAGES,
        SWITCHES,
        field::ACTS,
    ]);
const FILE_ACTS: &[K] =
    &joined::<{ FILE.len() + PAGES.len() + field::ACTS.len() }>(&[FILE, PAGES, field::ACTS]);

/// Действия строки, пока клавиши у предпросмотра.
const PEEK_ACTS: &[K] = &[K::CommonCancel];

/// Выбор найденного по проекту: удержание Enter его не повторяет.
const CHOICE: &[K] = &[K::ListAccept, K::ListOpenAside, K::FindSelectFound];

/// Какие действия раскладки берёт хоть одна строка.
#[cfg(test)]
pub(crate) const ACTS: [&[K]; 3] = [FIND_ACTS, GREP_ACTS, FILE_ACTS];

impl Line {
    pub(super) fn new(
        (number, origin): (u64, Origin),
        text: String,
        with: Option<String>,
        flags: Flags,
        of: Of,
    ) -> Self {
        Line {
            number,
            origin,
            query: Field::new(text),
            // Клавиши - пустому полю замены.
            on_replace: with.as_ref().is_some_and(String::is_empty),
            with: with.map(Field::new),
            flags,
            wanted: None,
            bad: None,
            of,
        }
    }

    pub(super) fn kind(&self) -> Kind {
        match self.of {
            Of::Find(_) => Kind::Find,
            Of::File(_) => Kind::File,
            Of::Grep(_) => Kind::Grep,
        }
    }

    /// Поле поиска или замены (`id` 1).
    pub(super) fn field(&mut self, id: usize) -> &mut Field {
        match (id, &mut self.with) {
            (1, Some(with)) => with,
            _ => &mut self.query,
        }
    }

    /// Поле, у которого клавиши.
    pub(super) fn typing(&mut self) -> &mut Field {
        self.field(usize::from(self.on_replace))
    }

    /// Искомое - по набранному и переключателям.
    pub(super) fn aim(&mut self) {
        (self.wanted, self.bad) = match self.query.text() {
            "" => (None, None),
            text => match Query::new(text, self.flags) {
                Ok(query) => (Some(Arc::new(query)), None),
                Err(bad) => (None, Some(bad)),
            },
        };
    }

    /// Поле замены открыто, клавиши ему, или закрыто.
    pub(super) fn flip_replace(&mut self) {
        self.with = match self.with.take() {
            Some(_) => None,
            None => Some(Field::new("")),
        };
        self.on_replace = self.with.is_some();
    }

    pub(super) fn flip(&mut self, switch: SearchToggle) {
        let flag = match switch {
            SearchToggle::Case => &mut self.flags.case,
            SearchToggle::Word => &mut self.flags.word,
            SearchToggle::Regex => &mut self.flags.regex,
        };
        *flag = !*flag;
    }

    pub(super) fn switches(&self) -> [bool; 3] {
        [self.flags.case, self.flags.word, self.flags.regex]
    }

    /// Ошибка в выражении словами.
    pub(super) fn wrong(&self) -> Option<String> {
        let BadPattern { at, problem } = self.bad?;

        Some(Phrase::BadPattern { at, problem }.to_string())
    }

    /// Клавиши у предпросмотра.
    pub(super) fn peeking(&self) -> bool {
        matches!(&self.of, Of::Grep(grep) if grep.inside.is_some())
    }
}

impl View<Prompt> for Line {
    fn view(&self, (): &(), _: &mut Reader) -> PromptView {
        let typing = match &self.with {
            Some(with) if self.on_replace => with,
            _ => &self.query,
        };
        let Input {
            caret, selection, ..
        } = typing.input();
        let rows = match &self.of {
            Of::Find(_) => None,
            Of::File(files) => Some((files.rows.len(), &files.list, files.version)),
            Of::Grep(grep) => Some((grep.lines.len(), &grep.list, grep.version)),
        };

        PromptView {
            kind: self.kind(),
            text: self.query.text().to_owned(),
            with: self.with.as_ref().map(|with| with.text().to_owned()),
            on_replace: self.on_replace,
            switches: self.switches(),
            bad: self.wrong(),
            caret,
            selection,
            rows: rows.map(|(count, list, version)| RowsView {
                count,
                picked: list.picked(),
                top: list.top(),
                version,
            }),
        }
    }
}

impl View<Area> for Line {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        let peeking = self.peeking();

        AreaView {
            origin: Some(self.origin.clone()),
            keys: Some(Keys {
                context: if peeking {
                    Context::Peek
                } else {
                    Context::Prompt
                },
                text: !peeking,
                passing: false,
            }),
            take: true,
            active: match &self.of {
                Of::Grep(grep) => grep.inside.clone(),
                _ => None,
            },
            acts: match self.of {
                _ if peeking => PEEK_ACTS,
                Of::Find(_) => FIND_ACTS,
                Of::File(_) => FILE_ACTS,
                Of::Grep(_) => GREP_ACTS,
            },
            once: match self.of {
                Of::Grep(_) => CHOICE,
                _ => &[],
            },
            ..AreaView::plain(AreaKind::Line {
                dismiss: self.kind() != Kind::Find,
                keeps: false,
                high: false,
            })
        }
    }
}

impl View<Place> for Line {
    /// Поиск в тексте - в углу текста активной панели, окошки - над всем её текстом.
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        seen.see::<Islands>(&());
        seen.see::<Shown>(&());
        let look = seen.look();

        paint::place(self, look, &seen.seen()).into()
    }
}
