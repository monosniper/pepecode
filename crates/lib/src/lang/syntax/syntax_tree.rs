//! Разбор текста с деревьями всех его языков. Из прежнего разбора и правок получается разбор
//! правленого текста: деревья и цвета считаются заново только там, где они изменились.

use std::{cmp::Reverse, ops::Range, sync::Arc};

use pepe_core::{ByteChange, Snapshot};
use tree_sitter::{InputEdit, Node, Point, QueryCursor, StreamingIterator, Tree};

use super::{
    FileHighlight, Grammar, Grammars, HighlightKind, InjectionKind, Language, LanguageChain,
    ParseResult,
    byte_edits::{ByteEdits, clip, differences, merge_ranges, touches},
    custom_parsers::{TwigInsert, paint_twig_insert, twig_inserts},
    declarations::declarations,
    parse_without_grammar, spans,
    structure::{Block, LineStarts, find_blocks, find_interface_names, visible_folds},
};
use crate::{
    hints::breadcrumbs::Symbol, infra::failure::Failure, lang::languages::CustomParser,
    text::Phrase,
};

/// Разобранный текст с деревьями: от него считается следующий разбор.
pub struct SyntaxTree {
    text: Snapshot,
    has_lone_returns: bool,
    document: Arc<Document>,
}

/// Дерево текста крупнее этого освобождает фоновый поток: на каждый мегабайт текста уходят
/// миллисекунды, а последним деревом мог владеть поток окна.
const MAX_QUICKLY_DROPPED_SIZE: usize = 256 << 10;

impl Drop for SyntaxTree {
    fn drop(&mut self) {
        if self.text.len_bytes() > MAX_QUICKLY_DROPPED_SIZE {
            let document = Arc::clone(&self.document);
            crate::infra::panics::spawn("освобождение дерева", move || {
                drop(document)
            });
        }
    }
}

impl SyntaxTree {
    /// Объявления текста по порядку, у шаблона - языка результата; вложенные языки в них не входят.
    /// Обходит всё дерево: вызывать не из потока окна.
    pub fn declarations(&self) -> Vec<Symbol> {
        let text = self.text.text();
        let lines = LineStarts::new(text.as_bytes());
        let layer = (self.document.layers.iter()).max_by_key(|layer| layer.key.chain_index);

        layer.map_or(Vec::new(), |layer| {
            declarations(&layer.tree, text.as_bytes(), &lines)
        })
    }

    /// Номер разобранного текста.
    pub fn revision(&self) -> u64 {
        self.text.revision()
    }
}

/// Печатает номер текста; деревья не печатаются.
impl std::fmt::Debug for SyntaxTree {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("SyntaxTree")
            .field("revision", &self.revision())
            .finish_non_exhaustive()
    }
}

/// Прежний разбор текста и правки, сделанные после него.
#[derive(Clone, Debug)]
pub struct PreviousParse {
    pub syntax_tree: Arc<SyntaxTree>,
    pub changes: Vec<ByteChange>,
}

struct Document {
    languages: LanguageChain,
    /// В порядке раскраски: внешний язык файла, затем те, что внутри него.
    layers: Vec<Layer>,
    twig_inserts: Vec<TwigInsert>,
    colors: FileHighlight,
    /// Начала имён интерфейсов и их методов в байтах.
    interface_names: Vec<usize>,
}

/// Какой это слой. Один язык бывает и языком результата, и кодом шаблона: `Gemfile.erb`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LayerKey {
    language: Language,
    /// Номер языка в `LanguageChain`; `None` - язык, вложенный по правилам другого.
    chain_index: Option<usize>,
}

/// Дерево разбора одного из языков текста. Все участки языка разбираются вместе, как один текст,
/// из которого вырезано остальное.
struct Layer {
    key: LayerKey,
    tree: Tree,
    /// Участки текста на языке слоя; у внешнего языка файла их нет: его весь текст.
    ranges: Vec<Range<usize>>,
    /// Что в слое можно свернуть.
    blocks: Vec<Block>,
}

/// Захват запроса подсветки. Порядок - порядок раскраски: внешние узлы раньше вложенных, а у
/// одного узла первым идёт захват, записанный в запросе последним: запросы грамматик ставят общие
/// правила выше частных.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Capture {
    start: usize,
    end: Reverse<usize>,
    pattern: Reverse<usize>,
    kind: u8,
}

impl Capture {
    fn range(&self) -> Range<usize> {
        self.start..self.end.0
    }
}

/// Классы цвета байтов участка, который красится заново.
pub(super) struct Canvas {
    start: usize,
    classes: Vec<Option<HighlightKind>>,
}

impl Canvas {
    pub fn new(range: &Range<usize>) -> Self {
        Canvas {
            start: range.start,
            classes: vec![None; range.len()],
        }
    }

    /// Красит байты `range`; часть вне участка отбрасывается.
    pub fn fill(&mut self, range: Range<usize>, class: Option<HighlightKind>) {
        let index = |byte: usize| byte.saturating_sub(self.start).min(self.classes.len());
        let indexes = index(range.start)..index(range.end);
        self.classes[indexes].fill(class);
    }

    /// Классы байтов `range`, лежащих в участке.
    pub fn classes(&self, range: Range<usize>) -> &[Option<HighlightKind>] {
        &self.classes[range.start - self.start..range.end - self.start]
    }
}

