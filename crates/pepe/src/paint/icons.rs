//! Иконки интерфейса и типов файлов: знаки шрифта `assets/icons.ttf`, вырезанного из
//! Symbols Nerd Font Mono скриптом `assets/subset-icons.sh`. Знак занимает две ячейки текста.

use crate::theme::FileKind;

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
pub const INFO: char = '\u{ea74}';
pub const EXTERNAL: char = '\u{eb14}';
pub const MINUS: char = '\u{eb3b}';
pub const FIT: char = '\u{eb4c}';
pub const ARCHIVE: char = '\u{ea98}';
pub const BINARY: char = '\u{eae8}';
pub const MEDIA: char = '\u{eaea}';
pub const CHECK: char = '\u{eab2}';
const FILE: char = '\u{ea7b}';

/// Имена или расширения, знак и тип файла со своим цветом.
type Entry = (&'static [&'static str], char, Option<FileKind>);

/// Иконки по имени файла целиком (без учёта регистра): имена и знак.
const BY_NAME: [Entry; 5] = [
    (&["dockerfile"], '\u{e650}', None),
    (&["makefile"], '\u{e673}', None),
    (&["license", "license.md", "copying"], '\u{e60a}', None),
    (
        &[".gitignore", ".gitattributes", ".gitmodules"],
        '\u{e702}',
        None,
    ),
    (&[".editorconfig"], '\u{e652}', None),
];

/// Иконки по расширению (без учёта регистра): расширения и знак.
const BY_EXTENSION: [Entry; 35] = [
    (&["php"], '\u{e608}', Some(FileKind::Php)),
    (&["rs"], '\u{e68b}', Some(FileKind::Rust)),
    (&["js", "mjs", "cjs"], '\u{e60c}', Some(FileKind::Script)),
    (&["ts"], '\u{e628}', Some(FileKind::Script)),
    (&["jsx", "tsx"], '\u{e7ba}', Some(FileKind::Script)),
    (&["html", "htm"], '\u{e60e}', Some(FileKind::Markup)),
    (&["css"], '\u{e614}', Some(FileKind::Style)),
    (&["scss", "sass", "less"], '\u{e603}', Some(FileKind::Style)),
    (&["json"], '\u{eb0f}', Some(FileKind::Json)),
    (&["md"], '\u{e609}', Some(FileKind::Markdown)),
    (&["toml"], '\u{e6b2}', Some(FileKind::Config)),
    (&["yml", "yaml"], '\u{e6a8}', Some(FileKind::Config)),
    (&["xml"], '\u{e619}', Some(FileKind::Markup)),
    (&["svg"], '\u{e698}', Some(FileKind::Image)),
    (
        &["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico"],
        '\u{e60d}',
        Some(FileKind::Image),
    ),
    (&["py"], '\u{e606}', Some(FileKind::Shell)),
    (&["sh", "bash", "zsh"], '\u{e691}', Some(FileKind::Shell)),
    (&["lock"], '\u{e672}', Some(FileKind::Config)),
    (&["sql", "db", "sqlite"], '\u{e64d}', Some(FileKind::Sql)),
    (&["go"], '\u{e627}', None),
    (&["c", "h"], '\u{e61e}', None),
    (&["cpp", "cc", "hpp"], '\u{e61d}', None),
    (&["java"], '\u{e738}', None),
    (&["lua"], '\u{e620}', None),
    (&["vue"], '\u{e6a0}', Some(FileKind::Script)),
    (&["twig"], '\u{e61c}', Some(FileKind::Markup)),
    (&["rb"], '\u{e739}', None),
    (&["kt"], '\u{e634}', None),
    (&["swift"], '\u{e755}', None),
    (&["txt", "log"], '\u{e64e}', None),
    (&["pdf"], '\u{e67d}', None),
    (
        &["zip", "gz", "tar", "7z", "xz"],
        '\u{e6aa}',
        Some(FileKind::Archive),
    ),
    (&["ttf", "otf", "woff", "woff2"], '\u{e659}', None),
    (&["csv"], '\u{e64a}', Some(FileKind::Sql)),
    (
        &["conf", "ini", "cfg", "env"],
        '\u{e615}',
        Some(FileKind::Config),
    ),
];

/// Иконка файла с именем `name`: по имени целиком, иначе по расширению, иначе общая.
pub fn file(name: &str) -> char {
    entry(name).map_or(FILE, |&(_, sign, _)| sign)
}

/// Тип файла с именем `name` для цвета значка; `None` - значок цвета третичного текста.
pub fn kind(name: &str) -> Option<FileKind> {
    entry(name).and_then(|&(.., kind)| kind)
}

fn entry(name: &str) -> Option<&'static Entry> {
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    // `Dockerfile.dev` - тот же Dockerfile.
    let docker = name
        .get(..11)
        .is_some_and(|start| start.eq_ignore_ascii_case("dockerfile."));
    let whole = if docker { "dockerfile" } else { name };
    let known =
        |names: &[&str], name: &str| names.iter().any(|known| known.eq_ignore_ascii_case(name));
    let by_name = BY_NAME.iter().find(|(names, ..)| known(names, whole));

    by_name.or_else(|| (BY_EXTENSION.iter()).find(|(extensions, ..)| known(extensions, extension)))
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
        assert_eq!(kind("a.PHP"), Some(FileKind::Php));
        assert_eq!(kind("x.tsx"), Some(FileKind::Script));
        assert_eq!(kind("pack.tar.gz"), Some(FileKind::Archive));
        assert_eq!(kind("README"), None);
    }

    #[test]
    fn every_icon_is_in_the_font() {
        let mut painter = crate::paint::Painter::new();
        let files = BY_NAME
            .iter()
            .chain(&BY_EXTENSION)
            .map(|&(_, sign, _)| sign);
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
            INFO,
        ];
        for sign in files.chain(ui) {
            assert!(painter.has_glyph(sign), "нет знака {sign:?}");
        }
        assert!(!painter.has_glyph('\u{e001}'));
    }
}
