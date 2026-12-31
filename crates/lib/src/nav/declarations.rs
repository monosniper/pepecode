//! Объявление имени из подсказки сервера, места которого в тексте файла нет: полное имя
//! складывается по подключениям и пространству имён файла и сверяется с символами проекта.

use std::path::PathBuf;

use lsp_types::SymbolKind;
use pepe_core::{Snapshot, TextPosition, is_word};

use super::symbols::{ProjectSymbol, is_name_range, name_position};
use crate::{
    hints::hover_names::HoverName,
    lang::languages::{Language, NameRules},
    lsp,
};

/// Объявление, место имени в котором ещё не уточнено; столбцы - в единицах UTF-16.
#[derive(Clone, Debug, PartialEq)]
struct Declaration {
    path: PathBuf,
    range: Option<(TextPosition, TextPosition)>,
}

/// Имя, подключённое в файле: каким оно видно и его полное имя по частям.
#[derive(Debug, PartialEq)]
struct Import {
    name: String,
    full_name: Vec<String>,
}

/// Места объявлений имени `name`: по адресу, который назвал сервер, а без него - среди символов
/// проекта `symbols`. `text` - файл, над которым открыта подсказка, `markup` - её разметка.
/// Столбцы - в единицах UTF-16; текст файла даёт `read`.
pub fn declarations(
    name: &HoverName,
    symbols: &[ProjectSymbol],
    (text, markup, language): (&Snapshot, &str, Option<Language>),
    read: impl Fn(&PathBuf) -> Option<Snapshot>,
) -> Vec<(PathBuf, TextPosition)> {
    let found = match &name.address {
        Some(address) => (linked_declaration(address).into_iter())
            // Адрес называет сервер, а не список символов: файла может и не быть.
            .filter(|declaration| read(&declaration.path).is_some())
            .collect(),
        None => {
            let rules = language.map(Language::name_rules);

            matching_symbols(name, symbols, &full_names(name, text, markup, rules))
        }
    };
    let mut places: Vec<(PathBuf, TextPosition)> = Vec::new();
    for Declaration { path, range } in found {
        let place = match range {
            None => TextPosition { line: 0, column: 0 },
            Some(range) if range.0 == range.1 || is_name_range(&name.name, range) => range.0,
            Some(range) => read(&path).map_or(range.0, |file| {
                name_position(&name.name, range, |line| {
                    (line < file.line_count()).then(|| file.line(line))
                })
            }),
        };
        if !places.contains(&(path.clone(), place)) {
            places.push((path, place));
        }
    }

    places
}

/// Файл из адреса `file:///a.rs#L10,5`.
pub fn linked_file(address: &str) -> Option<PathBuf> {
    lsp::path(address.split('#').next()?)
}

/// Место из адреса `file:///a.rs#L10,5`: строка и столбец считаются с единицы. Без столбца это вся
/// строка, а без строки - начало файла.
fn linked_declaration(address: &str) -> Option<Declaration> {
    let place = address.split_once('#').map_or("", |(_, place)| place);
    let path = linked_file(address)?;
    let place = place.trim_start_matches(['L', 'l']);
    let is_digit = |char: char| char.is_ascii_digit();
    let line_end = place.find(|char| !is_digit(char)).unwrap_or(place.len());
    let from_one = |number: &str| number.parse::<usize>().ok()?.checked_sub(1);
    let range = from_one(&place[..line_end]).map(|line| {
        let column = place[line_end..].strip_prefix([',', ':', 'C']);
        let column =
            column.and_then(|column| from_one(column.split(|char| !is_digit(char)).next()?));
        let at = |column| TextPosition { line, column };

        (at(column.unwrap_or(0)), at(column.unwrap_or(usize::MAX)))
    });

    Some(Declaration { path, range })
}