/// Разбирает снимок текста на языках `languages`. С `previous` считается только изменённое.
pub fn parse_snapshot(
    grammars: &mut Grammars,
    languages: &LanguageChain,
    snapshot: &Snapshot,
    previous: Option<&PreviousParse>,
) -> Result<ParseResult, Failure> {
    let text = snapshot.text();
    if let Some(result) = parse_without_grammar(languages.main(), text.as_bytes()) {
        return Ok(result);
    }
    let lines = LineStarts::new(text.as_bytes());
    // tree-sitter делит строки только по `\n`: с одиночным `\r` номера строк в его правках были бы
    // чужими.
    let previous = previous.filter(|previous| {
        let tree = &previous.syntax_tree;

        tree.document.languages == *languages && !tree.has_lone_returns && !lines.has_lone_returns
    });
    let document = parse_document(grammars, languages, (text.as_bytes(), &lines), previous)?;
    let result = document.result(text.as_bytes(), &lines);

    Ok(ParseResult {
        syntax_tree: Some(Arc::new(SyntaxTree {
            text: snapshot.clone(),
            has_lone_returns: lines.has_lone_returns,
            document: Arc::new(document),
        })),
        ..result
    })
}

/// Разбирает текст целиком и деревьев не оставляет.
pub(super) fn parse_whole(
    grammars: &mut Grammars,
    languages: &LanguageChain,
    text: &[u8],
) -> Result<ParseResult, Failure> {
    let lines = LineStarts::new(text);
    let document = parse_document(grammars, languages, (text, &lines), None)?;

    Ok(document.result(text, &lines))
}

fn parse_document(
    grammars: &mut Grammars,
    languages: &LanguageChain,
    (text, lines): (&[u8], &LineStarts),
    previous: Option<&PreviousParse>,
) -> Result<Document, Failure> {
    let previous = previous.map(|previous| Previous {
        document: &previous.syntax_tree.document,
        text: &previous.syntax_tree.text,
        edits: ByteEdits::new(&previous.changes),
    });
    let mut parse = Parse {
        text,
        lines,
        previous,
        recolored_ranges: Vec::new(),
    };
    let mut layers: Vec<Layer> = Vec::new();
    let mut interface_names = Vec::new();
    let main_key = LayerKey {
        language: languages.main(),
        chain_index: Some(0),
    };
    match parse.layer(grammars, main_key, Vec::new())? {
        None => parse.recolored_ranges.push(0..text.len()),
        Some(main) => {
            interface_names = parse.interface_names(&main);
            layers.push(main.layer);
            let mut changes = Vec::from([main.changed_ranges]);
            // Вложенный язык сам может содержать другие. Каждый встречается в тексте одним слоем.
            let mut outer = 0;
            while outer < layers.len() {
                for (key, kind) in inner_layers(layers[outer].key, languages) {
                    if layers.iter().any(|layer| layer.key == key) {
                        continue;
                    }
                    let ranges =
                        parse.inner_ranges(grammars, &layers[outer], &changes[outer], (key, kind));
                    if let Some(inner) = parse.inner_layer(grammars, key, ranges) {
                        layers.push(inner.layer);
                        changes.push(inner.changed_ranges);
                    }
                }
                outer += 1;
            }
        }
    }
    parse.recolor_vanished_layers(&layers);
    let twig_inserts = match languages.main().custom_parser() {
        Some(CustomParser::Twig) => parse.twig_inserts(),
        _ => Vec::new(),
    };
    let colors = parse.colors(grammars, &layers, &twig_inserts);

    Ok(Document {
        languages: languages.clone(),
        layers,
        twig_inserts,
        colors,
        interface_names,
    })
}

/// Слои, которые могут лежать внутри слоя `outer`, и какие правила их находят: вложенные языки и,
/// если это шаблон, следующий язык текста.
fn inner_layers(
    outer: LayerKey,
    languages: &LanguageChain,
) -> impl Iterator<Item = (LayerKey, InjectionKind)> {
    let nested = outer.language.nested().map(|language| {
        let key = LayerKey {
            language,
            chain_index: None,
        };

        (key, InjectionKind::Language(language))
    });
    let next_index = outer.chain_index.map(|index| index + 1);
    let next = next_index.and_then(|index| {
        let key = LayerKey {
            language: languages.get(index)?,
            chain_index: Some(index),
        };

        Some((key, InjectionKind::TemplateText))
    });

    nested.chain(next)
}

impl Document {
    fn result(&self, text: &[u8], lines: &LineStarts) -> ParseResult {
        let blocks = self.layers.iter().flat_map(|layer| &layer.blocks);

        ParseResult {
            colors: self.colors.clone(),
            folds: visible_folds(blocks, lines),
            interface_names: (self.interface_names.iter())
                .map(|&byte| lines.position(text, byte))
                .collect(),
            syntax_tree: None,
        }
    }
}

/// Прежний документ, его текст и правки после него.
struct Previous<'a> {
    document: &'a Document,
    text: &'a Snapshot,
    edits: ByteEdits,
}

impl Previous<'_> {
    fn layer(&self, key: LayerKey) -> Option<&Layer> {
        let mut layers = self.document.layers.iter();

        layers.find(|layer| layer.key == key)
    }

    /// Прежние участки `ranges` на своих местах в нынешнем тексте без тех, что задеты участками
    /// `changed_ranges`.
    fn kept_ranges(
        &self,
        ranges: impl IntoIterator<Item = Range<usize>>,
        changed_ranges: &[Range<usize>],
    ) -> Vec<Range<usize>> {
        (ranges.into_iter())
            .filter_map(|range| self.kept_range(range, changed_ranges))
            .collect()
    }

    /// Прежний участок на своём месте в нынешнем тексте; `None` - его задел один из
    /// `changed_ranges`.
    fn kept_range(
        &self,
        range: Range<usize>,
        changed_ranges: &[Range<usize>],
    ) -> Option<Range<usize>> {
        let (range, is_kept) = self.edits.to_new(range);

        (is_kept && !touches(changed_ranges, &range)).then_some(range)
    }
}

