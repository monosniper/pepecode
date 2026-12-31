//! Языки. Всё, чем они различаются, - в описаниях `languages/<язык>/`: их вшивает сборка
//! (`build.rs`), и нового языка в коде нет.

use std::path::Path;

use pepe_core::{CommentMarks, IndentStyle, IndentationLayer};

include!(concat!(env!("OUT_DIR"), "/languages.rs"));

/// Описание языка из `language.toml` и правил рядом с ним.
struct Description {
    /// Имя директории описания.
    name: &'static str,
    title: &'static str,
    server_id: &'static str,
    /// Язык, под именем которого этот стоит в настройках.
    module: Language,
    comment: Option<CommentMarks>,
    indentation: IndentationLayer,
    parser: Option<CustomParser>,
    /// Чем язык форматируется, если в настройках не сказано другого.
    format: Option<&'static str>,
    /// Программа, которой его обычно форматируют.
    formatter: Option<&'static Formatter>,
    has_range_format: bool,
    hover: HoverRules,
    names: NameRules,
    has_docblocks: bool,
    /// Знаки строчных комментариев документации (`///` Rust).
    doc_line_comments: &'static [&'static str],
    nodes: NodeKinds,
    grammar: Option<GrammarRules>,
    /// Теги, если это язык шаблонов.
    template: Option<TemplateTags>,
    content: ContentSigns,
}

/// Теги языка шаблонов: вне их - текст на другом языке.
pub struct TemplateTags {
    /// Начало любого тега.
    pub open: &'static str,
    /// Конец любого тега.
    pub close: &'static str,
    /// Виды узлов дерева разбора с текстом вне тегов.
    pub text: &'static [&'static str],
    /// Очередь обработки: шаблон с меньшим номером обрабатывают раньше, и он - внешний.
    pub order: u32,
    /// Расширения, общие для разных шаблонов: какой это, видно по тегам в тексте.
    pub extensions: &'static [&'static str],
}

/// Признаки языка в тексте - регулярные выражения.
pub struct ContentSigns {
    /// Первая значимая строка без отступа.
    pub first_line: &'static [&'static str],
    /// Любая строка.
    pub any_line: &'static [&'static str],
    /// Расширения других языков, файлы которых с признаками этого - на этом языке.
    pub extensions: &'static [&'static str],
}

/// Грамматика языка и правила для неё.
pub struct GrammarRules {
    /// Имя файлов грамматики и её символа.
    pub name: &'static str,
    /// Из чего она собрана: крейт, а без крейта - язык, и его версия.
    pub version: &'static str,
    /// Правила подсветки, подробнее правил самой грамматики.
    pub highlights: &'static str,
    /// Добавка и к ним, и к правилам самой грамматики.
    pub extra_highlights: &'static str,
    /// Где в тексте лежат вложенные языки.
    pub injections: &'static str,
    /// Вложенные языки в порядке раскраски и их имена в правилах вставок.
    pub nested: &'static [(&'static str, Language)],
}

/// Разбор, которого нет у грамматик tree-sitter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomParser {
    /// Markdown целиком: у его грамматики tree-sitter два вложенных разбора, а подсветке хватает
    /// разметки CommonMark.
    Markdown,
    /// Переводы gettext целиком.
    Gettext,
    /// Вставки шаблона Twig поверх разбора грамматикой.
    Twig,
}

/// Виды узлов дерева разбора, которые редактор понимает.
#[derive(Clone, Copy, Debug)]
pub struct NodeKinds {
    /// Подключения: идущие подряд сворачиваются вместе.
    pub imports: &'static [&'static str],
    /// Узлы, объявляющие то, что реализуют в другом месте: интерфейс, трейт.
    pub interfaces: &'static [&'static str],
    /// Методы внутри них.
    pub methods: &'static [&'static str],
}

/// Что не показывать из блоков кода в подсказке сервера о слове.
#[derive(Clone, Copy, Debug)]
pub struct HoverRules {
    /// Строки, которых в подсказке не бывает.
    pub hidden: &'static [LinePattern],
    /// Обёртка, которую сервер добавляет к объявлению ради разбора. Если в блоке нет ничего, кроме
    /// неё, она остаётся.
    pub wrapper: &'static [LinePattern],
}

/// Как в языке пишутся имена типов: по этому имя из подсказки сервера становится полным.
#[derive(Clone, Copy, Debug)]
pub struct NameRules {
    /// Встроенные типы и значения: объявления в файлах у них нет.
    pub builtin_types: &'static [&'static str],
    /// Знак между частями полного имени.
    pub separator: &'static str,
    /// Слова, с которых начинается подключение имён.
    pub import_words: &'static [&'static str],
    /// Слово перед пространством имён файла.
    pub namespace_word: Option<&'static str>,
}