/// Какими полными именами может быть `name`, вероятные первыми.
fn full_names(
    name: &HoverName,
    text: &Snapshot,
    markup: &str,
    rules: Option<NameRules>,
) -> Vec<Vec<String>> {
    let written: Vec<String> = [name.qualifier.clone(), vec![name.name.clone()]].concat();
    let Some(rules) = rules.filter(|_| !name.is_absolute) else {
        return vec![written];
    };
    let lines = || (0..text.line_count()).map(|line| text.line(line));
    let imports = imports(lines(), rules);
    // Подсказка называет и имя, которое в файле подключено под другим.
    let imported = (imports.iter().find(|import| import.name == written[0]))
        .or_else(|| (imports.iter()).find(|import| import.full_name.last() == Some(&written[0])));
    let imported = imported.map(|import| [&import.full_name, &written[1..]].concat());
    // Подсказка называет пространство имён того файла, где символ объявлен.
    let markup_lines = markup.lines().map(str::to_owned);
    let namespaces = [namespace(markup_lines, rules), namespace(lines(), rules)];
    let in_namespaces =
        (namespaces.into_iter().flatten()).map(|namespace| [&namespace, &written[..]].concat());

    imported
        .into_iter()
        .chain(in_namespaces)
        .chain([written.clone()])
        .collect()
}

/// Символы, чьё имя - `name`. Из одноимённых нужны те, чьё полное имя подошло к первому возможному
/// из `full_names`; если не подошло ни одно, имя без уточнения ведёт ко всем.
fn matching_symbols(
    name: &HoverName,
    symbols: &[ProjectSymbol],
    full_names: &[Vec<String>],
) -> Vec<Declaration> {
    let named: Vec<(Vec<String>, &ProjectSymbol)> = (symbols.iter())
        .map(|symbol| (symbol_name(symbol), symbol))
        .filter(|(parts, _)| parts.last() == Some(&name.name))
        .collect();
    let of_kinds = |is_wanted: fn(SymbolKind) -> bool| {
        let wanted = named.iter().filter(|(_, symbol)| is_wanted(symbol.kind));

        wanted.collect::<Vec<_>>()
    };
    let mut candidates = of_kinds(is_type);
    if name.is_maybe_function {
        candidates.extend(of_kinds(|kind| kind == SymbolKind::FUNCTION));
        // Псевдоним типа сервер TypeScript называет переменной.
        if candidates.is_empty() {
            candidates = of_kinds(|kind| kind == SymbolKind::VARIABLE);
        }
    }
    let is_part = |full_name: &[String], parts: &[String]| {
        parts.len() > 1 && full_name.ends_with(parts)
            || full_name.len() > 1 && parts.ends_with(full_name)
    };
    let same = (full_names.iter()).find_map(|full_name| {
        let equal = |parts: &Vec<String>| parts == full_name;
        let partly = |parts: &Vec<String>| is_part(full_name, parts);
        let matching = |is_same: &dyn Fn(&Vec<String>) -> bool| {
            let found = candidates.iter().filter(|(parts, _)| is_same(parts));
            let found: Vec<_> = found.copied().collect();

            (!found.is_empty()).then_some(found)
        };

        matching(&equal).or_else(|| matching(&partly))
    });
    let is_full = name.is_absolute || !name.qualifier.is_empty();
    let found = same.unwrap_or_else(|| {
        // Полное имя не совпало: годится только символ, о котором сервер полного имени не сказал.
        candidates.retain(|(parts, _)| !is_full || parts.len() == 1);

        candidates
    });

    (found.into_iter())
        .map(|(_, symbol)| Declaration {
            path: symbol.path.clone(),
            range: symbol.range,
        })
        .collect()
}

fn is_type(kind: SymbolKind) -> bool {
    matches!(
        kind,
        SymbolKind::CLASS
            | SymbolKind::INTERFACE
            | SymbolKind::ENUM
            | SymbolKind::STRUCT
            | SymbolKind::OBJECT
            | SymbolKind::TYPE_PARAMETER
    )
}

/// Полное имя символа по частям: сервер называет его целиком в самом имени или делит на имя и то,
/// где символ объявлен.
fn symbol_name(symbol: &ProjectSymbol) -> Vec<String> {
    let parts = |text: &str| -> Vec<String> {
        let parts = text.split(|char: char| !is_word(char) && char != '-');

        parts
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect()
    };
    // К имени функции сервер может приписать параметры.
    let name = parts(symbol.name.split('(').next().unwrap_or_default());
    match name.len() {
        1 => [parts(&symbol.container), name].concat(),
        _ => name,
    }
}

