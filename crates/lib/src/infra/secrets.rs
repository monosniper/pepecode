//! Вырезает секреты из строк журнала: токены GitLab и GitHub, заголовки авторизации, пароли в
//! адресах и в настройках.

use std::{env, sync::LazyLock};

use regex::{Captures, Regex};

/// Что стоит на месте секрета.
const MASK: &str = "***";

/// Переменные окружения с токенами: их значения вырезаются, как бы ни выглядели.
const TOKEN_VARIABLES: [&str; 3] = ["GITLAB_TOKEN", "GITHUB_TOKEN", "GH_TOKEN"];

/// Более короткое значение переменной - не токен: его вырезание испортило бы обычные слова.
const MIN_TOKEN_LEN: usize = 8;

/// Каждый образец оставляет группу 1 и заменяет остальное на `MASK`. Кавычки перед значением бывают
/// экранированными: JSON лежит и внутри строк JSON.
static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let patterns = [
        // Схема с параметрами: секрет - в кавычках за именем параметра, бывает и не один.
        r#"(?i)(authorization[\\"']*\s*[:=]\s*[\\"']*(?:token|oauth|digest|aws4-hmac-sha256)\s+)\w+\s*=[^\r\n]*"#,
        // Заголовок до конца строки: за словом `Bearer` стоит сам токен.
        r#"(?i)((?:authorization|(?:private|job|deploy)-token)[\\"']*\s*[:=]\s*[\\"']*)[^"'\\\r\n]+"#,
        r"(?i)(\bbearer\s+)[\w.~+/=-]+",
        r"()gl(?:pat|oas|dt|rt|cbt|ptt|ft|soat|agent|imt|ffct)-[\w.-]+",
        r"()(?:gh[opusr]_\w{16,}|github_pat_\w+)",
        // Имя и пароль в адресе: токен бывает и вместо имени.
        r#"(://)[^/\s"'\\]+@"#,
        r"(?i)([?&](?:\w+_)?token=)[^&\s]+",
        r#"((?:(?i:[\w-]*(?:password|passwd|passphrase|secret|(?:api|licen[cs]e|private|secret|secret[_-]?access)[_-]?key|(?:access|auth|refresh|session|private|job|deploy)[_-]?token))|[A-Z0-9_]+_TOKEN)[\\"']*\s*[:=]\s*)(?:"(?:[^"\\]|\\.)*"?|[\\"']+[^"'\\]+|[^\s"'\\&,;]+)"#,
    ];

    patterns
        .iter()
        .map(|pattern| Regex::new(pattern).expect("образец секрета разбирается"))
        .collect()
});

static KNOWN_TOKENS: LazyLock<Vec<String>> = LazyLock::new(|| {
    TOKEN_VARIABLES
        .iter()
        .filter_map(|name| env::var(name).ok())
        .map(|token| token.trim().to_owned())
        .filter(|token| token.len() >= MIN_TOKEN_LEN)
        .collect()
});

/// Текст `text`, в котором вместо секретов стоит `***`.
pub fn without_secrets(text: &str) -> String {
    let mut text = text.to_owned();
    for token in KNOWN_TOKENS.iter() {
        text = text.replace(token, MASK);
    }
    for pattern in PATTERNS.iter() {
        if pattern.is_match(&text) {
            text = pattern
                .replace_all(&text, |found: &Captures| {
                    let (whole, start) = (&found[0], &found[1]);
                    // Уже вырезанное остаётся: за `***` стоят обычные слова.
                    match whole[start.len()..].starts_with(MASK) {
                        true => whole.to_owned(),
                        false => format!("{start}{MASK}"),
                    }
                })
                .into_owned();
        }
    }

    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_cut_out() {
        for text in [
            "curl --header 'PRIVATE-TOKEN: Zx81secret'",
            "Authorization: Basic Zx81secret==",
            r#"Authorization: Token token="Zx81secret", nonce="1""#,
            r#"authorization: OAuth oauth_nonce="1", oauth_token="Zx81secret""#,
            r#"curl -H 'Authorization: Digest username="u", response="Zx81secret"'"#,
            r#"{"Authorization":"Bearer Zx81secret"}"#,
            r#"{"message":"{\"authorization\": \"Bearer Zx81secret\"}"}"#,
            "нашёлся bearer Zx81secret",
            "токен glpat-Zx81secret-1.2 в тексте",
            "ghp_0123456789Zx81secret0123456789",
            "github_pat_11AAZx81secret_0123",
            "git clone https://oauth2:Zx81secret@gitlab.com/a/b.git",
            "git fetch https://Zx81secret@github.com/a/b",
            "https://gitlab.com/api?private_token=Zx81secret&page=1",
            "GITLAB_TOKEN=Zx81secret make",
            r#"{"licenceKey":"Zx81secret"}"#,
            r#"{"password":"слово \"Zx81secret"}"#,
            "client_secret = Zx81secret",
            "AWS_SECRET_ACCESS_KEY=Zx81secret make",
            r#"SECRET_KEY = "Zx81secret""#,
            r#"{"privateKey":"Zx81secret"}"#,
            "private_key: Zx81secret",
            "passphrase=Zx81secret",
            r#"{"refresh_token":"Zx81secret","expires_in":3600}"#,
            r#"{"accessToken":"Zx81secret"}"#,
            "private_token: Zx81secret",
            "jobToken = Zx81secret",
            "deploy_token=Zx81secret",
            "session-token: Zx81secret",
        ] {
            let clean_text = without_secrets(text);
            assert!(!clean_text.contains("Zx81secret"), "{clean_text}");
            assert!(clean_text.contains(MASK), "{clean_text}");
            assert_eq!(without_secrets(&clean_text), clean_text, "второй раз");
        }
    }

    #[test]
    fn ordinary_text_stays() {
        for text in [
            r#"{"token":"rustAnalyzer/Indexing","value":{"kind":"begin","title":"Indexing"}}"#,
            "git push --force-with-lease=main origin",
            "https://gitlab.com/a/b/-/merge_requests/1",
            r#"{"semanticTokensProvider":{"tokenTypes":["comment"]},"weighs_x":1}"#,
        ] {
            assert_eq!(without_secrets(text), text);
        }
    }
}
