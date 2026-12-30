//! Имена в подсказке о слове, которые могут вести к объявлению: какое слово кода или описания - имя
//! типа или функции, а какое - обычный текст. Есть ли объявление, здесь не известно.

use std::ops::Range;

use pepe_core::is_word;
use pepe_ui::{
    draw::hover_card::WordSource,
    markdown::links,
    syntax::{HighlightKind, Span},
};

use super::hover::InfoLine;
use crate::lang::languages::{Language, NameRules};

/// Куда может вести слово подсказки.
#[derive(Clone, Debug, PartialEq)]
pub enum HoverTarget {
    /// Страница по адресу ссылки.
    Page(String),
    /// Объявление имени.
    Name(HoverName),
}

/// Имя типа или функции из подсказки.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct HoverName {
    pub name: String,
    /// Части полного имени перед ним: `App`, `Http` у `App\Http\Kernel`.
    pub qualifier: Vec<String>,
    /// Полное имя начинается со знака между частями (`\Kernel`): уточнять его нечем.
    pub is_absolute: bool,
    /// Имя бывает и у функции, а не только у типа.
    pub is_maybe_function: bool,
    /// Место объявления, которое назвал сервер: адрес `file://`.
    pub address: Option<String>,
}

/// Куда ведёт слово `word` подсказки со строками `lines` и разметкой `markup` о символе
/// `own_name` в файле на языке `language`. `None` - слово остаётся обычным текстом.
pub fn target(
    word: &WordSource,
    (lines, markup): (&[InfoLine], &str),
    own_name: &str,
    language: Option<Language>,
) -> Option<HoverTarget> {
    let rules = language.map(Language::name_rules);
    let mut found_name = match word {
        WordSource::Link { url, .. } if !url.starts_with(FILE_SCHEME) => {
            return Some(HoverTarget::Page((*url).to_owned()));
        }
        WordSource::Link { text, url } => HoverName {
            name: last_word(text)?.to_owned(),
            qualifier: Vec::new(),
            is_absolute: false,
            is_maybe_function: true,
            address: Some((*url).to_owned()),
        },
        WordSource::Code { row, bytes } => {
            let line = lines.get(*row)?;
            let kind = kind_at(&line.colors, bytes.start)?;

            kind.is_declared_name()
                .then(|| name_in(&line.text, bytes.clone(), rules))?
        }
        WordSource::Doc {
            text,
            bytes,
            is_code,
        } => {
            let name = name_in(text, bytes.clone(), rules);
            let is_call = text[bytes.end..].starts_with('(');
            let is_name =
                *is_code || is_call || has_two_humps(&name.name) || !name.qualifier.is_empty();
            // `$name`, `@tag` и `--flag` - не имена типов.
            let has_sigil = text[..bytes.start].ends_with(['$', '@', '-', '#']);

            (is_name && !has_sigil).then_some(HoverName {
                is_maybe_function: is_call,
                ..name
            })?
        }
    };
    let is_builtin = rules.is_some_and(|rules| rules.builtin_types.contains(&&*found_name.name));
    if is_builtin || found_name.name == own_name {
        return None;
    }
    if found_name.address.is_none() {
        found_name.address = address_in(markup, &found_name.name);
    }

    Some(HoverTarget::Name(found_name))
}

const FILE_SCHEME: &str = "file://";

/// Адрес файла из ссылки разметки, чей текст - имя `name`.
fn address_in(markup: &str, name: &str) -> Option<String> {
    if !markup.contains(FILE_SCHEME) {
        return None;
    }

    (links(markup).into_iter())
        .find(|(text, url)| url.starts_with(FILE_SCHEME) && last_word(text) == Some(name))
        .map(|(_, url)| url)
}

/// Последнее слово текста ссылки: `App\Kernel`, `Kernel()`.
fn last_word(text: &str) -> Option<&str> {
    text.split(|char| !is_word(char))
        .rfind(|word| !word.is_empty())
}

fn kind_at(colors: &[Span], byte: usize) -> Option<HighlightKind> {
    let is_here = |(start, end, _): &&Span| (*start as usize..*end as usize).contains(&byte);

    colors.iter().find(is_here).map(|&(.., kind)| kind)
}

