//! Текст вкладки: язык, что о тексте известно (подсветка, токены сервера, свёртки, знаки
//! интерфейсов, предпросмотр, git), и разбор, сервер и проверка после его изменения.

use std::{path::PathBuf, sync::Arc};

use crate::lang::{
    semantic_tokens::Token,
    syntax::{self, Classes, Colors, Contracts, ImplementedMethods, Language, Request},
};
use crate::text::{Text, t};
use crate::{app::App, viewers::ViewKind};

/// Поток подсветки, отвечающий событием `Highlighted`.
pub(crate) fn highlighter(proxy: &crate::app::Proxy) -> std::sync::mpsc::Sender<Request> {
    syntax::start(proxy.map(|(path, revision, colored)| {
        crate::app::Event::Lang(crate::app::LangEvent::Highlighted(path, revision, colored))
    }))
}

/// Поток цветов файлов без вкладки, отвечающий событием `FileColored`.
pub(crate) fn piece_colorer(
    proxy: &crate::app::Proxy,
) -> std::sync::mpsc::Sender<syntax::pieces::Ask> {
    syntax::pieces::start(proxy.map(|(path, colors)| {
        crate::app::Event::Lang(crate::app::LangEvent::FileColored(path, colors))
    }))
}

impl App {
    /// Поставлены грамматики: поток подсветки начинается заново (прежний помнит грамматики,
    /// которых не было), вкладки подсвечиваются снова.
    pub(crate) fn restart_highlighting(&mut self) {
        self.lang.syntax = Some(highlighter(&self.proxy));
        self.lang.pieces = piece_colorer(&self.proxy);
        for index in 0..self.tabs.len() {
            self.highlight(index);
        }
    }

    /// Язык, которым подсвечивается вкладка `index`: он включён в настройках, а файл не больше
    /// порога.
    pub(crate) fn language(&self, index: usize) -> Option<Language> {
        let buffer = self.tabs[index].buffer();
        let language = Language::of(buffer.path())
            .filter(|language| self.chrome.settings().languages[language.module()]);

        language.filter(|language| buffer.len_bytes() <= language.limit())
    }

    /// Текст вкладки `index` новый (открыт, изменён, перечитан): он уходит в предпросмотр,
    /// потоку подсветки (цвета приходят событием `Highlighted`; файл выключенного языка и файл
    /// больше порога остаются без цветов), языковому серверу и на проверку.
    pub(crate) fn text_changed(&mut self, index: usize) {
        if !ViewKind::of(self.tabs[index].buffer().path()).edits_text() {
            return;
        }
        self.follow_text(index);
        self.ask_preview();
        self.highlight(index);
        self.sync_server(index);
        self.check_soon(index);
    }

    /// Всё известное о тексте вкладки `index` по номерам строк (цвета, токены, знаки у номеров,
    /// замечания, авторы, изменённые строки, подсказки в коде) едет вслед за правками до ответов
    /// о нём.
    pub(super) fn follow_text(&mut self, index: usize) {
        let buffer = self.tabs[index].buffer();
        let path = buffer.path().to_owned();
        let moves = self
            .lang
            .text_facts
            .entry(path.clone())
            .or_default()
            .follow(buffer);
        self.follow_problems(&path, &moves);
        self.show_inlays(index);
    }

    /// Предпросмотр справа (Markdown, таблица, SVG) показанной вкладки разбирается в фоне, если он
    /// включён и для нынешнего текста ещё не спрошен; у файла крупнее порога - надпись.
    /// Скрытые вкладки ждут показа.
    pub(crate) fn ask_preview(&mut self) {
        let Some(buffer) = self
            .tabs
            .get(self.tabs.active())
            .map(pepe_core::Editor::buffer)
        else {
            return;
        };
        let path = buffer.path();
        if !self.viewers.preview_shown()
            || !crate::viewers::preview::has(path)
            || !ViewKind::of(path).edits_text()
        {
            return;
        }
        let parsed = self.lang.text_facts.entry(path.to_owned()).or_default();
        if parsed.preview_asked == Some(buffer.revision()) {
            return;
        }
        parsed.preview_asked = Some(buffer.revision());
        if buffer.len_bytes() > crate::viewers::preview::LIMIT {
            parsed.preview = Some(crate::viewers::preview::too_large());
            return self.redraw();
        }
        self.viewers.parse_preview(&self.proxy, buffer.snapshot());
    }

