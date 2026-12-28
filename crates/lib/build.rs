//! Собирает описания языков `languages/<язык>/language.toml` в перечисление `Language` и таблицы
//! при нём. Результат - `OUT_DIR/languages.rs`, его подключает `lang/languages.rs`. Для тестов
//! (возможность `tests`) собирает и грамматики - тем же `tools/grammars.py`, что при установке.
//! Версии крейтов грамматик записывает в сборку: с ними сверяется метка установленных грамматик
//! (`lang::grammars`).

use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use toml::{Table, Value};

/// Что можно написать в `language.toml`: опечатка в имени не остаётся незамеченной.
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
    "grammar",
    "server",
];
const GRAMMAR_KEYS: &[&str] = &["name", "crate", "version", "source", "highlights"];
const SERVER_KEYS: &[&str] = &[
    "name",
    "command",
    "install",
    "version",
    "builds",
    "review",
    "max_file_mb",
];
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
        let values = self.table.get(key).map(|value| {
            let values = value.as_array();

            values.unwrap_or_else(|| panic!("{}: {key} - не список", self.name))
        });

        (values.into_iter().flatten())
            .map(|value| {
                value
                    .as_str()
                    .unwrap_or_else(|| panic!("{}: в {key} не строка", self.name))
            })
            .collect()
    }

    fn number(&self, key: &str) -> Option<i64> {
        number(&self.name, &self.table, key)
    }

    /// Грамматика, описанная в этой директории.
    fn grammar(&self) -> Option<&Table> {
        self.table.get("grammar").and_then(Value::as_table)
    }

    /// Сервер, описанный в этой директории.
    fn server(&self) -> Option<&Table> {
        self.table.get("server").and_then(Value::as_table)
    }

    /// Модуль настроек, в который входит язык.
    fn module(&self) -> &str {
        self.text("module").unwrap_or(&self.name)
    }

    fn variant(&self) -> String {
        variant(&self.name)
    }

    /// Правила из файла `name` рядом с описанием; файла может и не быть.
    fn rules(&self, name: &str) -> String {
        let path = self.directory.join(name);
        match path.exists() {
            true => format!("include_str!({:?})", path.display().to_string()),
            false => "\"\"".into(),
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
    println!(
        "cargo:rustc-env=PEPE_GRAMMAR_VERSIONS={}",
        grammar_versions(&folders)
    );
    if env::var_os("CARGO_FEATURE_TESTS").is_some() {
        build_grammars(&root, &out_directory.join("grammars"));
    }
}

/// Крейты грамматик с версиями через пробел, по порядку имён. То же пишет `tools/grammars.py`.
fn grammar_versions(folders: &[Folder]) -> String {
    let versions: BTreeSet<String> = (folders.iter())
        .filter_map(|folder| {
            let field = |key| Some(required(&folder.name, folder.grammar()?, key));

            Some(format!("{}@{}", field("crate")?, field("version")?))
        })
        .collect();

    Vec::from_iter(versions).join(" ")
}

fn build_grammars(root: &Path, directory: &Path) {
    let script = root.join("tools/grammars.py");
    println!("cargo:rerun-if-changed={}", script.display());
    let status = Command::new("python3").arg(&script).arg(directory).status();
    let is_built = status.is_ok_and(|status| status.success());
    assert!(
        is_built,
        "tools/grammars.py не собрал грамматики для тестов"
    );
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
    out += "}\n\n";
    writeln!(
        out,
        "static DESCRIPTIONS: [Description; {}] = [",
        folders.len()
    )
    .unwrap();
    for folder in folders {
        let module = named(folder, folder.module());
        // Язык с чужой грамматикой берёт у неё и правила, и вложенные языки.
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

            text(&folder.name, grammar, "name")
                .unwrap_or(&folder.name)
                .to_owned()
        };
        let grammar = grammar_folder.map(|folder| {
            let nested: Vec<String> = (folder.texts("nested").iter())
                .map(|name| format!("({name:?}, Language::{})", named(folder, name)))
                .collect();

            format!(
                "GrammarRules {{ name: {:?}, highlights: {}, extra_highlights: {}, injections: {}, nested: &[{}] }}",
                own_grammar(folder),
                folder.rules("highlights.scm"),
                folder.rules("highlights-extra.scm"),
                folder.rules("injections.scm"),
                nested.join(", "),
            )
        });
        writeln!(
            out,
            "    Description {{\n        title: {:?},\n        server_id: {:?},\n        \
             module: Language::{module},\n        comment: {},\n        indentation: {},\n        \
             parser: {},\n        format: {},\n        has_docblocks: {},\n        doc_line_comments: &{:?},\n        nodes: NodeKinds {{ imports: &{:?}, \
             interfaces: &{:?}, methods: &{:?} }},\n        grammar: {},\n    }},",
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
            folder
                .table
                .get("docblocks")
                .is_some_and(|value| value.as_bool() == Some(true)),
            folder.texts("doc_line_comment"),
            folder.texts("imports"),
            folder.texts("interfaces"),
            folder.texts("methods"),
            option(grammar),
        )
        .unwrap();
    }
    out += "];\n\n";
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

/// Язык по имени файла и по расширению.
fn file_names(folders: &[Folder]) -> String {
    let mut by_name = String::new();
    let mut by_prefix = String::new();
    let mut by_extension = String::new();
    let mut owners = BTreeMap::new();
    for folder in folders {
        let variant = folder.variant();
        for name in folder.texts("files") {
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
            let install = match text(&folder.name, server, "install") {
                Some(install) => format!("ServerInstall::Command({install:?})"),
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
                 max_file_size: {},\n    }},\n",
                languages.join(", "),
                required(&folder.name, server, "name"),
                required(&folder.name, server, "command"),
                option(review),
                option(max_file_size),
            )
        })
        .collect();

    format!(
        "/// Встроенные языковые серверы по порядку модулей.\npub static SERVERS: [ServerDescription; {}] = [\n{}];\n",
        descriptions.len(),
        descriptions.concat()
    )
}
