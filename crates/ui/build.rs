//! Собирает значки из `assets/icons/{12,16,20}/<имя>.svg` в перечисление `Icon` с рисунком для
//! каждого размера сетки. Результат - `OUT_DIR/icons.rs`, его подключает `draw/icons/set.rs`.

use std::{env, fmt::Write, fs, path::Path};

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
    fs::write(
        Path::new(&env::var("OUT_DIR").unwrap()).join("icons.rs"),
        out,
    )
    .unwrap();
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
