//! Что известно о тексте вкладки из разбора: подсветка, токены сервера, свёртки, знаки
//! интерфейсов, предпросмотр; всё это едет вслед за правками до нового ответа.

use std::sync::Arc;

use crate::editor::texts::msg::Held;
use crate::lang::{
    parse::semantic_tokens::Token,
    syntax::{
        self, Colors, Contracts,
        follow::{moved, moved_line},
    },
};

/// Поток цветов файлов без вкладки, отвечающий событием `FileColored`.
pub(crate) fn piece_colorer(
    proxy: &crate::app::Proxy,
) -> std::sync::mpsc::Sender<syntax::pieces::Ask> {
    syntax::pieces::start(proxy.map(|(path, colors)| {
        crate::app::Event::Lang(crate::app::LangEvent::FileColored(path, colors))
    }))
}

/// Семантические токены сервера и текст, к которому они относятся: его номер и число строк.
#[derive(Debug)]
pub(crate) struct Tokens {
    pub(crate) revision: u64,
    pub(crate) lines: usize,
    pub(crate) tokens: Arc<[Token]>,
}

impl Tokens {
    /// Годятся ли токены для текста `buffer`: сдвинутые за правками до него или, если правки
    /// не известны, с тем же числом строк.
    pub(crate) fn fit(&self, buffer: &pepe_core::Buffer) -> bool {
        self.revision == buffer.revision() || self.lines == buffer.line_count()
    }
}

/// Что известно о тексте файла вкладки из подсветки и сервера.
#[derive(Debug, Default)]
pub(crate) struct TextFacts {
    /// Подсветка грамматики: токены сервера накладываются на неё при отрисовке строки.
    pub(crate) plain: Option<Arc<Colors>>,
    /// Номер текста, к которому относятся цвета `plain`.
    pub(crate) plain_at: u64,
    pub(crate) tokens: Option<Tokens>,
    /// Места свёртки: первая и последняя строка.
    pub(crate) foldable: Arc<Vec<(usize, usize)>>,
    /// Имена интерфейсов и их методов: у них знак реализаций.
    pub(crate) contracts: Arc<Contracts>,
    // Т16в: предпросмотр справа - у `Viewers` (issues И8).
    /// Готовое для предпросмотра справа (Markdown, таблица, SVG), разобранное в фоне.
    pub(crate) preview: Option<crate::viewers::preview::Preview>,
    /// Номер текста, разбор которого для предпросмотра уже спрошен.
    pub(crate) preview_asked: Option<u64>,
    /// Масштаб картинки SVG в предпросмотре; `None` - вписана целиком.
    pub(crate) zoom: Option<crate::paint::Zoom>,
    /// Номер текста, к которому относятся строки свёрток и знаков интерфейсов; `None` - текста
    /// ещё не было.
    pub(crate) marks_at: Option<u64>,
}

impl TextFacts {
    /// Снимает всё, что получено разбором текста и ответами сервера о нём: цвета, токены,
    /// свёртки и знаки интерфейсов. `true` - что-то было.
    pub(crate) fn forget_syntax(&mut self) -> bool {
        let had = self.plain.is_some() || !self.foldable.is_empty() || !self.contracts.is_empty();
        (self.plain, self.tokens) = (None, None);
        (self.foldable, self.contracts) = Default::default();

        had
    }

    /// Цвета, токены и отметки строк едут вслед за правками текста копии `held`, сделанными
    /// после их текста, до ответа о нём: строки ниже правки - вместе с ней, текст по краям
    /// правки - с ним, у вставленного цвета и отметок нет. Правки, которых копия не помнит,
    /// оставляют их как есть.
    pub(crate) fn follow(&mut self, held: &Held) {
        let (revision, lines) = (held.doc.revision, held.doc.snapshot.line_count());
        if let Some(plain) = self.plain.as_mut().filter(|_| self.plain_at != revision)
            && let Some(changes) = held.since(self.plain_at)
        {
            *plain = Arc::new(changes.iter().fold(Vec::clone(plain), |colors, change| {
                shift_colors(&colors, change)
            }));
            self.plain_at = revision;
        }
        if let Some(tokens) = self
            .tokens
            .as_mut()
            .filter(|known| known.revision != revision)
            && let Some(changes) = held.since(tokens.revision)
        {
            let shifted = changes
                .iter()
                .fold(tokens.tokens.to_vec(), |tokens, change| {
                    tokens
                        .iter()
                        .filter_map(|&token| shift_token(token, change))
                        .collect()
                });
            (tokens.tokens, tokens.revision) = (shifted.into(), revision);
            tokens.lines = lines;
        }
        let moves = syntax::follow::since(&mut self.marks_at, held);
        self.shift_marks(&moves);
    }

