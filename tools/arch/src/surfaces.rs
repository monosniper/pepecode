//! Правило 8: каждая рисующая часть `pepe-ui` есть в переборе длинными текстами
//! (`draw/long_texts/surfaces.rs`). Рисующая - тип, у метода которого есть `&mut Painter` или
//! `&mut DrawList`, метод самого `Painter` или функция с ними. Часть называется типом без `Layout`
//! или методом: `ModalLayout` - `Modal`, `files_head` - `FilesHead`.

use std::collections::BTreeSet;
use std::path::Path;

use quote::ToTokens;
use syn::{ImplItem, Item, Signature, Visibility};

use crate::Finding;
use crate::bounds::{flatten_tokens, is_test, read_sources, strip_tests, token_positions};

pub const RULE: &str = "Н8";

const DRAW: &str = "crates/ui/src/draw";
const SURFACES: &str = "crates/ui/src/draw/long_texts/surfaces.rs";

/// Что рисует, но частью не считается: имя и причина.
const ELEMENTS: &[(&str, &str)] = &[
    ("BorderedRect", "без надписей"),
    ("CheckBox", "без надписей"),
    ("CodeInRow", "строка кода в рамке, которую дал ряд"),
    ("DrawList", "сам список"),
    ("Field", "поле ввода: его рамку даёт часть"),
    ("FilesRail", "без надписей"),
    ("Float", "без надписей"),
    ("FocusRing", "без надписей"),
    ("Ghost", "без надписей"),
    ("Icon", "без надписей"),
    ("IconButton", "без надписей"),
    ("Kbd", "сочетание в ряду, который дал ему место"),
    ("LabeledButton", "кнопка: её рамку даёт часть"),
    ("LineTotals", "числа в ряду, который дал им место"),
    ("ListEmpty", "надпись в ряду списка"),
    ("ListFoot", "подвал: его рисуют списки"),
    ("Part", "область, а не содержимое"),
    ("Pdf", "страницы"),
    ("PdfStrip", "миниатюры с номерами страниц"),
    ("QueryBar", "поле ввода: его рамку даёт часть"),
    ("Row", "без надписей"),
    ("RowAside", "надпись в ряду списка"),
    ("RowButton", "без надписей"),
    ("RowIcon", "без надписей"),
    ("Solid", "кнопка: её рамку даёт часть"),
    ("Spinner", "без надписей"),
    ("TabArrow", "без надписей"),
    ("UpdateMark", "метка: её рисует строка состояния"),
    ("Viewport", "область, а не содержимое"),
    ("Wave", "без надписей"),
    ("Write", "надпись в данной рамке"),
    ("WriteCentered", "надпись в данной рамке"),
    ("WriteMarked", "надпись в данной рамке"),
    ("WriteName", "надпись в данной рамке"),
    ("WriteRow", "надпись в данной рамке"),
];

/// Рисующая часть: файл, название и строка.
struct DrawingPart {
    path: String,
    name: String,
    line: usize,
}

/// Перечень перебора и открытые рисующие части в исходниках дерева репозитория `root`.
fn read(root: &Path) -> Result<(BTreeSet<String>, Vec<DrawingPart>), String> {
    let mut sources = Vec::new();
    read_sources(&root.join(DRAW), &format!("{DRAW}/"), &mut sources)?;
    let listed = (sources.iter())
        .find(|(path, _)| path == SURFACES)
        .map(|(_, syntax)| listed_surfaces(syntax))
        .ok_or_else(|| format!("нет {SURFACES}"))?;
    let mut parts = Vec::new();
    sources.retain(|(path, _)| !path.contains("/long_texts"));
    for (path, mut syntax) in sources {
        strip_tests(&mut syntax.items, is_test);
        let stem = path.trim_end_matches(".rs").rsplit('/').next();
        let drawing = drawing_parts(&syntax, stem.unwrap_or_default()).into_iter();
        parts.extend(drawing.map(|(name, line)| DrawingPart {
            path: path.clone(),
            name,
            line,
        }));
    }

    Ok((listed, parts))
}