/// Слой нынешнего текста и участки, где его дерево не такое, как прежде.
struct ParsedLayer {
    layer: Layer,
    changed_ranges: Vec<Range<usize>>,
}

/// Идущий разбор.
struct Parse<'a> {
    text: &'a [u8],
    lines: &'a LineStarts,
    previous: Option<Previous<'a>>,
    /// Участки, цвета которых считаются заново.
    recolored_ranges: Vec<Range<usize>>,
}

impl Parse<'_> {
    /// Разбирает участки `ranges` на языке слоя `key`; пустые `ranges` - весь текст. `None` -
    /// грамматики нет; ошибка о ней возвращается один раз.
    fn layer(
        &mut self,
        grammars: &mut Grammars,
        key: LayerKey,
        ranges: Vec<Range<usize>>,
    ) -> Result<Option<ParsedLayer>, Failure> {
        let language = key.language;
        let is_first_use = !grammars.contains_key(&language);
        let grammar = match (grammars.entry(language)).or_insert_with(|| Grammar::new(language)) {
            Ok(grammar) => grammar,
            Err(error) if is_first_use => {
                let highlighting = Phrase::HighlightFailed(language.title().into());

                return Err(error.clone().of(highlighting));
            }
            Err(_) => return Ok(None),
        };
        let old_layer = (self.previous.as_ref())
            .and_then(|previous| Some((previous, previous.layer(key)?)))
            .filter(|(_, layer)| grammar.is_grammar_of(&layer.tree));
        let old_tree = old_layer.map(|(previous, layer)| self.edited_tree(previous, layer));
        // Соседние куски - одно место для tree-sitter: где между ними граница, языку не важно.
        let included_ranges: Vec<_> = (merge_ranges(ranges.clone()).into_iter())
            .map(|range| self.lines.tree_range(range))
            .collect();
        // С прежним деревом, где участки вложенного языка были другими, tree-sitter находит ошибки в
        // верном тексте.
        let has_same_ranges =
            |tree: &&Tree| ranges.is_empty() || tree.included_ranges() == included_ranges;
        let reused_tree = old_tree.as_ref().filter(has_same_ranges);
        let Some(tree) = grammar.parse(self.text, &included_ranges, reused_tree) else {
            return Ok(None);
        };
        let (Some((previous, old_layer)), Some(old_tree)) = (old_layer, old_tree) else {
            let full_range = 0..self.text.len();
            match ranges.is_empty() {
                true => self.recolored_ranges.push(full_range.clone()),
                false => self.recolored_ranges.extend(ranges.iter().cloned()),
            }
            let changed_ranges = Vec::from([full_range]);
            let layer = Layer {
                key,
                blocks: find_blocks(&tree, language, self.lines, &changed_ranges),
                tree,
                ranges,
            };

            return Ok(Some(ParsedLayer {
                layer,
                changed_ranges,
            }));
        };
        let tree_changes = old_tree
            .changed_ranges(&tree)
            .map(|range| range.start_byte..range.end_byte);
        // Узел, в который вошло прежде вырезанное, tree-sitter изменённым не считает, если вид узла
        // прежний.
        let bytes_of = |ranges: &[tree_sitter::Range]| {
            (ranges.iter().map(|range| range.start_byte..range.end_byte)).collect::<Vec<_>>()
        };
        let range_changes = match ranges.is_empty() {
            true => Vec::new(),
            false => differences(
                &bytes_of(&old_tree.included_ranges()),
                &bytes_of(&included_ranges),
            ),
        };
        // Соседний байт с каждой стороны: от удалённого узла не остаётся ни одного своего.
        let changed_ranges: Vec<Range<usize>> =
            (previous.edits.iter().map(|edit| edit.new.clone()))
                .chain(tree_changes)
                .chain(range_changes)
                .map(|range| range.start.saturating_sub(1)..(range.end + 1).min(self.text.len()))
                .collect();
        let changed_ranges = merge_ranges(changed_ranges);
        let new_captures = grammar.captures(&tree, &changed_ranges, self.text);
        let old_ranges: Vec<_> = (changed_ranges.iter())
            .map(|range| previous.edits.to_old(range.clone()))
            .map(|range| range.start..range.end.min(previous.text.len_bytes()))
            .collect();
        let old_captures = grammar.captures(&old_layer.tree, &old_ranges, previous.text);
        let mut recolored_ranges = changed_ranges.clone();
        recolored_ranges.extend(changed_captures(
            &old_captures,
            &new_captures,
            &previous.edits,
        ));
        let mut blocks = find_blocks(&tree, language, self.lines, &changed_ranges);
        blocks.extend(old_layer.blocks.iter().filter_map(|block| {
            let bytes = previous.kept_range(block.bytes.clone(), &changed_ranges)?;

            Some(Block {
                bytes,
                ..block.clone()
            })
        }));
        self.recolored_ranges.extend(recolored_ranges);
        let layer = Layer {
            key,
            tree,
            ranges,
            blocks,
        };

        Ok(Some(ParsedLayer {
            layer,
            changed_ranges,
        }))
    }

    /// Прежнее дерево слоя со сдвинутыми правками местами узлов.
    fn edited_tree(&self, previous: &Previous, layer: &Layer) -> Tree {
        let point = |byte: usize| {
            let (row, column) = previous.text.line_of_byte(byte);

            Point { row, column }
        };
        let mut tree = layer.tree.clone();
        // С конца: правка не сдвигает места тех, что до неё.
        for edit in previous.edits.iter().rev() {
            let start_position = point(edit.old.start);
            let (new_start, new_end) = (
                self.lines.point(edit.new.start),
                self.lines.point(edit.new.end),
            );
            let added_rows = new_end.row - new_start.row;
            tree.edit(&InputEdit {
                start_byte: edit.old.start,
                old_end_byte: edit.old.end,
                new_end_byte: edit.old.start + edit.new.len(),
                start_position,
                old_end_position: point(edit.old.end),
                new_end_position: Point {
                    row: start_position.row + added_rows,
                    column: match added_rows {
                        0 => start_position.column + edit.new.len(),
                        _ => new_end.column,
                    },
                },
            });
        }

        tree
    }

    /// Разбирает внутренний слой. Если его не удалось разобрать, текст остаётся как есть.
    fn inner_layer(
        &mut self,
        grammars: &mut Grammars,
        key: LayerKey,
        ranges: Vec<Range<usize>>,
    ) -> Option<ParsedLayer> {
        if ranges.is_empty() {
            return None;
        }

        self.layer(grammars, key, ranges).ok().flatten()
    }

    /// Участки слоя `key` внутри слоя `outer`: прежние и найденные в изменённом.
    fn inner_ranges(
        &self,
        grammars: &Grammars,
        outer: &Layer,
        changed_ranges: &[Range<usize>],
        (key, kind): (LayerKey, InjectionKind),
    ) -> Vec<Range<usize>> {
        let mut ranges = match grammars.get(&outer.key.language) {
            Some(Ok(grammar)) => {
                grammar.injected_ranges(&outer.tree, kind, changed_ranges, self.text)
            }
            _ => Vec::new(),
        };
        if let Some(previous) = &self.previous {
            let old_ranges = previous.layer(key).map(|layer| layer.ranges.clone());
            ranges.extend(previous.kept_ranges(old_ranges.unwrap_or_default(), changed_ranges));
        }
        // Узел слоя, у которого свои участки, накрывает и вырезанное между ними.
        if !outer.ranges.is_empty() {
            ranges = (ranges.into_iter())
                .flat_map(|range| clip(range, &outer.ranges))
                .collect();
        }

        unique_ranges(ranges)
    }

    /// Места имён интерфейсов: прежние и найденные в изменённом.
    fn interface_names(&self, parsed: &ParsedLayer) -> Vec<usize> {
        let node_kinds = parsed.layer.key.language.node_kinds();
        if node_kinds.interfaces.is_empty() {
            return Vec::new();
        }
        let (mut names, contracts) =
            find_interface_names(&parsed.layer.tree, node_kinds, &parsed.changed_ranges);
        if let Some(previous) = &self.previous {
            let changed_ranges = merge_ranges([parsed.changed_ranges.clone(), contracts].concat());
            let old_names = previous.document.interface_names.iter();
            let kept_names =
                previous.kept_ranges(old_names.map(|&byte| byte..byte + 1), &changed_ranges);
            names.extend(kept_names.into_iter().map(|range| range.start));
        }
        names.sort_unstable();

        names
    }

    /// Текст прежних слоёв, которых больше нет, красится заново.
    fn recolor_vanished_layers(&mut self, layers: &[Layer]) {
        let Some(previous) = &self.previous else {
            return;
        };
        let has_layer = |key| layers.iter().any(|layer| layer.key == key);
        let old_layers = previous.document.layers.iter();
        for old_layer in old_layers.filter(|layer| !has_layer(layer.key)) {
            let old_ranges = old_layer.ranges.iter().cloned();
            self.recolored_ranges
                .extend(old_ranges.map(|range| previous.edits.to_new(range).0));
        }
    }

    /// Вставки Twig нынешнего текста. Появившиеся, исчезнувшие и задетые правкой красятся заново.
    fn twig_inserts(&mut self) -> Vec<TwigInsert> {
        let inserts = twig_inserts(self.text);
        let Some(previous) = &self.previous else {
            return inserts;
        };
        let edited_ranges: Vec<Range<usize>> =
            (previous.edits.iter().map(|edit| edit.new.clone())).collect();
        let shift = |insert: &TwigInsert| {
            let (range, is_kept) = previous.edits.to_new(insert.range.clone());

            (
                is_kept && !touches(&edited_ranges, &range),
                TwigInsert {
                    range,
                    ..insert.clone()
                },
            )
        };
        let old_inserts: Vec<_> = previous.document.twig_inserts.iter().map(shift).collect();
        let find_same = |insert: &TwigInsert| {
            let index = (old_inserts)
                .binary_search_by_key(&insert.range.start, |(_, old)| old.range.start)
                .ok()?;

            Some(&old_inserts[index]).filter(|(is_kept, old)| *is_kept && old == insert)
        };
        let new_ranges = inserts.iter().filter(|insert| find_same(insert).is_none());
        let has_same = |insert: &TwigInsert| {
            let index = inserts.binary_search_by_key(&insert.range.start, |it| it.range.start);

            index.is_ok_and(|index| inserts[index] == *insert)
        };
        let old_ranges = (old_inserts.iter())
            .filter(|(is_kept, insert)| !is_kept || !has_same(insert))
            .map(|(_, insert)| insert);
        let recolored_ranges: Vec<_> = (new_ranges.chain(old_ranges))
            .map(|insert| insert.range.clone())
            .collect();
        self.recolored_ranges.extend(recolored_ranges);

        inserts
    }

    /// Цвета строк: прежние, сдвинутые за правками, и посчитанные заново.
    fn colors(
        self,
        grammars: &Grammars,
        layers: &[Layer],
        twig_inserts: &[TwigInsert],
    ) -> FileHighlight {
        let line_count = self.lines.count();
        let mut colors = match &self.previous {
            Some(previous) => {
                let mut colors = previous.document.colors.clone();
                for edit in previous.edits.iter().rev() {
                    let old_line = |byte| previous.text.line_of_byte(byte).0;
                    let old_lines = old_line(edit.old.start)..old_line(edit.old.end) + 1;
                    let new_lines =
                        self.lines.line(edit.new.start)..self.lines.line(edit.new.end) + 1;
                    colors.replace(old_lines, new_lines.map(|_| Arc::from([])));
                }

                colors
            }
            None => FileHighlight::default(),
        };
        let recolored_lines = (self.recolored_ranges.iter())
            .map(|range| self.lines.line(range.start)..self.lines.line(range.end) + 1)
            .collect();
        for lines in merge_ranges(recolored_lines) {
            let lines = lines.start..lines.end.min(line_count);
            let bytes = self.lines.start(lines.start)..self.lines.end(self.text, lines.end - 1);
            let mut canvas = Canvas::new(&bytes);
            for layer in layers {
                if let Some(Ok(grammar)) = grammars.get(&layer.key.language) {
                    grammar.paint(layer, &bytes, self.text, &mut canvas);
                }
            }
            let first_insert = twig_inserts.partition_point(|it| it.range.end <= bytes.start);
            for insert in (twig_inserts[first_insert..].iter())
                .take_while(|insert| insert.range.start < bytes.end)
            {
                paint_twig_insert(self.text, insert, &mut canvas);
            }
            let line_colors = lines.clone().map(|line| {
                let bytes = self.lines.start(line)..self.lines.end(self.text, line);

                spans(canvas.classes(bytes)).into()
            });
            let old_lines = match self.previous {
                Some(_) => lines.clone(),
                None => 0..0,
            };
            colors.replace(old_lines, line_colors);
        }

        colors
    }
}