    /// Предпросмотр файла `path` разобран.
    pub(crate) fn previewed(&mut self, path: PathBuf, ready: crate::viewers::preview::Preview) {
        if self.tabs.index_of(&path).is_some() {
            let known = self.lang.text_facts.entry(path).or_default();
            known.preview = Some(crate::viewers::preview::keep_last(
                known.preview.as_ref(),
                ready,
            ));
        }
        self.redraw();
    }

    /// Текст вкладки `index` уходит потоку подсветки; без языка снимается всё полученное
    /// разбором.
    fn highlight(&mut self, index: usize) {
        let buffer = self.tabs[index].buffer();
        let Some(language) = self.language(index) else {
            let had =
                (self.lang.text_facts.get_mut(buffer.path())).is_some_and(TextFacts::forget_syntax);
            if had && index == self.tabs.active() {
                self.redraw();
            }
            return;
        };
        let text = buffer.snapshot();
        let sent =
            (self.lang.syntax.as_ref()).map(|syntax| syntax.send(Request { language, text }));
        if sent.is_some_and(|sent| sent.is_err()) {
            // Поток завершён паникой: она уже в логе. Новые просьбы не шлются, а прежние цвета
            // и знаки снимаются: без него они разошлись бы с текстом.
            self.lang.syntax = None;
            self.lang.text_facts.values_mut().for_each(|parsed| {
                parsed.forget_syntax();
            });
            self.fail(t(Text::HighlightStopped).into());
        }
    }

    /// Цвета подсветки файла `path` для текста с номером `revision`. Ответ для текста, уже
    /// изменённого, тоже применяется со сдвигом вслед за правками: за ним идёт ответ для
    /// нынешнего.
    pub(crate) fn colored(
        &mut self,
        path: PathBuf,
        revision: u64,
        colored: Result<syntax::ParseResult, String>,
    ) {
        // Вкладку закрыли, язык выключили или файл перерос порог, пока текст разбирался.
        let Some(index) = self
            .tabs
            .index_of(&path)
            .filter(|&index| self.language(index).is_some())
        else {
            return;
        };
        match colored {
            Ok(syntax::ParseResult {
                colors,
                folds,
                contracts,
                implemented_methods: heirs,
                classes,
            }) => {
                let buffer = self.tabs[index].buffer();
                let fresh = TextFacts {
                    implemented_methods: heirs,
                    classes,
                    foldable: Arc::new(folds),
                    contracts: Arc::new(contracts),
                    ..TextFacts::default()
                }
                .caught_up(revision, buffer);
                let parsed = self.lang.text_facts.entry(path.clone()).or_default();
                (parsed.implemented_methods, parsed.foldable) =
                    (fresh.implemented_methods, fresh.foldable);
                (parsed.contracts, parsed.classes) = (fresh.contracts, fresh.classes);
                (parsed.plain, parsed.plain_at) = (Some(Arc::new(colors)), revision);
                self.follow_text(index);
                self.resolve(&path);
                if index == self.tabs.active() {
                    self.redraw();
                }
            }
            Err(error) => self.fail(error),
        }
    }

    /// Семантические токены файла `file` с номером текста `revision` пришли от сервера.
    pub(crate) fn tokens_arrived(
        &mut self,
        file: PathBuf,
        revision: u64,
        tokens: Vec<crate::lang::semantic_tokens::Token>,
    ) {
        let Some(index) =
            (self.tabs.index_of(&file)).filter(|&index| self.language(index).is_some())
        else {
            return;
        };
        let lines = self.tabs[index].buffer().line_count();
        self.lang.text_facts.entry(file.clone()).or_default().tokens = Some(Tokens {
            revision,
            lines,
            tokens: tokens.into(),
        });
        self.follow_text(index);
        if index == self.tabs.active() {
            self.redraw();
        }
    }
}

