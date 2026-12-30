//! Язык файла, назначенный пользователем: правила "шаблон пути → язык" из настроек и выбор для
//! одного открытого файла. Он важнее имени и содержимого файла, а где его нет, язык ищет
//! `LanguageChain`.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::Snapshot;

use super::{language_chain::LanguageChain, languages::Language};
use crate::{
    files::{
        path_pattern::{PathPattern, PatternError, PatternSyntax, lowercase},
        untitled::is_untitled,
    },
    text::{Phrase, UiText, Wording, shown},
    viewers::markdown_page::is_own_page,
};

/// Знак между шаблоном, языком и языком результата в записи правила.
const ARROW: &str = "->";

/// Правило: файлы, путь которых подходит под шаблон, - на этом языке. Имена языков хранятся как
/// записаны: правило с языком, которого эта версия не знает, не действует, но и не теряется.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileRule {
    pub pattern: String,
    /// Имя языка; пустое - язык не назван.
    pub language: String,
    /// Имя языка результата; нужен только языку шаблонов.
    pub result: Option<String>,
}

/// Почему правило не действует.
#[derive(Clone, Debug, PartialEq)]
pub enum RuleProblem {
    Pattern(PatternError),
    NoLanguage,
    /// Языка с таким именем нет: правило могла записать другая версия редактора.
    UnknownLanguage(String),
}

impl RuleProblem {
    /// Причина словами.
    pub fn wording(&self) -> Wording {
        let text = match self {
            RuleProblem::Pattern(PatternError::Empty) => UiText::EmptyPattern,
            RuleProblem::Pattern(PatternError::BadPart) => UiText::BadPatternPart,
            RuleProblem::Pattern(PatternError::UnclosedSet) => UiText::UnclosedPatternSet,
            RuleProblem::Pattern(PatternError::EmptySet) => UiText::EmptyPatternSet,
            RuleProblem::Pattern(PatternError::ReversedRange(start, end)) => {
                return Phrase::ReversedPatternRange(shown(start), shown(end)).into();
            }
            RuleProblem::NoLanguage => UiText::RuleWithoutLanguage,
            RuleProblem::UnknownLanguage(name) => {
                return Phrase::NoSuchLanguage(shown(name)).into();
            }
        };

        text.into()
    }
}

/// Причина, по которой шаблон `pattern` неверен.
pub fn pattern_problem(pattern: &str) -> Option<RuleProblem> {
    let parsed = PathPattern::parse(pattern, PatternSyntax::WithSets);

    parsed.err().map(RuleProblem::Pattern)
}

impl FileRule {
    pub fn new(pattern: &str, language: Language, result: Option<Language>) -> Self {
        FileRule {
            pattern: pattern.to_owned(),
            language: language.name().to_owned(),
            result: result.map(|result| result.name().to_owned()),
        }
    }

    /// Правило из записи `шаблон -> язык` или `шаблон -> язык -> результат`. Шаблон с пробелами по
    /// краям или с решёткой пишется в кавычках.
    pub fn parse(text: &str) -> Self {
        let (rest, last) = text.rsplit_once(ARROW).unwrap_or((text, ""));
        let last = last.trim();
        // Стрелка бывает и в самом шаблоне, поэтому средняя часть обязана быть именем языка.
        let with_result = (rest.rsplit_once(ARROW))
            .filter(|(_, language)| Language::named(language.trim()).is_some());
        let (pattern, language, result) = match with_result {
            Some((pattern, language)) => {
                (pattern, language.trim(), (!last.is_empty()).then_some(last))
            }
            None => (rest, last, None),
        };

        FileRule {
            pattern: unquoted(pattern.trim()).to_owned(),
            language: language.to_owned(),
            result: result.map(str::to_owned),
        }
    }

    /// Запись правила для файла настроек.
    pub fn text(&self) -> String {
        let pattern = &self.pattern;
        let needs_quotes = pattern.trim() != pattern
            || pattern.contains('#')
            || unquoted(pattern) != pattern
            || pattern.contains(ARROW);
        let quote = if pattern.contains('"') { '\'' } else { '"' };
        let pattern = match needs_quotes {
            true => format!("{quote}{pattern}{quote}"),
            false => pattern.clone(),
        };
        let result = (self.result.iter()).map(|result| format!(" {ARROW} {result}"));

        format!(
            "{pattern} {ARROW} {}{}",
            self.language,
            result.collect::<String>()
        )
        .trim()
        .to_owned()
    }

    pub fn language(&self) -> Option<Language> {
        Language::named(&self.language)
    }

    /// Язык результата, если внешний - язык шаблонов.
    pub fn result_language(&self) -> Option<Language> {
        self.language()?.template()?;

        Language::named(self.result.as_deref()?)
    }

