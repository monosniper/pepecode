//! Семантическая подсветка: находит токены строки и перекрашивает ими участки, раскрашенные
//! грамматикой.

use std::{ops::RangeInclusive, sync::Arc};

use crate::syntax::{HighlightKind, Span};

/// Токен: строка, начало и длина в единицах UTF-16 (так считает сервер) и вид подсветки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Token {
    pub line: usize,
    pub start: usize,
    pub length: usize,
    pub class: HighlightKind,
}

/// Сколько токенов в одном куске токенов файла. Кусок кончается вместе со строкой, поэтому бывает и
/// длиннее.
const CHUNK_SIZE: usize = 512;

/// Токены файла по порядку строк и столбцов. Лежат кусками, общими у копий: копия и правка
/// нескольких строк не проходят по всему файлу.
#[derive(Clone, Default)]
pub struct FileTokens {
    chunks: Vec<Chunk>,
}

/// Токены соседних строк; строки одного файла в разные куски не делятся.
#[derive(Clone)]
struct Chunk {
    /// Строка файла, от которой отсчитаны строки токенов.
    first_line: usize,
    /// Последняя строка куска в файле.
    last_line: usize,
    tokens: Arc<[Token]>,
}

impl Chunk {
    /// Токены куска со строками файла.
    fn file_tokens(&self) -> impl Iterator<Item = Token> {
        self.tokens.iter().map(|&token| Token {
            line: token.line + self.first_line,
            ..token
        })
    }
}

impl FileTokens {
    /// Токены строки `line`; сами строки в них отсчитаны от начала куска.
    pub fn on_line(&self, line: usize) -> &[Token] {
        let index = self.chunks.partition_point(|chunk| chunk.last_line < line);
        let Some(chunk) = (self.chunks.get(index)).filter(|chunk| chunk.first_line <= line) else {
            return &[];
        };
        let line = line - chunk.first_line;
        let start = chunk.tokens.partition_point(|token| token.line < line);
        let count = chunk.tokens[start..].partition_point(|token| token.line == line);

        &chunk.tokens[start..start + count]
    }

    pub fn iter(&self) -> impl Iterator<Item = Token> {
        self.chunks.iter().flat_map(Chunk::file_tokens)
    }

    /// Правка заменила строки `lines`, и последняя из них стала строкой `new_end`. Токены строк
    /// `lines` переводит `shifted`, порядка он не меняет; токены ниже сдвигаются вместе со строками.
    pub fn edit(
        &mut self,
        lines: RangeInclusive<usize>,
        new_end: usize,
        shifted: impl Fn(Token) -> Option<Token>,
    ) {
        let (start, old_end) = lines.into_inner();
        let line_after = |line: usize| line - old_end + new_end;
        let first = self.chunks.partition_point(|chunk| chunk.last_line < start);
        let last = (self.chunks).partition_point(|chunk| chunk.first_line <= old_end);
        let edited_tokens = (self.chunks[first..last].iter())
            .flat_map(Chunk::file_tokens)
            .filter_map(|token| match token.line {
                line if line < start => Some(token),
                line if line > old_end => Some(Token {
                    line: line_after(line),
                    ..token
                }),
                _ => shifted(token),
            });
        let edited_tokens: FileTokens = edited_tokens.collect();
        for chunk in &mut self.chunks[last..] {
            chunk.first_line = line_after(chunk.first_line);
            chunk.last_line = line_after(chunk.last_line);
        }
        self.chunks.splice(first..last, edited_tokens.chunks);
    }
}

impl FromIterator<Token> for FileTokens {
    /// Собирает токены, которые идут по порядку строк и столбцов.
    fn from_iter<I: IntoIterator<Item = Token>>(tokens: I) -> Self {
        let mut chunks: Vec<Chunk> = Vec::new();
        let mut chunk_tokens: Vec<Token> = Vec::new();
        let mut first_line = 0;
        let mut tokens = tokens.into_iter().peekable();
        while let Some(token) = tokens.next() {
            if chunk_tokens.is_empty() {
                first_line = token.line;
            }
            let last_line = token.line;
            chunk_tokens.push(Token {
                line: token.line - first_line,
                ..token
            });
            let is_line_over = tokens.peek().is_none_or(|next| next.line != last_line);
            if is_line_over && (chunk_tokens.len() >= CHUNK_SIZE || tokens.peek().is_none()) {
                chunks.push(Chunk {
                    first_line,
                    last_line,
                    tokens: chunk_tokens.as_slice().into(),
                });
                chunk_tokens.clear();
            }
        }

        FileTokens { chunks }
    }
}

