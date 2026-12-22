//! Подсветка синтаксиса: фоновый поток разбирает текст файла целиком (tree-sitter) и отдаёт
//! цвета по строкам. UI-поток деревьев разбора не видит.

use std::{cmp::Reverse, collections::HashMap, path::Path};

use pepe_core::{CommentMarks, Snapshot};
use tree_sitter::{Parser, Query, QueryCursor, Range, StreamingIterator, Tree};

use crate::text::{Phrase, UiText, t};

mod custom_parsers;
pub mod edit_tracking;
pub mod snippets;
mod structure;

use custom_parsers::{po, twig};
pub use pepe_ui::syntax::{CharPosition, FileHighlight, HighlightKind, InterfaceNames, Span};
pub use structure::Folds;
use structure::{LineStarts, collect_folds, find_interface_names, node_ranges};

/// Файл крупнее этого не подсвечивается: дерево разбора занимает около 22 байт на байт текста,
/// а разбор идёт заново после каждой правки.
pub const MAX_HIGHLIGHTED_SIZE: usize = 1 << 20;
/// Предел размера файла у языков со своим разбором без дерева (Markdown, переводы gettext):
/// на байт текста им нужен только байт классов.
const CUSTOM_PARSER_LIMIT: usize = 32 << 20;

/// Дополнение запроса подсветки PHP. Запросы PHP не красят обращение через `::` к константе класса
/// (`Handler::class`, `Status::ACTIVE`): имя класса в нём - тип, `class` - слово языка.
const PHP_SCOPES: &str = r#"
(class_constant_access_expression
  . [(name) @type (qualified_name (name) @type) (relative_name (name) @type)])
