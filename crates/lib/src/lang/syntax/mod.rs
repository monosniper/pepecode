//! Подсветка синтаксиса: фоновый поток разбирает текст файла (tree-sitter) и отдаёт цвета по
//! строкам. После правки разбирается только изменённое (`syntax_tree`). UI-поток деревья хранит, но
//! не читает.

use std::{collections::HashMap, sync::Arc};

use pepe_core::Snapshot;
use tree_sitter::{Parser, Query};

mod byte_edits;
mod custom_parsers;
mod declarations;
pub mod edit_tracking;
pub mod snippets;
mod structure;
mod syntax_tree;

use super::languages::{CustomParser, GrammarRules};
pub use super::{
    language_chain::LanguageChain,
    languages::{Language, MAX_HIGHLIGHTED_SIZE},
};
use crate::{infra::failure::Failure, text::UiText};
use custom_parsers::gettext;
pub use pepe_ui::syntax::{CharPosition, FileHighlight, HighlightKind, InterfaceNames, Span};
pub use structure::Folds;
pub use syntax_tree::{PreviousParse, SyntaxTree, parse_snapshot};

/// Грамматика языка и её запросы подсветки по порядку предпочтения: сначала правила из описания
/// языка, затем правила самой грамматики. Правило, которое не подходит к версии грамматики, не
/// собирается - тогда подсветка берёт правила грамматики.
fn load_grammar(language: Language) -> Result<(tree_sitter::Language, [String; 2]), Failure> {
    let rules = language.grammar().ok_or(UiText::NoGrammar)?;
    let (grammar, grammar_highlights) = crate::lang::grammars::load(rules)?;

    Ok((grammar, highlight_sources(rules, &grammar_highlights)))
}

/// Запросы подсветки по порядку предпочтения; `grammar_highlights` - правила самой грамматики.
fn highlight_sources(rules: &GrammarRules, grammar_highlights: &str) -> [String; 2] {
    let extra_highlights = rules.extra_highlights;
    // Языку без своих правил хватает правил грамматики.
    let highlights = match rules.highlights {
        "" => grammar_highlights,
        highlights => highlights,
    };

    [
        format!("{highlights}\n{extra_highlights}"),
        format!("{grammar_highlights}\n{extra_highlights}"),
    ]
}

/// Первый из запросов `sources`, который собирается к этой версии грамматики.
fn highlight_query(
    grammar: &tree_sitter::Language,
    sources: &[String; 2],
) -> Result<Query, Failure> {
    let mut refusal = String::new();
    let query = sources.iter().find_map(|source| {
        Query::new(grammar, source)
            .map_err(|error| refusal = error.to_string())
            .ok()
    });

    query.ok_or_else(|| Failure::new(UiText::HighlightRulesRefused, refusal))
}

/// Проверяет, что из правил языка `language` и правил `grammar_highlights` рядом с грамматикой
/// `grammar` собирается запрос подсветки. Ошибка - почему его нет.
pub fn check_highlights(
    language: Language,
    grammar: &tree_sitter::Language,
    grammar_highlights: &str,
) -> Result<(), Failure> {
    let rules = language.grammar().ok_or(UiText::NoGrammar)?;

    highlight_query(grammar, &highlight_sources(rules, grammar_highlights)).map(drop)
}

/// Какие правила языка проверены: подсветки или вставок.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulesKind {
    Highlights,
    Injections,
}

/// Правила языка `language`, которые к грамматике `grammar` не подошли: чего редактор без них не
/// возьмёт и почему. Подсветка тогда идёт по правилам самой грамматики, а вложенный текст остаётся
/// как есть.
pub fn refused_rules(
    language: Language,
    grammar: &tree_sitter::Language,
    grammar_highlights: &str,
) -> Vec<(RulesKind, String)> {
    let Some(rules) = language.grammar() else {
        return Vec::new();
    };
    let [own_highlights, _] = highlight_sources(rules, grammar_highlights);
    let sources = [
        (RulesKind::Highlights, own_highlights),
        (RulesKind::Injections, injection_source(language, rules)),
    ];
    let refusals = sources.into_iter().filter_map(|(kind, source)| {
        let error = match Query::new(grammar, &source) {
            Err(error) => error.to_string(),
            // Без захвата текста `Injections` правил не берёт.
            Ok(query)
                if kind == RulesKind::Injections
                    && query.pattern_count() > 0
                    && query.capture_index_for_name(INJECTION_CONTENT).is_none() =>
            {
                format!("no @{INJECTION_CONTENT}")
            }
            Ok(_) => return None,
        };

        Some((kind, error))
    });

    refusals.collect()
}