/// Сверяет рисующие части в исходниках дерева репозитория `root` с перечнем перебора.
pub fn check(root: &Path, errors: &mut Vec<Finding>) -> Result<(), String> {
    let (listed, parts) = read(root)?;
    for DrawingPart { path, name, line } in &parts {
        let is_element = ELEMENTS.iter().any(|(element, _)| element == name);
        if !listed.contains(name) && !is_element {
            let text = format!("{name} рисует, а в переборе длинными текстами её нет");
            errors.push(Finding::new(RULE, path, *line, text));
        }
    }
    for name in &listed {
        if !parts.iter().any(|part| part.name == *name) {
            let text = format!("{name} в переборе есть, а такой части нет");
            errors.push(Finding::new(RULE, SURFACES, 1, text));
        }
    }

    Ok(())
}

/// Названное здесь элементом, чего в исходниках уже нет.
pub fn unused_elements(root: &Path) -> Result<Vec<&'static str>, String> {
    let (_, parts) = read(root)?;
    let is_unused = |name: &&str| !parts.iter().any(|part| part.name == **name);

    Ok((ELEMENTS.iter().map(|(name, _)| *name))
        .filter(is_unused)
        .collect())
}

/// Части перечня `define_surfaces!`: имена перед `=>`.
fn listed_surfaces(syntax: &syn::File) -> BTreeSet<String> {
    let calls = syntax.items.iter().filter_map(|item| match item {
        Item::Macro(call) if call.mac.path.is_ident("define_surfaces") => Some(&call.mac.tokens),
        _ => None,
    });
    let mut tokens = Vec::new();
    for call in calls {
        flatten_tokens(call.clone(), &mut tokens);
    }

    token_positions(&tokens, &["=", ">"])
        .filter_map(|index| Some(tokens.get(index.checked_sub(1)?)?.0.clone()))
        .collect()
}

/// Открытые рисующие части файла `stem` и строки, где они рисуют. Функция `paint` называется файлом.
fn drawing_parts(syntax: &syn::File, stem: &str) -> Vec<(String, usize)> {
    let mut parts = Vec::new();
    for item in &syntax.items {
        match item {
            Item::Fn(it) if is_open(&it.vis) && has_drawing_argument(&it.sig) => {
                let name = it.sig.ident.to_string();
                let name = if name == "paint" { stem } else { &name };
                parts.push((camel_case(name), it.sig.ident.span().start().line));
            }
            Item::Impl(it) if it.trait_.is_none() => {
                let owner = it.self_ty.to_token_stream().to_string();
                let owner = owner
                    .split(['<', ' '])
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                for item in &it.items {
                    let ImplItem::Fn(method) = item else {
                        continue;
                    };
                    let signature = &method.sig;
                    let is_painter = owner == "Painter" && is_mutable_method(signature);
                    if !is_open(&method.vis) || !(is_painter || has_drawing_argument(signature)) {
                        continue;
                    }
                    let name = match owner == "Painter" {
                        true => camel_case(&signature.ident.to_string()),
                        false => owner.strip_suffix("Layout").unwrap_or(&owner).to_owned(),
                    };
                    parts.push((name, signature.ident.span().start().line));
                }
            }
            _ => {}
        }
    }

    parts
}

/// Видно ли снаружи крейта: прочее рисуют части, которые есть в перечне.
fn is_open(visibility: &Visibility) -> bool {
    matches!(visibility, Visibility::Public(_))
}

fn is_mutable_method(signature: &Signature) -> bool {
    let arguments = signature.inputs.to_token_stream().to_string();

    arguments.replace(' ', "").starts_with("&mutself")
}

fn has_drawing_argument(signature: &Signature) -> bool {
    let arguments = signature.inputs.to_token_stream().to_string();
    let arguments = arguments.replace(' ', "");
    // `FnOnce(&mut Painter)` - не аргумент, а то, что рисует внутри.
    let arguments = arguments.replace("FnOnce(&mutPainter", "");

    arguments.contains("&mutPainter") || arguments.contains("&mutDrawList")
}

fn camel_case(name: &str) -> String {
    let words = name.split('_').map(|word| {
        let mut chars = word.chars();

        (chars.next()).map_or(String::new(), |first| {
            first.to_uppercase().chain(chars).collect()
        })
    });

    words.collect()
}
