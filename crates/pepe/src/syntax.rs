//! Подсветка синтаксиса: фоновый поток разбирает текст файла целиком (tree-sitter) и отдаёт
//! цвета по строкам. UI-поток деревьев разбора не видит.

use std::{
    cmp::Reverse,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, mpsc::Sender},
};

use pepe_core::Snapshot;
use tree_sitter::{Parser, Query, QueryCursor, Range, StreamingIterator, Tree, TreeCursor};

use crate::proxy::Proxy;

/// Файл крупнее этого не подсвечивается: дерево разбора занимает около 22 байт на байт текста,
/// а разбор идёт заново после каждой правки.
pub const LIMIT: usize = 1 << 20;
/// Порог для языков со своим разбором без дерева (Markdown, переводы gettext): байт классов
/// на байт текста.
const OWN_LIMIT: usize = 32 << 20;

/// Участок строки одного цвета: байты начала и конца от начала строки и класс цвета.
pub type Span = (u32, u32, Class);

/// Цвета строк файла: по списку участков на строку, участки идут по порядку и не пересекаются.
pub type Colors = Vec<Arc<[Span]>>;

/// Вид подсветки: номер в `SCOPES`. Цвет каждому виду даёт стиль подсветки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Class(pub u8);

/// Базовые классы встроенных тем: у них по цвету на класс, а не на вид.
const KEYWORD: u8 = 0;
const STRING: u8 = 1;
const COMMENT: u8 = 2;
const FUNCTION: u8 = 3;
const TYPE: u8 = 4;
const CONSTANT: u8 = 5;
const PROPERTY: u8 = 6;
const TAG: u8 = 7;
/// Без базового класса - цветом текста.
pub const TEXT: u8 = u8::MAX;

/// Виды подсветки (имена захватов Helix) и базовый класс каждого. Первые восемь - сами
/// базовые классы, в их порядке.
pub const SCOPES: [(&str, u8); 75] = [
    ("keyword", KEYWORD),
    ("string", STRING),
    ("comment", COMMENT),
    ("function", FUNCTION),
    ("type", TYPE),
    ("constant", CONSTANT),
    ("variable.other.member", PROPERTY),
    ("tag", TAG),
    ("keyword.control", KEYWORD),
    ("keyword.control.conditional", KEYWORD),
    ("keyword.control.repeat", KEYWORD),
    ("keyword.control.import", KEYWORD),
    ("keyword.control.return", KEYWORD),
    ("keyword.control.exception", KEYWORD),
    ("keyword.operator", KEYWORD),
    ("keyword.directive", KEYWORD),
    ("keyword.function", KEYWORD),
    ("keyword.storage", KEYWORD),
    ("keyword.storage.type", KEYWORD),
    ("keyword.storage.modifier", KEYWORD),
    ("string.regexp", STRING),
    ("string.special", STRING),
    ("string.special.path", STRING),
    ("string.special.symbol", STRING),
    ("string.special.url", STRING),
    ("comment.line", COMMENT),
    ("comment.block", COMMENT),
    ("comment.block.documentation", COMMENT),
    ("comment.line.documentation", COMMENT),
    ("function.method", FUNCTION),
    ("function.builtin", FUNCTION),
    ("function.macro", FUNCTION),
    ("function.special", FUNCTION),
    ("constructor", FUNCTION),
    ("type.builtin", TYPE),
    ("type.parameter", TYPE),
    ("type.enum", TYPE),
    ("type.enum.variant", TYPE),
    ("constant.builtin", CONSTANT),
    ("constant.builtin.boolean", CONSTANT),
    ("constant.character", CONSTANT),
    ("constant.character.escape", STRING),
    ("constant.numeric", CONSTANT),
    ("constant.numeric.integer", CONSTANT),
    ("constant.numeric.float", CONSTANT),
    ("constant.macro", CONSTANT),
    ("variable", TEXT),
    ("variable.builtin", KEYWORD),
    ("variable.parameter", TEXT),
    ("variable.other", TEXT),
    ("namespace", TYPE),
    ("attribute", PROPERTY),
    ("label", CONSTANT),
    ("operator", TEXT),
    ("punctuation", TEXT),
    ("punctuation.bracket", TEXT),
    ("punctuation.delimiter", TEXT),
    ("punctuation.special", TEXT),
    ("special", TEXT),
    ("markup.heading", FUNCTION),
    ("markup.bold", TYPE),
    ("markup.italic", TYPE),
    ("markup.strikethrough", TEXT),
    ("markup.link", PROPERTY),
    ("markup.link.url", PROPERTY),
    ("markup.link.text", PROPERTY),
    ("markup.link.label", PROPERTY),
    ("markup.raw", STRING),
    ("markup.quote", TEXT),
    ("markup.list", TEXT),
    ("diff.plus", STRING),
    ("diff.minus", TAG),
    ("diff.delta", TYPE),
    ("markup.heading.marker", FUNCTION),
    ("markup.raw.block", STRING),
];

/// Захваты правил самих грамматик под именами, которых нет в Helix: их вид в `SCOPES`.
const ALIASES: [(&str, &str); 7] = [
    ("property", "variable.other.member"),
    ("number", "constant.numeric"),
    ("module", "namespace"),
    ("escape", "constant.character.escape"),
    ("variable.member", "variable.other.member"),
    ("boolean", "constant.builtin.boolean"),
    ("function.call", "function"),
];

#[allow(non_upper_case_globals)]
impl Class {
    pub const Keyword: Self = Self(KEYWORD);
    pub const String: Self = Self(STRING);
    pub const Comment: Self = Self(COMMENT);
    pub const Function: Self = Self(FUNCTION);
    pub const Type: Self = Self(TYPE);
    pub const Constant: Self = Self(CONSTANT);
    pub const Property: Self = Self(PROPERTY);
    pub const Tag: Self = Self(TAG);
    /// Число: вид `constant.numeric` (его номер в `SCOPES` проверяет тест).
    pub const NUMBER: Self = Self(42);

