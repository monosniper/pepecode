//! Языки текста файла. У шаблона их несколько: языки шаблонов и под ними язык результата.
//! Какие они, говорят имя файла и начало текста, а признаки лежат в описаниях языков.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use pepe_core::Snapshot;
use regex::{RegexSet, RegexSetBuilder};

use super::languages::{ContentSigns, Language, TemplateTags, extension_of};

/// Сколько байтов от начала текста просматривается в поисках признаков языка. Язык нужен на каждую
/// правку, поэтому большой текст целиком не читается.
const EXAMINED_SIZE: usize = 64 << 10;

/// Сколько строк, самое большее, сверяется с признаками первой строки: каждая стоит микросекунды.
const MAX_TRIED_LINES: usize = 50;

/// Знак на месте вырезанного тега: такого символа в текстах нет.
const REMOVED_TAG: char = '\u{FDD0}';

/// Языки текста от внешнего к внутреннему: языки шаблонов, за ними язык результата. У обычного
/// текста язык один. Текст вне тегов каждого шаблона - на следующем языке.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageChain {
    main: Language,
    inner: Vec<Language>,
}

impl From<Language> for LanguageChain {
    fn from(main: Language) -> Self {
        LanguageChain {
            main,
            inner: Vec::new(),
        }
    }
}

impl LanguageChain {
    /// Цепочка языков `languages` от внешнего.
    #[cfg(test)]
    pub fn new(languages: &[Language]) -> Self {
        LanguageChain {
            main: languages[0],
            inner: languages[1..].to_vec(),
        }
    }

    /// Языки файла `path` с текстом `text`.
    pub fn of(path: &Path, text: &Snapshot) -> Option<Self> {
        if !Self::depends_on_text(path) {
            return Language::of(path).map(Self::from);
        }

        Self::of_text(path, &start_of(text))
    }

    /// Языки файла `path`, внешний язык которого назвали прямо: `main`, а у шаблона - ещё, может
    /// быть, язык результата `result`. Чего не назвали, ищется как у любого файла.
    pub fn assigned(
        path: &Path,
        text: &Snapshot,
        (main, result): (Language, Option<Language>),
    ) -> Self {
        match main.template() {
            None => main.into(),
            Some(_) => Self::assigned_to_text(path, &start_of(text), (main, result)),
        }
    }

    fn assigned_to_text(
        path: &Path,
        text: &str,
        (main, result): (Language, Option<Language>),
    ) -> Self {
        let order = |language: &Language| language.template().map(|tags| tags.order);
        let (mut templates, result_path) = match is_template(path) {
            true => templates_named_by(path),
            // Расширение, которого не знает ни один язык, говорит о шаблоне, а не о результате.
            false if Language::of(path).is_none() => (Vec::new(), path.with_extension("")),
            false => (Vec::new(), path.to_owned()),
        };
        templates
            .retain(|language| order(language) > order(&main) && !has_same_tags(*language, main));
        templates.insert(0, main);
        add_templates_of_text(&mut templates, text);
        // Назван внешний язык: что нашлось снаружи от него, не действует.
        templates.retain(|language| order(language) >= order(&main));
        templates.sort_by_key(order);
        let result = result
            .filter(|result| !templates.contains(result))
            .or_else(|| {
                let text = without_tags(text, &templates);

                language_of_result(&result_path, &text)
                    .or_else(|| languages_of_text(&text).first().copied())
            });

        LanguageChain {
            main,
            inner: (templates.into_iter().skip(1))
                .chain(result.filter(|it| it.grammar().is_some()))
                .collect(),
        }
    }

    /// Мало ли имени файла `path`, чтобы назвать его языки.
    pub fn depends_on_text(path: &Path) -> bool {
        let is_shared = |extension: String| {
            let owners = Language::ALL.map(Language::content_signs);

            (owners.iter()).any(|signs| signs.extensions.contains(&&*extension))
        };

        is_template(path) || extension_of(path).is_some_and(is_shared)
    }