/// Запрос вставок языка: правило текста вне тегов шаблона и правила вложенных языков.
fn injection_source(language: Language, rules: &GrammarRules) -> String {
    let template_rule = language.template().map(|tags| {
        let nodes: String = tags.text.iter().map(|kind| format!("({kind})")).collect();

        format!("([{nodes}] @injection.content (#set! {TEMPLATE_TEXT}))\n")
    });

    template_rule.unwrap_or_default() + rules.injections
}

pub struct HighlightRequest {
    pub languages: LanguageChain,
    pub text: Snapshot,
    /// `None` - текст разбирается целиком.
    pub previous: Option<PreviousParse>,
}

/// Грамматика языка, готовая к работе; `classes` - класс цвета каждого захвата запроса `query`.
pub struct Grammar {
    parser: Parser,
    query: Query,
    classes: Vec<Option<HighlightKind>>,
    injections: Option<Injections>,
}

/// Захват, которым правило вставки называет вложенный текст.
const INJECTION_CONTENT: &str = "injection.content";

/// Свойство правила, которое находит текст вне тегов шаблона.
const TEMPLATE_TEXT: &str = "injection.template-text";

/// Запрос, который находит в дереве текст на вложенных языках.
struct Injections {
    query: Query,
    /// Чей текст находит каждый образец запроса; `None` - языка нет среди вложенных.
    kinds: Vec<Option<InjectionKind>>,
    /// Номер захвата с текстом.
    content: u32,
}

/// Чей текст лежит внутри текста на другом языке.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InjectionKind {
    /// Вложенного языка, названного правилом.
    Language(Language),
    /// Вне тегов шаблона: его язык следующий в `LanguageChain`.
    TemplateText,
}

impl Injections {
    /// Правила вставок языка `language`. `None` - вложенных языков нет или правила не подходят к
    /// версии грамматики: тогда вложенный текст остаётся как есть.
    fn new(language: Language, grammar: &tree_sitter::Language) -> Option<Self> {
        let rules = language.grammar()?;
        let query = Query::new(grammar, &injection_source(language, rules)).ok()?;
        let content = query.capture_index_for_name(INJECTION_CONTENT)?;
        let kind_of = |pattern| {
            let settings = query.property_settings(pattern);
            if (settings.iter()).any(|it| &*it.key == TEMPLATE_TEXT) {
                return Some(InjectionKind::TemplateText);
            }
            let name = (settings.iter())
                .filter(|it| &*it.key == "injection.language")
                .find_map(|it| it.value.as_deref())?;

            (rules.nested.iter())
                .find(|(nested_name, _)| *nested_name == name)
                .map(|&(_, language)| InjectionKind::Language(language))
        };
        let kinds = (0..query.pattern_count()).map(kind_of).collect();

        Some(Self {
            query,
            kinds,
            content,
        })
    }
}

impl Grammar {
    fn new(language: Language) -> Result<Self, Failure> {
        let (grammar, sources) = load_grammar(language)?;
        let mut parser = Parser::new();
        parser
            .set_language(&grammar)
            .map_err(|error| Failure::new(UiText::GrammarRefused, error))?;
        let query = highlight_query(&grammar, &sources)?;
        let classes = query
            .capture_names()
            .iter()
            .map(|name| HighlightKind::of(name))
            .collect();

        Ok(Self {
            parser,
            query,
            classes,
            injections: Injections::new(language, &grammar),
        })
    }
}

/// Грамматики языков; каждая готовится, когда встретился первый текст на её языке.
pub type Grammars = HashMap<Language, Result<Grammar, Failure>>;

/// Итог разбора текста для окна.
#[derive(Debug)]
pub struct ParseResult {
    pub colors: FileHighlight,
    pub folds: Folds,
    pub interface_names: InterfaceNames,
    /// Деревья для следующего разбора; `None` - язык разбирается без них.
    pub syntax_tree: Option<Arc<SyntaxTree>>,
}