(class_constant_access_expression
  (name) @keyword .
  (#eq? @keyword "class"))
"#;

/// Язык с подсветкой.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Language {
    Php,
    JavaScript,
    TypeScript,
    Tsx,
    Rust,
    Html,
    Json,
    Css,
    Sql,
    Markdown,
    Yaml,
    Shell,
    Make,
    Toml,
    Xml,
    Python,
    Go,
    Ini,
    Java,
    C,
    Cpp,
    Lua,
    Diff,
    Graphql,
    Ruby,
    Twig,
    /// Переводы gettext (`.po`, `.pot`).
    Po,
}

/// Правила подсветки из Helix (`queries/`, лицензия MPL-2.0 в `queries/LICENSE`): подробнее
/// правил самих грамматик. Правило, которое не подходит к версии грамматики, не собирается -
/// тогда подсветка берёт правила грамматики.
macro_rules! helix {
    ($name:literal) => {
        include_str!(concat!("../../../queries/", $name, ".scm"))
    };
}

impl Language {
    /// Языки и имена их модулей в настройках; номер модуля - место в таблице. TSX входит в модуль
    /// TypeScript.
    pub const TABLE: [(Self, &'static str); 26] = [
        (Self::Php, "php"),
        (Self::JavaScript, "javascript"),
        (Self::TypeScript, "typescript"),
        (Self::Rust, "rust"),
        (Self::Html, "html"),
        (Self::Json, "json"),
        (Self::Css, "css"),
        (Self::Sql, "sql"),
        (Self::Markdown, "markdown"),
        (Self::Yaml, "yaml"),
        (Self::Shell, "shell"),
        (Self::Make, "make"),
        (Self::Toml, "toml"),
        (Self::Xml, "xml"),
        (Self::Python, "python"),
        (Self::Go, "go"),
        (Self::Ini, "ini"),
        (Self::Java, "java"),
        (Self::C, "c"),
        (Self::Cpp, "cpp"),
        (Self::Lua, "lua"),
        (Self::Diff, "diff"),
        (Self::Graphql, "graphql"),
        (Self::Ruby, "ruby"),
        (Self::Twig, "twig"),
        (Self::Po, "po"),
    ];

    /// Имена модулей языков в настройках, по порядку их номеров.
    pub const MODULES: [&'static str; 26] = {
        let mut names = [""; 26];
        let mut index = 0;
        while index < names.len() {
            names[index] = Self::TABLE[index].1;
            index += 1;
        }
        names
    };

    /// Язык файла по имени и расширению.
    pub fn of(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?;
        let by_name = match name {
            "Makefile" | "makefile" | "GNUmakefile" => Some(Self::Make),
            ".bashrc" | ".bash_profile" | ".profile" | ".zshrc" => Some(Self::Shell),
            ".env" | ".editorconfig" | ".gitconfig" => Some(Self::Ini),
            "Gemfile" | "Rakefile" => Some(Self::Ruby),
            _ if name.starts_with(".env.") => Some(Self::Ini),
            _ => None,
        };
        if by_name.is_some() {
            return by_name;
        }
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match extension.as_str() {
            "php" => Self::Php,
            "js" | "mjs" | "cjs" | "jsx" => Self::JavaScript,
            "ts" | "mts" | "cts" => Self::TypeScript,
            "tsx" => Self::Tsx,
            "rs" => Self::Rust,
            "html" | "htm" => Self::Html,
            "json" | "jsonc" => Self::Json,
            "css" => Self::Css,
            "sql" => Self::Sql,
            "md" | "markdown" => Self::Markdown,
            "yaml" | "yml" => Self::Yaml,
            "sh" | "bash" | "zsh" => Self::Shell,
            "mk" | "mak" => Self::Make,
            "toml" => Self::Toml,
            "xml" | "xsd" | "xsl" | "svg" | "plist" | "dist" => Self::Xml,
            "py" | "pyi" => Self::Python,
            "go" => Self::Go,
            "ini" | "cfg" | "conf" | "properties" | "env" => Self::Ini,
            "java" => Self::Java,
            "c" | "h" => Self::C,
            "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => Self::Cpp,
            "lua" => Self::Lua,
            "diff" | "patch" => Self::Diff,
            "graphql" | "gql" => Self::Graphql,
            "rb" | "rake" | "gemspec" => Self::Ruby,
            "twig" => Self::Twig,
            "po" | "pot" => Self::Po,
            _ => return None,
        })
    }

    /// Название языка для строки статуса.
    pub fn title(self) -> &'static str {
        match self {
            Self::Php => "PHP",
            Self::JavaScript => "JavaScript",
            Self::TypeScript => "TypeScript",
            Self::Tsx => "TSX",
            Self::Rust => "Rust",
            Self::Html => "HTML",
            Self::Json => "JSON",
            Self::Css => "CSS",
            Self::Sql => "SQL",
            Self::Markdown => "Markdown",
            Self::Yaml => "YAML",
            Self::Shell => "Shell",
            Self::Make => "Makefile",
            Self::Toml => "TOML",
            Self::Xml => "XML",
            Self::Python => "Python",
            Self::Go => "Go",
            Self::Ini => "INI",
            Self::Java => "Java",
            Self::C => "C",
            Self::Cpp => "C++",
            Self::Lua => "Lua",
            Self::Diff => "Diff",
            Self::Graphql => "GraphQL",
            Self::Ruby => "Ruby",
            Self::Twig => "Twig",
            Self::Po => "gettext",
        }
    }

    /// Имя языка, каким его знают языковые серверы.
    pub fn id(self) -> &'static str {
        match self {
            Self::Tsx => "typescriptreact",
            Self::Shell => "shellscript",
            Self::Make => "makefile",
            other => Self::MODULES[other.module()],
        }
    }

    /// Знаки комментария языка: строчного, а если его нет - блочного. `None` - комментариев в языке
    /// нет.
    pub fn comment_marks(self) -> Option<CommentMarks> {
        let (open, close) = match self {
            Self::Php
            | Self::JavaScript
            | Self::TypeScript
            | Self::Tsx
            | Self::Rust
            | Self::Go
            | Self::Java
            | Self::C
            | Self::Cpp => ("//", None),
            // В файлах `.env` и `.properties` комментарий начинается только с `#`, а не с `;`.
            Self::Yaml
            | Self::Shell
            | Self::Make
            | Self::Toml
            | Self::Python
            | Self::Ini
            | Self::Graphql
            | Self::Ruby
            | Self::Po => ("#", None),
            Self::Sql | Self::Lua => ("--", None),
            Self::Css => ("/*", Some("*/")),
            Self::Html | Self::Xml | Self::Markdown => ("<!--", Some("-->")),
            Self::Twig => ("{#", Some("#}")),
            Self::Json | Self::Diff => return None,
        };

        Some(CommentMarks { open, close })
    }

    /// Наибольший файл, который подсвечивается.
    pub fn limit(self) -> usize {
        match self {
            Self::Markdown | Self::Po => CUSTOM_PARSER_LIMIT,
            _ => MAX_HIGHLIGHTED_SIZE,
        }
    }

    /// Номер модуля языка в `MODULES`.
    pub fn module(self) -> usize {
        let language = match self {
            Self::Tsx => Self::TypeScript,
            other => other,
        };
        let index = Self::TABLE
            .iter()
            .position(|&(table_language, _)| table_language == language);

        index.expect("каждый язык, кроме TSX, есть в таблице модулей")
    }

    /// Имя грамматики языка (`grammars::load`) и правила подсветки Helix для неё. `None` - у языка
    /// свой разбор без грамматики.
    pub fn grammar_name(self) -> Option<(&'static str, &'static str)> {
        Some(match self {
            Self::Php => ("php", helix!("php")),
            Self::JavaScript => ("javascript", helix!("javascript")),
            Self::TypeScript => ("typescript", helix!("typescript")),
            Self::Tsx => ("tsx", helix!("tsx")),
            Self::Rust => ("rust", helix!("rust")),
            // Twig - разметка HTML со вставками шаблона: вставки красит `twig`.
            Self::Html | Self::Twig => ("html", helix!("html")),
            Self::Json => ("json", helix!("json")),
            Self::Css => ("css", helix!("css")),
            Self::Sql => ("mysql_sql", helix!("sql")),
            Self::Yaml => ("yaml", helix!("yaml")),
            Self::Shell => ("bash", helix!("bash")),
            Self::Make => ("make", helix!("make")),
            Self::Toml => ("toml", helix!("toml")),
            Self::Xml => ("xml", helix!("xml")),
            Self::Python => ("python", helix!("python")),
            Self::Go => ("go", helix!("go")),
            Self::Ini => ("ini", helix!("ini")),
            Self::Java => ("java", helix!("java")),
            Self::C => ("c", helix!("c")),
            Self::Cpp => ("cpp", helix!("cpp")),
            Self::Lua => ("lua", helix!("lua")),
            Self::Diff => ("diff", helix!("diff")),
            Self::Graphql => ("graphql", helix!("graphql")),
            Self::Ruby => ("ruby", helix!("ruby")),
            Self::Markdown | Self::Po => return None,
        })
    }

    /// Имена грамматик и языки, которые ими пользуются.
    pub fn grammars() -> Vec<(&'static str, Vec<Self>)> {
        let mut grammars: Vec<(&str, Vec<Self>)> = Vec::new();
        let languages = Self::TABLE.iter().map(|(language, _)| *language);
        for language in languages.chain([Self::Tsx]) {
            let Some((name, _)) = language.grammar_name() else {
                continue;
            };
            match grammars
                .iter_mut()
                .find(|(grammar_name, _)| *grammar_name == name)
            {
                Some((_, languages)) => languages.push(language),
                None => grammars.push((name, vec![language])),
            }
        }

        grammars
    }

    /// Грамматика языка и её запросы подсветки по порядку предпочтения: сначала правила Helix,
    /// затем правила самой грамматики.
    fn load_grammar(self) -> Result<(tree_sitter::Language, [String; 2]), String> {
        let (name, helix_rules) = self.grammar_name().ok_or(t(UiText::NoGrammar))?;
        let (grammar, grammar_rules) = crate::lang::grammars::load(name)?;
        let scopes = match self {
            Self::Php => PHP_SCOPES,
            _ => "",
        };

        Ok((
            grammar,
            [
                format!("{helix_rules}\n{scopes}"),
                format!("{grammar_rules}\n{scopes}"),
            ],
        ))
    }
}