    /// Отметки строк `self`, найденные для текста с номером `revision`, сдвинутые до нынешнего
    /// текста копии `held`.
    pub(crate) fn caught_up(mut self, revision: u64, held: &Held) -> Self {
        self.marks_at = Some(revision);
        self.follow(held);

        self
    }

    /// Отметки строк после правок `moves`.
    fn shift_marks(&mut self, moves: &[pepe_core::Change]) {
        if moves.is_empty() {
            return;
        }
        let line = |line| moved_line(line, moves);
        let place = |place: syntax::Place| {
            let ((line, column), kept) =
                moved((place.line, place.column), moves, |spot| spot.chars);

            kept.then_some(syntax::Place { line, column })
        };
        let folds = self.foldable.iter().filter_map(|&(head, last)| {
            Some((line(head)?, line(last)?)).filter(|(head, last)| head < last)
        });
        self.foldable = Arc::new(folds.collect());
        self.contracts = Arc::new(self.contracts.iter().filter_map(|&at| place(at)).collect());
    }
}

/// Цвета строк после правки `change`: участки до её начала и после её конца остаются на своём
/// тексте, у вставленного цвета нет.
fn shift_colors(colors: &Colors, change: &pepe_core::Change) -> Colors {
    let pepe_core::Change {
        start,
        old_end,
        new_end,
        ..
    } = *change;
    if start.line >= colors.len() {
        return colors.clone();
    }
    let line = |index: usize| colors.get(index).map_or(&[][..], |spans| &spans[..]);
    let cut = start.byte as u32;
    let head = (line(start.line).iter())
        .filter(|span| span.0 < cut)
        .map(|&(from, to, class)| (from, to.min(cut), class));
    let (end, by) = (
        old_end.byte as u32,
        new_end.byte as i64 - old_end.byte as i64,
    );
    let moved = |at: u32| (at as i64 + by) as u32;
    let tail = (line(old_end.line).iter())
        .filter(|span| span.1 > end)
        .map(|&(from, to, class)| (moved(from.max(end)), moved(to), class));
    let mut out = Vec::with_capacity(colors.len() + new_end.line - start.line);
    out.extend_from_slice(&colors[..start.line]);
    if new_end.line == start.line {
        out.push(head.chain(tail).collect());
    } else {
        out.push(head.collect());
        out.extend((start.line + 1..new_end.line).map(|_| Arc::from([])));
        out.push(tail.collect());
    }
    out.extend_from_slice(colors.get(old_end.line + 1..).unwrap_or_default());

    out
}

