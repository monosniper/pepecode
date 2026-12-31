//! Собирает описания языков `languages/<язык>/language.toml` в перечисление `Language` и таблицы
//! при нём. Результат - `OUT_DIR/languages.rs`, его подключает `lang/languages.rs`. Там же - версии
//! грамматик: с ними сверяются метки собранных (`lang::grammars`). Сами грамматики собирает
//! `tools/grammars.py` в `grammars` рядом с программой.

use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use toml::{Table, Value};

/// Что можно написать в `language.toml`: опечатка в имени не остаётся незамеченной. Значки и
/// `library_dirs` читает сборка `pepe-ui`.
const KEYS: &[&str] = &[
    "name",
    "order",
    "module",
    "server_id",
    "extensions",
    "files",
    "line_comment",
    "block_comment",
    "indent",
    "tab_width",
    "parser",
    "nested",
    "docblocks",
    "doc_line_comment",
    "imports",
    "interfaces",
    "methods",
    "format",
    "range_format",
    "icon",
    "icon_color",
    "file_icons",
    "library_dirs",
    "build_dirs",
    "hover",
    "names",
    "formatter",
    "grammar",
    "server",
    "template",
    "content",
];
const TEMPLATE_KEYS: &[&str] = &["open", "close", "text", "order", "extensions"];
const CONTENT_KEYS: &[&str] = &["first_line", "any_line", "extensions"];
const HOVER_KEYS: &[&str] = &["hidden", "wrapper"];
const NAMES_KEYS: &[&str] = &[
    "builtin_types",
    "separator",
    "import_words",
    "namespace_word",
];
const FORMATTER_KEYS: &[&str] = &[
    "name",
    "order",
    "project_paths",
    "input",
    "arguments",
    "range_arguments",
    "work_files",
    "failure",
    "values",
];
const VALUE_KEYS: &[&str] = &["file", "key", "default"];
const GRAMMAR_KEYS: &[&str] = &["name", "crate", "version", "source", "highlights"];
const SERVER_KEYS: &[&str] = &[
    "name",
    "command",
    "install",
    "package",
    "version",
    "builds",
    "review",
    "max_file_mb",
    "background_works",
];
/// Менеджеры пакетов, имена которых бывают в `package` сервера.
const PACKAGE_KEYS: &[&str] = &["apt"];
const BUILD_KEYS: &[&str] = &["system", "url", "sha256"];

/// Язык: имя его директории и описание.
struct Folder {
    name: String,
    directory: PathBuf,
    table: Table,
}

impl Folder {
    fn read(directory: PathBuf) -> Self {
        let name = (directory.file_name()).and_then(|name| name.to_str());
        let name = name.expect("имя директории языка - не UTF-8").to_owned();
        let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        assert!(
            name.starts_with(|first: char| first.is_ascii_lowercase())
                && name.bytes().all(is_plain),
            "{name}: имя директории языка - строчные латинские буквы и цифры"
        );
        let path = directory.join("language.toml");
        let text = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
        let table = text
            .parse()
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let folder = Self {
            name,
            directory,
            table,
        };
        folder.check_keys(&folder.table, KEYS);
        if let Some(grammar) = folder.grammar() {
            folder.check_keys(grammar, GRAMMAR_KEYS);
        }
        if let Some(server) = folder.server() {
            folder.check_keys(server, SERVER_KEYS);
        }
        for (key, known_keys) in [
            ("hover", HOVER_KEYS),
            ("names", NAMES_KEYS),
            ("template", TEMPLATE_KEYS),
            ("content", CONTENT_KEYS),
        ] {
            if let Some(table) = folder.subtable(key) {
                folder.check_keys(table, known_keys);
            }
        }
        if let Some(formatter) = folder.formatter() {
            folder.check_keys(formatter, FORMATTER_KEYS);
        }

        folder
    }