/// Семантические токены сервера и текст, к которому они относятся: его номер и число строк.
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

/// Знак у метода с родителем или наследниками: строка и имя метода, куда ведёт щелчок -
/// методы родителей (`up`) или наследников.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MethodMark {
    pub(crate) line: usize,
    pub(crate) name: String,
    pub(crate) up: bool,
    pub(crate) targets: Vec<(PathBuf, pepe_core::Cursor)>,
}

/// Что известно о тексте файла вкладки из подсветки, сервера и git.
#[derive(Default)]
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
    /// Методы классов с родителем: интерфейсом или классом из `extends`.
    pub(crate) implemented_methods: ImplementedMethods,
    /// Классы файла с их методами: у переопределённых наследниками - знак.
    pub(crate) classes: Classes,
    /// Знаки у методов с родителем или наследниками, по порядку строк.
    pub(crate) method_marks: Vec<MethodMark>,
    /// Вид этих знаков для отрисовки: считается вместе с ними, а не на каждом кадре.
    pub(crate) method_signs: Arc<Vec<crate::paint::MethodSign>>,
    /// Готовое для предпросмотра справа (Markdown, таблица, SVG), разобранное в фоне.
    pub(crate) preview: Option<crate::viewers::preview::Preview>,
    /// Номер текста, разбор которого для предпросмотра уже спрошен.
    pub(crate) preview_asked: Option<u64>,
    /// Масштаб картинки SVG в предпросмотре; `None` - вписана целиком.
    pub(crate) zoom: Option<crate::paint::Zoom>,
    /// Строки, изменённые от ревизии просмотра, по сведениям git.
    pub(crate) changes: Arc<Vec<usize>>,
    /// Кто менял каждую строку, по сведениям git; `None` - не спрашивали.
    pub(crate) blame: Option<Arc<crate::vcs::git::Blames>>,
    /// Номер последнего вопроса git о строках файла: ответы на прежние отбрасываются.
    pub(crate) blame_asked: u64,
    /// Номер текста, о строках которого спрошен git.
    pub(crate) blame_text: u64,
    /// Номер текста, к которому относятся строки свёрток, знаков интерфейсов, изменённых строк
    /// и авторов; `None` - текста ещё не было.
    pub(crate) marks_at: Option<u64>,
    /// Докблоки файла чужой библиотеки и их вид.
    pub(crate) docs: crate::lang::docs::Docs,
    /// Подсказки в коде от сервера.
    pub(crate) inlays: crate::lang::inlays::Inlays,
}

impl TextFacts {
    /// Снимает всё, что получено разбором текста и ответами сервера о нём: цвета, токены,
    /// свёртки и знаки интерфейсов. `true` - что-то было.
    pub(crate) fn forget_syntax(&mut self) -> bool {
        let had = self.plain.is_some()
            || !self.foldable.is_empty()
            || !self.contracts.is_empty()
            || !self.method_signs.is_empty();
        (self.plain, self.tokens) = (None, None);
        (self.foldable, self.contracts) = Default::default();
        (self.implemented_methods, self.classes) = Default::default();
        (self.method_marks, self.method_signs) = Default::default();

        had
    }