    /// Вид по имени захвата: сам захват или ближайший вид выше по точкам
    /// (`keyword.control.php` - `keyword.control`); `None` - красится как текст.
    pub fn of(capture: &str) -> Option<Self> {
        let capture = (ALIASES.iter())
            .find(|(alias, _)| capture == *alias || capture.starts_with(&format!("{alias}.")))
            .map_or(capture, |(_, scope)| scope);
        let mut name = capture;
        loop {
            if let Some(index) = SCOPES.iter().position(|(scope, _)| *scope == name) {
                return Some(Self(index as u8));
            }
            name = &name[..name.rfind('.')?];
        }
    }

    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// Дополнение запроса подсветки PHP: класс перед `::` у константы класса.
const PHP_SCOPES: &str = r#"
(class_constant_access_expression
  . [(name) @type (qualified_name (name) @type) (relative_name (name) @type)])
(class_constant_access_expression
  (name) @keyword .
  (#eq? @keyword "class"))
"#;

/// Язык с подсветкой.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
        include_str!(concat!("../queries/", $name, ".scm"))
    };
}

impl Language {
    /// Модули языков в настройках: номер модуля - место в таблице. TSX входит в модуль
    /// TypeScript.
    const TABLE: [(Self, &'static str); 26] = [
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

    /// Название языка для людей: в строке статуса.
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

    /// Наибольший файл, который подсвечивается.
    pub fn limit(self) -> usize {
        match self {
            Self::Markdown | Self::Po => OWN_LIMIT,
            _ => LIMIT,
        }
    }

    /// Номер модуля языка в `MODULES`.
    pub fn module(self) -> usize {
        let language = match self {
            Self::Tsx => Self::TypeScript,
            other => other,
        };
        let found = Self::TABLE.iter().position(|&(known, _)| known == language);

        found.expect("каждый язык, кроме TSX, есть в таблице модулей")
    }

    /// Грамматика и запросы подсветки по порядку предпочтения: правила Helix, затем правила
    /// самой грамматики. У Markdown и переводов gettext свой разбор, грамматики нет.
    fn grammar(self) -> Option<(tree_sitter::Language, [String; 2])> {
        fn pair(
            grammar: impl Into<tree_sitter::Language>,
            helix: &str,
            own: &str,
        ) -> (tree_sitter::Language, [String; 2]) {
            (grammar.into(), [helix.to_owned(), own.to_owned()])
        }
        let typescript = || {
            format!(
                "{}\n{}",
                tree_sitter_typescript::HIGHLIGHTS_QUERY,
                tree_sitter_javascript::HIGHLIGHT_QUERY
            )
        };
        Some(match self {
            // Запросы PHP не красят обращение через `::` к константе класса
            // (`Handler::class`, `Status::ACTIVE`): имя класса в нём - тип, `class` - слово языка.
            Self::Php => (
                tree_sitter_php::LANGUAGE_PHP.into(),
                [
                    format!("{}\n{PHP_SCOPES}", helix!("php")),
                    format!("{}\n{PHP_SCOPES}", tree_sitter_php::HIGHLIGHTS_QUERY),
                ],
            ),
            Self::JavaScript => pair(
                tree_sitter_javascript::LANGUAGE,
                helix!("javascript"),
                tree_sitter_javascript::HIGHLIGHT_QUERY,
            ),
            Self::TypeScript => (
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
                [helix!("typescript").to_owned(), typescript()],
            ),
            Self::Tsx => (
                tree_sitter_typescript::LANGUAGE_TSX.into(),
                [helix!("tsx").to_owned(), typescript()],
            ),
            Self::Rust => pair(
                tree_sitter_rust::LANGUAGE,
                helix!("rust"),
                tree_sitter_rust::HIGHLIGHTS_QUERY,
            ),
            Self::Html => pair(
                tree_sitter_html::LANGUAGE,
                helix!("html"),
                tree_sitter_html::HIGHLIGHTS_QUERY,
            ),
            Self::Json => pair(
                tree_sitter_json::LANGUAGE,
                helix!("json"),
                tree_sitter_json::HIGHLIGHTS_QUERY,
            ),
            Self::Css => pair(
                tree_sitter_css::LANGUAGE,
                helix!("css"),
                tree_sitter_css::HIGHLIGHTS_QUERY,
            ),
            Self::Sql => pair(
                tree_sitter_sequel::LANGUAGE,
                helix!("sql"),
                tree_sitter_sequel::HIGHLIGHTS_QUERY,
            ),
            Self::Yaml => pair(
                tree_sitter_yaml::LANGUAGE,
                helix!("yaml"),
                tree_sitter_yaml::HIGHLIGHTS_QUERY,
            ),
            Self::Shell => pair(
                tree_sitter_bash::LANGUAGE,
                helix!("bash"),
                tree_sitter_bash::HIGHLIGHT_QUERY,
            ),
            Self::Make => pair(
                tree_sitter_make::LANGUAGE,
                helix!("make"),
                tree_sitter_make::HIGHLIGHTS_QUERY,
            ),
            Self::Toml => pair(
                tree_sitter_toml_ng::LANGUAGE,
                helix!("toml"),
                tree_sitter_toml_ng::HIGHLIGHTS_QUERY,
            ),
            Self::Xml => pair(
                tree_sitter_xml::LANGUAGE_XML,
                helix!("xml"),
                tree_sitter_xml::XML_HIGHLIGHT_QUERY,
            ),
            Self::Python => pair(
                tree_sitter_python::LANGUAGE,
                helix!("python"),
                tree_sitter_python::HIGHLIGHTS_QUERY,
            ),
            Self::Go => pair(
                tree_sitter_go::LANGUAGE,
                helix!("go"),
                tree_sitter_go::HIGHLIGHTS_QUERY,
            ),
            Self::Ini => pair(
                tree_sitter_ini::LANGUAGE,
                helix!("ini"),
                tree_sitter_ini::HIGHLIGHTS_QUERY,
            ),
            Self::Java => pair(
                tree_sitter_java::LANGUAGE,
                helix!("java"),
                tree_sitter_java::HIGHLIGHTS_QUERY,
            ),
            Self::C => pair(
                tree_sitter_c::LANGUAGE,
                helix!("c"),
                tree_sitter_c::HIGHLIGHT_QUERY,
            ),
            Self::Cpp => (
                tree_sitter_cpp::LANGUAGE.into(),
                [
                    helix!("cpp").to_owned(),
                    format!(
                        "{}\n{}",
                        tree_sitter_c::HIGHLIGHT_QUERY,
                        tree_sitter_cpp::HIGHLIGHT_QUERY
                    ),
                ],
            ),
            Self::Lua => pair(
                tree_sitter_lua::LANGUAGE,
                helix!("lua"),
                tree_sitter_lua::HIGHLIGHTS_QUERY,
            ),
            Self::Diff => pair(
                tree_sitter_diff::LANGUAGE,
                helix!("diff"),
                tree_sitter_diff::HIGHLIGHTS_QUERY,
            ),
            Self::Graphql => pair(tree_sitter_graphql::LANGUAGE, helix!("graphql"), ""),
            Self::Ruby => pair(
                tree_sitter_ruby::LANGUAGE,
                helix!("ruby"),
                tree_sitter_ruby::HIGHLIGHTS_QUERY,
            ),
            Self::Markdown | Self::Po => return None,
            // Twig - разметка HTML со вставками шаблона: вставки красит `twig`.
            Self::Twig => pair(
                tree_sitter_html::LANGUAGE,
                helix!("html"),
                tree_sitter_html::HIGHLIGHTS_QUERY,
            ),
        })
    }
}

/// Просьба подсветить текст: язык файла и снимок его текста.
pub struct Request {
    pub language: Language,
    pub text: Snapshot,
}

/// Грамматика языка, готовая к работе: разборщик, запрос и класс цвета каждого его захвата.
struct Grammar {
    parser: Parser,
    query: Query,
    classes: Vec<Option<Class>>,
}

impl Grammar {
    fn new(language: Language) -> Result<Self, String> {
        let (grammar, sources) = language.grammar().ok_or("у языка нет грамматики")?;
        let mut parser = Parser::new();
        parser
            .set_language(&grammar)
            .map_err(|error| error.to_string())?;
        // Первый запрос, который собирается к этой версии грамматики.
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
            .map(|name| Class::of(name))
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
        classes: &mut [Option<Class>],
    ) -> Option<Tree> {
        self.parser.set_included_ranges(ranges).ok()?;
        let tree = self.parser.parse(text, None)?;
        let mut cursor = QueryCursor::new();
        let mut captures = cursor.captures(&self.query, tree.root_node(), text);
        let mut found = Vec::new();
        while let Some((matched, index)) = captures.next() {
            let capture = matched.captures()[*index];
            if let Some(class) = self.classes[capture.index as usize] {
                let range = capture.node.byte_range();
                found.push((range.start, range.end, matched.pattern_index, class));
            }
        }
        // Внешние узлы раньше вложенных; у одного узла первым идёт захват, записанный в запросе
        // последним: запросы грамматик ставят общие правила выше частных.
        found.sort_by_key(|&(start, end, pattern, _)| (start, Reverse(end), Reverse(pattern)));
        found.dedup_by_key(|&mut (start, end, ..)| (start, end));
        for (start, end, _, class) in found {
            classes[start..end].fill(Some(class));
        }

        Some(tree)
    }
}

/// Грамматики языков: каждая готовится при первом тексте на своём языке.
type Grammars = HashMap<Language, Result<Grammar, String>>;

/// Цвета строк текста на языке `language`. Внутри PHP разбирается HTML, а внутри HTML -
/// JavaScript в `<script>` и CSS в `<style>`.
fn colors(grammars: &mut Grammars, language: Language, text: &[u8]) -> Result<Parsed, String> {
    // Markdown размечается своим разборщиком: у его грамматики tree-sitter два вложенных
    // разбора, а подсветке хватает разметки CommonMark.
    let own = match language {
        Language::Markdown => Some(crate::markdown::classes(text)),
        Language::Po => Some(po(text)),
        _ => None,
    };
    if let Some(classes) = own {
        return Ok(Parsed {
            colors: lines(text)
                .map(|line| spans(&classes[line]).into())
                .collect(),
            folds: Vec::new(),
            contracts: Vec::new(),
            heirs: Vec::new(),
        });
    }
    let starts = Starts::new(text);
    let mut classes = vec![None; text.len()];
    let mut mark = |language: Language, ranges: &[Range], classes: &mut [Option<Class>]| {
        let grammar = grammars
            .entry(language)
            .or_insert_with(|| Grammar::new(language));
        let grammar = grammar
            .as_mut()
            .map_err(|error| format!("подсветка {language:?}: {error}"))?;

        Ok::<_, String>(grammar.mark(text, ranges, classes))
    };
    let tree = mark(language, &[], &mut classes)?;
    let mut found = Vec::new();
    folds(tree.as_ref(), &starts, &mut found);
    // Интерфейсы и их реализации есть только в этих языках: в остальных обходы не нужны.
    let interfaces = matches!(
        language,
        Language::Php | Language::TypeScript | Language::Tsx | Language::Rust
    );
    let declared = tree
        .as_ref()
        .filter(|_| interfaces)
        .map_or(Vec::new(), |tree| contracts(tree, text, &starts));
    let heirs = tree
        .as_ref()
        .filter(|_| interfaces)
        .map_or(Vec::new(), |tree| heirs(tree, text, &starts));
    // Вложенный язык, который не удалось разобрать, оставляет текст как есть.
    let mut nested = |language, ranges: Vec<Range>, classes: &mut [Option<Class>]| {
        let tree = match ranges.is_empty() {
            true => None,
            false => mark(language, &ranges, classes).ok().flatten(),
        };
        folds(tree.as_ref(), &starts, &mut found);

        tree
    };
    let html = match (language, &tree) {
        (Language::Html | Language::Twig, _) => tree,
        (Language::Php, Some(tree)) => {
            nested(Language::Html, parts(tree, "text", None), &mut classes)
        }
        _ => None,
    };
    if let Some(html) = &html {
        for (element, inner) in [
            ("script_element", Language::JavaScript),
            ("style_element", Language::Css),
        ] {
            nested(inner, parts(html, "raw_text", Some(element)), &mut classes);
        }
    }
    // У строки одна свёртка: самая внешняя из начинающихся на ней. Из свёрток, кончающихся на
    // одной строке, остаётся начинающаяся раньше: объявление со скобкой на следующей строке
    // сворачивается вместе со скобкой.
    found.sort_by_key(|&(head, last)| (head, Reverse(last)));
    found.dedup_by_key(|fold| fold.0);
    found.sort_by_key(|&(head, last)| (last, head));
    found.dedup_by_key(|fold| fold.1);
    found.sort_unstable();
    if language == Language::Twig {
        twig(text, &mut classes);
    }

    Ok(Parsed {
        colors: lines(text)
            .map(|line| spans(&classes[line]).into())
            .collect(),
        folds: found,
        contracts: declared,
        heirs,
    })
}

/// Красит перевод gettext: комментарии `#`, ключевые слова `msgid`, `msgstr[1]`..., строки
/// в кавычках и их `\n`, `\"`. Классы - на каждый байт текста.
fn po(text: &[u8]) -> Vec<Option<Class>> {
    let mut classes = vec![None; text.len()];
    let escape = Class::of("constant.character.escape");
    let mut start = 0;
    for line in text.split(|&byte| byte == b'\n') {
        let end = start + line.len();
        let indent = line
            .iter()
            .take_while(|byte| byte.is_ascii_whitespace())
            .count();
        let at = start + indent;
        if line[indent..].starts_with(b"#") {
            classes[at..end].fill(Some(Class::Comment));
        } else if line[indent..].starts_with(b"msg") {
            let word = line[indent..]
                .iter()
                .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
                .count();
            classes[at..at + word].fill(Some(Class::Keyword));
        }
        // Строки в кавычках, с экранированием.
        let mut index = 0;
        while index < line.len() {
            if line[index] != b'"' || classes[start + index] == Some(Class::Comment) {
                index += 1;
                continue;
            }
            let from = index;
            index += 1;
            while index < line.len() && line[index] != b'"' {
                if line[index] == b'\\' && index + 1 < line.len() {
                    classes[start + index..start + index + 2].fill(escape);
                    index += 2;
                    continue;
                }
                classes[start + index] = Some(Class::String);
                index += 1;
            }
            let close = index.min(line.len() - 1);
            classes[start + from] = Some(Class::String);
            classes[start + close] = Some(Class::String);
            index += 1;
        }
        // Номер формы во множественном числе: `msgstr[1]`.
        if let Some(open) = line.iter().position(|&byte| byte == b'[')
            && classes[start..start + open]
                .iter()
                .all(|class| *class == Some(Class::Keyword) || class.is_none())
        {
            let digits = line[open + 1..]
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count();
            classes[start + open + 1..start + open + 1 + digits]
                .fill(Class::of("constant.numeric"));
        }
        start = end + 1;
    }

    classes
}

/// Слова языка шаблонов Twig: теги, операторы и значения.
const TWIG_WORDS: [&str; 42] = [
    "if",
    "elseif",
    "else",
    "endif",
    "for",
    "endfor",
    "in",
    "set",
    "endset",
    "block",
    "endblock",
    "extends",
    "include",
    "embed",
    "endembed",
    "use",
    "import",
    "from",
    "as",
    "macro",
    "endmacro",
    "with",
    "only",
    "ignore",
    "missing",
    "apply",
    "endapply",
    "verbatim",
    "endverbatim",
    "and",
    "or",
    "not",
    "is",
    "defined",
    "empty",
    "same",
    "true",
    "false",
    "null",
    "trans",
    "endtrans",
    "autoescape",
];

/// Красит вставки Twig поверх разметки: `{# комментарий #}`, `{% тег %}`, `{{ выражение }}` -
/// скобки как теги, слова языка, строки, числа и фильтры после `|`.
fn twig(text: &[u8], classes: &mut [Option<Class>]) {
    let mut at = 0;
    while let Some(open) = find(text, at, b"{") {
        let (kind, close): (u8, &[u8]) = match text.get(open + 1) {
            Some(b'#') => (b'#', b"#}"),
            Some(b'%') => (b'%', b"%}"),
            Some(b'{') => (b'{', b"}}"),
            _ => {
                at = open + 1;
                continue;
            }
        };
        // Незакрытая вставка тянется до конца текста, закрывающих скобок у неё нет.
        let closed = find(text, open + 2, close);
        let end = closed.map_or(text.len(), |end| end + 2);
        if kind == b'#' {
            classes[open..end].fill(Some(Class::Comment));
            at = end;
            continue;
        }
        classes[open..open + 2].fill(Some(Class::Tag));
        let inner_end = closed.unwrap_or(end);
        classes[inner_end..end].fill(Some(Class::Tag));
        let mut index = open + 2;
        let mut first = kind == b'%';
        while index < inner_end {
            let sign = text[index];
            if sign == b'\'' || sign == b'"' {
                let inner = &text[..inner_end];
                let close = find(inner, index + 1, &[sign]).map_or(inner_end, |close| close + 1);
                classes[index..close].fill(Some(Class::String));
                index = close;
                continue;
            }
            if sign.is_ascii_digit() {
                let stop = (index..inner_end)
                    .find(|&at| !text[at].is_ascii_digit() && text[at] != b'.')
                    .unwrap_or(inner_end);
                classes[index..stop].fill(Some(Class::Constant));
                index = stop;
                continue;
            }
            if sign.is_ascii_alphabetic() || sign == b'_' {
                let stop = (index..inner_end)
                    .find(|&at| !(text[at].is_ascii_alphanumeric() || text[at] == b'_'))
                    .unwrap_or(inner_end);
                let word = std::str::from_utf8(&text[index..stop]).unwrap_or_default();
                let before = text[open + 2..index]
                    .iter()
                    .rev()
                    .find(|sign| !sign.is_ascii_whitespace());
                let class = match () {
                    _ if before == Some(&b'|') => Some(Class::Function),
                    _ if first || TWIG_WORDS.contains(&word) => Some(Class::Keyword),
                    _ if text.get(stop) == Some(&b'(') => Some(Class::Function),
                    _ => None,
                };
                if class.is_some() {
                    classes[index..stop].fill(class);
                }
                first = false;
                index = stop;
                continue;
            }
            index += 1;
        }
        at = end;
    }
}

/// Первое вхождение `needle` в `text` начиная с `from`.
fn find(text: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    text.get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|at| at + from)
}

/// Начала строк текста в байтах. Строки делятся, как в `lines`: номера строк из дерева разбора
/// считают только `\n` и не годятся.
struct Starts(Vec<usize>);

impl Starts {
    fn new(text: &[u8]) -> Self {
        Self(lines(text).map(|line| line.start).collect())
    }