/// Токен после правки `change`: до её начала - на месте, после её конца - вслед за ним,
/// задетый правкой - снят.
fn shift_token(token: Token, change: &pepe_core::Change) -> Option<Token> {
    let pepe_core::Change {
        start,
        old_end,
        new_end,
        ..
    } = *change;
    let end = token.start + token.length;
    if token.line < start.line || (token.line == start.line && end <= start.utf16) {
        return Some(token);
    }
    if token.line > old_end.line {
        let line = token.line - old_end.line + new_end.line;

        return Some(Token { line, ..token });
    }
    (token.line == old_end.line && token.start >= old_end.utf16).then(|| Token {
        line: new_end.line,
        start: token.start - old_end.utf16 + new_end.utf16,
        ..token
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::app::App;

    #[test]
    fn large_file_gets_a_note_instead_of_a_preview() {
        let text = "слово ".repeat(crate::viewers::preview::LIMIT / 10);
        let (mut app, _events) = crate::app::tests::with_tab("large.md", &text);
        app.parts.viewers.set_preview(true);
        app.ask_preview();
        let path = app.parts.texts[&app.parts.panes[0]].buffer().path();
        assert!(
            app.parts.parse.text_facts[path].preview.is_some()
                && !app.parts.viewers.preview_started()
        );
    }

    #[test]
    fn forgotten_syntax_leaves_no_signs_and_no_colors() {
        let (mut app, _events) = crate::app::tests::with_tab("forget.php", "<?php\n");
        let path = app.parts.panes[0].to_owned();
        let known = app.parts.parse.text_facts.entry(path).or_default();
        known.plain = Some(Arc::new(vec![Arc::from([])]));
        known.foldable = Arc::new(vec![(0, 1)]);
        assert!(known.forget_syntax() && !known.forget_syntax());
        let decor = app.decor(crate::app::tests::tab(&app, 0));
        assert!(decor.foldable.is_empty() && decor.contracts.is_empty());
        assert!(decor.tints.is_none());
    }

    #[test]
    fn colors_below_an_edit_that_moves_lines_follow_their_text() {
        let (mut app, _events) = crate::app::tests::with_tab("follow.php", "<?php\n$a;\n$b;\n");
        crate::app::tests::opened(&mut app, 0);
        let path = app.parts.panes[0].to_owned();
        let class = |line: usize| syntax::Class(line as u8);
        let buffer = app.parts.texts[&app.parts.panes[0]].buffer();
        let known = app.parts.parse.text_facts.entry(path).or_default();
        let spans = (0..4).map(|line| Arc::from([(0, 2, class(line))]));
        (known.plain, known.plain_at) = (Some(Arc::new(spans.collect())), buffer.revision());
        let tokens = (0..4).map(|line| Token {
            line,
            start: 0,
            length: 2,
            class: class(line),
        });
        known.tokens = Some(Tokens {
            revision: buffer.revision(),
            lines: buffer.line_count(),
            tokens: tokens.collect(),
        });
        let line = |app: &App, line: usize| {
            let decor = app.decor(crate::app::tests::tab(app, 0));
            let tint = decor.tints.unwrap()[line].first().map(|span| span.2);
            let tokens = decor.tokens.expect("токены сдвинуты, а не сняты");
            let token = tokens.iter().find(|token| token.line == line);

            (tint, token.map(|token| token.class))
        };
        let apply = |app: &mut App, command| {
            crate::app::tests::tab_mut(app, 0).apply(command);
            crate::app::tests::edited(app, 0);
        };
        let place = |line, column| pepe_core::Command::Place {
            cursor: pepe_core::Cursor { line, column },
            select: false,
        };
        apply(&mut app, place(1, 0));
        apply(&mut app, pepe_core::Command::CutLine);
        assert_eq!(line(&app, 1), (Some(class(2)), Some(class(2))));
        apply(&mut app, place(0, 5));
        apply(&mut app, pepe_core::Command::NewLine);
        assert_eq!(line(&app, 0), (Some(class(0)), Some(class(0))));
        assert_eq!(line(&app, 1), (None, None));
        assert_eq!(line(&app, 2), (Some(class(2)), Some(class(2))));
        apply(&mut app, pepe_core::Command::Undo);
        assert_eq!(line(&app, 1), (Some(class(2)), Some(class(2))));
    }

    #[test]
    fn line_marks_below_an_inserted_line_follow_their_text() {
        let source = "<?php\ninterface A\n{\n    function a();\n}\n";
        let (mut app, _events) = crate::app::tests::with_tab("marks.php", source);
        crate::app::tests::opened(&mut app, 0);
        let path = crate::app::tests::tab(&app, 0).buffer().path().to_owned();
        let at = |line, column| syntax::Place { line, column };
        let old = crate::app::tests::tab(&app, 0).buffer().revision();
        let known = app.parts.parse.text_facts.entry(path.clone()).or_default();
        known.marks_at = Some(old);
        known.foldable = Arc::new(vec![(2, 4)]);
        known.contracts = Arc::new(vec![at(1, 10), at(3, 13)]);
        crate::app::tests::insert_line(&mut app);

        let decor = app.decor(crate::app::tests::tab(&app, 0));
        assert_eq!(*decor.foldable, [(3, 5)]);
        assert_eq!(*decor.contracts, [at(2, 10), at(4, 13)]);

        let parsed = syntax::ParseResult {
            colors: Vec::new(),
            folds: vec![(2, 4)],
            contracts: vec![at(1, 10)],
        };
        app.send(crate::lang::parse::msg::ParseMsg::Highlighted(
            path.clone(),
            old,
            Ok(parsed),
        ));
        let known = &app.parts.parse.text_facts[&path];
        assert_eq!(
            (&*known.foldable, &*known.contracts),
            (&vec![(3, 5)], &vec![at(2, 10)])
        );
    }

    #[test]
    fn tokens_of_an_older_text_stay_while_the_line_count_holds() {
        let (mut app, _events) = crate::app::tests::with_tab("tokens.php", "<?php\n$a;\n");
        let path = app.parts.panes[0].to_owned();
        let known = app.parts.parse.text_facts.entry(path).or_default();
        known.plain = Some(Arc::new(vec![Arc::from([]); 3]));
        let buffer = app.parts.texts[&app.parts.panes[0]].buffer();
        known.tokens = Some(Tokens {
            revision: buffer.revision(),
            lines: buffer.line_count(),
            tokens: Arc::from([]),
        });
        let tokens = |app: &App| app.decor(crate::app::tests::tab(app, 0)).tokens.is_some();
        assert!(tokens(&app));
        app.parts
            .texts
            .apply(app.parts.panes.get(0), pepe_core::Command::Type("b".into()));
        assert!(tokens(&app));
        crate::app::tests::tab_mut(&mut app, 0).apply(pepe_core::Command::Insert("\n".into()));
        assert!(!tokens(&app));
    }
}
