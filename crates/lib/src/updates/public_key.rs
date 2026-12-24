//! Открытый ключ выпусков. Секретный лежит вне репозитория, им подписывает `tools/release.sh`, а
//! открытый оттуда же читает эту постоянную: её вид не менять.

/// Открытый ключ в виде minisign; пустой - обновления не проверяются.
pub const PUBLIC_KEY: &str = "RWSTNTCA9IUJVaDM2O1MLEdhLmHfgsJSVhlRlnk/RHlf1C0Rde5dFQj/";

#[cfg(test)]
mod tests {
    use super::*;

    /// С испорченным ключом обновления сломались бы только у пользователей.
    #[test]
    fn release_key_is_readable() {
        assert!(
            PUBLIC_KEY.is_empty() || minisign_verify::PublicKey::from_base64(PUBLIC_KEY).is_ok()
        );
    }
}