    fn check_keys(&self, table: &Table, known_keys: &[&str]) {
        for key in table.keys() {
            assert!(
                known_keys.contains(&key.as_str()),
                "{}: поле {key}",
                self.name
            );
        }
    }

    fn text(&self, key: &str) -> Option<&str> {
        text(&self.name, &self.table, key)
    }

    fn texts(&self, key: &str) -> Vec<&str> {
        texts(&self.name, &self.table, key)
    }

    /// Поле "да или нет"; без него - нет.
    fn flag(&self, key: &str) -> bool {
        self.table.get(key).is_some_and(|value| {
            let value = value.as_bool();

            value.unwrap_or_else(|| panic!("{}: {key} - не true и не false", self.name))
        })
    }

    fn number(&self, key: &str) -> Option<i64> {
        number(&self.name, &self.table, key)
    }

    /// Таблица `key` описания, если она есть.
    fn subtable(&self, key: &str) -> Option<&Table> {
        self.table.get(key).map(|table| {
            let table = table.as_table();

            table.unwrap_or_else(|| panic!("{}: {key} - не таблица", self.name))
        })
    }

    /// Грамматика, описанная в этой директории.
    fn grammar(&self) -> Option<&Table> {
        self.table.get("grammar").and_then(Value::as_table)
    }

    /// Сервер, описанный в этой директории.
    fn server(&self) -> Option<&Table> {
        self.table.get("server").and_then(Value::as_table)
    }

    /// Программа форматирования, описанная в этой директории.
    fn formatter(&self) -> Option<&Table> {
        self.table.get("formatter").and_then(Value::as_table)
    }

    /// Модуль настроек, в который входит язык.
    fn module(&self) -> &str {
        self.text("module").unwrap_or(&self.name)
    }

    fn variant(&self) -> String {
        variant(&self.name)
    }

    /// Правила из файла `name` рядом с описанием, а без него - из директории `owner`, чьей
    /// грамматикой язык пользуется; файла может и не быть.
    fn rules(&self, name: &str, owner: &Folder) -> String {
        let mut paths = [self, owner]
            .map(|folder| folder.directory.join(name))
            .into_iter();
        match paths.find(|path| path.exists()) {
            Some(path) => format!("include_str!({:?})", path.display().to_string()),
            None => "\"\"".into(),
        }
    }
}

fn text<'a>(folder: &str, table: &'a Table, key: &str) -> Option<&'a str> {
    table.get(key).map(|value| {
        value
            .as_str()
            .unwrap_or_else(|| panic!("{folder}: {key} - не строка"))
    })
}

fn number(folder: &str, table: &Table, key: &str) -> Option<i64> {
    table.get(key).map(|value| {
        value
            .as_integer()
            .unwrap_or_else(|| panic!("{folder}: {key} - не число"))
    })
}

fn texts<'a>(folder: &str, table: &'a Table, key: &str) -> Vec<&'a str> {
    let values = table.get(key).map(|value| {
        let values = value.as_array();

        values.unwrap_or_else(|| panic!("{folder}: {key} - не список"))
    });

    (values.into_iter().flatten())
        .map(|value| {
            let text = value.as_str();

            text.unwrap_or_else(|| panic!("{folder}: в {key} не строка"))
        })
        .collect()
}

fn required<'a>(folder: &str, table: &'a Table, key: &str) -> &'a str {
    text(folder, table, key).unwrap_or_else(|| panic!("{folder}: нет поля {key}"))
}