/// Пространство имён, которое называет первая такая строка из `lines`.
fn namespace(lines: impl Iterator<Item = String>, rules: NameRules) -> Option<Vec<String>> {
    let word = rules.namespace_word?;
    let is_name = |char: char| is_word(char) || rules.separator.contains(char);

    lines.into_iter().find_map(|line| {
        let name = line
            .trim()
            .strip_prefix(word)?
            .strip_prefix(' ')?
            .trim_start();
        let name = &name[..name.find(|char| !is_name(char)).unwrap_or(name.len())];

        Some(name.split(rules.separator).map(str::to_owned).collect())
    })
}

/// Имена, подключённые в файле со строками `lines`.
fn imports(lines: impl Iterator<Item = String>, rules: NameRules) -> Vec<Import> {
    let mut imports = Vec::new();
    let mut statement = String::new();
    for line in lines {
        let is_start = || {
            let first_word = line.trim_start().split(|char| !is_word(char)).next();
            // Перед подключением бывает видимость: `pub use`.
            let line = line.trim_start();
            let after_pub = line.strip_prefix("pub ").unwrap_or(line);

            [first_word, after_pub.split(' ').next()]
                .into_iter()
                .flatten()
                .any(|word| rules.import_words.contains(&word))
        };
        if statement.is_empty() && !is_start() {
            continue;
        }
        statement.push_str(&line);
        statement.push('\n');
        let is_open = statement.matches(['{', '(']).count() > statement.matches(['}', ')']).count();
        let continues = (is_open || line.trim_end().ends_with([',', '\\']))
            && statement.len() < MAX_IMPORT_SIZE;
        if !continues {
            read_import(&std::mem::take(&mut statement), rules, &mut imports);
        }
    }

    imports
}

/// Подключение длиннее не читается: скорее это не оно.
const MAX_IMPORT_SIZE: usize = 16 << 10;

