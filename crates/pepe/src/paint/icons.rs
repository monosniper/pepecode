//! Иконки интерфейса и типов файлов: знаки шрифта `assets/icons.ttf`, вырезанного из
//! Symbols Nerd Font Mono скриптом `assets/subset-icons.sh`. Знак занимает две ячейки текста.

/// Имя шрифта с иконками.
pub const FAMILY: &str = "Symbols Nerd Font Mono";

pub const CHEVRON_RIGHT: char = '\u{eab6}';
pub const CHEVRON_DOWN: char = '\u{eab4}';
pub const SETTINGS: char = '\u{e615}';
pub const FOLDER: char = '\u{ea83}';
pub const FOLDER_OPEN: char = '\u{eaf7}';
pub const ADD: char = '\u{ea60}';
pub const ERROR: char = '\u{ea87}';
pub const WARNING: char = '\u{ea6c}';
/// Переход от интерфейса к реализациям и от реализации к методу интерфейса.
pub const IMPL_DOWN: char = '\u{ea9d}';
pub const IMPL_UP: char = '\u{eaa0}';
pub const BRANCH: char = '\u{f418}';
pub const SEARCH: char = '\u{ea6d}';
pub const UP: char = '\u{eaa1}';
pub const DOWN: char = '\u{ea9a}';
pub const CLOSE: char = '\u{ea76}';
/// Фильтр выключен и включён.
pub const FILTER: char = '\u{eaf1}';
pub const FILTER_ON: char = '\u{ebce}';
pub const INFO: char = '\u{ea74}';
pub const EXTERNAL: char = '\u{eb14}';
pub const MINUS: char = '\u{eb3b}';
pub const FIT: char = '\u{eb4c}';
pub const ARCHIVE: char = '\u{ea98}';
pub const BINARY: char = '\u{eae8}';
pub const MEDIA: char = '\u{eaea}';
pub const CHECK: char = '\u{eab2}';
const FILE: char = '\u{ea7b}';

/// Иконки по имени файла целиком (без учёта регистра): имена и знак.
const BY_NAME: [(&[&str], char); 5] = [
    (&["dockerfile"], '\u{e650}'),
    (&["makefile"], '\u{e673}'),
    (&["license", "license.md", "copying"], '\u{e60a}'),
    (&[".gitignore", ".gitattributes", ".gitmodules"], '\u{e702}'),
    (&[".editorconfig"], '\u{e652}'),
];

/// Иконки по расширению (без учёта регистра): расширения и знак.
const BY_EXTENSION: [(&[&str], char); 35] = [
    (&["php"], '\u{e608}'),
    (&["rs"], '\u{e68b}'),
    (&["js", "mjs", "cjs"], '\u{e60c}'),
    (&["ts"], '\u{e628}'),
    (&["jsx", "tsx"], '\u{e7ba}'),
    (&["html", "htm"], '\u{e60e}'),
    (&["css"], '\u{e614}'),
    (&["scss", "sass", "less"], '\u{e603}'),
    (&["json"], '\u{eb0f}'),
    (&["md"], '\u{e609}'),
    (&["toml"], '\u{e6b2}'),
    (&["yml", "yaml"], '\u{e6a8}'),
    (&["xml"], '\u{e619}'),
    (&["svg"], '\u{e698}'),
    (
        &["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico"],
        '\u{e60d}',
    ),
    (&["py"], '\u{e606}'),
    (&["sh", "bash", "zsh"], '\u{e691}'),
    (&["lock"], '\u{e672}'),
    (&["sql", "db", "sqlite"], '\u{e64d}'),
    (&["go"], '\u{e627}'),
    (&["c", "h"], '\u{e61e}'),
    (&["cpp", "cc", "hpp"], '\u{e61d}'),
    (&["java"], '\u{e738}'),
    (&["lua"], '\u{e620}'),
    (&["vue"], '\u{e6a0}'),
    (&["twig"], '\u{e61c}'),
    (&["rb"], '\u{e739}'),
    (&["kt"], '\u{e634}'),
    (&["swift"], '\u{e755}'),
    (&["txt", "log"], '\u{e64e}'),
    (&["pdf"], '\u{e67d}'),
    (&["zip", "gz", "tar", "7z", "xz"], '\u{e6aa}'),
    (&["ttf", "otf", "woff", "woff2"], '\u{e659}'),
    (&["csv"], '\u{e64a}'),
    (&["conf", "ini", "cfg", "env"], '\u{e615}'),
];

/// Иконка файла с именем `name`: по имени целиком, иначе по расширению, иначе общая. Значки
/// файлов одноцветные, цвета темы.
pub fn file(name: &str) -> char {
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    // `Dockerfile.dev` - тот же Dockerfile.
    let docker = name
        .get(..11)
        .is_some_and(|start| start.eq_ignore_ascii_case("dockerfile."));
    let whole = if docker { "dockerfile" } else { name };
    let known =
        |names: &[&str], name: &str| names.iter().any(|known| known.eq_ignore_ascii_case(name));
    let by_name = BY_NAME.iter().find(|(names, ..)| known(names, whole));
    let found = by_name
        .or_else(|| (BY_EXTENSION.iter()).find(|(extensions, ..)| known(extensions, extension)));

    found.map_or(FILE, |&(_, sign)| sign)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_is_picked_by_the_name_then_by_the_extension() {
        assert_eq!(file("main.rs"), '\u{e68b}');
        assert_eq!(file("INDEX.PHP"), '\u{e608}');
        assert_eq!(file("Makefile"), '\u{e673}');
        assert_eq!(file("archive.tar.gz"), '\u{e6aa}');
        assert_eq!(file("README"), FILE);
        assert_eq!(file(".env"), '\u{e615}');
        assert_eq!(file("Dockerfile.dev"), file("dockerfile"));
        assert_eq!(file("dockerfile-notes.md"), file("a.md"));
        assert_eq!(file("license"), '\u{e60a}');
    }

    #[test]
    fn every_icon_is_in_the_font() {
        let mut painter = crate::paint::Painter::new();
        let files = BY_NAME.iter().chain(&BY_EXTENSION).map(|&(_, sign)| sign);
        let ui = [
            CHEVRON_RIGHT,
            CHEVRON_DOWN,
            SETTINGS,
            FOLDER,
            FOLDER_OPEN,
            FILE,
            ADD,
            ERROR,
            WARNING,
            IMPL_DOWN,
            IMPL_UP,
            BRANCH,
            SEARCH,
            UP,
            DOWN,
            CLOSE,
            FILTER,
            FILTER_ON,
            INFO,
        ];
        for sign in files.chain(ui) {
            assert!(painter.has_glyph(sign), "нет знака {sign:?}");
        }
        assert!(!painter.has_glyph('\u{e001}'));
    }
}