/// Образец строки кода; отступ и пробелы в конце строки не важны.
#[derive(Clone, Copy, Debug)]
pub enum LinePattern {
    Whole(&'static str),
    Start(&'static str),
    End(&'static str),
}

impl LinePattern {
    pub fn matches(self, line: &str) -> bool {
        let line = line.trim();
        match self {
            LinePattern::Whole(text) => line == text,
            LinePattern::Start(start) => line.starts_with(start),
            LinePattern::End(end) => line.ends_with(end),
        }
    }
}

/// Программа форматирования.
#[derive(Debug, PartialEq)]
pub struct Formatter {
    /// Имя в настройках и в `PATH`.
    pub name: &'static str,
    /// Где она лежит в проекте, который ставит её себе сам: пути от директории файла или любой
    /// выше.
    pub project_paths: &'static [&'static str],
    pub input: FormatterInput,
    /// Вместо `{file}` подставляется путь файла, вместо `{<имя>}` - значение из `values`.
    pub arguments: &'static [&'static str],
    /// Добавка к ним, чтобы отформатировать часть файла: `{start}` и `{end}` - её края в единицах
    /// UTF-16. Пусто - программа форматирует только целиком.
    pub range_arguments: &'static [&'static str],
    /// Файлы, рядом с ближайшим из которых программа запускается, а без них - в корне проекта.
    /// Пусто - в директории файла.
    pub work_files: &'static [&'static str],
    /// Файлы настроек, которые программа исполняет сама или через названные в них плагины. С
    /// `имя:ключ` это файл JSON, в котором есть такой ключ.
    pub code_files: &'static [&'static str],
    /// Слова, по которым узнаётся ошибка, если код выхода о ней не говорит.
    pub failure: Option<&'static str>,
    pub values: &'static [ProjectValue],
}

/// Как программа форматирования получает текст.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatterInput {
    /// Читает из stdin, пишет в stdout.
    Stdin,
    /// Правит на месте копию файла с тем же именем.
    Copy,
}

/// Значение для аргумента из файла проекта: то, что в кавычках на строке, которая начинается с
/// `key`.
#[derive(Debug, PartialEq)]
pub struct ProjectValue {
    pub name: &'static str,
    pub file: &'static str,
    pub key: &'static str,
    pub default: &'static str,
}

/// Встроенный языковой сервер.
pub struct ServerDescription {
    pub languages: &'static [Language],
    pub name: &'static str,
    pub command: &'static str,
    pub install: ServerInstall,
    /// Настройки `initialize` в JSON для окна просмотра, где открыт чужой код.
    pub review: Option<&'static str>,
    /// Наибольший файл в байтах, с которым сервер справляется; `None` - `MAX_SERVED_SIZE`.
    pub max_file_size: Option<usize>,
    /// Начала меток работ, которые сервер заводит ради вопросов, заданных редактором без просьбы
    /// пользователя.
    pub background_works: &'static [&'static str],
}

/// Как ставится встроенный сервер.
pub enum ServerInstall {
    Nothing,
    /// Способ теми же словами, что в настройках.
    Command(&'static str),
    /// Системный пакет: менеджер и имя пакета у него.
    Package(&'static [(&'static str, &'static str)]),
    /// Готовые сборки: система, адрес и SHA-256 архива.
    Builds {
        version: &'static str,
        builds: &'static [(&'static str, &'static str, &'static str)],
    },
}

/// Файл крупнее этого не подсвечивается: дерево разбора занимает около 22 байт на байт текста. В
/// пределе помещается код в 300 тыс. строк.
pub const MAX_HIGHLIGHTED_SIZE: usize = 12 << 20;
/// Файл крупнее этого серверу языка не показывается, если в описании сервера нет своего предела
/// (`max_file_mb`). До него и серверу PHP, и серверу JavaScript хватает около секунды, чтобы ответить
/// о слове после правки. Дальше `tsserver` держит гигабайты памяти, а PHPantom ищет замечания
/// десятки секунд: время растёт квадратично.
const MAX_SERVED_SIZE: usize = 2 << 20;
/// Предел размера файла у языков со своим разбором без дерева: на байт текста им нужен только байт
/// классов.
const CUSTOM_PARSER_LIMIT: usize = 32 << 20;

impl Language {
    /// Имена модулей языков в настройках, по порядку их номеров.
    pub const MODULES: [&'static str; Self::TABLE.len()] = {
        let mut names = [""; Self::TABLE.len()];
        let mut index = 0;
        while index < names.len() {
            names[index] = Self::TABLE[index].1;
            index += 1;
        }
        names
    };