/// Имя языка в перечислении: имя директории с большой буквы.
fn variant(folder: &str) -> String {
    let (first, rest) = folder.split_at(1);

    first.to_uppercase() + rest
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = root.canonicalize().expect("корень репозитория");
    let languages = root.join("languages");
    println!("cargo:rerun-if-changed={}", languages.display());
    let mut folders: Vec<Folder> = (fs::read_dir(&languages).expect("директория languages"))
        .map(|entry| entry.expect("директория languages").path())
        .filter(|path| path.is_dir())
        .map(Folder::read)
        .collect();
    // Языки без номера идут после пронумерованных по алфавиту.
    folders.sort_by(|a, b| {
        let key = |folder: &Folder| {
            (
                folder.number("order").unwrap_or(i64::MAX),
                folder.name.clone(),
            )
        };

        key(a).cmp(&key(b))
    });
    let out_directory = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    fs::write(out_directory.join("languages.rs"), generated(&folders))
        .expect("запись languages.rs");
    let grammars = profile_directory(&out_directory).join("grammars");
    build_grammars(&root, &grammars);
    // Программа ищет грамматики рядом с собой, а у тестов, которые лежат глубже, путь вшит.
    if env::var_os("CARGO_FEATURE_TESTS").is_some() {
        println!("cargo:rustc-env=PEPE_GRAMMARS={}", grammars.display());
    }
}

/// Каталог, куда cargo кладёт программу: в нём лежит `build`, а внутри - `OUT_DIR`.
fn profile_directory(out_directory: &Path) -> &Path {
    let build = (out_directory.ancestors()).find(|path| path.file_name() == Some("build".as_ref()));

    (build.and_then(Path::parent)).expect("OUT_DIR не внутри каталога build")
}

