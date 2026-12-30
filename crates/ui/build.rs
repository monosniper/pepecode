//! Собирает значки из `assets/icons/{12,16,20}/<имя>.svg` в перечисление `Icon` с рисунком для
//! каждого размера сетки. Результат - `OUT_DIR/icons.rs`, его подключает `draw/icons/set.rs`.
//! Какой значок у какого файла, говорят описания языков `languages/<язык>/language.toml` и
//! `assets/file_icons.toml`: из них - `OUT_DIR/file_icons.rs`. Оттуда же имена директорий с
//! библиотеками, `OUT_DIR/library_dirs.rs`.

use std::{
    collections::BTreeSet,
    env,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

use toml::{Table, Value};

#[path = "src/theme/file_kinds.rs"]
mod file_kinds;

use file_kinds::FILE_KINDS;

const GRIDS: [(&str, &str); 3] = [("S12", "12"), ("S16", "16"), ("S20", "20")];

fn main() {
    let root = Path::new("assets/icons");
    println!("cargo:rerun-if-changed={}", root.display());
    let icons_by_size: Vec<_> = (GRIDS.iter())
        .map(|&(size, folder)| {
            println!("cargo:rerun-if-changed={}", root.join(folder).display());
            (size, icons(&root.join(folder)))
        })
        .collect();
    let names: Vec<&String> = icons_by_size[0].1.iter().map(|(name, _)| name).collect();
    for (size, icons) in &icons_by_size {
        let size_names: Vec<&String> = icons.iter().map(|(name, _)| name).collect();
        assert_eq!(names, size_names, "у размера {size} другой набор значков");
    }

    let mut out = String::new();
    out += "/// Значок интерфейса.\n";
    out += "#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]\npub enum Icon {\n";
    for name in &names {
        writeln!(out, "    {},", camel_case(name)).unwrap();
    }
    out += "}\n\nimpl Icon {\n    #[cfg(test)]\n";
    writeln!(out, "    pub(crate) const ALL: [Self; {}] = [", names.len()).unwrap();
    for name in &names {
        writeln!(out, "        Self::{},", camel_case(name)).unwrap();
    }
    out += "    ];\n\n    /// Части рисунка в сетке `size`.\n";
    out += "    pub(super) const fn art(self, size: Size) -> &'static [IconPath] {\n";
    out += "        match (self, size) {\n";
    for (size, icons) in &icons_by_size {
        for (name, parts) in icons {
            let parts: Vec<String> = (parts.iter())
                .map(|(fill, path)| format!("{}({path:?})", if *fill { "Fill" } else { "Line" }))
                .collect();
            let (name, parts) = (camel_case(name), parts.join(", "));
            writeln!(out, "            (Self::{name}, {size}) => &[{parts}],").unwrap();
        }
    }
    out += "        }\n    }\n}\n";
    let out_directory = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::write(out_directory.join("icons.rs"), out).expect("запись icons.rs");

    let languages = languages();
    let owners = languages.iter().cloned().chain(other_files());
    let file_icons = file_icons(owners, &names);
    let language_icons = language_icons(&languages);
    fs::write(
        out_directory.join("file_icons.rs"),
        format!("{file_icons}\n{language_icons}"),
    )
    .unwrap();
    let library_dirs: BTreeSet<String> = (languages.iter())
        .flat_map(|(name, table)| directories(name, table, "library_dirs"))
        .collect();
    let library_dirs = Vec::from_iter(library_dirs);
    let code = format!(
        "/// Директории с чужими библиотеками внутри проекта: `library_dirs` всех языков.\n\
         pub const LIBRARY_DIRS: &[&str] = &{library_dirs:?};\n"
    );
    fs::write(out_directory.join("library_dirs.rs"), code).unwrap();
}

/// Описания языков с именами их директорий, по алфавиту.
fn languages() -> Vec<(String, Table)> {
    let root = Path::new("../../languages");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut languages: Vec<_> = (fs::read_dir(root).expect("директория languages"))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let table = read_table(&path.join("language.toml"));

            (name, table)
        })
        .collect();
    languages.sort_by(|one, other| one.0.cmp(&other.0));

    languages
}