/// Захваты, которые есть только в прежнем или только в нынешнем разборе, - участки нынешнего
/// текста.
fn changed_captures(
    old_captures: &[Capture],
    new_captures: &[Capture],
    edits: &ByteEdits,
) -> Vec<Range<usize>> {
    let mut changed_ranges = Vec::new();
    let mut shifted_captures = Vec::new();
    for capture in old_captures {
        let (range, is_kept) = edits.to_new(capture.range());
        match is_kept {
            true => shifted_captures.push(Capture {
                start: range.start,
                end: Reverse(range.end),
                ..*capture
            }),
            false => changed_ranges.push(range),
        }
    }
    shifted_captures.sort_unstable();
    for (captures, others) in [
        (&shifted_captures[..], new_captures),
        (new_captures, &shifted_captures[..]),
    ] {
        changed_ranges.extend(
            (captures.iter())
                .filter(|capture| others.binary_search(capture).is_err())
                .map(Capture::range),
        );
    }

    changed_ranges
}

/// Текст, из которого запрос подсветки берёт содержимое узлов.
trait QueryText: Copy {
    fn chunks(self, range: Range<usize>) -> impl Iterator<Item = impl AsRef<[u8]>>;
}

impl QueryText for &[u8] {
    fn chunks(self, range: Range<usize>) -> impl Iterator<Item = impl AsRef<[u8]>> {
        std::iter::once(&self[range])
    }
}