/// Цвета строк текста на языках `languages` и вложенных в них.
pub fn parse(
    grammars: &mut Grammars,
    languages: impl Into<LanguageChain>,
    text: &[u8],
) -> Result<ParseResult, Failure> {
    let languages = languages.into();
    match parse_without_grammar(languages.main(), text) {
        Some(result) => Ok(result),
        None => syntax_tree::parse_whole(grammars, &languages, text),
    }
}

/// Разбор языков без грамматики.
fn parse_without_grammar(language: Language, text: &[u8]) -> Option<ParseResult> {
    let classes = match language.custom_parser()? {
        CustomParser::Markdown => crate::markdown::classes(text),
        CustomParser::Gettext => gettext(text),
        CustomParser::Twig => return None,
    };

    Some(ParseResult {
        colors: lines(text)
            .map(|line| spans(&classes[line]).into())
            .collect(),
        folds: Vec::new(),
        interface_names: Vec::new(),
        syntax_tree: None,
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
    // Грамматику могли тем временем поставить: отказ не запоминается.
    grammars.retain(|_, grammar| grammar.is_ok());

    (parse(grammars, language, text.as_bytes()).ok())
        .map(|parse_result| parse_result.colors)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use custom_parsers::{paint_twig_insert, twig_inserts};
    use syntax_tree::Canvas;

    use pepe_ui::syntax::SCOPES;

    use super::*;

    /// Участки строки `line`: текст каждого и его класс.
    fn colored(
        languages: impl Into<LanguageChain>,
        text: &str,
        line: usize,
    ) -> Vec<(String, HighlightKind)> {
        let colors = parse(&mut HashMap::new(), languages, text.as_bytes())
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

    /// Свои правила подсветки и вставок каждого языка подходят к закреплённой версии его грамматики:
    /// правила самой грамматики вместо них не берутся.
    #[test]
    fn own_rules_of_every_language_fit_its_grammar() {
        for language in Language::ALL {
            let Some(rules) = language.grammar() else {
                continue;
            };
            let (grammar, grammar_highlights) = crate::lang::grammars::load(rules).unwrap();
            let refusals = refused_rules(language, &grammar, &grammar_highlights);
            assert_eq!(refusals, [], "{language:?}");
            assert!(Grammar::new(language).is_ok(), "{language:?}");
        }
    }

    #[test]
    fn xml_is_colored_by_its_own_rules() {
        let text = "<?xml version=\"1.0\" encoding='UTF-8'?>\n\
            <!DOCTYPE note SYSTEM \"note.dtd\" [\n\
            <!ELEMENT note (to, from?)>\n\
            <!ATTLIST to id ID #REQUIRED kind (a|b) \"a\">\n\
            <!ENTITY who \"Имя\">\n\
            ]>\n\
            <!-- заметка -->\n\
            <x:note id=\"1\">раз &lt; <to/></x:note>\n\
            <?php echo ?>\n";
        assert_colored(
            &[Language::Xml],
            text,
            &[
                (0, "xml", "tag"),
                (0, "version", "attribute"),
                (0, "\"1.0\"", "string"),
                (0, "'UTF-8'", "string"),
                (1, "DOCTYPE", "keyword"),
                (1, "note", "variable"),
                (1, "SYSTEM", "constant"),
                (1, "\"note.dtd\"", "string"),
                (2, "ELEMENT", "keyword"),
                (2, "from", "variable"),
                (3, "id", "attribute"),
                (3, "ID", "type.builtin"),
                (3, "#REQUIRED", "keyword.directive"),
                (3, "b", "string"),
                (4, "who", "constant"),
                (4, "\"Имя\"", "string"),
                (6, "<!-- заметка -->", "comment"),
                (7, "x:note", "tag"),
                (7, "id", "attribute"),
                (7, "\"1\"", "string"),
                (7, "&lt;", "string.special.symbol"),
                (7, "to", "tag"),
                (8, "php", "tag"),
            ],
        );
        assert_colored(
            &[Language::Xml],
            "<a><![CDATA[ x <b> ]]></a>\n",
            &[(0, "CDATA", "keyword"), (0, " x <b> ", "markup.raw")],
        );
    }

    /// Виды - из своих правил: у правил грамматики они общее (`keyword` вместо `keyword.directive`).
    #[test]
    fn cpp_is_colored_by_its_own_rules() {
        let text = "#include <vector>\n\
            template <typename T>\n\
            class Shape { public: virtual ~Shape() = default; int side_; };\n\
            int main() { return many == nullptr ? Color::Red : a::twice(1); }\n";
        assert_colored(
            &[Language::Cpp],
            text,
            &[
                (0, "#include", "keyword.directive"),
                (0, "<vector>", "string"),
                (1, "template", "keyword.storage.type"),
                (2, "class", "keyword.storage.type"),
                (2, "virtual", "keyword"),
                (2, "side_", "variable.other.member"),
                (3, "int", "type.builtin"),
                (3, "main", "function"),
                (3, "return", "keyword.control.return"),
                (3, "nullptr", "constant.builtin"),
                (3, "Color", "namespace"),
                (3, "Red", "type.enum.variant"),
                (3, "twice", "function"),
            ],
        );
    }

    #[test]
    fn injection_rules_name_every_nested_language() {
        for language in Language::ALL {
            let template_text = language.template().map(|_| InjectionKind::TemplateText);
            let nested = language.nested().map(InjectionKind::Language);
            let nested: Vec<InjectionKind> = template_text.into_iter().chain(nested).collect();
            let injections = load_grammar(language)
                .ok()
                .and_then(|(grammar, _)| Injections::new(language, &grammar));
            let named = injections.map_or(Vec::new(), |injections| injections.kinds);
            let named: Option<Vec<InjectionKind>> = named.into_iter().collect();
            assert_eq!(named, Some(nested), "{language:?}");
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
        let mut canvas = Canvas::new(&(0..text.len()));
        for insert in twig_inserts(text) {
            paint_twig_insert(text, &insert, &mut canvas);
        }
        let classes = canvas.classes(0..text.len());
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

        // Постоянные и типы интерфейса - не методы, а в других языках значков нет.
        let interface_names = |language, text: &str| {
            let parsed = parse(&mut HashMap::new(), language, text.as_bytes());

            parsed.unwrap().interface_names
        };
        let rust = "trait T {\n    const N: usize;\n    type A;\n    fn a(&self) {}\n}\n";
        assert_eq!(interface_names(Language::Rust, rust), [at(0, 6), at(3, 7)]);
        let typescript = "interface A {\n  b: number;\n  c(): void;\n}\nclass D { e() {} }\n";
        assert_eq!(
            interface_names(Language::Typescript, typescript),
            [at(0, 10), at(2, 2)]
        );
        let java = "interface A {\n  void b();\n}\n";
        assert_eq!(interface_names(Language::Java, java), []);
    }

    #[test]
    fn imports_in_a_row_are_folded_in_their_languages() {
        let folds = |language, text: &str| {
            let parsed = parse(&mut HashMap::new(), language, text.as_bytes());

            parsed.unwrap().folds
        };
        assert_eq!(
            folds(Language::Rust, "use a;\nuse b;\nfn c() {}\n"),
            [(0, 1)]
        );
        assert_eq!(
            folds(
                Language::Typescript,
                "import a from 'a';\nimport b from 'b';\n"
            ),
            [(0, 1)]
        );
        assert_eq!(folds(Language::Python, "import a\nimport b\n"), [(0, 1)]);
        assert_eq!(folds(Language::Go, "import \"a\"\nimport \"b\"\n"), []);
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

    /// Сверяет участки текста на языках `languages`: строка, текст участка и его класс.
    fn assert_colored(languages: &[Language], text: &str, cases: &[(usize, &str, &str)]) {
        for &(line, part, kind) in cases {
            let line = colored(LanguageChain::new(languages), text, line);
            let kind = HighlightKind::of(kind).unwrap();
            assert!(has_span(&line, part, kind), "{part}: {line:?}");
        }
    }

    #[test]
    fn json_is_colored_around_two_template_languages() {
        let text = "// заметка\n\
            {\"pools\": {\"servers\": [ {{- range service \"a@<%= @location -%>|passing\" }} \
            \"{{ .Node }}:5001\",{{ end }} ]}, \"last\": true}\n";
        let languages = [Language::Erb, Language::Gotmpl, Language::Json];
        assert_colored(
            &languages,
            text,
            &[
                (0, "// заметка", "comment"),
                (1, "\"pools\"", "variable.other.member"),
                (1, "\"servers\"", "variable.other.member"),
                (1, "{{- ", "tag"),
                (1, "range", "keyword"),
                (1, "service", "function"),
                (1, "\"a@", "string"),
                (1, "<%=", "tag"),
                (1, "@location", "variable.other.member"),
                (1, "-%>", "tag"),
                (1, "|passing\"", "string"),
                (1, "\"", "string"),
                (1, "Node", "variable.other.member"),
                (1, ":5001\"", "string"),
                (1, "end", "keyword"),
                // Теги языку результата не видны: за ними JSON разобран дальше.
                (1, "\"last\"", "variable.other.member"),
                (1, "true", "constant.builtin.boolean"),
            ],
        );
    }

    #[test]
    fn code_of_templates_is_colored_by_its_language() {
        let erb = "<% if @on -%>\n<b id=\"<%= f(1) %>\">\n<% end %><%# к %>\n";
        assert_colored(
            &[Language::Erb, Language::Html],
            erb,
            &[
                (0, "if", "keyword"),
                (0, "-%>", "tag"),
                (1, "b", "tag"),
                (1, "id", "attribute"),
                (1, "f", "function"),
                (1, "1", "constant"),
                (2, "end", "keyword"),
                (2, "<%# к %>", "comment"),
            ],
        );
        let epp =
            "<%- | String $port | -%>\n[main]\n<% if $port { -%>\na = <%= $port %>\n<% } -%>\n";
        assert_colored(
            &[Language::Epp, Language::Ini],
            epp,
            &[
                (1, "main", "type"),
                (2, "if", "keyword"),
                (2, "$port", "variable"),
                (3, "a", "variable.other.member"),
                (3, "$port", "variable"),
            ],
        );
        let yaml =
            "a:\n  {{- range .b }}\n  - c: {{ .d | default 1 }}\n  {{- end }}\ne: \"x\" # к\n";
        assert_colored(
            &[Language::Gotmpl, Language::Yaml],
            yaml,
            &[
                (0, "a", "variable.other.member"),
                (1, "range", "keyword"),
                (2, "c", "variable.other.member"),
                (2, "default", "function"),
                (4, "e", "variable.other.member"),
                (4, "\"x\"", "string"),
                (4, "# к", "comment"),
            ],
        );
    }

    /// Язык результата бывает тем же, что язык кода: это два разных слоя.
    #[test]
    fn result_and_code_in_one_language_do_not_mix() {
        let text = "def a\n  <% if b %>1<% end %>\nend\n";
        assert_colored(
            &[Language::Erb, Language::Ruby],
            text,
            &[
                (0, "def", "keyword"),
                (1, "if", "keyword"),
                (1, "1", "constant"),
                (2, "end", "keyword"),
            ],
        );
    }

    /// Без языка результата текст вне тегов остаётся без цвета, а сворачивается только код.
    #[test]
    fn text_of_unknown_language_has_neither_colors_nor_folds() {
        let text = "слова\nслова\nслова\n<% if a %>\nслова\nслова\n<% end %>\n";
        let parsed = parse(&mut HashMap::new(), Language::Erb, text.as_bytes()).unwrap();
        assert!(parsed.colors[0].is_empty() && !parsed.colors[3].is_empty());
        assert_eq!(parsed.folds, [(3, 5)]);
    }

    #[test]
    fn nginx_is_colored_and_folded_by_its_blocks() {
        let text = "http {\n\
            upstream b { least_conn; }\n\
            map $a $b {\n\
            default 1;\n\
            '' \"x $c\";\n\
            }\n\
            server {\n\
            listen 443 ssl; # к\n\
            location ~* \\.(png|jpe?g)$ { expires 30d; }\n\
            return 301 https://$host/a;\n\
            gzip on;\n\
            }\n\
            }\n";
        assert_colored(
            &[Language::Nginx],
            text,
            &[
                (0, "http", "keyword"),
                (1, "upstream", "keyword"),
                (1, "least_conn", "variable.other.member"),
                (2, "$a", "variable.parameter"),
                (3, "default", "variable.other.member"),
                (4, "''", "string"),
                (4, "$c", "variable.parameter"),
                (7, "listen", "variable.other.member"),
                (7, "443", "constant.numeric"),
                (7, "# к", "comment"),
                (8, "location", "keyword"),
                (8, "~*", "operator"),
                (8, "\\.", "constant.character.escape"),
                (8, "30d", "constant.numeric"),
                (9, "return", "keyword"),
                (9, "$host", "variable.parameter"),
                (10, "on", "constant.builtin.boolean"),
            ],
        );
        let folds = parse(&mut HashMap::new(), Language::Nginx, text.as_bytes())
            .unwrap()
            .folds;
        assert_eq!(folds, [(0, 11), (2, 4), (6, 10)]);
    }

    #[test]
    fn nginx_is_colored_around_template_tags() {
        let text = "server {\n\
            listen <%= @port %>;\n\
            <% @paths.each do |path| -%>\n\
            location /<%= path %>/x { expires 1h; }\n\
            <% end -%>\n\
            }\n";
        assert_colored(
            &[Language::Erb, Language::Nginx],
            text,
            &[
                (0, "server", "keyword"),
                (1, "listen", "variable.other.member"),
                (1, "@port", "variable.other.member"),
                (2, "each", "function"),
                (3, "location", "keyword"),
                (3, "path", "variable"),
                (3, "expires", "variable.other.member"),
                (4, "end", "keyword"),
            ],
        );
    }

    /// Код между кусками разметки её языку не виден.
    #[test]
    fn script_with_php_inside_is_colored_by_both() {
        let text = "<script>let a = \"<?= $b ?>\", c = 1;</script>\n";
        assert_colored(
            &[Language::Php],
            text,
            &[
                (0, "let", "keyword"),
                (0, "$b", "variable"),
                (0, "1", "constant"),
            ],
        );
    }

    #[test]
    fn puppet_manifest_is_colored() {
        let text = "class web::site (String $root = '/srv') {\n\
            file { \"${root}/${facts['os']['name']}/$::fqdn\":\n\
            ensure => file, # заметка\n\
            }\n\
            if $x =~ /^a/ { fail('нет') } else { contain web::b }\n\
            }\n\
            define web::vhost { }\n\
            node 'a', default { }\n\
            /* блок */\n\
            class { 'c': mode => 1 }\n";
        let kind = |name| HighlightKind::of(name).unwrap();
        let (variable, keyword) = (kind("variable"), HighlightKind::Keyword);
        let cases = [
            (0, "class", keyword),
            (0, "site", HighlightKind::Type),
            (0, "String", HighlightKind::Type),
            (0, "$root", kind("variable.parameter")),
            (0, "'/srv'", HighlightKind::String),
            (1, "file", HighlightKind::Type),
            (1, "${", kind("punctuation.special")),
            (1, "root", variable),
            (1, "/", HighlightKind::String),
            (1, "facts", variable),
            (1, "'os'", HighlightKind::String),
            (1, "$::fqdn", variable),
            (2, "ensure", HighlightKind::Property),
            (2, "file", HighlightKind::Constant),
            (2, "# заметка", HighlightKind::Comment),
            (4, "if", keyword),
            (4, "$x", variable),
            (4, "/^a/", kind("string.regexp")),
            (4, "fail", HighlightKind::Function),
            (4, "else", keyword),
            (4, "contain", keyword),
            (6, "define", keyword),
            (6, "vhost", HighlightKind::Function),
            (7, "node", keyword),
            (7, "default", HighlightKind::Constant),
            (8, "/* блок */", HighlightKind::Comment),
            (9, "class", keyword),
            (9, "'c'", HighlightKind::String),
            (9, "mode", HighlightKind::Property),
        ];
        for (line, part, kind) in cases {
            let line = colored(Language::Puppet, text, line);
            assert!(has_span(&line, part, kind), "{part}: {line:?}");
        }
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
        for language in Language::ALL {
            let Some(marks) = language.comment_marks() else {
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
        let js = colored(Language::Javascript, "const a = `b ${1} c`; // к\n", 0);
        assert!(
            has_span(&js, "const", HighlightKind::Keyword)
                && has_span(&js, "// к", HighlightKind::Comment)
        );
        assert!(has_span(&js, "1", HighlightKind::Constant));
        let call = colored(Language::Javascript, "console.log(1);\n", 0);
        assert!(has_span(&call, "log", HighlightKind::Function));
        let ts = colored(Language::Typescript, "let a: number = 1;\n", 0);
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
}