/// Читает подключение `statement`: `use A\{B, C as D};`, `import { A as B } from './c'`,
/// `from a.b import C`.
fn read_import(statement: &str, rules: NameRules, imports: &mut Vec<Import>) {
    let mut rest = statement;
    // Начало имён внутри скобок, по уровню вложенности.
    let mut prefixes: Vec<Vec<String>> = vec![Vec::new()];
    let mut path: Vec<String> = Vec::new();
    let mut alias = None;
    let mut is_after_separator = false;
    let mut finish = |path: &mut Vec<String>, alias: &mut Option<String>, prefix: &[String]| {
        let mut full_name = [prefix, &std::mem::take(path)].concat();
        // `use a::{self}` подключает сам `a`.
        full_name.pop_if(|part| part == "self");
        if let Some(name) = alias.take().or_else(|| full_name.last().cloned()) {
            imports.push(Import { name, full_name });
        }
    };
    while let Some(first) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix(rules.separator) {
            is_after_separator = true;
            rest = after;
            continue;
        }
        let word = &rest[..rest.find(|char| !is_word(char)).unwrap_or(rest.len())];
        if word.is_empty() {
            let prefix = prefixes.last().cloned().unwrap_or_default();
            match first {
                '{' | '(' => {
                    let inner = match is_after_separator {
                        true => [prefix, std::mem::take(&mut path)].concat(),
                        false => prefix,
                    };
                    path.clear();
                    prefixes.push(inner);
                }
                '}' | ')' | ',' | ';' => {
                    if !path.is_empty() {
                        finish(&mut path, &mut alias, &prefix);
                    }
                    if matches!(first, '}' | ')') && prefixes.len() > 1 {
                        prefixes.pop();
                    }
                    if first == ';' {
                        return;
                    }
                }
                _ => {}
            }
            if !first.is_whitespace() {
                is_after_separator = false;
            }
            rest = &rest[first.len_utf8()..];
            continue;
        }
        rest = &rest[word.len()..];
        match word {
            "as" if !path.is_empty() => {
                let name = rest.trim_start();
                let end = name.find(|char| !is_word(char)).unwrap_or(name.len());
                alias = Some(name[..end].to_owned());
                rest = &name[end..];
            }
            // `from a.b import C`: имена после слова лежат в том, что названо до него.
            "import" if !path.is_empty() => prefixes = vec![std::mem::take(&mut path)],
            // `import C from './c'`: дальше только адрес модуля.
            "from" if !path.is_empty() || !statement.trim_start().starts_with("from") => {
                rest = "";
            }
            word if rules.import_words.contains(&word) && path.is_empty() => {}
            word => {
                // Слово без знака перед ним начинает имя заново: `use function a`.
                if !is_after_separator {
                    path.clear();
                }
                path.push(word.to_owned());
            }
        }
        is_after_separator = false;
    }
    if !path.is_empty() {
        let prefix = prefixes.last().cloned().unwrap_or_default();
        finish(&mut path, &mut alias, &prefix);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use pepe_core::Buffer;

    use super::*;

    fn read_imports(text: &str, language: Language) -> Vec<String> {
        let lines = text.lines().map(str::to_owned);
        let imports = imports(lines, language.name_rules());

        (imports.iter())
            .map(|import| format!("{}={}", import.name, import.full_name.join("/")))
            .collect()
    }

    #[test]
    fn imports_are_read_in_the_syntax_of_the_language() {
        let php = "<?php\nnamespace A;\nuse App\\Model;\nuse App\\{User, Http\\Kernel as Core};\n\
                   use function App\\load;\nuse One\\Two,\n    Three;\nclass B {}\n$used = Fake;\n";
        assert_eq!(
            read_imports(php, Language::Php),
            [
                "Model=App/Model",
                "User=App/User",
                "Core=App/Http/Kernel",
                "load=App/load",
                "Two=One/Two",
                "Three=Three",
            ]
        );
        let rust = "use std::{io::{self, Read}, path::Path};\npub use a::B as C;\nfn f() {}\n";
        assert_eq!(
            read_imports(rust, Language::Rust),
            [
                "io=std/io",
                "Read=std/io/Read",
                "Path=std/path/Path",
                "C=a/B"
            ]
        );
        let script =
            "import Main, { type A, B as C } from './b.js';\nimport { D } from 'd'\nlet x;";
        assert_eq!(
            read_imports(script, Language::Typescript),
            ["Main=Main", "A=A", "C=B", "D=D"]
        );
        let python =
            "from a.b import C as D, E\nimport os.path\nfrom .m import (\n    F,\n    G\n)\n";
        assert_eq!(
            read_imports(python, Language::Python),
            ["D=a/b/C", "E=a/b/E", "path=os/path", "F=m/F", "G=m/G"]
        );
        assert_eq!(
            read_imports("import java.util.List;\n", Language::Java),
            ["List=java/util/List"]
        );
        // Незакрытая скобка не уносит с собой остальной файл.
        let broken = format!("use A\\{{\n{}", "строка кода\n".repeat(5000));
        assert!(read_imports(&broken, Language::Php).len() < 5000);
    }

    fn snapshot(text: &str) -> Snapshot {
        Buffer::decoded(Path::new("/a.php"), text.as_bytes(), None).snapshot()
    }

    fn symbol(name: &str, container: &str, kind: SymbolKind, file: &str) -> ProjectSymbol {
        let at = |column| TextPosition { line: 1, column };
        let short_name = name.rsplit('\\').next().unwrap();

        ProjectSymbol {
            name: name.into(),
            kind,
            container: container.into(),
            path: file.into(),
            range: Some((at(6), at(6 + short_name.len()))),
            letters: Vec::new(),
            score: None,
        }
    }

    fn name(text: &str) -> HoverName {
        let mut qualifier: Vec<String> = text.split('\\').map(str::to_owned).collect();
        let name = qualifier.pop().unwrap();
        let is_absolute = qualifier.first().is_some_and(String::is_empty);
        qualifier.retain(|part| !part.is_empty());

        HoverName {
            name,
            qualifier,
            is_absolute,
            is_maybe_function: true,
            address: None,
        }
    }

    /// Файлы объявлений имени из подсказки над текстом PHP `text`.
    fn found(
        hover_name: &HoverName,
        symbols: &[ProjectSymbol],
        (text, markup): (&str, &str),
    ) -> String {
        let text = snapshot(text);
        let context = (&text, markup, Some(Language::Php));
        let found = declarations(hover_name, symbols, context, |_| None);
        let files = found
            .iter()
            .map(|(path, _)| path.to_string_lossy().into_owned());

        files.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn full_name_chooses_among_the_same_short_names() {
        let class = SymbolKind::CLASS;
        let symbols = [
            symbol("Model", "App", class, "app"),
            symbol("Lib\\Model", "", class, "lib"),
            symbol("Model", "", class, "global"),
            symbol("Models", "App", class, "other"),
            symbol("Model", "App\\Factory", SymbolKind::METHOD, "method"),
        ];
        let find = |text: &str, context| found(&name(text), &symbols, context);
        let plain = ("<?php\n", "");
        assert_eq!(find("Model", ("<?php\nuse Lib\\Model;\n", "")), "lib");
        let renamed = ("<?php\nuse Lib\\Model as Alias;\n", "");
        assert_eq!(find("Model", renamed), "lib");
        assert_eq!(find("Model", ("<?php\nnamespace App;\n", "")), "app");
        assert_eq!(
            find("Model", ("<?php\n", "```php\nnamespace Lib;\n```")),
            "lib"
        );
        assert_eq!(find("Model", plain), "global");
        assert_eq!(find("\\Model", ("<?php\nnamespace App;\n", "")), "global");
        assert_eq!(find("App\\Model", plain), "app");
        // Пространство имён не помогло: все одноимённые.
        assert_eq!(find("Model", ("<?php\nnamespace X;\n", "")), "global");
        assert_eq!(found(&name("Model"), &symbols[..2], plain), "app lib");
        // Полное имя названо, а такого символа нет.
        assert_eq!(found(&name("X\\Model"), &symbols[..2], plain), "");
        assert_eq!(find("Nothing", plain), "");
    }

    #[test]
    fn description_names_only_types() {
        let symbols = [
            symbol("run", "", SymbolKind::FUNCTION, "function"),
            symbol("Type", "", SymbolKind::VARIABLE, "alias"),
        ];
        let in_doc = |text: &str| HoverName {
            is_maybe_function: false,
            ..name(text)
        };
        let plain = ("", "");
        assert_eq!(found(&name("run"), &symbols, plain), "function");
        assert_eq!(found(&in_doc("run"), &symbols, plain), "");
        assert_eq!(found(&name("Type"), &symbols, plain), "alias");
        assert_eq!(found(&in_doc("Type"), &symbols, plain), "");
    }

    #[test]
    fn place_is_the_name_inside_the_symbol() {
        let text = snapshot("");
        let file = snapshot("<?php\n/** Model */\nfinal class Model {\n}\n");
        let at = |line, column| TextPosition { line, column };
        let find = |hover_name: &HoverName, symbols: &[ProjectSymbol]| {
            let context = (&text, "", Some(Language::Php));

            declarations(hover_name, symbols, context, |path| {
                (path.as_os_str() == "/m.php").then(|| file.clone())
            })
        };
        let place = |line, column| vec![(PathBuf::from("/m.php"), at(line, column))];
        let mut whole = symbol("Model", "", SymbolKind::CLASS, "/m.php");
        whole.range = Some((at(2, 0), at(3, 1)));
        assert_eq!(
            find(&name("Model"), &[whole.clone(), whole.clone()]),
            place(2, 12)
        );
        whole.range = None;
        assert_eq!(find(&name("Model"), &[whole]), place(0, 0));
        for (address, expected) in [
            ("file:///m.php#L3", place(2, 12)),
            ("file:///m.php#L3,5", place(2, 4)),
            ("file:///m.php#3:5-4:1", place(2, 4)),
            ("file:///m.php#L3-L4", place(2, 12)),
            ("file:///m.php", place(0, 0)),
            ("file:///нет.php#L3", Vec::new()),
            ("https://x.y/m.php", Vec::new()),
        ] {
            let linked = HoverName {
                address: Some(address.into()),
                ..name("Model")
            };
            assert_eq!(find(&linked, &[]), expected, "{address}");
        }
    }
}