    /// Цвета, токены и отметки строк едут вслед за правками текста `buffer`, сделанными после
    /// их текста, до ответа о нём: строки ниже правки - вместе с ней, текст по краям правки -
    /// с ним, у вставленного цвета и отметок нет. Неизвестные буферу правки оставляют их как
    /// есть. Возвращает правки, по которым сдвинуты отметки строк.
    pub(crate) fn follow(&mut self, buffer: &pepe_core::Buffer) -> Vec<pepe_core::Change> {
        let revision = buffer.revision();
        if let Some(plain) = self.plain.as_mut().filter(|_| self.plain_at != revision)
            && let Some(changes) = buffer.changes_since(self.plain_at)
        {
            *plain = Arc::new(changes.fold(Vec::clone(plain), |colors, change| {
                shift_colors(&colors, change)
            }));
            self.plain_at = revision;
        }
        if let Some(tokens) = self
            .tokens
            .as_mut()
            .filter(|known| known.revision != revision)
            && let Some(changes) = buffer.changes_since(tokens.revision)
        {
            let shifted = changes.fold(tokens.tokens.to_vec(), |tokens, change| {
                tokens
                    .iter()
                    .filter_map(|&token| shift_token(token, change))
                    .collect()
            });
            (tokens.tokens, tokens.revision) = (shifted.into(), revision);
            tokens.lines = buffer.line_count();
        }
        let moves = match self.marks_at.replace(revision) {
            Some(at) => (buffer.changes_since(at).into_iter().flatten().copied()).collect(),
            None => Vec::new(),
        };
        self.shift_marks(&moves, buffer.line_count());

        moves
    }

    /// Отметки строк `self`, найденные для текста с номером `revision`, сдвинутые до нынешнего
    /// текста `buffer`.
    pub(crate) fn caught_up(mut self, revision: u64, buffer: &pepe_core::Buffer) -> Self {
        self.marks_at = Some(revision);
        self.follow(buffer);

        self
    }

    /// Отметки строк после правок `moves`; `lines` - число строк после них.
    fn shift_marks(&mut self, moves: &[pepe_core::Change], lines: usize) {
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
        self.implemented_methods.retain_mut(|heir| {
            match (place(heir.method), place(heir.interface)) {
                (Some(method), Some(interface)) => {
                    (heir.method, heir.interface) = (method, interface);
                    true
                }
                _ => false,
            }
        });
        self.classes.retain_mut(|class| {
            (class.methods).retain_mut(|(_, at)| place(*at).map(|moved| *at = moved).is_some());

            place(class.at).map(|moved| class.at = moved).is_some()
        });
        self.method_marks
            .retain_mut(|mark| line(mark.line).map(|at| mark.line = at).is_some());
        let signs = self.method_signs.iter().filter_map(|sign| {
            let line = line(sign.line)?;

            Some(crate::paint::MethodSign {
                line,
                ..sign.clone()
            })
        });
        let mut signs: Vec<_> = signs.collect();
        signs.dedup_by_key(|sign| sign.line);
        self.method_signs = Arc::new(signs);
        self.inlays.list.retain_mut(|inlay| {
            let ((line, column), kept) =
                moved((inlay.at.line, inlay.at.column), moves, |at| at.chars);
            inlay.at = pepe_core::Cursor { line, column };

            kept
        });
        let mut changes: Vec<usize> = (self.changes.iter()).filter_map(|&at| line(at)).collect();
        changes.dedup();
        self.changes = Arc::new(changes);
        if let Some(blame) = self.blame.as_mut().filter(|blame| !blame.is_empty()) {
            let mut moved = vec![None; lines];
            for (at, author) in blame.iter().enumerate() {
                if let Some(slot) = line(at).and_then(|at| moved.get_mut(at))
                    && slot.is_none()
                {
                    slot.clone_from(author);
                }
            }
            *blame = Arc::new(moved);
        }
    }
}

/// Строка `line` после правок `moves`: до начала правки - на месте, после её конца - вслед за
/// ним; `None` - начало строки заменено.
fn moved_line(line: usize, moves: &[pepe_core::Change]) -> Option<usize> {
    moves.iter().try_fold(line, |line, change| {
        let (start, old_end, new_end) = (change.start, change.old_end, change.new_end);
        if line < start.line || (line == start.line && start.chars > 0) {
            Some(line)
        } else if line > old_end.line {
            Some(line - old_end.line + new_end.line)
        } else {
            (line == old_end.line).then_some(new_end.line)
        }
    })
}

