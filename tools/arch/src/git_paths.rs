//! Правило 12: путь от git не теряет байтов. Вопрос, в ответе на который бывают пути, задаётся с
//! ключом `-z`: без него git пишет необычное имя в кавычках, а перевод строки в нём рвёт запись.
//! Путь репозитория не переводят в строку: для показа он `shown_name`, для git - `GitArgs`. Общего
//! ключа `--literal-pathspecs` нет ни в одной команде: git передаёт его хукам.

use std::path::Path;

use quote::ToTokens;
use syn::visit::{self, Visit};

use crate::Finding;
use crate::bounds::{flatten_tokens, token_positions};
use crate::labels::sources;
use crate::shown_names::without_logs;

const RULE: &str = "Н12";

/// Где собирают команды git и читают их вывод.
const COMMANDS: &str = "crates/lib/src/vcs";

/// Компоненты, которые говорят с git о файлах.
const COMPONENTS: &[&str] = &["changes", "diffs", "session", "vcs"];
const PEPE: &str = "crates/pepe/src";

/// Подкоманды, которые печатают пути. Вывод `git log -L` с этим ключом тоже байтовый, но заголовки
/// правок в нём остаются как есть.
const PRINTS_PATHS: &[&str] = &[
    "config",
    "diff",
    "diff-tree",
    "grep",
    "log",
    "ls-files",
    "status",
];

/// Чем путь переводят в строку.
const LOSSY: &[&[&str]] = &[
    &[".", "to_str", "("],
    &[".", "to_string_lossy", "("],
    &[".", "display", "(", ")"],
];

const LITERAL_PATHS: &str = "\"--literal-pathspecs\"";

pub fn check(root: &Path, errors: &mut Vec<Finding>) -> Result<(), String> {
    for (path, syntax) in sources(root, COMMANDS)? {
        // Помощник тестов: git в нём запускают без редактора.
        if path.ends_with("/test_repository.rs") {
            continue;
        }
        let mut functions = Functions {
            path: &path,
            errors,
        };
        functions.visit_file(&syntax);
        check_strings(&path, &syntax, errors);
    }
    for (path, syntax) in sources(root, PEPE)? {
        let is_checked = |component: &&str| path.starts_with(&format!("{PEPE}/{component}/"));
        if COMPONENTS.iter().any(is_checked) {
            check_strings(&path, &syntax, errors);
        }
    }

    Ok(())
}

fn tokens_of(syntax: &impl ToTokens) -> Vec<(String, usize)> {
    let mut tokens = Vec::new();
    flatten_tokens(syntax.to_token_stream(), &mut tokens);

    tokens
}

/// Путь стал строкой, или в команде стоит общий ключ о путях.
fn check_strings(path: &str, syntax: &syn::File, errors: &mut Vec<Finding>) {
    let tokens = without_logs(tokens_of(syntax));
    for pattern in LOSSY {
        for index in token_positions(&tokens, pattern) {
            let text = format!("путь git переведён в строку: {}()", pattern[1]);
            errors.push(Finding::new(RULE, path, tokens[index + 1].1, text));
        }
    }
    for (_, line) in tokens.iter().filter(|(token, _)| token == LITERAL_PATHS) {
        let text = "ключ --literal-pathspecs доходит до хуков: путь ставит GitArgs::paths";
        errors.push(Finding::new(RULE, path, *line, text));
    }
}

/// Обходит функции: ключ ищется в той, где названа подкоманда.
struct Functions<'a> {
    path: &'a str,
    errors: &'a mut Vec<Finding>,
}

impl Functions<'_> {
    fn check(&mut self, body: &syn::Block) {
        let tokens = tokens_of(body);
        if tokens.iter().any(|(token, _)| token == "\"-z\"") {
            return;
        }
        for index in token_positions(&tokens, &["GitArgs", ":", ":", "new", "("]) {
            let Some((name, line)) = tokens.get(index + 5) else {
                continue;
            };
            let name = name.trim_matches('"');
            if PRINTS_PATHS.contains(&name) {
                let text = format!("git {name} печатает пути, а ключа -z нет");
                self.errors.push(Finding::new(RULE, self.path, *line, text));
            }
        }
    }
}

impl<'ast> Visit<'ast> for Functions<'_> {
    fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
        self.check(&function.block);
        visit::visit_item_fn(self, function);
    }

    fn visit_impl_item_fn(&mut self, function: &'ast syn::ImplItemFn) {
        self.check(&function.block);
        visit::visit_impl_item_fn(self, function);
    }
}
