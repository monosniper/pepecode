//! Открытый ключ выпусков. Секретный лежит вне репозитория, им подписывает `tools/release.sh`, а
//! открытый оттуда же читает эту постоянную: её вид не менять.

/// Открытый ключ в виде minisign. Пустым он бывает только у источника обновлений в тестах.
pub const PUBLIC_KEY: &str = "RWSTNTCA9IUJVaDM2O1MLEdhLmHfgsJSVhlRlnk/RHlf1C0Rde5dFQj/";

#[cfg(test)]
mod tests {
    use super::*;

    /// С испорченным ключом обновления сломались бы только у пользователей, а с ключом из тестов
    /// выпуск подписал бы каждый: его секретная половина лежит в репозитории.
    #[test]
    fn release_key_is_readable_and_is_not_a_test_one() {
        let key = minisign_verify::PublicKey::from_base64(PUBLIC_KEY).unwrap();
        for test_key in [
            include_str!("test_keys/test-only.pub"),
            include_str!("test_keys/other-only.pub"),
        ] {
            assert_ne!(
                key,
                minisign_verify::PublicKey::from_base64(test_key).unwrap()
            );
        }
    }
}