impl QueryText for &Snapshot {
    fn chunks(self, range: Range<usize>) -> impl Iterator<Item = impl AsRef<[u8]>> {
        self.byte_chunks(range)
    }
}

impl Grammar {
    fn is_grammar_of(&self, tree: &Tree) -> bool {
        (self.parser.language()).is_some_and(|language| *language == *tree.language())
    }

    /// Дерево разбора текста. При непустом `ranges` разбираются только эти участки: так язык
    /// разбирается внутри другого. Части прежнего дерева `old_tree`, которых правки не коснулись,
    /// переходят в новое.
    fn parse(
        &mut self,
        text: &[u8],
        ranges: &[tree_sitter::Range],
        old_tree: Option<&Tree>,
    ) -> Option<Tree> {
        self.parser.set_included_ranges(ranges).ok()?;

        self.parser.parse(text, old_tree)
    }

    /// Захваты совпадений, задевших участки `ranges`, по порядку раскраски.
    fn captures(&self, tree: &Tree, ranges: &[Range<usize>], text: impl QueryText) -> Vec<Capture> {
        let mut found_captures = Vec::new();
        let mut cursor = QueryCursor::new();
        for range in ranges {
            cursor.set_byte_range(range.clone());
            let node_text = |node: Node| text.chunks(node.byte_range());
            // `QueryCursor::captures` отбросил бы захваты вне участка.
            let mut matches = cursor.matches(&self.query, tree.root_node(), node_text);
            while let Some(query_match) = matches.next() {
                for capture in query_match.captures() {
                    if let Some(kind) = self.classes[capture.index as usize] {
                        found_captures.push(Capture {
                            start: capture.node.start_byte(),
                            end: Reverse(capture.node.end_byte()),
                            pattern: Reverse(query_match.pattern_index),
                            kind: kind.0,
                        });
                    }
                }
            }
        }
        found_captures.sort();
        found_captures.dedup();

        found_captures
    }