    /// Языки файла `path`, текст которого начинается с `text`.
    fn of_text(path: &Path, text: &str) -> Option<Self> {
        let (templates, result_path) = templates_of(path, text);
        let text = without_tags(text, &templates);
        let result = language_of_result(&result_path, &text).or_else(|| {
            let by_text = is_template(path).then(|| languages_of_text(&text));

            by_text?.first().copied()
        });
        // Язык без грамматики внутри шаблона не разобрать.
        let result = result.filter(|it| templates.is_empty() || it.grammar().is_some());
        let mut languages = templates.into_iter().chain(result);

        Some(LanguageChain {
            main: languages.next()?,
            inner: languages.collect(),
        })
    }

    /// Язык файла целиком: у шаблона - внешний язык шаблонов.
    pub fn main(&self) -> Language {
        self.main
    }

    /// Самый внутренний язык: у шаблона - язык результата, если он известен.
    pub fn innermost(&self) -> Language {
        self.inner.last().copied().unwrap_or(self.main)
    }

    /// Язык номер `index` от внешнего.
    pub fn get(&self, index: usize) -> Option<Language> {
        match index.checked_sub(1) {
            None => Some(self.main),
            Some(index) => self.inner.get(index).copied(),
        }
    }
}

fn is_shared_template_extension(extension: &str) -> bool {
    let mut templates = Language::ALL.iter().filter_map(|it| it.template());

    templates.any(|tags| tags.extensions.contains(&extension))
}

/// Шаблон ли файл `path`, судя по расширению.
fn is_template(path: &Path) -> bool {
    let is_shared = |extension: String| is_shared_template_extension(&extension);

    Language::of(path).is_some_and(|language| language.template().is_some())
        || extension_of(path).is_some_and(is_shared)
}

/// Начало текста, по которому ищутся признаки языка.
fn start_of(text: &Snapshot) -> String {
    let mut start = String::new();
    for chunk in text.byte_chunks(0..text.len_bytes()) {
        start.push_str(&chunk[..chunk.floor_char_boundary(EXAMINED_SIZE - start.len())]);
        if start.len() + char::MAX_LEN_UTF8 > EXAMINED_SIZE {
            break;
        }
    }

    start
}

/// Язык по имени без расширений шаблонов и, если расширение общее, по тексту без тегов.
fn language_of_result(path: &Path, text: &str) -> Option<Language> {
    language_by_shared_extension(path, text).or_else(|| Language::of(path))
}

/// Языки шаблонов, названные своими расширениями пути `path`, и путь без расширений шаблонов.
fn templates_named_by(path: &Path) -> (Vec<Language>, PathBuf) {
    let (mut templates, mut result_path) = (Vec::new(), path.to_owned());
    while is_template(&result_path) {
        if !extension_of(&result_path).is_some_and(|it| is_shared_template_extension(&it)) {
            templates.extend(Language::of(&result_path));
        }
        result_path.set_extension("");
    }

    (templates, result_path)
}

fn has_same_tags(language: Language, other: Language) -> bool {
    let open = |language: Language| language.template().map(|tags| tags.open);

    open(language) == open(other)
}

/// Добавляет языки шаблонов, теги которых есть в тексте. Из языков с одинаковыми тегами остаётся
/// уже названный.
fn add_templates_of_text(templates: &mut Vec<Language>, text: &str) {
    let mut other_templates: Vec<(Language, &TemplateTags)> = (Language::ALL.iter())
        .filter_map(|&language| Some((language, language.template()?)))
        .collect();
    other_templates.sort_by_key(|(_, tags)| tags.order);
    for (language, tags) in other_templates {
        let is_named = templates
            .iter()
            .any(|&other| has_same_tags(language, other));
        if text.contains(tags.open) && !is_named {
            templates.push(language);
        }
    }
}

/// Языки шаблонов файла `path` от внешнего к внутреннему и путь без их расширений. Кроме языков,
/// названных расширениями, это все, чьи теги есть в тексте.
fn templates_of(path: &Path, text: &str) -> (Vec<Language>, PathBuf) {
    if !is_template(path) {
        return (Vec::new(), path.to_owned());
    }
    let (mut templates, result_path) = templates_named_by(path);
    add_templates_of_text(&mut templates, text);
    if templates.is_empty() {
        // Язык шаблона с общим расширением: он остаётся, если тегов в тексте нет.
        templates.extend(default_template(path));
    }
    templates.sort_by_key(|language| language.template().map(|tags| tags.order));
    templates.dedup();

    (templates, result_path)
}