    fn description(self) -> &'static Description {
        &DESCRIPTIONS[self as usize]
    }

    /// Язык файла по имени и расширению. У шаблона это язык шаблона, а все языки его текста знает
    /// `LanguageChain`.
    pub fn of(path: &Path) -> Option<Self> {
        // Имя бывает и не в UTF-8, а расширение у него при этом понятное.
        let by_name = path.file_name()?.to_str().and_then(Self::by_file_name);
        let extension = extension_of(path);
        let by_extension = extension.and_then(|extension| Self::by_extension(&extension));

        // `.env.erb` - шаблон, хотя начинается, как `.env.local`.
        (by_extension.filter(|language| language.template().is_some()))
            .or(by_name)
            .or(by_extension)
    }

    /// Язык по имени, которым его называют в разметке: имя директории описания, имя для языковых
    /// серверов или расширение.
    pub fn by_name(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        let named = (Self::TABLE.iter())
            .find(|(language, module)| *module == name || language.id() == name)
            .map(|&(language, _)| language);

        named.or_else(|| Self::by_extension(&name))
    }

    /// Язык по имени его описания - так его называют настройки.
    pub fn named(name: &str) -> Option<Self> {
        (Self::ALL.into_iter()).find(|language| language.name() == name)
    }

    /// Имя описания языка.
    pub fn name(self) -> &'static str {
        self.description().name
    }

    /// Название языка для строки статуса.
    pub fn title(self) -> &'static str {
        self.description().title
    }

    /// Имя языка, каким его знают языковые серверы.
    pub fn id(self) -> &'static str {
        self.description().server_id
    }

    /// Знаки комментария языка: строчного, а если его нет - блочного. `None` - комментариев в языке
    /// нет.
    pub fn comment_marks(self) -> Option<CommentMarks> {
        self.description().comment
    }

    /// Отступ, принятый в языке.
    pub fn indentation(self) -> IndentationLayer {
        self.description().indentation
    }

    /// Наибольший файл, который подсвечивается.
    pub fn limit(self) -> usize {
        match self.grammar() {
            None => CUSTOM_PARSER_LIMIT,
            Some(_) => MAX_HIGHLIGHTED_SIZE,
        }
    }

    /// Наибольший файл, который показывается серверу языка.
    pub fn served_limit(self) -> usize {
        match self.grammar() {
            None => CUSTOM_PARSER_LIMIT,
            Some(_) => {
                (self.server().and_then(|server| server.max_file_size)).unwrap_or(MAX_SERVED_SIZE)
            }
        }
    }

    /// Встроенный сервер языка.
    fn server(self) -> Option<&'static ServerDescription> {
        let module = self.description().module;

        SERVERS.iter().find(|it| it.languages.contains(&module))
    }

    /// Начала меток работ, которые сервер языка заводит ради фоновых вопросов редактора.
    pub fn background_works(self) -> &'static [&'static str] {
        self.server().map_or(&[], |server| server.background_works)
    }

    /// Номер модуля языка в `MODULES`.
    pub fn module(self) -> usize {
        let module = self.description().module;
        let index = (Self::TABLE.iter()).position(|&(language, _)| language == module);

        index.expect("модуль языка есть в таблице")
    }

    /// Красят ли язык правила рядом с его грамматикой `grammar`: своих правил в описании нет или
    /// вместе с добавкой к этой грамматике они не подходят.
    pub fn needs_grammar_highlights(self, grammar: &tree_sitter::Language) -> bool {
        self.grammar().is_none_or(|rules| {
            rules.highlights.is_empty()
                || tree_sitter::Query::new(
                    grammar,
                    &format!("{}\n{}", rules.highlights, rules.extra_highlights),
                )
                .is_err()
        })
    }

    pub fn grammar(self) -> Option<&'static GrammarRules> {
        self.description().grammar.as_ref()
    }

    /// Языки, которые встречаются внутри текста на этом, в порядке раскраски.
    pub fn nested(self) -> impl Iterator<Item = Self> {
        let nested = self.grammar().map_or(&[][..], |grammar| grammar.nested);

        nested.iter().map(|&(_, language)| language)
    }

    /// Теги языка шаблонов; `None` - язык не для шаблонов.
    pub fn template(self) -> Option<&'static TemplateTags> {
        self.description().template.as_ref()
    }

    /// Признаки, по которым язык узнаётся в тексте.
    pub fn content_signs(self) -> &'static ContentSigns {
        &self.description().content
    }

    pub fn custom_parser(self) -> Option<CustomParser> {
        self.description().parser
    }

    /// Чем язык принято форматировать - словами настройки `format.<язык>`.
    pub fn format(self) -> Option<&'static str> {
        self.description().format
    }

    /// Программа, которой язык обычно форматируют, даже если по умолчанию это делает сервер.
    pub fn formatter(self) -> Option<&'static Formatter> {
        self.description().formatter
    }

    /// Умеют ли программы форматировать часть файла на этом языке.
    pub fn has_range_format(self) -> bool {
        self.description().has_range_format
    }

    /// Что не показывать из ответа сервера в подсказке о слове.
    pub fn hover_rules(self) -> HoverRules {
        self.description().hover
    }

    /// Как пишутся имена типов.
    pub fn name_rules(self) -> NameRules {
        self.description().names
    }

    /// Оформляются ли докблоки языка.
    pub fn has_docblocks(self) -> bool {
        self.description().has_docblocks
    }

    /// Знаки строчных комментариев документации: строки с ними подряд над объявлением - его
    /// описание.
    pub fn doc_line_comments(self) -> &'static [&'static str] {
        self.description().doc_line_comments
    }

    pub fn node_kinds(self) -> NodeKinds {
        self.description().nodes
    }

    /// Имена грамматик и языки, которые ими пользуются: сначала языки со своим модулем настроек.
    pub fn grammars() -> Vec<(&'static GrammarRules, Vec<Self>)> {
        let mut grammars: Vec<(&GrammarRules, Vec<Self>)> = Vec::new();
        for language in Self::ALL {
            let Some(rules) = language.grammar() else {
                continue;
            };
            match (grammars.iter_mut()).find(|(grammar, _)| grammar.name == rules.name) {
                Some((_, languages)) => languages.push(language),
                None => grammars.push((rules, vec![language])),
            }
        }

        grammars
    }
}