/// Похоже ли слово обычного текста на имя класса: `OriginContext`, а не `Origin` или `HTTP`.
fn has_two_humps(word: &str) -> bool {
    word.starts_with(char::is_uppercase)
        && word.chars().filter(|char| char.is_uppercase()).count() > 1
        && word.chars().any(char::is_lowercase)
}

/// Имя на месте `bytes` текста с частями полного имени перед ним.
fn name_in(text: &str, bytes: Range<usize>, rules: Option<NameRules>) -> HoverName {
    let separator = rules.map_or(".", |rules| rules.separator);
    let mut before = &text[..bytes.start];
    let mut qualifier = Vec::new();
    let mut is_absolute = false;
    while let Some(rest) = before.strip_suffix(separator) {
        let head = rest.trim_end_matches(is_word);
        if head.len() == rest.len() {
            is_absolute = true;
            break;
        }
        qualifier.insert(0, rest[head.len()..].to_owned());
        before = head;
    }

    HoverName {
        name: text[bytes].to_owned(),
        qualifier,
        is_absolute,
        is_maybe_function: true,
        address: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hints::hover::lines;

    /// Слова подсказки `markup` и имена, которые могут вести к объявлению.
    fn names(markup: &str, own_name: &str) -> Vec<HoverName> {
        let lines = lines(markup, Some(Language::Php));
        let mut names = Vec::new();
        for (row, line) in lines.iter().enumerate() {
            let mut end = 0;
            for word in line.text.split(|char| !is_word(char)) {
                let start = end + line.text[end..].find(word).unwrap();
                end = start + word.len();
                if word.is_empty() {
                    continue;
                }
                let bytes = start..end;
                let source = match line.code {
                    true => WordSource::Code { row, bytes },
                    false => WordSource::Doc {
                        text: &line.text,
                        bytes,
                        is_code: line.text[..start].matches('`').count() % 2 == 1,
                    },
                };
                let target = target(&source, (&lines, markup), own_name, Some(Language::Php));
                if let Some(HoverTarget::Name(name)) = target {
                    names.push(name);
                }
            }
        }

        names
    }

    fn texts(names: &[HoverName]) -> Vec<&str> {
        names.iter().map(|name| &*name.name).collect()
    }

    #[test]
    fn only_types_and_functions_of_the_code_are_names() {
        let names = names(
            "```php\n<?php\nclass A {\n    public function getProfile(string $token, ?OriginContext $context = null, \
             \\App\\Http\\Kernel $kernel): int|OriginProfileInterface;\n}\n```",
            "getProfile",
        );
        assert_eq!(
            texts(&names),
            ["OriginContext", "Kernel", "OriginProfileInterface"]
        );
        assert_eq!(names[1].qualifier, ["App", "Http"]);
        assert!(names[1].is_absolute && !names[0].is_absolute);
        let names = self::names(
            "```php\n<?php\n$profile = OriginProfileInterface\n```",
            "profile",
        );
        assert_eq!(texts(&names), ["OriginProfileInterface"]);
    }

    #[test]
    fn class_names_of_the_description_are_names() {
        let names = names(
            "Профиль. Нет токена - OriginNotFoundException, см. `Token`, `$token`, `string`, HTTP, \
             App\\Token и `load()`.",
            "getProfile",
        );
        assert_eq!(
            texts(&names),
            ["OriginNotFoundException", "Token", "Token", "load"]
        );
        let functions: Vec<_> = names.iter().map(|name| name.is_maybe_function).collect();
        assert_eq!(functions, [false, false, false, true]);
    }

    #[test]
    fn address_given_by_the_server_goes_with_the_name() {
        let markup = "```php\n<?php\nfunction a(): Model;\n```\n[`App\\Model`](file:///p/m.php#L3) и [сайт](https://x.y)";
        let names = names(markup, "a");
        assert_eq!(names[0].address.as_deref(), Some("file:///p/m.php#L3"));
        let target_of = |text, url| {
            let word = WordSource::Link { text, url };

            target(&word, (&[], markup), "a", Some(Language::Php))
        };
        assert_eq!(
            target_of("сайт", "https://x.y"),
            Some(HoverTarget::Page("https://x.y".into()))
        );
        let Some(HoverTarget::Name(name)) = target_of("App\\Model", "file:///p/m.php#L3") else {
            panic!("ссылка на файл - имя");
        };
        assert_eq!(name.name, "Model");
        assert_eq!(target_of("a()", "file:///p/a.php"), None, "сам символ");
    }
}