/// Язык, который назвал общее для шаблонов расширение файла `path` и своим.
fn default_template(path: &Path) -> Option<Language> {
    let mut path = path.to_owned();
    while is_template(&path) {
        let by_extension = Language::of(&path);
        if by_extension.is_some() {
            return by_extension;
        }
        path.set_extension("");
    }

    None
}

/// Текст с `REMOVED_TAG` вместо тегов шаблонов `templates`.
fn without_tags(text: &str, templates: &[Language]) -> String {
    let mut text = text.to_owned();
    for tags in templates.iter().filter_map(|language| language.template()) {
        let mut result = String::with_capacity(text.len());
        let mut rest = &text[..];
        while let Some((before_tag, tag)) = rest.split_once(tags.open) {
            result.push_str(before_tag);
            result.push(REMOVED_TAG);
            rest = tag
                .split_once(tags.close)
                .map_or("", |(_, after_tag)| after_tag);
        }
        result.push_str(rest);
        text = result;
    }

    text
}

/// Язык файла, чьё расширение общее у нескольких языков, если в тексте есть признаки одного из них.
fn language_by_shared_extension(path: &Path, text: &str) -> Option<Language> {
    let extension = extension_of(path)?;
    let is_claimed = |language: &Language| {
        let extensions = language.content_signs().extensions;

        extensions.contains(&&*extension)
    };
    if !Language::ALL.iter().any(is_claimed) {
        return None;
    }

    languages_of_text(text).into_iter().find(is_claimed)
}

/// Признаки всех языков: выражения и язык каждого.
struct Signs {
    patterns: RegexSet,
    languages: Vec<Language>,
}

impl Signs {
    fn new(patterns_of: impl Fn(&ContentSigns) -> &'static [&'static str]) -> Self {
        let patterns: Vec<(&str, Language)> = (Language::ALL.into_iter())
            .flat_map(|language| {
                let patterns = patterns_of(language.content_signs()).iter();

                patterns.map(move |&pattern| (pattern, language))
            })
            .collect();
        let texts = patterns.iter().map(|(pattern, _)| pattern);

        Signs {
            patterns: (RegexSetBuilder::new(texts).multi_line(true).build())
                .expect("признаки языков - верные выражения"),
            languages: patterns.iter().map(|&(_, language)| language).collect(),
        }
    }

    /// Языки, признаки которых есть в `text`.
    fn found_in(&self, text: &str) -> impl Iterator<Item = Language> {
        let matches = self.patterns.matches(text).into_iter();

        matches.map(|index| self.languages[index])
    }
}

/// Языки, признаки которых есть в тексте: сначала узнанные по первой значимой строке.
fn languages_of_text(text: &str) -> Vec<Language> {
    static FIRST_LINE: LazyLock<Signs> = LazyLock::new(|| Signs::new(|signs| signs.first_line));
    static ANY_LINE: LazyLock<Signs> = LazyLock::new(|| Signs::new(|signs| signs.any_line));
    let mut languages = Vec::new();
    let mut tried_count = 0;
    for line in text.lines() {
        let starts_with_tag = line.trim_start().starts_with(REMOVED_TAG);
        let line = line.replace(REMOVED_TAG, "");
        let line = line.trim();
        // Комментарий о языке не говорит, если это не `#!` в начале текста.
        let is_first = tried_count == 0;
        if line.is_empty() || !is_first && is_comment(line) {
            continue;
        }
        languages.extend(FIRST_LINE.found_in(line));
        tried_count += 1;
        // Строка, начала которой не видно, о языке ещё не говорит.
        let is_skipped = starts_with_tag || is_first && is_comment(line);
        if !languages.is_empty() || !is_skipped || tried_count == MAX_TRIED_LINES {
            break;
        }
    }
    languages.extend(ANY_LINE.found_in(&text.replace(REMOVED_TAG, "")));

    languages
}