pub struct HighlightRequest {
    pub language: Language,
    pub text: Snapshot,
}

/// Грамматика языка, готовая к работе; `classes` - класс цвета каждого захвата запроса `query`.
pub struct Grammar {
    parser: Parser,
    query: Query,
    classes: Vec<Option<HighlightKind>>,
}

impl Grammar {
    fn new(language: Language) -> Result<Self, String> {
        let (grammar, sources) = language.load_grammar()?;
        let mut parser = Parser::new();
        parser
            .set_language(&grammar)
            .map_err(|error| error.to_string())?;
        // Берётся первый запрос, который собирается к этой версии грамматики.
        let mut failure = String::new();
        let query = sources.iter().find_map(|source| {
            Query::new(&grammar, source)
                .map_err(|error| failure = error.to_string())
                .ok()
        });
        let query = query.ok_or(failure)?;
        let classes = query
            .capture_names()
            .iter()
            .map(|name| HighlightKind::of(name))
            .collect();

        Ok(Self {
            parser,
            query,
            classes,
        })
    }

    /// Записывает в `classes` классы цвета байтов текста и возвращает дерево разбора. При
    /// непустом `ranges` разбираются только эти участки: так язык разбирается внутри другого.
    /// Для одного узла берётся последний подходящий захват запроса, вложенный узел перекрашивает
    /// часть внешнего.
    fn mark(
        &mut self,
        text: &[u8],
        ranges: &[Range],
        classes: &mut [Option<HighlightKind>],
    ) -> Option<Tree> {
        self.parser.set_included_ranges(ranges).ok()?;
        let tree = self.parser.parse(text, None)?;
        let mut cursor = QueryCursor::new();
        let mut captures = cursor.captures(&self.query, tree.root_node(), text);
        let mut class_ranges = Vec::new();
        while let Some((query_match, index)) = captures.next() {
            let capture = query_match.captures()[*index];
            if let Some(class) = self.classes[capture.index as usize] {
                let range = capture.node.byte_range();
                class_ranges.push((range.start, range.end, query_match.pattern_index, class));
            }
        }
        // Внешние узлы раньше вложенных; у одного узла первым идёт захват, записанный в запросе
        // последним: запросы грамматик ставят общие правила выше частных.
        class_ranges
            .sort_by_key(|&(start, end, pattern, _)| (start, Reverse(end), Reverse(pattern)));
        class_ranges.dedup_by_key(|&mut (start, end, ..)| (start, end));
        for (start, end, _, class) in class_ranges {
            classes[start..end].fill(Some(class));
        }

        Some(tree)
    }
}