    pub fn problem(&self) -> Option<RuleProblem> {
        let unknown = |name: &str| RuleProblem::UnknownLanguage(name.to_owned());
        let language_problem = || match self.language() {
            None if self.language.is_empty() => Some(RuleProblem::NoLanguage),
            None => Some(unknown(&self.language)),
            Some(_) => (self.result.as_deref())
                .filter(|name| Language::named(name).is_none())
                .map(unknown),
        };

        pattern_problem(&self.pattern).or_else(language_problem)
    }

    fn compiled(&self) -> Option<CompiledRule> {
        Some(CompiledRule {
            text: self.pattern.clone(),
            pattern: PathPattern::parse(&self.pattern, PatternSyntax::WithSets).ok()?,
            language: self.language()?,
            result: self.result_language(),
        })
    }
}

/// Текст без кавычек, если он стоит в них целиком.
fn unquoted(text: &str) -> &str {
    let inner = |quote: char| {
        let text = text.strip_prefix(quote)?.strip_suffix(quote)?;

        (!text.contains(quote)).then_some(text)
    };

    inner('"').or_else(|| inner('\'')).unwrap_or(text)
}

/// Правка списка правил; правила названы номерами по порядку.
#[derive(Clone, Debug, PartialEq)]
pub enum RuleEdit {
    /// Добавить в конец.
    Add(FileRule),
    Replace(usize, FileRule),
    /// Переставить правило `from` так, чтобы оно стало номером `to`.
    Move {
        from: usize,
        to: usize,
    },
    Remove(usize),
}

impl RuleEdit {
    /// Правит список; `false` - менять нечего.
    pub fn apply(self, rules: &mut Vec<FileRule>) -> bool {
        match self {
            RuleEdit::Add(rule) => rules.push(rule),
            RuleEdit::Replace(index, rule) => match rules.get_mut(index) {
                Some(old) if *old != rule => *old = rule,
                _ => return false,
            },
            RuleEdit::Move { from, to } => {
                if from == to || from.max(to) >= rules.len() {
                    return false;
                }
                let rule = rules.remove(from);
                rules.insert(to, rule);
            }
            RuleEdit::Remove(index) => {
                if index >= rules.len() {
                    return false;
                }
                rules.remove(index);
            }
        }

        true
    }
}

/// Подходящий под файл шаблон для нового правила.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternScope {
    /// Все файлы с тем же расширением.
    Extension,
    /// То же, но только в директории файла.
    Directory,
}

/// Шаблон файлов, похожих на `path`: с тем же расширением, а у файла без расширения - с тем же
/// именем. `None` - файл лежит вне проекта `root`, и пути от корня у него нет.
pub fn pattern_like(path: &Path, root: Option<&Path>, scope: PatternScope) -> Option<String> {
    let name = path.file_name()?.to_string_lossy();
    let name = match path.extension() {
        Some(extension) => format!("*.{}", escaped(&extension.to_string_lossy())),
        None => escaped(&name),
    };
    if scope == PatternScope::Extension {
        return Some(name);
    }
    let directory = path.strip_prefix(root?).ok()?.parent()?;
    let directory = escaped(&directory.to_string_lossy());

    // У файла в корне проекта `/` говорит, что речь о самом корне.
    Some(format!("{directory}/{name}"))
}

