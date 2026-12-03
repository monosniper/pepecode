//! Иконки интерфейса и типов файлов: знаки шрифта `assets/icons.ttf`, вырезанного из
//! Symbols Nerd Font Mono скриптом `assets/subset-icons.sh`. Знак занимает две ячейки текста.

/// Имя шрифта с иконками.
pub const FAMILY: &str = "Symbols Nerd Font Mono";

pub const CHEVRON_RIGHT: char = '\u{eab6}';
pub const CHEVRON_DOWN: char = '\u{eab4}';
pub const CLOSE: char = '\u{ea76}';
pub const SETTINGS: char = '\u{e615}';
/// Точка на вкладке файла с несохранёнными правками.
pub const DIRTY: char = '\u{ea71}';
pub const FOLDER: char = '\u{ea83}';
pub const FOLDER_OPEN: char = '\u{eaf7}';
const FILE: char = '\u{ea7b}';

const GREY: u32 = 0x9aa5b1;

/// Иконки по имени файла целиком (без учёта регистра): имена, знак, цвет.
const BY_NAME: [(&[&str], char, u32); 5] = [
    (&["dockerfile"], '\u{e650}', 0x2496ed),
    (&["makefile"], '\u{e673}', 0xe37933),
    (&["license", "license.md", "copying"], '\u{e60a}', 0xcbcb41),
    (
        &[".gitignore", ".gitattributes", ".gitmodules"],
        '\u{e702}',
        0xf14e32,
    ),
    (&[".editorconfig"], '\u{e652}', GREY),
];

/// Иконки по расширению (без учёта регистра): расширения, знак, цвет.
const BY_EXTENSION: [(&[&str], char, u32); 35] = [
    (&["php"], '\u{e608}', 0x8892bf),
    (&["rs"], '\u{e68b}', 0xdea584),
    (&["js", "mjs", "cjs"], '\u{e60c}', 0xd4b830),
    (&["ts"], '\u{e628}', 0x3178c6),
    (&["jsx", "tsx"], '\u{e7ba}', 0x4fb3d1),
    (&["html", "htm"], '\u{e60e}', 0xe44d26),
    (&["css"], '\u{e614}', 0x42a5f5),
    (&["scss", "sass", "less"], '\u{e603}', 0xcd6799),
    (&["json"], '\u{eb0f}', 0xcbcb41),
    (&["md"], '\u{e609}', 0x519aba),
    (&["toml"], '\u{e6b2}', 0xb0683a),
    (&["yml", "yaml"], '\u{e6a8}', 0xa074c4),
    (&["xml"], '\u{e619}', 0xe37933),
    (&["svg"], '\u{e698}', 0xffb13b),
    (
        &["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico"],
        '\u{e60d}',
        0xa074c4,
    ),
    (&["py"], '\u{e606}', 0x4b8bbe),
    (&["sh", "bash", "zsh"], '\u{e691}', 0x6fae3f),
    (&["lock"], '\u{e672}', GREY),
    (&["sql", "db", "sqlite"], '\u{e64d}', GREY),
    (&["go"], '\u{e627}', 0x00add8),
    (&["c", "h"], '\u{e61e}', 0x599eff),
    (&["cpp", "cc", "hpp"], '\u{e61d}', 0xf34b7d),
    (&["java"], '\u{e738}', 0xb07219),
    (&["lua"], '\u{e620}', 0x51a0cf),
    (&["vue"], '\u{e6a0}', 0x41b883),
    (&["twig"], '\u{e61c}', 0x8dc149),
    (&["rb"], '\u{e739}', 0xcc342d),
    (&["kt"], '\u{e634}', 0xa97bff),
    (&["swift"], '\u{e755}', 0xf05138),
    (&["txt", "log"], '\u{e64e}', GREY),
    (&["pdf"], '\u{e67d}', 0xcc342d),
    (&["zip", "gz", "tar", "7z", "xz"], '\u{e6aa}', GREY),
    (&["ttf", "otf", "woff", "woff2"], '\u{e659}', GREY),
    (&["csv"], '\u{e64a}', 0x8dc149),
    (&["conf", "ini", "cfg", "env"], '\u{e615}', GREY),
];

/// Иконка и её цвет для файла с именем `name`: по имени целиком, иначе по расширению.
/// Цвет `None` - у файла нет своей иконки: рисуется общая, цветом темы.
pub fn file(name: &str) -> (char, Option<u32>) {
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

    found.map_or((FILE, None), |&(_, sign, color)| (sign, Some(color)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_is_picked_by_the_name_then_by_the_extension() {
        assert_eq!(file("main.rs"), ('\u{e68b}', Some(0xdea584)));
        assert_eq!(file("INDEX.PHP").0, '\u{e608}');
        assert_eq!(file("Makefile").0, '\u{e673}');
        assert_eq!(file("archive.tar.gz").0, '\u{e6aa}');
        assert_eq!(file("README"), (FILE, None));
        assert_eq!(file(".env").0, '\u{e615}');
        assert_eq!(file("Dockerfile.dev").0, file("dockerfile").0);
        assert_eq!(file("dockerfile-notes.md").0, file("a.md").0);
        assert_eq!(file("license").0, '\u{e60a}');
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
            CLOSE,
            SETTINGS,
            DIRTY,
            FOLDER,
            FOLDER_OPEN,
            FILE,
        ];
        for sign in files.chain(ui) {
            assert!(painter.has_glyph(sign), "нет знака {sign:?}");
        }
        assert!(!painter.has_glyph('\u{e001}'));
    }
}