/// Равны, когда равны токены: на куски они могут быть поделены по-разному.
impl PartialEq for FileTokens {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl std::fmt::Debug for FileTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// Накладывает токены строки `line_tokens` на участки грамматики `spans`. Участок токена
/// перекрашивается целиком, а участки вокруг него обрезаются. Обрабатывается только окно строки:
/// его текст - `text`, он начинается с байта `base` и столбца UTF-16 `column`. Столбцы токенов даны
/// в единицах UTF-16 строки, участки - в байтах строки. Возвращаются только участки внутри окна.
pub fn apply_tokens(
    spans: &[Span],
    line_tokens: &[Token],
    text: &str,
    base: u32,
    column: usize,
) -> Vec<Span> {
    let window_end = base + text.len() as u32;
    // Для каждой единицы UTF-16 окна - её байт в строке. Считается за один проход.
    let mut unit_bytes: Vec<u32> = (text.char_indices())
        .flat_map(|(byte, ch)| std::iter::repeat_n(base + byte as u32, ch.len_utf16()))
        .collect();
    let unit_count = unit_bytes.len();
    unit_bytes.push(window_end);
    let byte_of = |unit: usize| unit_bytes[unit.saturating_sub(column).min(unit_count)];
    let token_end = |token: &Token| token.start.saturating_add(token.length);
    // Токены не перекрываются, поэтому их концы идут в том же порядке, что и начала.
    let first_token = line_tokens.partition_point(|token| token_end(token) <= column);
    let token_spans: Vec<(u32, u32, HighlightKind)> = (line_tokens[first_token..].iter())
        .take_while(|token| token.start < column + unit_count)
        .map(|token| (byte_of(token.start), byte_of(token_end(token)), token.class))
        .filter(|(start, end, _)| start < end)
        .collect();
    let first_span = spans.partition_point(|span| span.1 <= base);
    let window_spans: Vec<Span> = (spans[first_span..].iter())
        .take_while(|span| span.0 < window_end)
        .map(|&(start, end, kind)| (start.max(base), end.min(window_end), kind))
        .collect();

    merge(&window_spans, &token_spans)
}

/// Накладывает участки `painted` (по порядку, без перекрытий) на участки строки `spans`: вне них
/// участки строки остаются, а внутри обрезаются. Оба списка проходятся один раз.
fn merge(spans: &[Span], painted: &[(u32, u32, HighlightKind)]) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::with_capacity(spans.len() + 2 * painted.len());
    // Токен может закончиться дальше участка, в котором начался, и закрыть начало следующего.
    // Закрытая часть отсекается, и порядок сохраняется.
    let mut push = |(start, end, kind): Span| {
        let start = out.last().map_or(start, |last: &Span| start.max(last.1));
        if start < end {
            out.push((start, end, kind));
        }
    };
    let mut remaining_tokens = painted.iter().peekable();
    for &(mut start, end, kind) in spans {
        // Токены, которые начинаются до конца этого участка: он режется вокруг них.
        while let Some(&&(from, to, token_kind)) = remaining_tokens.peek() {
            if from >= end {
                break;
            }
            if start < from {
                push((start, from, kind));
            }
            push((from, to, token_kind));
            start = start.max(to);
            remaining_tokens.next();
        }
        if start < end {
            push((start, end, kind));
        }
    }
    remaining_tokens.for_each(|&span| push(span));

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_merge_with_spans_across_borders_and_in_gaps() {
        let spans = [
            (0, 10, HighlightKind::Keyword),
            (10, 20, HighlightKind::String),
            (30, 32, HighlightKind::Tag),
        ];
        let painted = [
            (8, 15, HighlightKind::Type),
            (22, 25, HighlightKind::Function),
            (31, 40, HighlightKind::Constant),
        ];
        assert_eq!(
            merge(&spans, &painted),
            [
                (0, 8, HighlightKind::Keyword),
                (8, 15, HighlightKind::Type),
                (15, 20, HighlightKind::String),
                (22, 25, HighlightKind::Function),
                (30, 31, HighlightKind::Tag),
                (31, 40, HighlightKind::Constant),
            ]
        );
    }

    #[test]
    fn token_repaints_over_grammar_spans() {
        // Токен занимает символы 1..3, то есть байты 2..6 кириллицы.
        let token = |line, start, length| Token {
            line,
            start,
            length,
            class: HighlightKind::Type,
        };
        let painted = apply_tokens(
            &[(0, 10, HighlightKind::Keyword)],
            &[token(0, 1, 2)],
            "абвгд",
            0,
            0,
        );
        assert_eq!(
            painted,
            [
                (0, 2, HighlightKind::Keyword),
                (2, 6, HighlightKind::Type),
                (6, 10, HighlightKind::Keyword)
            ]
        );
        // Эмодзи - это две единицы UTF-16 и четыре байта, поэтому токен после него занимает байты
        // 4..5.
        let painted = apply_tokens(
            &[(0, 6, HighlightKind::Keyword)],
            &[token(0, 2, 1)],
            "😀ab",
            0,
            0,
        );
        assert_eq!(
            painted,
            [
                (0, 4, HighlightKind::Keyword),
                (4, 5, HighlightKind::Type),
                (5, 6, HighlightKind::Keyword)
            ]
        );
        // Окно "вгд" начинается с байта 4 и столбца 2: участки и токены за его пределами
        // отсекаются.
        let spans = [
            (0, 2, HighlightKind::Tag),
            (2, 8, HighlightKind::Keyword),
            (8, 10, HighlightKind::String),
        ];
        let line_tokens = [token(0, 0, 1), token(0, 1, 2), token(0, 4, 1)];
        assert_eq!(
            apply_tokens(&spans, &line_tokens, "вгд", 4, 2),
            [
                (4, 6, HighlightKind::Type),
                (6, 8, HighlightKind::Keyword),
                (8, 10, HighlightKind::Type)
            ]
        );
    }