/// Начинается ли строка знаком строчного комментария какого-нибудь языка.
fn is_comment(line: &str) -> bool {
    static MARKS: LazyLock<BTreeSet<&str>> = LazyLock::new(|| {
        (Language::ALL
            .iter()
            .filter_map(|language| language.comment_marks()))
        .filter(|marks| marks.close.is_none())
        .map(|marks| marks.open)
        .collect()
    });

    MARKS.iter().any(|mark| line.starts_with(mark))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Языки файла `path` с текстом `text` от внешнего к внутреннему.
    fn chain(path: &str, text: &str) -> Vec<Language> {
        let chain = LanguageChain::of_text(Path::new(path), text);

        chain.map_or(Vec::new(), |it| [&[it.main], &it.inner[..]].concat())
    }

    #[test]
    fn result_language_comes_from_the_inner_extension() {
        use Language::*;
        assert_eq!(chain("config.json.erb", "<%= a %>"), [Erb, Json]);
        assert_eq!(chain("a.rb.epp", "x"), [Epp, Ruby]);
        assert_eq!(chain("values.yaml.tmpl", "{{ .a }}"), [Gotmpl, Yaml]);
        assert_eq!(chain("values.yaml.tmpl", "a: 1"), [Gotmpl, Yaml]);
        assert_eq!(chain("a.JSON.ERB", ""), [Erb, Json]);
        assert_eq!(chain(".env.erb", "A=1"), [Erb, Ini]);
        assert_eq!(chain("Gemfile.erb", ""), [Erb, Ruby]);
        // Имя важнее содержимого.
        assert_eq!(chain("a.yaml.erb", "{}"), [Erb, Yaml]);
        // Язык без грамматики в шаблоне не разобрать.
        assert_eq!(chain("a.md.erb", "# a"), [Erb]);
    }

    #[test]
    fn result_language_comes_from_the_text() {
        use Language::*;
        let cases = [
            ("{\"a\": 1}", Some(Json)),
            ("\n  [\n1]", Some(Json)),
            ("// заметка\n{", Some(Json)),
            ("<%# к %>\n<% if @a -%>\n{\n<% end -%>", Some(Json)),
            ("<?php\n$a = 1;", Some(Php)),
            ("<?xml version=\"1.0\"?>", Some(Xml)),
            ("<beans>", Some(Xml)),
            ("<!DOCTYPE html>", Some(Html)),
            ("<div>", Some(Html)),
            ("# заметка\nkey: value", Some(Yaml)),
            ("---\n- a", Some(Yaml)),
            ("# заметка\n---\n# ещё\nkey: value", Some(Yaml)),
            ("# заметка\n#!/bin/bash\nслова", None),
            ("<%= @name %>: 1\nport: 2", Some(Yaml)),
            ("key: <%= @value %>", Some(Yaml)),
            ("#!/bin/bash\necho", Some(Shell)),
            ("#!/usr/bin/env python3", Some(Python)),
            ("#!/usr/bin/ruby -w", Some(Ruby)),
            ("[main]\na = 1", Some(Ini)),
            ("name = value", Some(Ini)),
            ("Просто текст: слова", None),
            ("Текст\nkey: value", None),
            ("", None),
        ];
        for (text, result) in cases {
            let expected: Vec<Language> = [Erb].into_iter().chain(result).collect();
            assert_eq!(chain("a.erb", text), expected, "{text}");
        }
    }

    /// Язык назван прямо: он внешний, что бы ни говорили имя и текст.
    #[test]
    fn assigned_language_wins_over_the_name_and_the_text() {
        use Language::*;
        let chain = |path: &str, text: &str, main, result| {
            let chain = LanguageChain::assigned_to_text(Path::new(path), text, (main, result));

            [&[chain.main], &chain.inner[..]].concat()
        };
        assert_eq!(chain("a.txt", "x", Erb, Some(Json)), [Erb, Json]);
        assert_eq!(
            chain("a.yaml.erb", "<%= a %>", Erb, Some(Json)),
            [Erb, Json]
        );
        assert_eq!(chain("a.yaml.erb", "<%= a %>", Epp, None), [Epp, Yaml]);
        assert_eq!(
            chain("app.json.ctmpl", "{{ .a }}", Gotmpl, None),
            [Gotmpl, Json]
        );
        assert_eq!(
            chain("a.ctmpl", "{\"a\": {{ .a }}}", Gotmpl, None),
            [Gotmpl, Json]
        );
        assert_eq!(chain("a.json", "x", Gotmpl, None), [Gotmpl, Json]);
        assert_eq!(chain("a.ctmpl", "слова", Gotmpl, None), [Gotmpl]);
        // Внутри назван ещё один шаблон, снаружи его нет.
        let both = "{{ .a }}<%= @b %>";
        assert_eq!(chain("a.tpl", both, Erb, Some(Json)), [Erb, Gotmpl, Json]);
        assert_eq!(chain("a.tpl", both, Gotmpl, Some(Json)), [Gotmpl, Json]);
        assert_eq!(chain("a.gotmpl.erb", "", Erb, None), [Erb, Gotmpl]);
        // Язык без грамматики под шаблоном не разобрать.
        assert_eq!(chain("a.erb", "", Erb, Some(Markdown)), [Erb]);
    }

    #[test]
    fn templates_come_from_the_tags_when_the_extension_is_shared() {
        use Language::*;
        for extension in ["tpl", "tmpl", "template"] {
            let chain = |text| chain(&format!("a.{extension}"), text);
            assert_eq!(chain("{\"a\": \"<%= @a %>\"}"), [Erb, Json]);
            assert_eq!(chain("{\"a\": \"{{ .a }}\"}"), [Gotmpl, Json]);
            assert_eq!(
                chain("{{ range service \"a@<%= @b -%>\" }}\n{\"a\": 1}"),
                [Erb, Gotmpl, Json]
            );
        }
        assert_eq!(chain("a.tpl", "{\"a\": 1}"), [Json]);
        assert_eq!(chain("a.tpl", "слова"), []);
        assert_eq!(chain("a.tmpl", "слова"), [Gotmpl]);
        assert_eq!(chain("a.yaml.tpl", "a: 1"), [Yaml]);
        // У ERB и EPP теги одинаковы: язык называет расширение.
        assert_eq!(chain("a.epp", "<%= $a %>{{ .b }}"), [Epp, Gotmpl]);
        assert_eq!(chain("a.erb", "<%= @a %>{{ .b }}"), [Erb, Gotmpl]);
        assert_eq!(chain("a.gotmpl.erb", ""), [Erb, Gotmpl]);
    }

    #[test]
    fn conf_is_nginx_only_when_it_looks_like_one() {
        use Language::*;
        let configs = [
            "server {\n}",
            "# сайт\nupstream b {\n}",
            "user www;\n\nhttp {\n",
            "    location ~* \\.php$ {\n",
            "proxy_pass http://b;",
        ];
        for text in configs {
            assert_eq!(chain("site.conf", text), [Nginx], "{text}");
            assert_eq!(chain("site.conf.erb", text), [Erb, Nginx], "{text}");
        }
        for text in [
            "",
            "[server]\na = 1",
            "server = a\nlisten = 80",
            "# server\nuser a;",
        ] {
            assert_eq!(chain("site.conf", text), [Ini], "{text}");
        }
        assert_eq!(chain("nginx.conf", ""), [Nginx]);
        assert_eq!(chain("nginx.conf.erb", "a = 1"), [Erb, Nginx]);
        assert_eq!(chain("a.nginx", ""), [Nginx]);
        assert_eq!(
            chain("a.erb", "server {\n  listen <%= @port %>;\n}"),
            [Erb, Nginx]
        );
        assert_eq!(chain("a.cfg", "server {"), [Ini]);
    }

    #[test]
    fn ordinary_files_do_not_depend_on_their_text() {
        assert_eq!(chain("a.json", "{{ .a }}<%= @a %>"), [Language::Json]);
        assert_eq!(chain("a.txt", "{}"), []);
        for path in ["a.json", "a.txt", ".env.local", "a.html.twig"] {
            assert!(!LanguageChain::depends_on_text(Path::new(path)), "{path}");
        }
        for path in ["a.erb", "a.epp", "a.tpl", "a.gotmpl", "site.conf"] {
            assert!(LanguageChain::depends_on_text(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn only_the_start_of_a_large_text_is_examined() {
        let of = |text: &str| {
            let directory = crate::infra::util::TempDir::new("language-chain");
            let path = directory.join("a.tpl");
            std::fs::write(&path, text).unwrap();
            let buffer = pepe_core::Buffer::open(&path).unwrap();

            LanguageChain::of(&path, &buffer.snapshot())
        };
        let padding = "ж".repeat(EXAMINED_SIZE);
        assert_eq!(of("{{ .a }}").unwrap().main(), Language::Gotmpl);
        assert_eq!(
            of(&format!("{{{{ .a }}}}{padding}")).unwrap().main(),
            Language::Gotmpl
        );
        assert_eq!(of(&format!("{padding}{{{{ .a }}}}")), None);
    }
}
