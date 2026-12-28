//! Имена типов файлов. По ним же сборка проверяет цвета значков в описаниях языков.

/// Имена типов файлов в настройках, `color.file.<имя>`. Порядок тот же, что в `FileKind`.
pub(crate) const FILE_KINDS: [&str; 12] = [
    "php", "script", "json", "markdown", "style", "markup", "rust", "config", "sql", "image",
    "archive", "shell",
];