/// Грамматики языков; каждая готовится, когда встретился первый текст на её языке.
pub type Grammars = HashMap<Language, Result<Grammar, String>>;

/// Итог разбора текста для окна.
#[derive(Debug)]
pub struct ParseResult {
    pub colors: FileHighlight,
    pub folds: Folds,
    pub interface_names: InterfaceNames,
}

/// Цвета строк текста на языке `language`. Внутри PHP разбирается HTML, а внутри HTML -
/// JavaScript в `<script>` и CSS в `<style>`.
pub fn parse(
    grammars: &mut Grammars,
    language: Language,
    text: &[u8],
) -> Result<ParseResult, String> {
    // Markdown размечается своим разборщиком: у его грамматики tree-sitter два вложенных
    // разбора, а подсветке хватает разметки CommonMark.
    let custom_classes = match language {
        Language::Markdown => Some(crate::markdown::classes(text)),
        Language::Po => Some(po(text)),
        _ => None,
    };
    if let Some(classes) = custom_classes {
        return Ok(ParseResult {
            colors: lines(text)
                .map(|line| spans(&classes[line]).into())
                .collect(),
            folds: Vec::new(),
            interface_names: Vec::new(),
        });
    }
    let line_starts = LineStarts::new(text);
    let mut classes = vec![None; text.len()];
    // Если грамматику не удалось подготовить, ошибка возвращается только в первый раз, дальше
    // текст остаётся без цветов.
    let mut mark_language =
        |language: Language, ranges: &[Range], classes: &mut [Option<HighlightKind>]| {
            let is_first_use = !grammars.contains_key(&language);
            let grammar = grammars
                .entry(language)
                .or_insert_with(|| Grammar::new(language));
            match grammar {
                Ok(grammar) => Ok(grammar.mark(text, ranges, classes)),
                Err(error) if is_first_use => Err(Phrase::HighlightFailed {
                    language: &language.title(),
                    error: &error,
                }
                .to_string()),
                Err(_) => Ok(None),
            }
        };
    let tree = mark_language(language, &[], &mut classes)?;
    let mut folds = Vec::new();
    collect_folds(tree.as_ref(), &line_starts, &mut folds);
    // Интерфейсы есть только в этих языках: в остальных обход не нужен.
    let has_interfaces = matches!(
        language,
        Language::Php | Language::TypeScript | Language::Tsx | Language::Rust
    );
    let interface_names = tree
        .as_ref()
        .filter(|_| has_interfaces)
        .map_or(Vec::new(), |tree| {
            find_interface_names(tree, text, &line_starts)
        });
    // Вложенный язык, который не удалось разобрать, оставляет текст как есть.
    let mut parse_nested = |language, ranges: Vec<Range>, classes: &mut [Option<HighlightKind>]| {
        let tree = match ranges.is_empty() {
            true => None,
            false => mark_language(language, &ranges, classes).ok().flatten(),
        };
        collect_folds(tree.as_ref(), &line_starts, &mut folds);

        tree
    };
    let html = match (language, &tree) {
        (Language::Html | Language::Twig, _) => tree,
        (Language::Php, Some(tree)) => parse_nested(
            Language::Html,
            node_ranges(tree, "text", None),
            &mut classes,
        ),
        _ => None,
    };
    if let Some(html) = &html {
        for (parent_kind, inner_language) in [
            ("script_element", Language::JavaScript),
            ("style_element", Language::Css),
        ] {
            parse_nested(
                inner_language,
                node_ranges(html, "raw_text", Some(parent_kind)),
                &mut classes,
            );
        }
    }
    // У строки одна свёртка: самая внешняя из начинающихся на ней. Из свёрток, кончающихся на
    // одной строке, остаётся начинающаяся раньше: объявление со скобкой на следующей строке
    // сворачивается вместе со скобкой.
    folds.sort_by_key(|&(head, last)| (head, Reverse(last)));
    folds.dedup_by_key(|fold| fold.0);
    folds.sort_by_key(|&(head, last)| (last, head));
    folds.dedup_by_key(|fold| fold.1);
    folds.sort_unstable();
    if language == Language::Twig {
        twig(text, &mut classes);
    }

    Ok(ParseResult {
        colors: lines(text)
            .map(|line| spans(&classes[line]).into())
            .collect(),
        folds,
        interface_names,
    })
}