/// Записи `assets/file_icons.toml`: файлы, которые не принадлежат языкам.
fn other_files() -> Vec<(String, Table)> {
    const KEYS: [&str; 4] = ["files", "extensions", "icon", "icon_color"];

    let path = Path::new("assets/file_icons.toml");
    println!("cargo:rerun-if-changed={}", path.display());
    let table = read_table(path);
    let records = table.get("files").and_then(Value::as_array);
    let records = records.expect("file_icons.toml: нет списка files");

    (records.iter())
        .map(|record| {
            let record = record
                .as_table()
                .expect("file_icons.toml: запись - таблица");
            for key in record.keys() {
                assert!(KEYS.contains(&key.as_str()), "file_icons.toml: поле {key}");
            }

            ("file_icons.toml".to_owned(), record.clone())
        })
        .collect()
}

fn read_table(path: &Path) -> Table {
    let text = fs::read_to_string(path);
    let text = text.unwrap_or_else(|error| panic!("{}: {error}", path.display()));

    text.parse()
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn string<'a>(owner: &str, key: &str, value: &'a Value) -> &'a str {
    let text = value.as_str();

    text.unwrap_or_else(|| panic!("{owner}: {key} - не строка"))
}

fn strings<'a>(owner: &str, table: &'a Table, key: &str) -> Vec<&'a str> {
    let values = table.get(key).map(|value| {
        let values = value.as_array();

        values.unwrap_or_else(|| panic!("{owner}: {key} - не список"))
    });

    (values.into_iter().flatten())
        .map(|value| string(owner, key, value))
        .collect()
}

/// Имена директорий из поля `key`.
fn directories(owner: &str, table: &Table, key: &str) -> Vec<String> {
    let names = strings(owner, table, key);
    for name in &names {
        assert!(
            !name.is_empty() && !name.contains('/'),
            "{owner}: в {key} имена директорий, а не пути: {name:?}"
        );
    }

    names.into_iter().map(str::to_owned).collect()
}

/// Таблицы значков по имени файла, его началу и расширению; что написано раньше, важнее.
fn file_icons(owners: impl Iterator<Item = (String, Table)>, icons: &[&String]) -> String {
    let (mut by_name, mut by_prefix, mut by_extension) =
        (String::new(), String::new(), String::new());
    for (owner, table) in owners {
        let icon = |key: &str, value: &Value| {
            let name = string(&owner, key, value);
            assert!(
                icons.iter().any(|icon| *icon == name),
                "{owner}: {key} - нет значка {name:?}, имена - файлы assets/icons/16"
            );

            camel_case(name)
        };
        let color = |key: &str, value: &Value| {
            let name = string(&owner, key, value);
            assert!(
                FILE_KINDS.contains(&name),
                "{owner}: {key} - нет типа файлов {name:?}, есть {}",
                FILE_KINDS.join(", ")
            );

            camel_case(name)
        };
        let own_icon = table.get("icon").map(|value| icon("icon", value));
        let own_color = table
            .get("icon_color")
            .map(|value| color("icon_color", value));
        let special_icons = table.get("file_icons").map(|value| {
            let icons = value.as_table();

            icons.unwrap_or_else(|| panic!("{owner}: file_icons - не таблица"))
        });
        let (files, extensions) = (
            strings(&owner, &table, "files"),
            strings(&owner, &table, "extensions"),
        );
        for name in special_icons.into_iter().flat_map(Table::keys) {
            assert!(
                files.contains(&&**name) || extensions.contains(&&**name),
                "{owner}: file_icons - {name:?} нет ни в files, ни в extensions"
            );
        }
        // Значок и тип файла для цвета: свой у этого имени или общий.
        let look = |name: &str| match special_icons.and_then(|icons| icons.get(name)) {
            Some(Value::Table(look)) => {
                for key in look.keys() {
                    assert!(
                        ["icon", "color"].contains(&&**key),
                        "{owner}: file_icons - у {name:?} поле {key}"
                    );
                }
                let value = look.get("icon");
                let value =
                    value.unwrap_or_else(|| panic!("{owner}: file_icons - у {name:?} нет icon"));
                let color = look.get("color").map(|value| color("file_icons", value));

                Some((icon("file_icons", value), color))
            }
            Some(value) => Some((icon("file_icons", value), own_color.clone())),
            None => Some((own_icon.clone()?, own_color.clone())),
        };
        let add = |table: &mut String, name: &str, text: &str| {
            let Some((icon, color)) = look(name) else {
                return;
            };
            let color = color.map_or("None".into(), |kind| format!("Some(FileKind::{kind})"));
            writeln!(table, "    ({text:?}, Icon::{icon}, {color}),").unwrap();
        };
        for name in files {
            match name.strip_suffix('*') {
                Some(prefix) => add(&mut by_prefix, name, prefix),
                None => add(&mut by_name, name, name),
            }
        }
        for extension in extensions {
            add(&mut by_extension, extension, extension);
        }
    }

    format!(
        "/// Значки по полному имени файла.\nconst BY_NAME: &[Entry] = &[\n{by_name}];\n\n\
         /// Значки по началу имени.\nconst BY_PREFIX: &[Entry] = &[\n{by_prefix}];\n\n\
         /// Значки по расширению.\nconst BY_EXTENSION: &[Entry] = &[\n{by_extension}];\n"
    )
}