/// Расширение файла в нижнем регистре.
pub(super) fn extension_of(path: &Path) -> Option<String> {
    Some(path.extension()?.to_str()?.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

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
    fn extension_names_the_language_of_a_name_outside_utf8() {
        let name = crate::platform::os_str(b"\xf4\xe0\xe9\xeb.php").unwrap();
        assert_eq!(Language::of(Path::new(name)), Some(Language::Php));
    }

    #[test]
    fn descriptions_differ_where_the_languages_do() {
        assert_eq!(Language::ALL.last(), Some(&Language::Tsx));
        assert_eq!(
            (Language::Tsx.id(), Language::Go.id()),
            ("typescriptreact", "go")
        );
        assert_eq!(
            (Language::Cpp.title(), Language::Po.title()),
            ("C++", "gettext")
        );
        let marks =
            |language: Language| (language.comment_marks()).map(|marks| (marks.open, marks.close));
        assert_eq!(marks(Language::Rust), Some(("//", None)));
        assert_eq!(marks(Language::Css), Some(("/*", Some("*/"))));
        assert_eq!(marks(Language::Json), None);
        let limits = |language: Language| (language.limit(), language.served_limit());
        assert_eq!(
            limits(Language::Po),
            (CUSTOM_PARSER_LIMIT, CUSTOM_PARSER_LIMIT)
        );
        assert_eq!(
            limits(Language::Go),
            (MAX_HIGHLIGHTED_SIZE, MAX_SERVED_SIZE)
        );
        let indentation = Language::Rust.indentation();
        assert_eq!(
            (indentation.style, indentation.size),
            (Some(IndentStyle::Spaces), Some(4))
        );
        for language in [Language::Php, Language::Javascript, Language::Tsx] {
            assert!(language.has_docblocks(), "{language:?}");
        }
        assert!(!Language::Rust.has_docblocks());
        assert_eq!(Language::Rust.doc_line_comments(), ["///"]);
        assert_eq!(Language::Php.doc_line_comments(), [] as [&str; 0]);
        let nested = |language: Language| language.nested().collect::<Vec<_>>();
        assert_eq!(nested(Language::Php), [Language::Html]);
        assert_eq!(
            nested(Language::Twig),
            [Language::Javascript, Language::Css]
        );
        assert_eq!(nested(Language::Rust), []);
    }

    /// Предел из описания сервера действует у всех его языков, а у остальных - общий. Серверу
    /// показывают только то, что подсвечивается.
    #[test]
    fn served_limit_comes_from_the_server_description() {
        assert!(SERVERS.iter().any(|server| server.max_file_size.is_some()));
        for server in &SERVERS {
            let limit = server.max_file_size.unwrap_or(MAX_SERVED_SIZE);
            for language in Language::ALL {
                let module = Language::TABLE[language.module()].0;
                if language.grammar().is_some() && server.languages.contains(&module) {
                    assert_eq!(language.served_limit(), limit, "{language:?}");
                    assert!(limit <= language.limit(), "{language:?}");
                }
            }
        }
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