    /// Строка, в которой лежит байт `at`.
    fn line(&self, at: usize) -> usize {
        self.0
            .partition_point(|&start| start <= at)
            .saturating_sub(1)
    }

    /// Место байта `at`: строка и символ в ней.
    fn place(&self, text: &[u8], at: usize) -> Place {
        let line = self.line(at);

        Place {
            line,
            column: String::from_utf8_lossy(&text[self.0[line]..at])
                .chars()
                .count(),
        }
    }
}

/// Места, где код можно свернуть: строка, которая останется видна, и последняя скрываемая.
pub type Folds = Vec<(usize, usize)>;

/// Виды узлов, объявляющих то, что реализуют в другом месте: интерфейс PHP и TypeScript,
/// трейт Rust, и виды узлов их методов.
const CONTRACTS: [&str; 2] = ["interface_declaration", "trait_item"];
const METHODS: [&str; 4] = [
    "method_declaration",
    "method_signature",
    "function_signature_item",
    "function_item",
];

/// Место в тексте: строка и символ в ней.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub line: usize,
    pub column: usize,
}

/// Имена интерфейсов (трейтов) и их методов: у таких строк редактор показывает знак перехода
/// к реализациям.
pub type Contracts = Vec<Place>;

/// Итог разбора текста для окна.
pub struct Parsed {
    pub colors: Colors,
    pub folds: Folds,
    pub contracts: Contracts,
    pub heirs: Heirs,
}

/// Имена интерфейсов (трейтов) и их методов в дереве разбора. У таких строк редактор
/// показывает знак перехода к реализациям.
fn contracts(tree: &Tree, text: &[u8], starts: &Starts) -> Contracts {
    let mut found = Vec::new();
    walk(tree, |cursor| {
        let node = cursor.node();
        // Предки ищутся только у методов: подъём к родителю в tree-sitter - спуск от корня.
        let owner = match (
            CONTRACTS.contains(&node.kind()),
            METHODS.contains(&node.kind()),
        ) {
            (true, _) => Some(node),
            (false, true) => std::iter::successors(node.parent(), |above| above.parent())
                .take(4)
                .find(|above| CONTRACTS.contains(&above.kind())),
            (false, false) => None,
        };
        // Метод считается, только если у его интерфейса есть имя.
        let names = node
            .child_by_field_name("name")
            .zip(owner.and_then(|owner| owner.child_by_field_name("name")));
        if let Some((name, _)) = names {
            found.push(starts.place(text, name.start_byte()));
        }
    });

    found
}

/// Метод класса, объявившего, что реализует интерфейс (трейт): место и имя метода, место и
/// имя интерфейса. Какой метод интерфейса реализован, выясняет окно: по одной записи на каждую
/// пару метода и интерфейса класса.
#[derive(Clone, Debug, PartialEq)]
pub struct Heir {
    pub method: Place,
    pub method_name: String,
    pub interface: Place,
    pub interface_name: String,
}

pub type Heirs = Vec<Heir>;

/// Виды узлов классов, списков их интерфейсов и их методов.
const CLASSES: [&str; 2] = ["class_declaration", "impl_item"];
const CLAUSES: [&str; 2] = ["class_interface_clause", "implements_clause"];
const DEFINED: [&str; 3] = ["method_declaration", "method_definition", "function_item"];

fn heirs(tree: &Tree, text: &[u8], starts: &Starts) -> Heirs {
    // Имя без пространства имён и параметров типа и место его начала.
    let named = |node: tree_sitter::Node| {
        let whole = String::from_utf8_lossy(&text[node.byte_range()]).into_owned();
        let plain = whole.split('<').next().unwrap_or_default().trim_end();
        let last = plain
            .rsplit(['\\', ':'])
            .next()
            .unwrap_or_default()
            .to_owned();
        let shift = plain.len() - last.len();

        (starts.place(text, node.start_byte() + shift), last)
    };
    let mut found = Vec::new();
    walk(tree, |cursor| {
        let node = cursor.node();
        if CLASSES.contains(&node.kind()) {
            let mut walk = node.walk();
            let children: Vec<_> = node.children(&mut walk).collect();
            // Список интерфейсов - прямо в классе либо на уровень глубже, как в TypeScript.
            let deeper = children.iter().flat_map(|child| {
                let mut walk = child.walk();

                child.children(&mut walk).collect::<Vec<_>>()
            });
            let clauses = children
                .iter()
                .copied()
                .chain(deeper)
                .filter(|child| CLAUSES.contains(&child.kind()));
            let listed = clauses.flat_map(|clause| {
                let mut walk = clause.walk();

                clause.named_children(&mut walk).collect::<Vec<_>>()
            });
            let interfaces: Vec<_> = node
                .child_by_field_name("trait")
                .into_iter()
                .chain(listed)
                .map(named)
                .collect();
            let body = node.child_by_field_name("body");
            let mut walk = node.walk();
            let methods = body
                .into_iter()
                .flat_map(|body| body.children(&mut walk).collect::<Vec<_>>());
            for method in methods.filter(|method| DEFINED.contains(&method.kind())) {
                let Some(name) = method.child_by_field_name("name") else {
                    continue;
                };
                let method = starts.place(text, name.start_byte());
                let word = String::from_utf8_lossy(&text[name.byte_range()]).into_owned();
                for (interface, interface_name) in &interfaces {
                    found.push(Heir {
                        method,
                        method_name: word.clone(),
                        interface: *interface,
                        interface_name: interface_name.clone(),
                    });
                }
            }
        }
    });

    found
}

/// Объявления методов в тексте файла интерфейса на языке `language`: имя, строка и символ
/// имени. По ним метод класса находит свой метод в файле интерфейса.
pub fn declared(language: Language, text: &[u8]) -> Vec<(String, usize, usize)> {
    let mut parser = Parser::new();
    let tree = language
        .grammar()
        .filter(|(grammar, _)| parser.set_language(grammar).is_ok())
        .and_then(|_| parser.parse(text, None));
    let Some(tree) = tree else {
        return Vec::new();
    };
    let starts = Starts::new(text);
    let mut found = Vec::new();
    walk(&tree, |cursor| {
        let name = Some(cursor.node())
            .filter(|node| METHODS.contains(&node.kind()))
            .and_then(|node| node.child_by_field_name("name"));
        if let Some(name) = name {
            let place = starts.place(text, name.start_byte());
            let word = String::from_utf8_lossy(&text[name.byte_range()]).into_owned();
            found.push((word, place.line, place.column));
        }
    });

    found
}

/// Виды узлов подключений: `use` в PHP и Rust, `import` в JavaScript и TypeScript.
const IMPORTS: [&str; 3] = [
    "namespace_use_declaration",
    "use_declaration",
    "import_statement",
];

/// Добавляет в `found` свёртки дерева разбора: узлы длиной от трёх строк, кроме корня. Последняя
/// строка узла остаётся видна: на ней закрывающая скобка или тег.
fn folds(tree: Option<&Tree>, starts: &Starts, found: &mut Folds) {
    let Some(tree) = tree else {
        return;
    };
    // Последняя строка узла: узел, кончающийся переводом строки, не занимает следующую.
    let last = |node: &tree_sitter::Node| starts.line(node.end_byte().saturating_sub(1));
    walk(tree, |cursor| {
        let node = cursor.node();
        let (start, end) = (starts.line(node.start_byte()), last(&node));
        if node.is_named() && cursor.depth() > 0 && end >= start + 2 {
            found.push((start, end - 1));
        }
        // Подряд идущие строки подключений сворачиваются вместе под первой из них.
        let import = |node: &tree_sitter::Node| IMPORTS.contains(&node.kind());
        if import(&node) && !node.prev_sibling().is_some_and(|before| import(&before)) {
            let run = std::iter::successors(Some(node), |node| node.next_sibling().filter(import));
            let end = run.last().map_or(end, |tail| last(&tail));
            if end > start {
                found.push((start, end));
            }
        }
    });
}

/// Участки узлов вида `kind` в дереве разбора; с `parent` - только лежащих в узле такого вида.
fn parts(tree: &Tree, kind: &str, parent: Option<&str>) -> Vec<Range> {
    let mut found = Vec::new();
    walk(tree, |cursor| {
        let node = cursor.node();
        // Сначала вид узла: подъём к родителю в tree-sitter - спуск от корня.
        let inside = || {
            parent.is_none_or(|parent| node.parent().is_some_and(|above| above.kind() == parent))
        };
        if node.kind() == kind && !node.byte_range().is_empty() && inside() {
            found.push(node.range());
        }
    });

    found
}

/// Обходит дерево разбора в глубину, показывая `visit` каждый узел.
fn walk(tree: &Tree, mut visit: impl FnMut(&TreeCursor)) {
    let mut cursor = tree.walk();
    loop {
        visit(&cursor);
        // Вниз, иначе вправо, иначе вверх до первого правого соседа.
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

/// Байты каждой строки текста без перевода строки: строки делят `\n`, `\r` и `\r\n`, как в ядре.
pub fn lines(text: &[u8]) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    let mut start = Some(0);
    std::iter::from_fn(move || {
        let from = start?;
        let end = text[from..]
            .iter()
            .position(|byte| matches!(byte, b'\n' | b'\r'));
        start = end.map(|end| {
            let crlf = text[from + end..].starts_with(b"\r\n");

            from + end + 1 + usize::from(crlf)
        });

        Some(from..end.map_or(text.len(), |end| from + end))
    })
}

/// Участки одного класса в строке по классу каждого её байта.
fn spans(classes: &[Option<Class>]) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    for (at, class) in classes.iter().enumerate() {
        let (Some(class), at) = (*class, at as u32) else {
            continue;
        };
        match spans.last_mut() {
            Some((_, end, last)) if *end == at && *last == class => *end += 1,
            _ => spans.push((at, at + 1, class)),
        }
    }

    spans
}

/// Запускает поток подсветки. Он берёт из очереди последнюю просьбу для каждого файла и отвечает
/// путём и цветами; грамматика языка готовится при первом его файле.
pub fn start(proxy: Proxy<(PathBuf, Result<Parsed, String>)>) -> Sender<Request> {
    let mut grammars = HashMap::new();
    let same = |one: &Request, other: &Request| one.text.path() == other.text.path();

    crate::queue::worker(
        move |all| crate::queue::newest_first(all, same),
        move |request: Request| {
            let text = request.text.text();
            let colored = colors(&mut grammars, request.language, text.as_bytes());
            proxy.send_event((request.text.path().to_owned(), colored))
        },
    )
}

/// Цвета куска кода `text` языка `language` вне файла, по строкам; вызывать не из UI-потока.
/// Код PHP без открывающего тега грамматика считает текстом страницы: тег дописывается своей
/// строкой, её цвета снимаются. Грамматики общие для всех вызовов: собираются один раз.
pub fn snippet_colors(language: Language, text: &str) -> Colors {
    static GRAMMARS: std::sync::Mutex<Option<Grammars>> = std::sync::Mutex::new(None);
    let mut grammars = GRAMMARS.lock().unwrap_or_else(|poison| poison.into_inner());
    let grammars = grammars.get_or_insert_with(HashMap::new);
    let php = language == Language::Php;
    let source = match php {
        true => format!("<?php\n{text}"),
        false => text.to_owned(),
    };
    let mut colors = (colors(grammars, language, source.as_bytes()).ok())
        .map(|parsed| parsed.colors)
        .unwrap_or_default();
    if php && !colors.is_empty() {
        colors.remove(0);
    }

    colors
}

/// Цвета строки кода `text` файла `path`, если модуль его языка включён (`enabled`).
pub fn line_colors(path: &Path, text: &str, enabled: &[bool]) -> Vec<Span> {
    let language = Language::of(path).filter(|language| enabled[language.module()]);
    let colors = language.map(|language| snippet_colors(language, text));

    (colors.and_then(|colors| colors.into_iter().next()))
        .map_or_else(Vec::new, |line| line.to_vec())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    /// Текст участков строки `line` с их классами.
    fn colored(language: Language, text: &str, line: usize) -> Vec<(String, Class)> {
        let colors = colors(&mut HashMap::new(), language, text.as_bytes())
            .unwrap()
            .colors;
        let source = text.split('\n').nth(line).unwrap();
        let spans = colors[line].iter();

        spans
            .map(|&(start, end, class)| (source[start as usize..end as usize].to_owned(), class))
            .collect()
    }

    /// Есть ли участок `text` вида `class` или вида с базовым классом `class`.
    fn has(colored: &[(String, Class)], text: &str, class: Class) -> bool {
        let base = |kind: Class| SCOPES[kind.index()].1;

        (colored.iter())
            .any(|(part, kind)| part == text && (*kind == class || base(*kind) == class.0))
    }

    /// Языки, к грамматикам которых правила Helix не подходят: их красят правила грамматики.
    const HELIX_UNFIT: [Language; 2] = [Language::Xml, Language::Cpp];

    #[test]
    fn php_snippet_is_colored_without_its_opening_tag() {
        let enabled = [true; Language::MODULES.len()];
        let line = line_colors(Path::new("a.php"), "$x = 'a';", &enabled);
        assert_eq!(
            line.first().map(|&(start, end, _)| (start, end)),
            Some((0, 2))
        );
        assert!(
            line_colors(Path::new("a.php"), "$x", &[false; Language::MODULES.len()]).is_empty()
        );
        let block = snippet_colors(Language::Php, "$x = 1;\n$y = 2;");
        assert_eq!(block.len(), 2);
    }

    #[test]
    fn every_language_has_a_working_query_and_helix_rules_fit() {
        let all = Language::TABLE.iter().map(|&(language, _)| language);
        let mut unfit = Vec::new();
        for language in all.chain([Language::Tsx]) {
            let Some((grammar, [helix, _])) = language.grammar() else {
                assert!(matches!(language, Language::Markdown | Language::Po));
                continue;
            };
            assert!(Grammar::new(language).is_ok(), "{language:?}");
            if Query::new(&grammar, &helix).is_err() {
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
        assert!(has(&line, "{{", Class::Tag), "{line:?}");
        assert!(has(&line, "upper", Class::Function), "{line:?}");
        let line = colored(Language::Twig, text, 1);
        assert!(has(&line, "if", Class::Keyword), "{line:?}");
        assert!(has(&line, "{# заметка #}", Class::Comment), "{line:?}");
    }

    #[test]
    fn unclosed_twig_insert_has_no_closing_brackets() {
        let text = b"{{ ab";
        let mut classes = vec![None; text.len()];
        twig(text, &mut classes);
        assert_eq!(classes[..2], [Some(Class::Tag); 2]);
        assert!(classes[2..].iter().all(|class| *class != Some(Class::Tag)));
    }

    #[test]
    fn gettext_translation_is_colored() {
        let text = "# заметка\nmsgid \"a\\nb\"\nmsgstr[1] \"с\"\n";
        let comment = colored(Language::Po, text, 0);
        assert!(has(&comment, "# заметка", Class::Comment), "{comment:?}");
        let id = colored(Language::Po, text, 1);
        assert!(has(&id, "msgid", Class::Keyword), "{id:?}");
        assert!(
            has(&id, "\\n", Class::of("constant.character.escape").unwrap()),
            "{id:?}"
        );
        let plural = colored(Language::Po, text, 2);
        assert!(has(&plural, "msgstr", Class::Keyword), "{plural:?}");
        assert!(
            has(&plural, "1", Class::of("constant.numeric").unwrap()),
            "{plural:?}"
        );
        assert!(has(&plural, "\"с\"", Class::String), "{plural:?}");
    }

    #[test]
    fn named_classes_point_at_their_scopes() {
        assert_eq!(Class::of("constant.numeric"), Some(Class::NUMBER));
    }

    #[test]
    fn php_variable_is_one_color_with_its_dollar() {
        let line = colored(Language::Php, "<?php\n$cookieName = $this->name;\n", 1);
        let variable = Class::of("variable").unwrap();
        assert!(has(&line, "$cookieName", variable), "{line:?}");
        assert!(has(&line, "$this", variable), "{line:?}");
    }

    #[test]
    fn class_constant_access_is_colored() {
        let line = colored(
            Language::Php,
            "<?php\n$a = [Handler::class => [Factory::class], Status::ACTIVE];\n",
            1,
        );
        assert!(has(&line, "Handler", Class::Type), "{line:?}");
        assert!(has(&line, "Factory", Class::Type), "{line:?}");
        assert!(has(&line, "class", Class::Keyword), "{line:?}");
        assert!(has(&line, "Status", Class::Type), "{line:?}");
        assert!(has(&line, "ACTIVE", Class::Constant), "{line:?}");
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
            has(&first, "$a", Class::of("variable").unwrap()),
            "{first:?}"
        );
        assert!(has(&markup, "div", Class::Tag) && has(&markup, "class", Class::Property));
        assert!(has(&script, "const", Class::Keyword) && has(&script, "script", Class::Tag));
        assert!(has(&style, "color", Class::Property) && has(&style, "style", Class::Tag));
    }

    #[test]
    fn blocks_of_three_lines_and_more_can_be_folded() {
        let text = "fn a() {\n    let b = [\n        1,\n        2,\n    ];\n}\nfn c() {}\n";
        let folds = colors(&mut HashMap::new(), Language::Rust, text.as_bytes())
            .unwrap()
            .folds;

        assert_eq!(folds, [(0, 4), (1, 3)]);

        let php = "<?php\nnamespace A;\n\nuse B\\C;\nuse D\\E;\nuse F;\n\nclass G {}\n";
        let folds = colors(&mut HashMap::new(), Language::Php, php.as_bytes())
            .unwrap()
            .folds;
        assert_eq!(folds, [(3, 5)]);
    }

    #[test]
    fn declaration_and_its_brace_on_the_next_line_fold_once() {
        // Класс и метод со скобкой на следующей строке: знак свёртки - на строке объявления.
        let php = "<?php\nclass A\n{\n    public function b(): void\n    {\n        $c = 1;\n        \
                   $d = 2;\n    }\n}\n";
        let folds = colors(&mut HashMap::new(), Language::Php, php.as_bytes())
            .unwrap()
            .folds;
        assert_eq!(folds, [(1, 7), (3, 6)]);
        // Скобка в той же строке: свёртка одна и так.
        let php = "<?php\nclass A {\n    public function b(): void {\n        $c = 1;\n        \
                   $d = 2;\n    }\n}\n";
        let folds = colors(&mut HashMap::new(), Language::Php, php.as_bytes())
            .unwrap()
            .folds;
        assert_eq!(folds, [(1, 5), (2, 4)]);
    }

    #[test]
    fn interfaces_and_their_methods_are_marked() {
        let php = "<?php\ninterface Имя\n{\n    public function go(): void;\n}\nclass A { function b() {} }\n";
        let marks = colors(&mut HashMap::new(), Language::Php, php.as_bytes())
            .unwrap()
            .contracts;
        let at = |line, column| Place { line, column };
        assert_eq!(marks, [at(1, 10), at(3, 20)]);

        let rust = "trait T {\n    fn a(&self);\n}\nfn b() {}\n";
        let marks = colors(&mut HashMap::new(), Language::Rust, rust.as_bytes())
            .unwrap()
            .contracts;
        assert_eq!(marks, [at(0, 6), at(1, 7)]);
    }

    #[test]
    fn methods_of_implementing_classes_name_their_interfaces() {
        let php = "<?php\nclass A extends B implements Ns\\\\One, Two\n{\n    public function go(): void {}\n}\n";
        let heirs = colors(&mut HashMap::new(), Language::Php, php.as_bytes())
            .unwrap()
            .heirs;
        let flat = |heir: &Heir| {
            (
                heir.method.line,
                heir.method.column,
                heir.method_name.clone(),
                heir.interface.line,
                heir.interface.column,
                heir.interface_name.clone(),
            )
        };
        let names: Vec<_> = heirs.iter().map(flat).collect();
        assert_eq!(
            names,
            [
                (3, 20, "go".to_owned(), 1, 33, "One".to_owned()),
                (3, 20, "go".to_owned(), 1, 38, "Two".to_owned())
            ]
        );

        let rust = "impl Tr for S {\n    fn a(&self) {}\n}\nimpl S {\n    fn b() {}\n}\n";
        let heirs = colors(&mut HashMap::new(), Language::Rust, rust.as_bytes())
            .unwrap()
            .heirs;
        let names: Vec<_> = heirs.iter().map(flat).collect();
        assert_eq!(names, [(1, 7, "a".to_owned(), 0, 5, "Tr".to_owned())]);
    }

    #[test]
    fn interface_methods_are_declared_by_the_tree_not_by_words() {
        let php = "<?php\ninterface I\n{\n    // this function returns\n    public function go(): void;\n}\n";
        assert_eq!(
            declared(Language::Php, php.as_bytes()),
            [("go".to_owned(), 4, 20)]
        );
        let ts = "interface I {\n    run(x: number): void;\n}\n";
        assert_eq!(
            declared(Language::TypeScript, ts.as_bytes()),
            [("run".to_owned(), 1, 4)]
        );
        assert!(declared(Language::Markdown, b"fn a() {}").is_empty());
    }

    #[test]
    fn lone_carriage_returns_split_lines_for_folds_and_marks() {
        let rust = "trait T {\r    fn a(&self);\r    fn b(&self);\r}\r";
        let parsed = colors(&mut HashMap::new(), Language::Rust, rust.as_bytes()).unwrap();
        let at = |line, column| Place { line, column };
        assert_eq!(parsed.contracts, [at(0, 6), at(1, 7), at(2, 7)]);
        assert_eq!(parsed.folds, [(0, 2)]);
    }

    #[test]
    fn sql_keywords_and_strings_are_colored() {
        let sql = colored(Language::Sql, "SELECT id FROM users WHERE name = 'a';\n", 0);

        assert!(has(&sql, "SELECT", Class::Keyword) && has(&sql, "'a'", Class::String));
    }

    #[test]
    fn rust_is_colored_by_its_structure() {
        let text =
            "// заметка\nfn main() {\n    let s: &'static str = r#\"a\"b\"#;\n    let n = 42;\n}\n";
        let first = colored(Language::Rust, text, 0);
        assert_eq!(first.len(), 1);
        assert!(has(&first, "// заметка", Class::Comment));
        let second = colored(Language::Rust, text, 1);
        assert!(has(&second, "fn", Class::Keyword) && has(&second, "main", Class::Function));
        let third = colored(Language::Rust, text, 2);
        assert!(has(&third, "r#\"a\"b\"#", Class::String) && has(&third, "str", Class::Type));
        assert!(has(
            &colored(Language::Rust, text, 3),
            "42",
            Class::Constant
        ));
        // Частное правило запроса побеждает общее: метод - функция, а не свойство.
        let call = colored(
            Language::Rust,
            "fn f(v: Vec<u8>) { v.len(); Vec::new(); }\n",
            0,
        );
        assert!(has(&call, "len", Class::Function) && has(&call, "Vec", Class::Type));
        // Пустая последняя строка тоже есть в ответе: число строк совпадает с ядром.
        let colors = colors(&mut HashMap::new(), Language::Rust, text.as_bytes())
            .unwrap()
            .colors;
        assert_eq!(colors.len(), 6);
    }

    #[test]
    fn php_javascript_typescript_and_html_are_colored() {
        let php = colored(Language::Php, "<?php\nfunction f() { return \"x\"; }\n", 1);
        assert!(has(&php, "function", Class::Keyword) && has(&php, "\"x\"", Class::String));
        let js = colored(Language::JavaScript, "const a = `b ${1} c`; // к\n", 0);
        assert!(has(&js, "const", Class::Keyword) && has(&js, "// к", Class::Comment));
        assert!(has(&js, "1", Class::Constant));
        let call = colored(Language::JavaScript, "console.log(1);\n", 0);
        assert!(has(&call, "log", Class::Function));
        let ts = colored(Language::TypeScript, "let a: number = 1;\n", 0);
        assert!(has(&ts, "let", Class::Keyword) && has(&ts, "number", Class::Type));
        let html = colored(Language::Html, "<a href=\"x\">т</a>\n", 0);
        assert!(has(&html, "a", Class::Tag) && has(&html, "href", Class::Property));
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