/// Место `at` (строка и столбец в единицах `unit`) после правок `moves`: до начала правки - на
/// месте, с её конца - вслед за ним, внутри неё - в конце вставленного. `false` - место было
/// внутри заменённого текста.
pub(crate) fn moved(
    at: (usize, usize),
    moves: &[pepe_core::Change],
    unit: fn(&pepe_core::Spot) -> usize,
) -> ((usize, usize), bool) {
    moves
        .iter()
        .fold((at, true), |((line, column), kept), change| {
            let (start, old_end, new_end) = (change.start, change.old_end, change.new_end);
            if (line, column) < (start.line, unit(&start)) {
                ((line, column), kept)
            } else if (line, column) < (old_end.line, unit(&old_end)) {
                ((new_end.line, unit(&new_end)), false)
            } else if line == old_end.line {
                let column = (column - unit(&old_end)).saturating_add(unit(&new_end));

                ((new_end.line, column), kept)
            } else {
                ((line - old_end.line + new_end.line, column), kept)
            }
        })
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

    #[test]
    fn large_file_gets_a_note_instead_of_a_preview() {
        let text = "слово ".repeat(crate::viewers::preview::LIMIT / 10);
        let (mut app, _events) = crate::app::tests::with_tab("large.md", &text);
        app.viewers.set_preview(true);
        app.ask_preview();
        let path = app.tabs[0].buffer().path();
        assert!(app.lang.text_facts[path].preview.is_some() && !app.viewers.preview_started());
    }

    #[test]
    fn forgotten_syntax_leaves_no_signs_and_no_colors() {
        let (mut app, _events) = crate::app::tests::with_tab("forget.php", "<?php\n");
        let path = app.tabs[0].buffer().path().to_owned();
        let known = app.lang.text_facts.entry(path.clone()).or_default();
        known.plain = Some(Arc::new(vec![Arc::from([])]));
        known.foldable = Arc::new(vec![(0, 1)]);
        known.method_signs = Arc::new(vec![crate::paint::MethodSign {
            line: 0,
            up: true,
            inherited: true,
            tip: "".into(),
        }]);
        known.changes = Arc::new(vec![1]);
        assert!(known.forget_syntax() && !known.forget_syntax());
        let decor = app.decor(&app.tabs[0]);
        assert!(
            decor.foldable.is_empty()
                && decor.contracts.is_empty()
                && decor.method_signs.is_empty()
        );
        assert!(decor.tints.is_none() && !app.lang.text_facts[&path].changes.is_empty());
    }

    #[test]
    fn colors_below_an_edit_that_moves_lines_follow_their_text() {
        let (mut app, _events) = crate::app::tests::with_tab("follow.php", "<?php\n$a;\n$b;\n");
        let path = app.tabs[0].buffer().path().to_owned();
        let class = |line: usize| syntax::Class(line as u8);
        let buffer = app.tabs[0].buffer();
        let known = app.lang.text_facts.entry(path).or_default();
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
            let decor = app.decor(&app.tabs[0]);
            let tint = decor.tints.unwrap()[line].first().map(|span| span.2);
            let tokens = decor.tokens.expect("токены сдвинуты, а не сняты");
            let token = tokens.iter().find(|token| token.line == line);

            (tint, token.map(|token| token.class))
        };
        let apply = |app: &mut App, command| {
            app.tabs[0].apply(command);
            app.text_changed(0);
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
        let path = app.tabs[0].buffer().path().to_owned();
        let at = |line, column| syntax::Place { line, column };
        let blame = Arc::new(crate::vcs::git::Blame {
            author: "А".into(),
            time: 0,
            summary: String::new(),
            label: "А".into(),
        });
        let old = app.tabs[0].buffer().revision();
        let known = app.lang.text_facts.entry(path.clone()).or_default();
        known.marks_at = Some(old);
        known.foldable = Arc::new(vec![(2, 4)]);
        known.contracts = Arc::new(vec![at(1, 10), at(3, 13)]);
        known.implemented_methods = vec![syntax::ImplementedMethod {
            method: at(3, 13),
            method_name: "a".into(),
            interface: at(1, 10),
            interface_name: "A".into(),
            extends: false,
        }];
        known.classes = vec![syntax::ClassMethods {
            name: "B".into(),
            at: at(1, 6),
            methods: vec![("a".into(), at(3, 13))],
        }];
        known.method_marks = vec![MethodMark {
            line: 3,
            name: "a".into(),
            up: true,
            targets: vec![(path.clone(), pepe_core::Cursor { line: 0, column: 0 })],
        }];
        known.method_signs = Arc::new(vec![crate::paint::MethodSign {
            line: 3,
            up: true,
            inherited: false,
            tip: "".into(),
        }]);
        known.changes = Arc::new(vec![3]);
        known.blame = Some(Arc::new(vec![None, None, None, Some(blame), None]));
        let noted = || vec![crate::lang::problems::Problem::noted("x", 3, 4, "м")];
        app.lang.checks.checked.insert(path.clone(), noted());
        let served = [(path.clone(), noted())].into_iter().collect();
        app.lang.problems.served.insert(1, served);
        app.remap_problems(&path);
        app.review.set_blaming(true);
        app.tabs[0].apply(pepe_core::Command::Place {
            cursor: pepe_core::Cursor { line: 0, column: 5 },
            select: false,
        });
        app.tabs[0].apply(pepe_core::Command::NewLine);
        app.text_changed(0);

        let decor = app.decor(&app.tabs[0]);
        assert_eq!(*decor.foldable, [(3, 5)]);
        assert_eq!(*decor.contracts, [at(2, 10), at(4, 13)]);
        let signs: Vec<usize> = decor.method_signs.iter().map(|sign| sign.line).collect();
        assert_eq!((signs, &*decor.changed), (vec![4], &vec![4]));
        let known = &app.lang.text_facts[&path];
        assert_eq!(
            (
                known.implemented_methods[0].method,
                known.implemented_methods[0].interface
            ),
            (at(4, 13), at(2, 10))
        );
        assert_eq!(known.method_marks[0].line, 4);
        let class = &known.classes[0];
        assert_eq!((class.at, class.methods[0].1), (at(2, 6), at(4, 13)));
        let authors = crate::lang::git_facts::authors(&app.review, &app.tabs, &app.lang)
            .expect("авторы сдвинуты, а не сняты");
        assert!(authors[4].is_some() && authors[3].is_none() && authors.len() == 7);
        let (underlines, starts) = &app.lang.problems.underlined[&path];
        assert!(underlines.iter().all(|line| line.0 == 4) && underlines.len() == 2);
        assert!(starts.iter().all(|start| start.line == 4) && !starts.is_empty());

        let parsed = syntax::ParseResult {
            colors: Vec::new(),
            folds: vec![(2, 4)],
            contracts: vec![at(1, 10)],
            implemented_methods: Vec::new(),
            classes: Vec::new(),
        };
        app.colored(path.clone(), old, Ok(parsed));
        let known = &app.lang.text_facts[&path];
        assert_eq!(
            (&*known.foldable, &*known.contracts),
            (&vec![(3, 5)], &vec![at(2, 10)])
        );
    }

    #[test]
    fn tokens_of_an_older_text_stay_while_the_line_count_holds() {
        let (mut app, _events) = crate::app::tests::with_tab("tokens.php", "<?php\n$a;\n");
        let path = app.tabs[0].buffer().path().to_owned();
        let known = app.lang.text_facts.entry(path).or_default();
        known.plain = Some(Arc::new(vec![Arc::from([]); 3]));
        let buffer = app.tabs[0].buffer();
        known.tokens = Some(Tokens {
            revision: buffer.revision(),
            lines: buffer.line_count(),
            tokens: Arc::from([]),
        });
        let tokens = |app: &App| app.decor(&app.tabs[0]).tokens.is_some();
        assert!(tokens(&app));
        app.tabs[0].apply(pepe_core::Command::Type("b".into()));
        assert!(tokens(&app));
        app.tabs[0].apply(pepe_core::Command::Insert("\n".into()));
        assert!(!tokens(&app));
    }
}