/// Значки самих языков по имени директории описания; верны ли имена значков, проверил `file_icons`.
fn language_icons(languages: &[(String, Table)]) -> String {
    let mut out = String::from("/// Значки языков.\nconst BY_LANGUAGE: &[(&str, Icon)] = &[\n");
    for (name, table) in languages {
        if let Some(icon) = table.get("icon") {
            let icon = camel_case(string(name, "icon", icon));
            writeln!(out, "    ({name:?}, Icon::{icon}),").unwrap();
        }
    }

    out + "];\n"
}

/// Значки каталога `folder` по имени файла. Каждый - список частей: залита ли часть и её путь.
fn icons(folder: &Path) -> Vec<(String, Vec<(bool, String)>)> {
    let mut icons: Vec<_> = fs::read_dir(folder)
        .unwrap_or_else(|error| panic!("{}: {error}", folder.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "svg"))
        .map(|path| {
            let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
            let svg = fs::read_to_string(&path).unwrap();
            let parts = parts(&svg).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            (name, parts)
        })
        .collect();
    icons.sort();

    icons
}

/// Части рисунка SVG - элементы `path`. Часть с `fill="currentColor"` заливается, остальные
/// обводятся линией.
fn parts(svg: &str) -> Result<Vec<(bool, String)>, String> {
    let mut parts = Vec::new();
    for element in svg.split('<').skip(1) {
        let element = element.split('>').next().unwrap_or_default();
        let tag = element.split_whitespace().next().unwrap_or_default();
        match tag {
            "svg" | "/svg" => {}
            "path" | "path/" => {
                let path_data = attribute(element, "d").ok_or("путь без d")?;
                let is_filled = match attribute(element, "fill") {
                    Some("currentColor") => true,
                    Some("none") | None => false,
                    Some(fill) => return Err(format!("неизвестная заливка {fill}")),
                };
                parts.push((is_filled, path_data.to_owned()));
            }
            _ => return Err(format!("неизвестный элемент <{tag}>")),
        }
    }
    if parts.is_empty() {
        return Err("нет ни одного пути".into());
    }

    Ok(parts)
}

fn attribute<'a>(element: &'a str, name: &str) -> Option<&'a str> {
    let start = element.find(&format!(" {name}=\""))? + name.len() + 3;

    element[start..].split('"').next()
}

fn camel_case(name: &str) -> String {
    (name.split('-'))
        .map(|part| part[..1].to_uppercase() + &part[1..])
        .collect()
}