    /// Участки, найденные правилами `kind` и задевшие участки `ranges`, по порядку.
    fn injected_ranges(
        &self,
        tree: &Tree,
        kind: InjectionKind,
        ranges: &[Range<usize>],
        text: &[u8],
    ) -> Vec<Range<usize>> {
        let Some(injections) = &self.injections else {
            return Vec::new();
        };
        let mut found_injections = Vec::new();
        let mut cursor = QueryCursor::new();
        for range in ranges {
            // Соприкосновения достаточно, а запрос ищет только пересечения.
            cursor.set_byte_range(range.start.saturating_sub(1)..range.end + 1);
            let mut matches = cursor.matches(&injections.query, tree.root_node(), text);
            while let Some(query_match) = matches.next() {
                if injections.kinds[query_match.pattern_index] != Some(kind) {
                    continue;
                }
                found_injections.extend(
                    (query_match.captures().iter())
                        .filter(|capture| capture.index == injections.content)
                        .map(|capture| capture.node.byte_range())
                        .filter(|bytes| !bytes.is_empty() && touches(ranges, bytes)),
                );
            }
        }

        unique_ranges(found_injections)
    }

    /// Красит участок `range`. Для одного узла берётся последний подходящий захват запроса,
    /// вложенный узел перекрашивает часть внешнего. Вырезанное между участками слоя не красится: узел
    /// языка результата накрывает и теги шаблона внутри него.
    fn paint(&self, layer: &Layer, range: &Range<usize>, text: &[u8], canvas: &mut Canvas) {
        let mut captures = self.captures(&layer.tree, std::slice::from_ref(range), text);
        captures.dedup_by_key(|capture| (capture.start, capture.end));
        for capture in captures {
            let class = Some(HighlightKind(capture.kind));
            if layer.ranges.is_empty() {
                canvas.fill(capture.range(), class);
                continue;
            }
            for part in clip(capture.range(), &layer.ranges) {
                canvas.fill(part, class);
            }
        }
    }
}

/// Участки `ranges` по порядку мест, каждый один раз.
fn unique_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_unstable_by_key(|range| (range.start, range.end));
    ranges.dedup();

    ranges
}

#[cfg(test)]
mod tests {
    use pepe_core::{Buffer, Command, Editor};

    use super::*;

    const RUST: &str = r#"use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Заметка
trait Shape {
    const SIDES: usize;
    fn area(&self) -> f64;
    fn name(&self) -> String { "shape".into() }
}

impl Shape for Circle {
    fn area(&self) -> f64 {
        let radius = self.radius * 2.5e3; // комментарий
        match radius { x if x > 1.0 => PI * x, _ => { return 0.0; } }
    }
}

#[derive(
    Clone,
    Debug,
)]
struct Circle;

fn main() {
    let text = r"a\n"; /* блок */
    println!("{text} {}", Vec::<u8>::new().len());
}
"#;
    const PHP: &str = r#"<html><body class="a">