/// Собирает грамматики в `directory`. Собранное из того же и целое остаётся как есть.
fn build_grammars(root: &Path, directory: &Path) {
    let script = root.join("tools/grammars.py");
    println!("cargo:rerun-if-changed={}", script.display());
    println!("cargo:rerun-if-env-changed=CC");
    let output = (Command::new("python3").arg(&script).arg(directory).output())
        .unwrap_or_else(|error| panic!("грамматикам нужна программа python3: {error}"));
    assert!(
        output.status.success(),
        "tools/grammars.py не собрал грамматики:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // Удалённый или изменённый руками файл набора собирает следующая сборка. Время у файлов - как у
    // скрипта: свежее собственного запуска cargo принял бы за правку и собрал бы крейт ещё раз.
    let time = fs::metadata(&script).and_then(|metadata| metadata.modified());
    let time = time.expect("время tools/grammars.py");
    for entry in fs::read_dir(directory).expect("каталог грамматик") {
        let path = entry.expect("каталог грамматик").path();
        let file = fs::File::open(&path).expect("файл грамматики");
        file.set_modified(time).expect("время файла грамматики");
        println!("cargo:rerun-if-changed={}", path.display());
    }
}

/// Версия грамматики `grammar` из директории `folder`: крейт, а без крейта - язык, и его версия. То
/// же пишет в метку `tools/grammars.py`.
fn grammar_version(folder: &Folder, grammar: &Table) -> String {
    let source = text(&folder.name, grammar, "crate").unwrap_or(&folder.name);

    format!("{source}@{}", required(&folder.name, grammar, "version"))
}

fn generated(folders: &[Folder]) -> String {
    let by_name: BTreeMap<&str, &Folder> = (folders.iter())
        .map(|folder| (folder.name.as_str(), folder))
        .collect();
    let named = |folder: &Folder, name: &str| -> String {
        assert!(
            by_name.contains_key(name),
            "{}: нет языка {name}",
            folder.name
        );

        variant(name)
    };
    let mut out = String::from(
        "/// Язык текста. Порядок - порядок номеров `order` в описаниях.\n\
         #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]\npub enum Language {\n",
    );
    for folder in folders {
        writeln!(
            out,
            "    /// {}.\n    {},",
            required(&folder.name, &folder.table, "name"),
            folder.variant()
        )
        .unwrap();
    }
    let modules: Vec<&Folder> = (folders.iter())
        .filter(|folder| folder.module() == folder.name)
        .collect();
    writeln!(
        out,
        "}}\n\nimpl Language {{\n    /// Языки и имена их модулей в настройках; номер модуля - место в таблице.\n    \
         pub const TABLE: [(Self, &'static str); {}] = [",
        modules.len()
    )
    .unwrap();
    for folder in &modules {
        writeln!(
            out,
            "        (Self::{}, {:?}),",
            folder.variant(),
            folder.name
        )
        .unwrap();
    }
    out += "    ];\n";
    let others = folders
        .iter()
        .filter(|folder| folder.module() != folder.name);
    let all = modules.iter().copied().chain(others);
    let all: Vec<String> = all
        .map(|folder| format!("Self::{}", folder.variant()))
        .collect();
    writeln!(
        out,
        "    /// Все языки: сначала те, у кого свой модуль.\n    pub const ALL: [Self; {}] = [{}];\n",
        all.len(),
        all.join(", ")
    )
    .unwrap();
    out += &file_names(folders);
    writeln!(
        out,
        "\n    /// Директории с собранным: `build_dirs` всех языков.\n    \
         pub const BUILD_DIRS: &[&'static str] = &{:?};",
        Vec::from_iter(build_dirs(folders))
    )
    .unwrap();
    out += "}\n\n";
    let formatters = Formatters::new(folders);
    writeln!(
        out,
        "static DESCRIPTIONS: [Description; {}] = [",
        folders.len()
    )
    .unwrap();
    for folder in folders {
        let module = named(folder, folder.module());
        // Язык с чужой грамматикой берёт у неё и правила, и вложенные языки, если нет своих.
        let grammar_folder = match folder.table.get("grammar") {
            None => None,
            Some(Value::String(name)) => {
                named(folder, name);

                Some(by_name[name.as_str()])
            }
            Some(_) => Some(folder),
        };
        let own_grammar = |folder: &Folder| {
            let grammar = folder.grammar();
            let grammar =
                grammar.unwrap_or_else(|| panic!("{}: нет своей грамматики", folder.name));
            let name = text(&folder.name, grammar, "name").unwrap_or(&folder.name);

            format!(
                "name: {name:?}, version: {:?}",
                grammar_version(folder, grammar)
            )
        };
        let grammar = grammar_folder.map(|owner| {
            let nested_owner = match folder.table.contains_key("nested") {
                true => folder,
                false => owner,
            };
            let nested: Vec<String> = (nested_owner.texts("nested").iter())
                .map(|name| format!("({name:?}, Language::{})", named(folder, name)))
                .collect();

            format!(
                "GrammarRules {{ {}, highlights: {}, extra_highlights: {}, injections: {}, nested: &[{}] }}",
                own_grammar(owner),
                folder.rules("highlights.scm", owner),
                folder.rules("highlights-extra.scm", owner),
                folder.rules("injections.scm", owner),
                nested.join(", "),
            )
        });
        writeln!(
            out,
            "    Description {{\n        name: {:?},\n        title: {:?},\n        server_id: {:?},\n        \
             module: Language::{module},\n        comment: {},\n        indentation: {},\n        \
             parser: {},\n        format: {},\n        formatter: {},\n        has_range_format: {},\n        hover: {},\n        names: {},\n        has_docblocks: {},\n        doc_line_comments: &{:?},\n        nodes: NodeKinds {{ imports: &{:?}, \
             interfaces: &{:?}, methods: &{:?} }},\n        grammar: {},\n        template: {},\n        content: {},\n    }},",
            folder.name,
            required(&folder.name, &folder.table, "name"),
            folder.text("server_id").unwrap_or(&folder.name),
            comment(folder),
            indentation(folder),
            option(
                folder
                    .text("parser")
                    .map(|parser| format!("CustomParser::{}", variant(parser)))
            ),
            option(folder.text("format").map(|format| format!("{format:?}"))),
            option(formatters.usual(folder)),
            folder.flag("range_format"),
            hover(folder),
            names(folder),
            folder.flag("docblocks"),
            folder.texts("doc_line_comment"),
            folder.texts("imports"),
            folder.texts("interfaces"),
            folder.texts("methods"),
            option(grammar),
            option(template(folder)),
            content(folder),
        )
        .unwrap();
    }
    out += "];\n\n";
    out += &formatters.code();
    out += &servers(&modules, &by_name);

    out
}

fn option(value: Option<String>) -> String {
    value.map_or("None".into(), |value| format!("Some({value})"))
}

/// Знаки комментария: строчного, а если его нет - блочного.
fn comment(folder: &Folder) -> String {
    let block = folder.texts("block_comment");
    assert!(
        matches!(block.len(), 0 | 2),
        "{}: в block_comment два знака",
        folder.name
    );
    let marks = match (folder.text("line_comment"), &block[..]) {
        (Some(open), _) => Some(format!("CommentMarks {{ open: {open:?}, close: None }}")),
        (None, [open, close]) => Some(format!(
            "CommentMarks {{ open: {open:?}, close: Some({close:?}) }}"
        )),
        _ => None,
    };

    option(marks)
}

/// Отступ по умолчанию: `indent` - число пробелов или `"tab"`, как в настройках.
fn indentation(folder: &Folder) -> String {
    let (style, size) = match folder.table.get("indent") {
        None => (None, None),
        Some(Value::String(tab)) if tab == "tab" => (Some("Tabs"), None),
        Some(Value::Integer(size @ 1..=16)) => (Some("Spaces"), Some(size)),
        Some(other) => panic!("{}: отступ {other:?}", folder.name),
    };

    format!(
        "IndentationLayer {{ style: {}, size: {}, tab_width: {} }}",
        option(style.map(|style| format!("IndentStyle::{style}"))),
        option(size.map(i64::to_string)),
        option(folder.number("tab_width").map(|width| width.to_string())),
    )
}

/// Имена директорий, в которые языки складывают собранное.
fn build_dirs(folders: &[Folder]) -> BTreeSet<&str> {
    let mut names = BTreeSet::new();
    for folder in folders {
        for name in folder.texts("build_dirs") {
            assert!(
                !name.is_empty() && !name.contains('/'),
                "{}: в build_dirs имена директорий, а не пути: {name:?}",
                folder.name
            );
            names.insert(name);
        }
    }

    names
}

/// Что не показывать из кода в подсказке о слове.
fn hover(folder: &Folder) -> String {
    let no_rules = Table::new();
    let table = folder.subtable("hover").unwrap_or(&no_rules);
    // `*` на краю - любой текст; в середине строки он ничего не значит, и это скорее ошибка.
    let pattern = |text: &str| {
        let (kind, mark) = match (text.strip_prefix('*'), text.strip_suffix('*')) {
            (None, None) => ("Whole", text),
            (Some(end), None) => ("End", end),
            (None, Some(start)) => ("Start", start),
            (Some(_), Some(_)) => ("", ""),
        };
        assert!(
            !mark.is_empty() && !mark.contains('*'),
            "{}: в hover {text:?} - нужен текст, `текст*` или `*текст`",
            folder.name
        );

        format!("LinePattern::{kind}({mark:?})")
    };
    let patterns = |key| {
        let patterns = texts(&folder.name, table, key);

        Vec::from_iter(patterns.into_iter().map(pattern)).join(", ")
    };

    format!(
        "HoverRules {{ hidden: &[{}], wrapper: &[{}] }}",
        patterns("hidden"),
        patterns("wrapper")
    )
}

/// Как в языке пишутся имена типов.
fn names(folder: &Folder) -> String {
    let no_rules = Table::new();
    let table = folder.subtable("names").unwrap_or(&no_rules);

    format!(
        "NameRules {{ builtin_types: &{:?}, separator: {:?}, import_words: &{:?}, namespace_word: {:?} }}",
        texts(&folder.name, table, "builtin_types"),
        text(&folder.name, table, "separator").unwrap_or("."),
        texts(&folder.name, table, "import_words"),
        text(&folder.name, table, "namespace_word"),
    )
}

/// Теги языка-шаблона.
fn template(folder: &Folder) -> Option<String> {
    let table = folder.subtable("template")?;
    let sign = |key| {
        let sign = required(&folder.name, table, key);
        assert!(!sign.is_empty(), "{}: пустой {key}", folder.name);

        sign
    };
    let order = number(&folder.name, table, "order");
    let order = order.unwrap_or_else(|| panic!("{}: в template нет поля order", folder.name));

    let text_nodes = texts(&folder.name, table, "text");
    assert!(
        !text_nodes.is_empty(),
        "{}: в template нет поля text",
        folder.name
    );

    Some(format!(
        "TemplateTags {{ text: &{text_nodes:?}, open: {:?}, close: {:?}, order: {order}, extensions: &{:?} }}",
        sign("open"),
        sign("close"),
        texts(&folder.name, table, "extensions"),
    ))
}

/// Признаки, по которым язык узнаётся в тексте.
fn content(folder: &Folder) -> String {
    let no_signs = Table::new();
    let table = folder.subtable("content").unwrap_or(&no_signs);
    let list = |key| texts(&folder.name, table, key);

    format!(
        "ContentSigns {{ first_line: &{:?}, any_line: &{:?}, extensions: &{:?} }}",
        list("first_line"),
        list("any_line"),
        list("extensions"),
    )
}

/// Программы форматирования из описаний по порядку `order`.
struct Formatters<'a>(Vec<(&'a Folder, &'a Table)>);

impl<'a> Formatters<'a> {
    fn new(folders: &'a [Folder]) -> Self {
        let own = |folder: &'a Folder| Some((folder, folder.formatter()?));
        let mut formatters: Vec<_> = folders.iter().filter_map(own).collect();
        formatters.sort_by_key(|(folder, table)| {
            let order = table.get("order").map(|order| {
                let order = order.as_integer();

                order.unwrap_or_else(|| panic!("{}: order - не число", folder.name))
            });

            order.unwrap_or(i64::MAX)
        });
        let formatters = Self(formatters);
        let mut names = BTreeSet::new();
        for (folder, table) in &formatters.0 {
            let name = required(&folder.name, table, "name");
            assert!(
                names.insert(name),
                "{}: программа форматирования {name} уже описана",
                folder.name
            );
        }

        formatters
    }

    /// Программа, которой обычно форматируют язык: своя, другого языка или названная в `format`.
    fn usual(&self, folder: &Folder) -> Option<String> {
        let named = |name: &str| {
            (self.0.iter())
                .position(|(folder, table)| required(&folder.name, table, "name") == name)
        };
        let by_format = folder.text("format").filter(|format| *format != "server");
        let by_format = by_format.map(|format| {
            named(format)
                .unwrap_or_else(|| panic!("{}: format - нет программы {format:?}", folder.name))
        });
        let owner = match folder.table.get("formatter") {
            None => return by_format.map(|index| format!("&FORMATTERS[{index}]")),
            Some(Value::Table(_)) => &folder.name,
            Some(Value::String(owner)) => owner,
            Some(_) => panic!("{}: formatter - таблица или директория языка", folder.name),
        };
        let index = (self.0.iter()).position(|(folder, _)| folder.name == *owner);
        let index = index
            .unwrap_or_else(|| panic!("{}: у {owner} нет программы форматирования", folder.name));

        Some(format!("&FORMATTERS[{index}]"))
    }

    fn code(&self) -> String {
        let formatters: Vec<String> = (self.0.iter())
            .map(|(folder, table)| formatter(folder, table))
            .collect();

        format!(
            "/// Программы форматирования, которые редактор умеет запускать сам.\n\
             pub static FORMATTERS: [Formatter; {}] = [\n{}];\n\n",
            formatters.len(),
            formatters.concat()
        )
    }
}

/// Имена в фигурных скобках из аргумента `argument`.
fn placeholders(argument: &str) -> impl Iterator<Item = &str> {
    let parts = argument.split('{').skip(1);

    parts.map(move |part| {
        let closed = part.split_once('}');

        closed.map_or_else(
            || panic!("в {argument:?} не закрыта скобка"),
            |(name, _)| name,
        )
    })
}

fn formatter(folder: &Folder, table: &Table) -> String {
    let name = &folder.name;
    let input = match text(name, table, "input").unwrap_or("stdin") {
        "stdin" => "Stdin",
        "copy" => "Copy",
        other => panic!("{name}: input - stdin или copy, а не {other:?}"),
    };
    let values = table.get("values").map(|values| {
        let values = values.as_table();

        values.unwrap_or_else(|| panic!("{name}: values - не таблица"))
    });
    let values: Vec<_> = values.into_iter().flatten().collect();
    let list = |key, known_names: &[&str]| {
        let arguments = texts(name, table, key);
        for argument in &arguments {
            for placeholder in placeholders(argument) {
                assert!(
                    known_names.contains(&placeholder),
                    "{name}: в {key} неизвестное {{{placeholder}}}, есть {}",
                    known_names.join(", ")
                );
            }
        }

        arguments
    };
    assert!(
        values.iter().all(|(name, _)| *name != "file"),
        "{name}: {{file}} - путь файла, и значения с таким именем быть не может"
    );
    let value_names = values.iter().map(|(name, _)| name.as_str());
    let known_names: Vec<&str> = ["file"].into_iter().chain(value_names).collect();
    let arguments = list("arguments", &known_names);
    assert!(
        input != "Copy" || arguments.iter().any(|argument| argument.contains("{file}")),
        "{name}: у программы с input = \"copy\" в arguments нет {{file}}"
    );
    let range_arguments = list("range_arguments", &["start", "end"]);
    let project_paths = texts(name, table, "project_paths");
    for path in &project_paths {
        assert!(
            !path.is_empty() && !path.starts_with('/'),
            "{name}: в project_paths пути от директории проекта: {path:?}"
        );
    }
    let values: Vec<String> = (values.iter())
        .map(|(key, value)| {
            let value = value.as_table();
            let value = value.unwrap_or_else(|| panic!("{name}: values.{key} - не таблица"));
            folder.check_keys(value, VALUE_KEYS);
            let field = |field| required(name, value, field);

            format!(
                "ProjectValue {{ name: {key:?}, file: {:?}, key: {:?}, default: {:?} }}",
                field("file"),
                field("key"),
                field("default")
            )
        })
        .collect();

    format!(
        "    Formatter {{\n        name: {:?},\n        project_paths: &{project_paths:?},\n        \
         input: FormatterInput::{input},\n        arguments: &{arguments:?},\n        \
         range_arguments: &{range_arguments:?},\n        work_files: &{:?},\n        \
         failure: {:?},\n        values: &[{}],\n    }},\n",
        required(name, table, "name"),
        texts(name, table, "work_files"),
        text(name, table, "failure"),
        values.join(", ")
    )
}

/// Язык по имени файла и по расширению.
fn file_names(folders: &[Folder]) -> String {
    let mut by_name = String::new();
    let mut by_prefix = String::new();
    let mut by_extension = String::new();
    let (mut owners, mut name_owners) = (BTreeMap::new(), BTreeMap::new());
    for folder in folders {
        let variant = folder.variant();
        for name in folder.texts("files") {
            assert!(
                name != "*",
                "{}: files - это имена, а не все файлы",
                folder.name
            );
            if let Some(other) = name_owners.insert(name, &folder.name) {
                panic!("{}: файл {name} уже у языка {other}", folder.name);
            }
            match name.strip_suffix('*') {
                Some(prefix) => writeln!(
                    by_prefix,
                    "            _ if name.starts_with({prefix:?}) => Some(Self::{variant}),"
                ),
                None => writeln!(by_name, "            {name:?} => Some(Self::{variant}),"),
            }
            .unwrap();
        }
        for extension in folder.texts("extensions") {
            if let Some(other) = owners.insert(extension, &folder.name) {
                panic!(
                    "{}: расширение {extension} уже у языка {other}",
                    folder.name
                );
            }
            writeln!(
                by_extension,
                "            {extension:?} => Some(Self::{variant}),"
            )
            .unwrap();
        }
    }

    format!(
        "    fn by_file_name(name: &str) -> Option<Self> {{\n        match name {{\n{by_name}{by_prefix}            \
         _ => None,\n        }}\n    }}\n\n    /// `extension` - в нижнем регистре.\n    \
         fn by_extension(extension: &str) -> Option<Self> {{\n        match extension {{\n{by_extension}            \
         _ => None,\n        }}\n    }}\n"
    )
}

/// Языковые серверы и модули, которым они служат: своему и тем, в чьём описании
/// `server = "<язык>"`.
fn servers(modules: &[&Folder], by_name: &BTreeMap<&str, &Folder>) -> String {
    for folder in modules {
        if let Some(Value::String(owner)) = folder.table.get("server") {
            let server = by_name.get(owner.as_str()).and_then(|owner| owner.server());
            assert!(server.is_some(), "{}: у {owner} нет сервера", folder.name);
        }
    }
    let descriptions: Vec<String> = (modules.iter())
        .filter_map(|folder| Some((folder, folder.server()?)))
        .map(|(folder, server)| {
            let is_served = |other: &&&Folder| {
                other.name == folder.name
                    || other.table.get("server").and_then(Value::as_str) == Some(&folder.name)
            };
            let languages: Vec<String> = (modules.iter().filter(is_served))
                .map(|folder| format!("Language::{}", folder.variant()))
                .collect();
            let builds: Vec<String> = (server
                .get("builds")
                .and_then(Value::as_array)
                .into_iter()
                .flatten())
            .map(|build| {
                let build = build.as_table().expect("сборка сервера - таблица");
                folder.check_keys(build, BUILD_KEYS);
                let field = |key| required(&folder.name, build, key);

                format!(
                    "({:?}, {:?}, {:?})",
                    field("system"),
                    field("url"),
                    field("sha256")
                )
            })
            .collect();
            let packages = server.get("package").map(|names| {
                let names = names.as_table();
                let names =
                    names.unwrap_or_else(|| panic!("{}: package - не таблица", folder.name));
                folder.check_keys(names, PACKAGE_KEYS);
                let names = (names.keys())
                    .map(|manager| (manager.as_str(), required(&folder.name, names, manager)));

                names.collect::<Vec<_>>()
            });
            let install = match text(&folder.name, server, "install") {
                Some(install) if install.starts_with("package ") => {
                    panic!("{}: имя пакета - в поле package", folder.name)
                }
                Some(install) => format!("ServerInstall::Command({install:?})"),
                None if let Some(names) = packages => format!("ServerInstall::Package(&{names:?})"),
                None if builds.is_empty() => "ServerInstall::Nothing".into(),
                None => format!(
                    "ServerInstall::Builds {{ version: {:?}, builds: &[{}] }}",
                    required(&folder.name, server, "version"),
                    builds.join(", ")
                ),
            };
            let review = server.get("review").map(|review| {
                let review = serde_json::to_string(review).expect("настройки сервера");

                format!("{review:?}")
            });

            let max_file_size =
                number(&folder.name, server, "max_file_mb").map(|size| format!("{size} << 20"));

            format!(
                "    ServerDescription {{\n        languages: &[{}],\n        name: {:?},\n        \
                 command: {:?},\n        install: {install},\n        review: {},\n        \
                 max_file_size: {},\n        background_works: &{:?},\n    }},\n",
                languages.join(", "),
                required(&folder.name, server, "name"),
                required(&folder.name, server, "command"),
                option(review),
                option(max_file_size),
                texts(&folder.name, server, "background_works"),
            )
        })
        .collect();

    format!(
        "/// Встроенные языковые серверы по порядку модулей.\npub static SERVERS: [ServerDescription; {}] = [\n{}];\n",
        descriptions.len(),
        descriptions.concat()
    )
}