/// Байты каждой строки текста без перевода строки. Строки делят `\n`, `\r` и `\r\n`, как в ядре.
pub fn lines(text: &[u8]) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    let mut start = Some(0);
    std::iter::from_fn(move || {
        let line_start = start?;
        let end = text[line_start..]
            .iter()
            .position(|byte| matches!(byte, b'\n' | b'\r'));
        start = end.map(|end| {
            let crlf = text[line_start + end..].starts_with(b"\r\n");

            line_start + end + 1 + usize::from(crlf)
        });

        Some(line_start..end.map_or(text.len(), |end| line_start + end))
    })
}

/// Собирает из класса каждого байта строки участки одного класса.
fn spans(classes: &[Option<HighlightKind>]) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    for (byte, class) in classes.iter().enumerate() {
        let (Some(class), byte) = (*class, byte as u32) else {
            continue;
        };
        match spans.last_mut() {
            Some((_, end, last_class)) if *end == byte && *last_class == class => *end += 1,
            _ => spans.push((byte, byte + 1, class)),
        }
    }

    spans
}

/// Цвета строк текста `text` на языке `language`, который разбирается целиком: так красится код
/// подсказки сервера. Разбор долгий, вызывать не из UI-потока. Грамматики общие для всех вызовов и
/// готовятся один раз.
pub fn snippet_colors(language: Language, text: &str) -> FileHighlight {
    static GRAMMARS: std::sync::Mutex<Option<Grammars>> = std::sync::Mutex::new(None);
    let mut grammars = GRAMMARS.lock().unwrap_or_else(|poison| poison.into_inner());
    let grammars = grammars.get_or_insert_with(HashMap::new);

    (parse(grammars, language, text.as_bytes()).ok())
        .map(|parse_result| parse_result.colors)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use custom_parsers::twig;
    use std::collections::HashSet;

    use pepe_ui::syntax::SCOPES;

    use super::*;

    /// Участки строки `line`: текст каждого и его класс.
    fn colored(language: Language, text: &str, line: usize) -> Vec<(String, HighlightKind)> {
        let colors = parse(&mut HashMap::new(), language, text.as_bytes())
            .unwrap()
            .colors;
        let source = text.split('\n').nth(line).unwrap();
        let spans = colors[line].iter();

        spans
            .map(|&(start, end, class)| (source[start as usize..end as usize].to_owned(), class))
            .collect()
    }

    /// Есть ли участок `text` вида `class` или вида с базовым классом `class`.
    fn has_span(colored: &[(String, HighlightKind)], text: &str, class: HighlightKind) -> bool {
        let base_class = |kind: HighlightKind| SCOPES[kind.index()].1;

        (colored.iter())
            .any(|(part, kind)| part == text && (*kind == class || base_class(*kind) == class.0))
    }

    /// Языки, к грамматикам которых правила Helix не подходят: их красят правила грамматики.
    const HELIX_UNFIT: [Language; 2] = [Language::Xml, Language::Cpp];

    #[test]
    fn every_language_has_a_working_query_and_helix_rules_fit() {
        let languages = Language::TABLE.iter().map(|&(language, _)| language);
        let mut unfit = Vec::new();
        for language in languages.chain([Language::Tsx]) {
            let Ok((grammar, [helix_rules, _])) = language.load_grammar() else {
                assert!(matches!(language, Language::Markdown | Language::Po));
                continue;
            };
            assert!(Grammar::new(language).is_ok(), "{language:?}");
            if Query::new(&grammar, &helix_rules).is_err() {
                unfit.push(language);
            }
        }
        assert_eq!(unfit, HELIX_UNFIT);
    }

    #[test]
    fn modules_and_languages_match_one_to_one() {
        let names: HashSet<_> = Language::TABLE.iter().map(|&(_, name)| name).collect();
        let languages: HashSet<_> = Language::TABLE
            .iter()
            .map(|&(language, _)| language)
            .collect();
        assert_eq!(names.len(), Language::TABLE.len());
        assert_eq!(languages.len(), Language::TABLE.len());
        for (index, &(language, name)) in Language::TABLE.iter().enumerate() {
            assert_eq!((language.module(), Language::MODULES[index]), (index, name));
        }
    }

    #[test]
    fn twig_inserts_are_colored_over_html() {
        let text = "<p>{{ user.name|upper }}</p>\n{% if items %}{# заметка #}{% endif %}\n";
        let line = colored(Language::Twig, text, 0);
        assert!(has_span(&line, "{{", HighlightKind::Tag), "{line:?}");
        assert!(
            has_span(&line, "upper", HighlightKind::Function),
            "{line:?}"
        );
        let line = colored(Language::Twig, text, 1);
        assert!(has_span(&line, "if", HighlightKind::Keyword), "{line:?}");
        assert!(
            has_span(&line, "{# заметка #}", HighlightKind::Comment),
            "{line:?}"
        );
    }

    #[test]
    fn unclosed_twig_insert_has_no_closing_brackets() {
        let text = b"{{ ab";
        let mut classes = vec![None; text.len()];
        twig(text, &mut classes);
        assert_eq!(classes[..2], [Some(HighlightKind::Tag); 2]);
        assert!(
            classes[2..]
                .iter()
                .all(|class| *class != Some(HighlightKind::Tag))
        );
    }

    #[test]
    fn gettext_translation_is_colored() {
        let text = "# заметка\nmsgid \"a\\nb\"\nmsgstr[1] \"с\"\n";
        let comment = colored(Language::Po, text, 0);
        assert!(
            has_span(&comment, "# заметка", HighlightKind::Comment),
            "{comment:?}"
        );
        let id = colored(Language::Po, text, 1);
        assert!(has_span(&id, "msgid", HighlightKind::Keyword), "{id:?}");
        assert!(
            has_span(
                &id,
                "\\n",
                HighlightKind::of("constant.character.escape").unwrap()
            ),
            "{id:?}"
        );
        let plural = colored(Language::Po, text, 2);
        assert!(
            has_span(&plural, "msgstr", HighlightKind::Keyword),
            "{plural:?}"
        );
        assert!(
            has_span(&plural, "1", HighlightKind::of("constant.numeric").unwrap()),
            "{plural:?}"
        );
        assert!(
            has_span(&plural, "\"с\"", HighlightKind::String),
            "{plural:?}"
        );
    }

    #[test]
    fn php_variable_is_one_color_with_its_dollar() {
        let line = colored(Language::Php, "<?php\n$cookieName = $this->name;\n", 1);
        let variable = HighlightKind::of("variable").unwrap();
        assert!(has_span(&line, "$cookieName", variable), "{line:?}");
        assert!(has_span(&line, "$this", variable), "{line:?}");
    }

    #[test]
    fn class_constant_access_is_colored() {
        let line = colored(
            Language::Php,
            "<?php\n$a = [Handler::class => [Factory::class], Status::ACTIVE];\n",
            1,
        );
        assert!(has_span(&line, "Handler", HighlightKind::Type), "{line:?}");
        assert!(has_span(&line, "Factory", HighlightKind::Type), "{line:?}");
        assert!(has_span(&line, "class", HighlightKind::Keyword), "{line:?}");
        assert!(has_span(&line, "Status", HighlightKind::Type), "{line:?}");
        assert!(
            has_span(&line, "ACTIVE", HighlightKind::Constant),
            "{line:?}"
        );
    }

    #[test]
    fn html_inside_php_and_script_and_style_inside_html_are_colored() {
        let page = "<?php $a = 1; ?>\n<div class=\"x\"><?= $a ?></div>\n<script>const b = 2;</script>\n<style>p { color: red; }</style>\n";
        let (first, markup) = (
            colored(Language::Php, page, 0),
            colored(Language::Php, page, 1),
        );
        let (script, style) = (
            colored(Language::Php, page, 2),
            colored(Language::Php, page, 3),
        );

        assert!(
            has_span(&first, "$a", HighlightKind::of("variable").unwrap()),
            "{first:?}"
        );
        assert!(
            has_span(&markup, "div", HighlightKind::Tag)
                && has_span(&markup, "class", HighlightKind::Property)
        );
        assert!(
            has_span(&script, "const", HighlightKind::Keyword)
                && has_span(&script, "script", HighlightKind::Tag)
        );
        assert!(
            has_span(&style, "color", HighlightKind::Property)
                && has_span(&style, "style", HighlightKind::Tag)
        );
    }

    #[test]
    fn blocks_of_three_lines_and_more_can_be_folded() {
        let text = "fn a() {\n    let b = [\n        1,\n        2,\n    ];\n}\nfn c() {}\n";
        let folds = parse(&mut HashMap::new(), Language::Rust, text.as_bytes())
            .unwrap()
            .folds;

        assert_eq!(folds, [(0, 4), (1, 3)]);

        let php = "<?php\nnamespace A;\n\nuse B\\C;\nuse D\\E;\nuse F;\n\nclass G {}\n";
        let folds = parse(&mut HashMap::new(), Language::Php, php.as_bytes())
            .unwrap()
            .folds;
        assert_eq!(folds, [(3, 5)]);
    }

    #[test]
    fn declaration_and_its_brace_on_the_next_line_fold_once() {
        // Класс и метод со скобкой на следующей строке: значок свёртки - на строке объявления.
        let php = "<?php\nclass A\n{\n    public function b(): void\n    {\n        $c = 1;\n        \
                   $d = 2;\n    }\n}\n";
        let folds = parse(&mut HashMap::new(), Language::Php, php.as_bytes())
            .unwrap()
            .folds;
        assert_eq!(folds, [(1, 7), (3, 6)]);
        // Скобка в той же строке: свёртка одна и так.
        let php = "<?php\nclass A {\n    public function b(): void {\n        $c = 1;\n        \
                   $d = 2;\n    }\n}\n";
        let folds = parse(&mut HashMap::new(), Language::Php, php.as_bytes())
            .unwrap()
            .folds;
        assert_eq!(folds, [(1, 5), (2, 4)]);
    }

    #[test]
    fn interfaces_and_their_methods_are_marked() {
        let php = "<?php\ninterface Имя\n{\n    public function go(): void;\n}\nclass A { function b() {} }\n";
        let interface_names = parse(&mut HashMap::new(), Language::Php, php.as_bytes())
            .unwrap()
            .interface_names;
        let at = |line, column| CharPosition { line, column };
        assert_eq!(interface_names, [at(1, 10), at(3, 20)]);

        let rust = "trait T {\n    fn a(&self);\n}\nfn b() {}\n";
        let interface_names = parse(&mut HashMap::new(), Language::Rust, rust.as_bytes())
            .unwrap()
            .interface_names;
        assert_eq!(interface_names, [at(0, 6), at(1, 7)]);
    }

    #[test]
    fn lone_carriage_returns_split_lines_for_folds_and_marks() {
        let rust = "trait T {\r    fn a(&self);\r    fn b(&self);\r}\r";
        let parsed = parse(&mut HashMap::new(), Language::Rust, rust.as_bytes()).unwrap();
        let at = |line, column| CharPosition { line, column };
        assert_eq!(parsed.interface_names, [at(0, 6), at(1, 7), at(2, 7)]);
        assert_eq!(parsed.folds, [(0, 2)]);
    }

    #[test]
    fn sql_keywords_and_strings_are_colored() {
        let sql = colored(Language::Sql, "SELECT id FROM users WHERE name = 'a';\n", 0);

        assert!(
            has_span(&sql, "SELECT", HighlightKind::Keyword)
                && has_span(&sql, "'a'", HighlightKind::String)
        );
    }

    #[test]
    fn mysql_statements_are_colored_by_their_structure() {
        let text = "-- заметка\n\
            INSERT INTO `t` (a) VALUES (1) ON DUPLICATE KEY UPDATE a = VALUES(a);\n\
            CREATE TABLE t (d DATETIME NOT NULL, n INT(11) UNSIGNED) ENGINE=InnoDB;\n\
            SELECT COUNT(*) FROM t WHERE f = TRUE LIMIT 5;\n";
        assert!(has_span(
            &colored(Language::Sql, text, 0),
            "-- заметка",
            HighlightKind::Comment
        ));
        let insert = colored(Language::Sql, text, 1);
        assert!(
            has_span(&insert, "DUPLICATE", HighlightKind::Keyword)
                && has_span(&insert, "UPDATE", HighlightKind::Keyword)
        );
        assert!(has_span(&insert, "1", HighlightKind::Constant));
        let create = colored(Language::Sql, text, 2);
        assert!(
            has_span(&create, "DATETIME", HighlightKind::Type)
                && has_span(&create, "INT", HighlightKind::Type)
        );
        assert!(has_span(&create, "UNSIGNED", HighlightKind::Property));
        let select = colored(Language::Sql, text, 3);
        assert!(
            has_span(&select, "COUNT", HighlightKind::Function)
                && has_span(&select, "TRUE", HighlightKind::Constant)
        );
        assert!(
            has_span(&select, "LIMIT", HighlightKind::Keyword)
                && has_span(&select, "5", HighlightKind::Constant)
        );
    }

    #[test]
    fn rust_is_colored_by_its_structure() {
        let text =
            "// заметка\nfn main() {\n    let s: &'static str = r#\"a\"b\"#;\n    let n = 42;\n}\n";
        let first = colored(Language::Rust, text, 0);
        assert_eq!(first.len(), 1);
        assert!(has_span(&first, "// заметка", HighlightKind::Comment));
        let second = colored(Language::Rust, text, 1);
        assert!(
            has_span(&second, "fn", HighlightKind::Keyword)
                && has_span(&second, "main", HighlightKind::Function)
        );
        let third = colored(Language::Rust, text, 2);
        assert!(
            has_span(&third, "r#\"a\"b\"#", HighlightKind::String)
                && has_span(&third, "str", HighlightKind::Type)
        );
        assert!(has_span(
            &colored(Language::Rust, text, 3),
            "42",
            HighlightKind::Constant
        ));
        // Частное правило запроса побеждает общее: метод - функция, а не свойство.
        let call = colored(
            Language::Rust,
            "fn f(v: Vec<u8>) { v.len(); Vec::new(); }\n",
            0,
        );
        assert!(
            has_span(&call, "len", HighlightKind::Function)
                && has_span(&call, "Vec", HighlightKind::Type)
        );
        // Пустая последняя строка тоже есть в ответе: число строк совпадает с ядром.
        let colors = parse(&mut HashMap::new(), Language::Rust, text.as_bytes())
            .unwrap()
            .colors;
        assert_eq!(colors.len(), 6);
    }

    /// Строка в знаках комментария языка раскрашена комментарием целиком.
    #[test]
    fn comment_marks_make_a_comment_in_the_grammar_of_the_language() {
        let languages = Language::TABLE.iter().map(|(language, _)| *language);
        for language in languages.chain([Language::Tsx]) {
            let Some(marks) = language.comment_marks() else {
                assert!(matches!(language, Language::Json | Language::Diff));
                continue;
            };
            let close = marks
                .close
                .map_or(String::new(), |close| format!(" {close}"));
            let line = format!("{} x{close}", marks.open);
            let (text, index) = match language {
                Language::Php => (format!("<?php\n{line}\n"), 1),
                _ => (format!("{line}\n"), 0),
            };
            let colored = colored(language, &text, index);
            // В Markdown комментарий - вставка HTML.
            let kind = match language {
                Language::Markdown => HighlightKind::Tag,
                _ => HighlightKind::Comment,
            };
            assert!(has_span(&colored, &line, kind), "{language:?} {colored:?}");
        }
    }

    #[test]
    fn php_javascript_typescript_and_html_are_colored() {
        let php = colored(Language::Php, "<?php\nfunction f() { return \"x\"; }\n", 1);
        assert!(
            has_span(&php, "function", HighlightKind::Keyword)
                && has_span(&php, "\"x\"", HighlightKind::String)
        );
        let js = colored(Language::JavaScript, "const a = `b ${1} c`; // к\n", 0);
        assert!(
            has_span(&js, "const", HighlightKind::Keyword)
                && has_span(&js, "// к", HighlightKind::Comment)
        );
        assert!(has_span(&js, "1", HighlightKind::Constant));
        let call = colored(Language::JavaScript, "console.log(1);\n", 0);
        assert!(has_span(&call, "log", HighlightKind::Function));
        let ts = colored(Language::TypeScript, "let a: number = 1;\n", 0);
        assert!(
            has_span(&ts, "let", HighlightKind::Keyword)
                && has_span(&ts, "number", HighlightKind::Type)
        );
        let html = colored(Language::Html, "<a href=\"x\">т</a>\n", 0);
        assert!(
            has_span(&html, "a", HighlightKind::Tag)
                && has_span(&html, "href", HighlightKind::Property)
        );
    }

    #[test]
    fn lines_split_on_every_line_break_of_the_core() {
        let split = |text: &str| lines(text.as_bytes()).collect::<Vec<_>>();

        assert_eq!(split("a\nбв\r\nг\rд"), [0..1, 2..6, 8..10, 11..13]);
        assert_eq!(split("").len(), 1);
        assert_eq!(split("a\n"), [0..1, 2..2]);
    }

    #[test]
    fn language_is_known_by_the_extension() {
        assert_eq!(Language::of(Path::new("a/B.PHP")), Some(Language::Php));
        assert_eq!(Language::of(Path::new("x.tsx")), Some(Language::Tsx));
        assert_eq!(
            Language::of(Path::new("app/Makefile")),
            Some(Language::Make)
        );
        assert_eq!(Language::of(Path::new(".env.local")), Some(Language::Ini));
        assert_eq!(Language::of(Path::new("ci.yml")), Some(Language::Yaml));
        assert_eq!(Language::of(Path::new("x.md")), Some(Language::Markdown));
        assert_eq!(Language::of(Path::new("x.txt")), None);
        assert_eq!(Language::MODULES[Language::Tsx.module()], "typescript");
        assert_eq!(Language::MODULES[Language::Ruby.module()], "ruby");
        assert_eq!(Language::Shell.id(), "shellscript");
    }
}