<?php
use A\B;
use C\D;
interface Имя { public function go(): void; }
class A extends B { function b($x) { return $this->c(self::D, "x $x"); } }
?>
<p id='q'>текст <?= $a ?></p>
<script>const b = `x ${1 + c}`; function f() { return /re/g; }</script>
<style>p > a { color: red; /* к */ }</style>
<?php foreach ($a as $b): ?><i><?= Handler::class ?></i><?php endforeach; ?>
</body></html>
"#;
    const TWIG: &str = "{% extends 'a.twig' %}\n<p class=\"{{ a|upper }}\">{# к #}</p>\n\
        {% if items %}\n<script>let a = 1;</script>\n{% endif %}\n<b>{{ f(1.5) }}</b>\n";
    const TYPESCRIPT: &str = "import { a } from 'b';\nimport c from \"d\";\n\ninterface Shape {\n  \
        area(x: number): string;\n}\n\nclass A<T> implements Shape {\n  area(x) { return `a${x}`; }\n\
        }\nconst f = async (a?: string) => { await g(a ?? null); };\n";
    const JSON: &str =
        "{\n  \"a\": [1, true, null],\n  \"b\": {\"c\": \"d\\n\"},\n  \"e\": -1.5\n}\n";
    const PYTHON: &str = "import os\n\n@wrap\ndef f(a, b=1):\n    \"\"\"Док\"\"\"\n    if a:\n        \
        return f\"{b}\"\n    return [x for x in a]\n\nclass A(B):\n    c = None\n";

    /// ERB, внутри него шаблон Go, внутри него JSON.
    const JSON_TEMPLATE: &str = "// заметка\n<% if @on -%>\n{\"pools\": {\n  \"servers\": [\n    \
        {{- range service \"a@<%= @location -%>|passing\" }}\n    \"{{ .Node }}:5001\",\n    \
        {{ end }}\n    1\n  ],\n  \"<%= @name %>\": {{ if .a }}true{{ else }}null{{ end }}\n}}\n\
        <% end -%>\n";
    const HTML_TEMPLATE: &str = "<ul class=\"<%= @a %>\">\n<% @items.each do |item| %>\n  <li>\
        <%= item.name %></li>\n<% end %>\n</ul>\n<script>let a = \"<%= @b %>\", b = 1;</script>\n";
    const RUBY_TEMPLATE: &str = "class <%= @name %>\n  def go\n    \"<%= 1 + a %>\"\n  end\nend\n";
    const YAML_TEMPLATE: &str = "a:\n  {{- range $i, $b := .items }}\n  - name: {{ $b | quote }}\n    \
        n: 1\n  {{- end }}\nc: \"{{ .d }}\"\n";

    const NGINX: &str = "# к\nhttp {\n  upstream b {\n    server 10.0.0.1:80 weight=5; # к\n  }\n  \
        map $a $b { default 1; ~^x \"y $a\"; }\n  location ~* \\.php$ {\n    return 301 \
        https://$host/a;\n  }\n}\n";
    const NGINX_TEMPLATE: &str = "server {\n  listen <%= @port %>;\n  <% if @on -%>\n  location \
        /<%= @path %> {\n    expires 30d;\n  }\n  <% end -%>\n}\n";

    /// Что вставляется в текст в случайных правках.
    const INSERTED: [&str; 31] = [
        "x",
        "1",
        " ",
        "\n",
        "\"",
        "'",
        "(",
        ")",
        "{",
        "}",
        "<",
        ">",
        "/",
        "*/",
        "/*",
        "//",
        "#",
        "fn a() {}\n",
        "ё😀",
        "<?php ",
        "?>",
        "{{ a }}",
        "{%",
        "<script>",
        "</script>",
        ";\nuse a;\n",
        "<%",
        "%>",
        "<%= a %>",
        "}}",
        "{{ end }}",
    ];

    /// Повторяемые случайные числа.
    struct Random(u64);

    impl Random {
        fn number_below(&mut self, limit: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;

            (self.0 % limit as u64) as usize
        }
    }

    fn editor(text: &str) -> Editor {
        let directory = crate::infra::util::TempDir::new("syntax-tree");
        let path = directory.join("a");
        std::fs::write(&path, text).unwrap();

        Editor::new(Buffer::open(&path).unwrap())
    }

    fn bytes_since(editor: &Editor, revision: u64) -> Vec<ByteChange> {
        let changes = editor.buffer().changes_since(revision).unwrap();

        changes.map(|change| change.bytes).collect()
    }

    /// Тот же разбор, посчитанный по его деревьям целиком.
    fn recount(grammars: &Grammars, document: &Document, text: &[u8]) -> ParseResult {
        let (lines, full_range) = (LineStarts::new(text), 0..text.len());
        let parse = Parse {
            text,
            lines: &lines,
            previous: None,
            recolored_ranges: vec![full_range.clone()],
        };
        let layers = &document.layers;
        let twig_inserts = match document.languages.main() {
            Language::Twig => twig_inserts(text),
            _ => Vec::new(),
        };
        let node_kinds = layers[0].key.language.node_kinds();
        let interface_names = find_interface_names(
            &layers[0].tree,
            node_kinds,
            std::slice::from_ref(&full_range),
        )
        .0;
        let colors = parse.colors(grammars, layers, &twig_inserts);

        Document {
            languages: document.languages.clone(),
            layers: (layers.iter())
                .map(|layer| Layer {
                    key: layer.key,
                    tree: layer.tree.clone(),
                    ranges: layer.ranges.clone(),
                    blocks: find_blocks(
                        &layer.tree,
                        layer.key.language,
                        &lines,
                        std::slice::from_ref(&full_range),
                    ),
                })
                .collect(),
            twig_inserts,
            colors,
            interface_names,
        }
        .result(text, &lines)
    }

    fn assert_same(result: &ParseResult, expected: &ParseResult, context: &str) {
        for (line, (spans, expected_spans)) in
            result.colors.iter().zip(expected.colors.iter()).enumerate()
        {
            assert_eq!(spans, expected_spans, "строка {line}: {context}");
        }
        assert_eq!(result.colors.len(), expected.colors.len(), "{context}");
        assert_eq!(result.folds, expected.folds, "{context}");
        assert_eq!(
            result.interface_names, expected.interface_names,
            "{context}"
        );
    }

    /// Правит текст случайно, по нескольку правок между разборами, и сверяет разбор по изменённому
    /// с пересчётом по его деревьям и, если ошибок в тексте нет, с разбором с нуля. Разбор ошибок у
    /// tree-sitter зависит от пути, поэтому с ошибками деревья могут и различаться. В конце правки
    /// отменяются: текст снова верный, и разбор обязан совпасть.
    fn edit_at_random(languages: &LanguageChain, source: &str, seed: u64) {
        let mut grammars = Grammars::new();
        let mut random = Random(seed);
        let mut editor = editor(source);
        let mut result =
            parse_snapshot(&mut grammars, languages, &editor.buffer().snapshot(), None).unwrap();
        let mut check = |editor: &Editor, result: &mut ParseResult, context: &str| {
            let syntax_tree = result.syntax_tree.clone().unwrap();
            let changes = bytes_since(editor, syntax_tree.revision());
            let previous = PreviousParse {
                syntax_tree,
                changes,
            };
            let snapshot = editor.buffer().snapshot();
            let text = snapshot.text();
            let context = format!("{languages:?}, {seed}, {context}:\n{text}");
            *result = parse_snapshot(&mut grammars, languages, &snapshot, Some(&previous)).unwrap();
            let document = &result.syntax_tree.as_ref().unwrap().document;
            assert_same(
                result,
                &recount(&grammars, document, text.as_bytes()),
                &context,
            );
            let has_errors = |document: &Document| {
                document
                    .layers
                    .iter()
                    .any(|it| it.tree.root_node().has_error())
            };
            let full_parse = parse_snapshot(&mut grammars, languages, &snapshot, None).unwrap();
            if !has_errors(document)
                || !has_errors(&full_parse.syntax_tree.as_ref().unwrap().document)
            {
                assert_same(result, &full_parse, &context);
            }
        };
        for step in 0..60 {
            for _ in 0..=random.number_below(3) {
                let line_count = editor.buffer().line_count();
                let mut position = |editor: &Editor| {
                    let line = random.number_below(line_count);
                    let column = random.number_below(editor.buffer().line_len(line) + 1);

                    pepe_core::TextPosition { line, column }
                };
                let (start, end) = (position(&editor), position(&editor));
                // Каждая третья правка заменяет или удаляет выделенное, бывает и в несколько строк.
                let places = [(start, false), (end, true)];
                let place_count = 1 + usize::from(random.number_below(3) == 0);
                for (caret_position, select) in places.into_iter().take(place_count) {
                    editor.apply(Command::SetCaret {
                        caret_position,
                        select,
                    });
                }
                match random.number_below(8) {
                    0 => editor.apply(Command::Delete(pepe_core::Motion::Left)),
                    1 => editor.apply(Command::Delete(pepe_core::Motion::WordRight)),
                    2 => editor.apply(Command::Undo),
                    3 => editor.apply(Command::CutLine),
                    4 => editor.apply(Command::Duplicate),
                    _ => {
                        let inserted = INSERTED[random.number_below(INSERTED.len())];
                        editor.apply(Command::Insert(inserted.into()))
                    }
                };
            }
            check(&editor, &mut result, &format!("шаг {step}"));
        }
        while editor.apply(Command::Undo) {
            if random.number_below(3) == 0 {
                check(&editor, &mut result, "отмена");
            }
        }
        assert_eq!(editor.buffer().snapshot().text(), source);
        check(&editor, &mut result, "отменено");
    }

    /// Правка меняет цвет строк, на которых ни текст, ни дерево не изменились.
    #[test]
    fn colors_that_depend_on_an_edited_name_are_recounted() {
        let mut editor = editor("#[derive(\n    Debug,\n)]\nstruct A;\n");
        let mut grammars = Grammars::new();
        let mut parse = |editor: &Editor, previous: Option<&PreviousParse>| {
            let snapshot = editor.buffer().snapshot();

            parse_snapshot(&mut grammars, &Language::Rust.into(), &snapshot, previous).unwrap()
        };
        let first = parse(&editor, None);
        assert_eq!(first.colors[1][0].2, HighlightKind::Type);
        editor.apply(Command::SetCaret {
            caret_position: pepe_core::TextPosition { line: 0, column: 8 },
            select: false,
        });
        editor.apply(Command::Type("d".into()));
        let previous = PreviousParse {
            changes: bytes_since(&editor, first.syntax_tree.as_ref().unwrap().revision()),
            syntax_tree: first.syntax_tree.unwrap(),
        };
        let second = parse(&editor, Some(&previous));
        assert_eq!(second.colors, parse(&editor, None).colors);
        assert_ne!(second.colors[1], first.colors[1]);
    }

    /// Правка вплотную к вложенному тексту: он на месте и остаётся раскрашенным.
    #[test]
    fn nested_text_next_to_an_edit_keeps_its_colors() {
        for column in [6, 7, 8, 18, 19, 20] {
            let mut editor = editor("<script>let a = 1;</script>\n<p>b</p>\n");
            let mut grammars = Grammars::new();
            let snapshot = editor.buffer().snapshot();
            let first =
                parse_snapshot(&mut grammars, &Language::Html.into(), &snapshot, None).unwrap();
            let syntax_tree = first.syntax_tree.unwrap();
            editor.apply(Command::SetCaret {
                caret_position: pepe_core::TextPosition { line: 0, column },
                select: false,
            });
            editor.apply(Command::Type(" ".into()));
            let previous = PreviousParse {
                changes: bytes_since(&editor, syntax_tree.revision()),
                syntax_tree,
            };
            let snapshot = editor.buffer().snapshot();
            let mut parse = |previous| {
                parse_snapshot(&mut grammars, &Language::Html.into(), &snapshot, previous).unwrap()
            };
            let (incremental_parse, full_parse) = (parse(Some(&previous)), parse(None));
            assert_same(
                &incremental_parse,
                &full_parse,
                &format!("столбец {column}"),
            );
        }
    }

    #[test]
    fn edited_text_is_parsed_like_a_new_one() {
        use Language::*;
        let sources = [
            (vec![Rust], RUST),
            (vec![Php], PHP),
            (vec![Twig], TWIG),
            (vec![Html], TWIG),
            (vec![Typescript], TYPESCRIPT),
            (vec![Json], JSON),
            (vec![Python], PYTHON),
            (vec![Erb, Gotmpl, Json], JSON_TEMPLATE),
            (vec![Erb, Html], HTML_TEMPLATE),
            (vec![Erb, Ruby], RUBY_TEMPLATE),
            (vec![Gotmpl, Yaml], YAML_TEMPLATE),
            (vec![Nginx], NGINX),
            (vec![Erb, Nginx], NGINX_TEMPLATE),
        ];
        std::thread::scope(|scope| {
            for (languages, source) in sources {
                scope.spawn(move || {
                    let languages = LanguageChain::new(&languages);
                    for seed in 1..=5 {
                        edit_at_random(&languages, source, seed);
                    }
                    for (seed, line_break) in [(6, "\r\n"), (7, "\r")] {
                        edit_at_random(&languages, &source.replace('\n', line_break), seed);
                    }
                });
            }
        });
    }

    #[test]
    fn repeated_ranges_with_one_start_are_kept_once() {
        assert_eq!(unique_ranges(vec![0..5, 0..9, 0..5, 0..9]), [0..5, 0..9]);
    }
}
