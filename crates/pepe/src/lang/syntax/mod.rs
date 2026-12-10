//! Подсветка синтаксиса: фоновый поток разбирает текст файла целиком (tree-sitter) и отдаёт
//! цвета по строкам. UI-поток деревьев разбора не видит.

use std::{
    cmp::Reverse,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::Sender,
};

use pepe_core::Snapshot;
use tree_sitter::{Parser, Query, QueryCursor, Range, StreamingIterator, Tree};

use crate::infra::proxy::Proxy;
use crate::text::{Phrase, Text, t};

mod own;
mod structure;

use own::{po, twig};
pub use pepe_ui::syntax::{Class, Colors, Contracts, Place, Span};
#[cfg(test)]
pub use structure::{ClassMethods, ImplementedMethod};
pub use structure::{Classes, Folds, ImplementedMethods, Outline, declared};
use structure::{LineStarts, contracts, declared_classes, folds, implemented_methods, parts};

/// Файл крупнее этого не подсвечивается: дерево разбора занимает около 22 байт на байт текста,
/// а разбор идёт заново после каждой правки.
pub const LIMIT: usize = 1 << 20;
/// Порог для языков со своим разбором без дерева (Markdown, переводы gettext): байт классов
/// на байт текста.
const OWN_LIMIT: usize = 32 << 20;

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
        include_str!(concat!("../../../queries/", $name, ".scm"))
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

    /// Имя грамматики (`grammars::load`) и правила Helix языка. У Markdown и переводов gettext
    /// свой разбор, грамматики нет.
    fn grammar_name(self) -> Option<(&'static str, &'static str)> {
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

    /// Грамматики подсветки и языки, которые их берут.
    pub fn grammars() -> Vec<(&'static str, Vec<Self>)> {
        let mut found: Vec<(&str, Vec<Self>)> = Vec::new();
        let languages = Self::TABLE.iter().map(|(language, _)| *language);
        for language in languages.chain([Self::Tsx]) {
            let Some((name, _)) = language.grammar_name() else {
                continue;
            };
            match found.iter_mut().find(|(known, _)| *known == name) {
                Some((_, languages)) => languages.push(language),
                None => found.push((name, vec![language])),
            }
        }

        found
    }

    /// Грамматика и запросы подсветки по порядку предпочтения: правила Helix, затем правила
    /// самой грамматики.
    fn grammar(self) -> Result<(tree_sitter::Language, [String; 2]), String> {
        let (name, helix) = self.grammar_name().ok_or(t(Text::NoGrammar))?;
        let (grammar, own) = crate::lang::grammars::load(name)?;
        // Запросы PHP не красят обращение через `::` к константе класса
        // (`Handler::class`, `Status::ACTIVE`): имя класса в нём - тип, `class` - слово языка.
        let scopes = match self {
            Self::Php => PHP_SCOPES,
            _ => "",
        };

        Ok((
            grammar,
            [format!("{helix}\n{scopes}"), format!("{own}\n{scopes}")],
        ))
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
        let (grammar, sources) = language.grammar()?;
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

/// Место в тексте: строка и символ в ней.
/// Итог разбора текста для окна.
pub struct ParseResult {
    pub colors: Colors,
    pub folds: Folds,
    pub contracts: Contracts,
    pub implemented_methods: ImplementedMethods,
    pub classes: Classes,
}

/// Цвета строк текста на языке `language`. Внутри PHP разбирается HTML, а внутри HTML -
/// JavaScript в `<script>` и CSS в `<style>`.
fn colors(grammars: &mut Grammars, language: Language, text: &[u8]) -> Result<ParseResult, String> {
    // Markdown размечается своим разборщиком: у его грамматики tree-sitter два вложенных
    // разбора, а подсветке хватает разметки CommonMark.
    let own = match language {
        Language::Markdown => Some(crate::markdown::classes(text)),
        Language::Po => Some(po(text)),
        _ => None,
    };
    if let Some(classes) = own {
        return Ok(ParseResult {
            colors: lines(text)
                .map(|line| spans(&classes[line]).into())
                .collect(),
            folds: Vec::new(),
            contracts: Vec::new(),
            implemented_methods: Vec::new(),
            classes: Vec::new(),
        });
    }
    let starts = LineStarts::new(text);
    let mut classes = vec![None; text.len()];
    // Грамматика, которая не готовится, - ошибка только в первый раз: дальше текст без цветов.
    let mut mark = |language: Language, ranges: &[Range], classes: &mut [Option<Class>]| {
        let first = !grammars.contains_key(&language);
        let grammar = grammars
            .entry(language)
            .or_insert_with(|| Grammar::new(language));
        match grammar {
            Ok(grammar) => Ok(grammar.mark(text, ranges, classes)),
            Err(error) if first => Err(Phrase::HighlightFailed {
                language: &language.title(),
                error: &error,
            }
            .to_string()),
            Err(_) => Ok(None),
        }
    };
    let tree = mark(language, &[], &mut classes)?;
    let mut found = Vec::new();
    folds(tree.as_ref(), &starts, &mut found);
    // Интерфейсы и наследование есть только в этих языках: в остальных обходы не нужны.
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
        .map_or(Vec::new(), |tree| implemented_methods(tree, text, &starts));
    let inheritable = (tree.as_ref().filter(|_| interfaces))
        .map_or(Vec::new(), |tree| declared_classes(tree, text, &starts));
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

    Ok(ParseResult {
        colors: lines(text)
            .map(|line| spans(&classes[line]).into())
            .collect(),
        folds: found,
        contracts: declared,
        implemented_methods: heirs,
        classes: inheritable,
    })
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
/// путём, номером разобранного текста и цветами; грамматика языка готовится при первом его файле.
pub fn start(proxy: Proxy<(PathBuf, u64, Result<ParseResult, String>)>) -> Sender<Request> {
    let mut grammars = HashMap::new();
    let same = |one: &Request, other: &Request| one.text.path() == other.text.path();

    crate::infra::work_queue::worker(
        "подсветка",
        move |all| crate::infra::work_queue::newest_first(all, same),
        move |request: Request| {
            let text = request.text.text();
            let colored = colors(&mut grammars, request.language, text.as_bytes());
            let path = request.text.path().to_owned();
            proxy.send_event((path, request.text.revision(), colored))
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
    use own::twig;
    use std::collections::HashSet;
    use structure::{Outline, declared};

    use pepe_ui::syntax::SCOPES;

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

    /// Установленные грамматики (`tools/grammars.py`) грузятся с настоящего пути, и первая
    /// подсветка после загрузки не дольше, чем у вкомпилированной. Нужна установка, поэтому
    /// запускается руками: `cargo test -p pepe installed_grammars -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn installed_grammars_load_and_color_as_fast_as_bundled() {
        let dir = crate::platform::data().unwrap().join("grammars");
        let rust = include_str!("mod.rs");
        let all = Language::TABLE.iter().map(|&(language, _)| language);
        for language in all.chain([Language::Tsx]) {
            let Some((name, helix)) = language.grammar_name() else {
                continue;
            };
            let text = if language == Language::Rust {
                rust
            } else {
                "x"
            };
            let first = |(grammar, own): (tree_sitter::Language, String)| {
                let start = std::time::Instant::now();
                let query = Query::new(&grammar, helix).or_else(|_| Query::new(&grammar, &own));
                let mut parser = Parser::new();
                parser.set_language(&grammar).unwrap();
                let tree = parser.parse(text, None).unwrap();
                let mut cursor = QueryCursor::new();
                let query = query.unwrap();
                let mut captures = cursor.captures(&query, tree.root_node(), text.as_bytes());
                while captures.next().is_some() {}

                start.elapsed()
            };
            let start = std::time::Instant::now();
            let installed = crate::lang::grammars::installed(&dir, name).unwrap();
            let loaded = start.elapsed();
            let installed = first(installed);
            let bundled = first(crate::lang::grammars::bundled(name));
            eprintln!(
                "{name}: загрузка {loaded:?}, подсветка {installed:?}, вкомпилированная {bundled:?}"
            );
            assert!(loaded + installed < bundled * 2 + std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn php_snippet_is_colored_without_its_opening_tag() {
        let enabled = [true; Language::MODULES.len()];
        let line = line_colors(Path::new("a.php"), "$x = 'a';", &enabled);
        let variable = Class::of("variable").unwrap();
        assert_eq!(line.first(), Some(&(0, 2, variable)));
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
            let Ok((grammar, [helix, _])) = language.grammar() else {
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
            .implemented_methods;
        let flat = |heir: &ImplementedMethod| {
            (
                heir.method.line,
                heir.method.column,
                heir.method_name.clone(),
                heir.interface.line,
                heir.interface.column,
                heir.interface_name.clone(),
                heir.extends,
            )
        };
        let names: Vec<_> = heirs.iter().map(flat).collect();
        assert_eq!(
            names,
            [
                (3, 20, "go".to_owned(), 1, 16, "B".to_owned(), true),
                (3, 20, "go".to_owned(), 1, 33, "One".to_owned(), false),
                (3, 20, "go".to_owned(), 1, 38, "Two".to_owned(), false)
            ]
        );

        let rust = "impl Tr for S {\n    fn a(&self) {}\n}\nimpl S {\n    fn b() {}\n}\n";
        let heirs = colors(&mut HashMap::new(), Language::Rust, rust.as_bytes())
            .unwrap()
            .implemented_methods;
        let names: Vec<_> = heirs.iter().map(flat).collect();
        assert_eq!(
            names,
            [(1, 7, "a".to_owned(), 0, 5, "Tr".to_owned(), false)]
        );

        let ts = "abstract class A extends ns.Base<T> {\n    run(): void {}\n}\n";
        let heirs = colors(&mut HashMap::new(), Language::TypeScript, ts.as_bytes())
            .unwrap()
            .implemented_methods;
        let names: Vec<_> = heirs.iter().map(flat).collect();
        assert_eq!(
            names,
            [(1, 4, "run".to_owned(), 0, 28, "Base".to_owned(), true)]
        );
    }

    #[test]
    fn classes_list_their_methods_for_heirs() {
        let php =
            "<?php\ninterface I { function a(); }\nfinal class A\n{\n    function b() {}\n}\n";
        let classes = colors(&mut HashMap::new(), Language::Php, php.as_bytes())
            .unwrap()
            .classes;
        let at = |line, column| Place { line, column };
        let class = ClassMethods {
            name: "A".into(),
            at: at(2, 12),
            methods: vec![("b".into(), at(4, 13))],
        };
        assert_eq!(classes, [class]);
    }

    #[test]
    fn interface_methods_are_declared_by_the_tree_not_by_words() {
        let php = "<?php\ninterface I\n{\n    // this function returns\n    public function go(): void;\n}\n";
        let outline = declared(Language::Php, php.as_bytes());
        assert_eq!(outline.methods, [("go".to_owned(), 4, 20)]);
        assert_eq!(outline.base, None);
        let ts = "interface I {\n    run(x: number): void;\n}\n";
        assert_eq!(
            declared(Language::TypeScript, ts.as_bytes()).methods,
            [("run".to_owned(), 1, 4)]
        );
        assert_eq!(
            declared(Language::Markdown, b"fn a() {}"),
            Outline::default()
        );
        // Родитель первого класса - по нему цепочка классов идёт вверх.
        let php = "<?php\nclass B extends \\Ns\\A\n{\n    function run() {}\n}\n";
        let outline = declared(Language::Php, php.as_bytes());
        let base = Some((
            "A".to_owned(),
            Place {
                line: 1,
                column: 20,
            },
        ));
        assert_eq!(
            (outline.methods, outline.base),
            (vec![("run".to_owned(), 3, 13)], base)
        );
        let ts = "class B extends A {\n    run() {}\n}\n";
        let outline = declared(Language::TypeScript, ts.as_bytes());
        assert_eq!(outline.methods, [("run".to_owned(), 1, 4)]);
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
    fn mysql_statements_are_colored_by_their_structure() {
        let text = "-- заметка\n\
            INSERT INTO `t` (a) VALUES (1) ON DUPLICATE KEY UPDATE a = VALUES(a);\n\
            CREATE TABLE t (d DATETIME NOT NULL, n INT(11) UNSIGNED) ENGINE=InnoDB;\n\
            SELECT COUNT(*) FROM t WHERE f = TRUE LIMIT 5;\n";
        assert!(has(
            &colored(Language::Sql, text, 0),
            "-- заметка",
            Class::Comment
        ));
        let insert = colored(Language::Sql, text, 1);
        assert!(
            has(&insert, "DUPLICATE", Class::Keyword) && has(&insert, "UPDATE", Class::Keyword)
        );
        assert!(has(&insert, "1", Class::Constant));
        let create = colored(Language::Sql, text, 2);
        assert!(has(&create, "DATETIME", Class::Type) && has(&create, "INT", Class::Type));
        assert!(has(&create, "UNSIGNED", Class::Property));
        let select = colored(Language::Sql, text, 3);
        assert!(has(&select, "COUNT", Class::Function) && has(&select, "TRUE", Class::Constant));
        assert!(has(&select, "LIMIT", Class::Keyword) && has(&select, "5", Class::Constant));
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