/// Имя, в котором особые знаки шаблона значат сами себя.
fn escaped(name: &str) -> String {
    let is_special = |char: char| "*?[".contains(char);

    (name.chars())
        .map(|char| match is_special(char) {
            true => format!("[{char}]"),
            false => char.to_string(),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
struct CompiledRule {
    /// Шаблон, как он записан.
    text: String,
    pattern: PathPattern,
    language: Language,
    result: Option<Language>,
}

/// Язык, назначенный файлу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignedLanguage {
    /// Обычный текст: без подсветки и сервера.
    PlainText,
    /// Язык и, у шаблона, - язык результата.
    Language(Language, Option<Language>),
}

/// Языки файлов: сначала выбранные для одного файла, затем правила по порядку, затем то, что говорят
/// имя и содержимое.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileLanguages {
    /// Корень проекта: от него считаются пути шаблонов с `/`.
    root: Option<PathBuf>,
    rules: Arc<[CompiledRule]>,
    chosen: Arc<BTreeMap<PathBuf, AssignedLanguage>>,
}

impl FileLanguages {
    /// `rules` - правила в том порядке, в каком они проверяются; неверные пропускаются.
    pub fn new<'a>(
        root: Option<PathBuf>,
        rules: impl IntoIterator<Item = &'a FileRule>,
        chosen: BTreeMap<PathBuf, AssignedLanguage>,
    ) -> Self {
        FileLanguages {
            root,
            rules: rules.into_iter().filter_map(FileRule::compiled).collect(),
            chosen: chosen.into(),
        }
    }

    /// Язык, назначенный файлу `path`; `None` - не назначен.
    pub fn assigned(&self, path: &Path) -> Option<AssignedLanguage> {
        if let Some(chosen) = self.chosen.get(path) {
            return Some(*chosen);
        }
        let rule = self.rule_of(path)?;

        Some(AssignedLanguage::Language(rule.language, rule.result))
    }

    /// Шаблон правила, которое действует на файл `path`.
    pub fn matching_pattern(&self, path: &Path) -> Option<&str> {
        self.rule_of(path).map(|rule| &*rule.text)
    }

    fn rule_of(&self, path: &Path) -> Option<&CompiledRule> {
        // Имён у безымянных текстов и у страниц самого редактора нет: правила не о них.
        if self.rules.is_empty() || is_untitled(path) || is_own_page(path) {
            return None;
        }
        let name = lowercase(&path.file_name()?.to_string_lossy());
        let path_from_root = (self.root.as_ref()).and_then(|root| path.strip_prefix(root).ok());

        (self.rules.iter()).find(|rule| rule.pattern.matches(&name, path_from_root))
    }

    /// Языки файла `path` с текстом `text`.
    pub fn chain_of(&self, path: &Path, text: &Snapshot) -> Option<LanguageChain> {
        match self.assigned(path) {
            None => LanguageChain::of(path, text),
            Some(AssignedLanguage::PlainText) => None,
            Some(AssignedLanguage::Language(language, result)) => {
                Some(LanguageChain::assigned(path, text, (language, result)))
            }
        }
    }

    /// Мало ли пути `path`, чтобы назвать язык файла.
    pub fn depends_on_text(&self, path: &Path) -> bool {
        match self.assigned(path) {
            None => LanguageChain::depends_on_text(path),
            Some(AssignedLanguage::PlainText) => false,
            Some(AssignedLanguage::Language(language, _)) => language.template().is_some(),
        }
    }

    /// Язык файла `path`, насколько его видно без текста.
    pub fn language_of(&self, path: &Path) -> Option<Language> {
        match self.assigned(path) {
            None => Language::of(path),
            Some(AssignedLanguage::PlainText) => None,
            Some(AssignedLanguage::Language(language, _)) => Some(language),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn languages(rules: &[&str]) -> FileLanguages {
        let rules: Vec<FileRule> = rules.iter().map(|text| FileRule::parse(text)).collect();

        FileLanguages::new(Some("/p".into()), &rules, BTreeMap::new())
    }

    fn language(rules: &[&str], path: &str) -> Option<Language> {
        languages(rules).language_of(Path::new(path))
    }

    #[test]
    fn first_matching_rule_wins_over_the_name() {
        use Language::*;
        let rules = ["deploy/*.conf -> nginx", "*.conf -> yaml", "*.json -> toml"];
        assert_eq!(language(&rules, "/p/deploy/a.conf"), Some(Nginx));
        assert_eq!(language(&rules, "/p/a.conf"), Some(Yaml));
        assert_eq!(language(&rules, "/p/a.json"), Some(Toml));
        assert_eq!(language(&rules, "/p/a.php"), Some(Php));
        let swapped = ["*.conf -> yaml", "deploy/*.conf -> nginx"];
        assert_eq!(language(&swapped, "/p/deploy/a.conf"), Some(Yaml));
        // Вне проекта действуют только шаблоны имени.
        assert_eq!(language(&rules, "/deploy/a.conf"), Some(Yaml));
    }

    #[test]
    fn bad_rule_is_skipped_and_the_rest_work() {
        let rules = [
            "lib/[*.inc -> php",
            "*.inc -> cobol",
            "*.inc ->",
            "*.inc -> php",
        ];
        assert_eq!(language(&rules, "/p/lib/a.inc"), Some(Language::Php));
        let problems = rules.map(|text| FileRule::parse(text).problem());
        assert_eq!(
            problems,
            [
                Some(RuleProblem::Pattern(PatternError::UnclosedSet)),
                Some(RuleProblem::UnknownLanguage("cobol".into())),
                Some(RuleProblem::NoLanguage),
                None
            ]
        );
    }

    #[test]
    fn rule_is_read_as_it_was_written() {
        let rule = |pattern: &str, language: &str, result: Option<&str>| FileRule {
            pattern: pattern.into(),
            language: language.into(),
            result: result.map(str::to_owned),
        };
        for (text, expected) in [
            ("*.inc -> php", rule("*.inc", "php", None)),
            (
                "config/*.json.erb -> erb -> json",
                rule("config/*.json.erb", "erb", Some("json")),
            ),
            ("a -> b.txt -> php", rule("a -> b.txt", "php", None)),
            ("*.inc ->", rule("*.inc", "", None)),
            ("*.inc", rule("*.inc", "", None)),
        ] {
            assert_eq!(FileRule::parse(text), expected, "{text}");
        }
        for pattern in [
            "*.inc", " a", "a #b", "\"a\"", "a \" #b", "x -> erb", "", "#a",
        ] {
            let rule = rule(pattern, "erb", Some("json"));
            assert_eq!(FileRule::parse(&rule.text()), rule, "{}", rule.text());
        }
    }

    #[test]
    fn rules_are_added_moved_and_removed() {
        let rule = |pattern: &str| FileRule::new(pattern, Language::Php, None);
        let mut rules: Vec<FileRule> = ["a", "b", "c"].map(rule).into();
        let mut apply = |edit: RuleEdit| {
            let is_changed = edit.apply(&mut rules);
            let patterns: String = rules.iter().map(|rule| &*rule.pattern).collect();

            (is_changed, patterns)
        };
        assert_eq!(
            apply(RuleEdit::Move { from: 0, to: 2 }),
            (true, "bca".into())
        );
        assert_eq!(
            apply(RuleEdit::Move { from: 2, to: 0 }),
            (true, "abc".into())
        );
        assert_eq!(
            apply(RuleEdit::Move { from: 1, to: 1 }),
            (false, "abc".into())
        );
        assert_eq!(
            apply(RuleEdit::Move { from: 1, to: 3 }),
            (false, "abc".into())
        );
        assert_eq!(apply(RuleEdit::Add(rule("d"))), (true, "abcd".into()));
        assert_eq!(
            apply(RuleEdit::Replace(1, rule("b"))),
            (false, "abcd".into())
        );
        assert_eq!(
            apply(RuleEdit::Replace(1, rule("x"))),
            (true, "axcd".into())
        );
        assert_eq!(apply(RuleEdit::Remove(0)), (true, "xcd".into()));
        assert_eq!(apply(RuleEdit::Remove(3)), (false, "xcd".into()));
    }

    #[test]
    fn chosen_language_is_only_for_its_file() {
        let chosen = [
            (PathBuf::from("/p/a.conf"), AssignedLanguage::PlainText),
            (
                PathBuf::from("/p/b.conf"),
                AssignedLanguage::Language(Language::Json, None),
            ),
        ];
        let rules = [FileRule::new("*.conf", Language::Nginx, None)];
        let languages = FileLanguages::new(Some("/p".into()), &rules, chosen.into());
        let of = |path: &str| languages.language_of(Path::new(path));
        assert_eq!(of("/p/a.conf"), None);
        assert_eq!(of("/p/b.conf"), Some(Language::Json));
        assert_eq!(of("/p/c.conf"), Some(Language::Nginx));
        assert!(!languages.depends_on_text(Path::new("/p/c.conf")));
    }

    #[test]
    fn pages_of_the_editor_and_untitled_texts_have_no_rules() {
        let languages = languages(&["* -> php"]);
        assert_eq!(languages.assigned(Path::new("/.pepe-untitled/1")), None);
        assert!(languages.assigned(Path::new("/p/1")).is_some());
    }

    #[test]
    fn pattern_like_a_file_matches_it() {
        let root = Some(Path::new("/p"));
        for (path, by_extension, by_directory) in [
            ("/p/a/b/x.env.tpl", "*.tpl", Some("a/b/*.tpl")),
            ("/p/x.tpl", "*.tpl", Some("/*.tpl")),
            ("/p/a/Procfile", "Procfile", Some("a/Procfile")),
            ("/p/[id]/x.tpl", "*.tpl", Some("[[]id]/*.tpl")),
            ("/q/x.tpl", "*.tpl", None),
        ] {
            let path = Path::new(path);
            let pattern = |scope| pattern_like(path, root, scope);
            assert_eq!(
                pattern(PatternScope::Extension).as_deref(),
                Some(by_extension)
            );
            assert_eq!(pattern(PatternScope::Directory).as_deref(), by_directory);
            for pattern in [Some(by_extension), by_directory].into_iter().flatten() {
                let rules = [FileRule::new(pattern, Language::Erb, None)];
                let languages = FileLanguages::new(Some("/p".into()), &rules, BTreeMap::new());
                assert!(languages.assigned(path).is_some(), "{pattern}");
            }
        }
    }
}