    /// Токены в строках файла: по одному-два на каждой строке, кроме каждой седьмой.
    fn sample_tokens(line_count: usize) -> Vec<Token> {
        let lines = (0..line_count).filter(|line| line % 7 != 3);

        lines
            .flat_map(|line| {
                (0..1 + line % 2).map(move |index| Token {
                    line,
                    start: 10 * index,
                    length: 5,
                    class: HighlightKind::Type,
                })
            })
            .collect()
    }

    #[test]
    fn edited_tokens_match_a_plain_list() {
        let line_count = 3 * CHUNK_SIZE;
        let mut plain = sample_tokens(line_count);
        let mut tokens: FileTokens = plain.iter().copied().collect();
        // Первая и последняя заменённые строки и новый номер последней.
        for (start, old_end, new_end) in [
            (0, 0, 0),
            (5, 5, 9),
            (line_count / 2, line_count / 2, line_count / 2 + 1),
            (100, 2 * CHUNK_SIZE, 100),
            (0, 3, 2),
            (1, 90, 5 * CHUNK_SIZE),
            (100 * CHUNK_SIZE, 100 * CHUNK_SIZE, 100 * CHUNK_SIZE + 1),
            (0, 100 * CHUNK_SIZE, 0),
        ] {
            // С последней строки остаются вторые токены, остальные заменены.
            let shifted = |token: Token| {
                (token.line == old_end && token.start > 0).then_some(Token {
                    line: new_end,
                    ..token
                })
            };
            plain = (plain.into_iter())
                .filter_map(|token| match token.line {
                    line if line < start => Some(token),
                    line if line > old_end => Some(Token {
                        line: line - old_end + new_end,
                        ..token
                    }),
                    _ => shifted(token),
                })
                .collect();
            tokens.edit(start..=old_end, new_end, shifted);
            assert!(tokens.iter().eq(plain.iter().copied()), "{start}");
            let columns = |tokens: &[Token]| tokens.iter().map(|it| it.start).collect::<Vec<_>>();
            for line in 0..plain.last().map_or(0, |token| token.line) + 2 {
                let expected: Vec<Token> = (plain.iter().copied())
                    .filter(|it| it.line == line)
                    .collect();
                assert_eq!(columns(tokens.on_line(line)), columns(&expected), "{line}");
            }
        }
    }

    /// Правка одной строки не копирует токены остальных.
    #[test]
    fn edit_keeps_the_other_chunks_shared() {
        let before: FileTokens = sample_tokens(20 * CHUNK_SIZE).into_iter().collect();
        let mut after = before.clone();
        after.edit(CHUNK_SIZE..=CHUNK_SIZE, CHUNK_SIZE + 1, Some);
        let is_shared = |chunk: &&Chunk| {
            (before.chunks.iter()).any(|it| Arc::ptr_eq(&it.tokens, &chunk.tokens))
        };
        let new_count = after
            .chunks
            .iter()
            .filter(|chunk| !is_shared(chunk))
            .count();
        assert!(before.chunks.len() > 10);
        assert_eq!(new_count, 1);
    }

    /// Все токены одной длинной строки лежат в одном куске.
    #[test]
    fn long_line_is_not_split() {
        let token = |line, start| Token {
            line,
            start,
            length: 1,
            class: HighlightKind::Type,
        };
        let long_line = (0..3 * CHUNK_SIZE).map(|start| token(4, start));
        let tokens: FileTokens = long_line.chain([token(5, 0)]).collect();
        assert_eq!(tokens.on_line(4).len(), 3 * CHUNK_SIZE);
        assert_eq!(tokens.on_line(5).len(), 1);
        for line in [0, 3, 6] {
            assert!(tokens.on_line(line).is_empty(), "{line}");
        }
    }

    #[test]
    fn token_at_the_largest_column_does_not_overflow() {
        let far_token = Token {
            line: usize::MAX,
            start: usize::MAX,
            length: 1,
            class: HighlightKind::Type,
        };
        let painted = apply_tokens(&[(0, 3, HighlightKind::Keyword)], &[far_token], "abc", 0, 0);
        assert_eq!(painted, [(0, 3, HighlightKind::Keyword)]);
    }
}
