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

/// Иконка и её цвет для файла с именем `name`: по имени целиком, иначе по расширению.
/// Цвет `None` - у файла нет своей иконки: рисуется общая, цветом темы.
pub fn file(name: &str) -> (char, Option<u32>) {
    // Регистр имени и расширения не важен.
    let name = name.to_ascii_lowercase();
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    let (sign, color) = match (name.as_str(), extension) {
        ("dockerfile", _) => ('\u{e650}', 0x2496ed),
        (name, _) if name.starts_with("dockerfile.") => ('\u{e650}', 0x2496ed),
        ("makefile", _) => ('\u{e673}', 0xe37933),
        ("license" | "license.md" | "copying", _) => ('\u{e60a}', 0xcbcb41),
        (".gitignore" | ".gitattributes" | ".gitmodules", _) => ('\u{e702}', 0xf14e32),
        (".editorconfig", _) => ('\u{e652}', GREY),
        (_, "php") => ('\u{e608}', 0x8892bf),
        (_, "rs") => ('\u{e68b}', 0xdea584),
        (_, "js" | "mjs" | "cjs") => ('\u{e60c}', 0xd4b830),
        (_, "ts") => ('\u{e628}', 0x3178c6),
        (_, "jsx" | "tsx") => ('\u{e7ba}', 0x4fb3d1),
        (_, "html" | "htm") => ('\u{e60e}', 0xe44d26),
        (_, "css") => ('\u{e614}', 0x42a5f5),
        (_, "scss" | "sass" | "less") => ('\u{e603}', 0xcd6799),
        (_, "json") => ('\u{eb0f}', 0xcbcb41),
        (_, "md") => ('\u{e609}', 0x519aba),
        (_, "toml") => ('\u{e6b2}', 0xb0683a),
        (_, "yml" | "yaml") => ('\u{e6a8}', 0xa074c4),
        (_, "xml") => ('\u{e619}', 0xe37933),
        (_, "svg") => ('\u{e698}', 0xffb13b),
        (_, "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico") => ('\u{e60d}', 0xa074c4),
        (_, "py") => ('\u{e606}', 0x4b8bbe),
        (_, "sh" | "bash" | "zsh") => ('\u{e691}', 0x6fae3f),
        (_, "lock") => ('\u{e672}', GREY),
        (_, "sql" | "db" | "sqlite") => ('\u{e64d}', GREY),
        (_, "go") => ('\u{e627}', 0x00add8),
        (_, "c" | "h") => ('\u{e61e}', 0x599eff),
        (_, "cpp" | "cc" | "hpp") => ('\u{e61d}', 0xf34b7d),
        (_, "java") => ('\u{e738}', 0xb07219),
        (_, "lua") => ('\u{e620}', 0x51a0cf),
        (_, "vue") => ('\u{e6a0}', 0x41b883),
        (_, "twig") => ('\u{e61c}', 0x8dc149),
        (_, "rb") => ('\u{e739}', 0xcc342d),
        (_, "kt") => ('\u{e634}', 0xa97bff),
        (_, "swift") => ('\u{e755}', 0xf05138),
        (_, "txt" | "log") => ('\u{e64e}', GREY),
        (_, "pdf") => ('\u{e67d}', 0xcc342d),
        (_, "zip" | "gz" | "tar" | "7z" | "xz") => ('\u{e6aa}', GREY),
        (_, "ttf" | "otf" | "woff" | "woff2") => ('\u{e659}', GREY),
        (_, "csv") => ('\u{e64a}', 0x8dc149),
        (_, "conf" | "ini" | "cfg" | "env") => ('\u{e615}', GREY),
        _ => return (FILE, None),
    };

    (sign, Some(color))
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
        let names = [
            "Dockerfile",
            "Makefile",
            "LICENSE",
            ".gitignore",
            ".editorconfig",
            "a.php",
            "a.rs",
            "a.js",
            "a.ts",
            "a.tsx",
            "a.html",
            "a.css",
            "a.scss",
            "a.json",
            "a.md",
            "a.toml",
            "a.yml",
            "a.xml",
            "a.svg",
            "a.png",
            "a.py",
            "a.sh",
            "a.lock",
            "a.sql",
            "a.go",
            "a.c",
            "a.cpp",
            "a.java",
            "a.lua",
            "a.vue",
            "a.twig",
            "a.rb",
            "a.kt",
            "a.swift",
            "a.txt",
            "a.pdf",
            "a.zip",
            "a.ttf",
            "a.csv",
            "a.conf",
            "a",
        ];
        let signs = names.iter().map(|name| file(name).0);
        let ui = [
            CHEVRON_RIGHT,
            CHEVRON_DOWN,
            CLOSE,
            DIRTY,
            FOLDER,
            FOLDER_OPEN,
        ];
        for sign in signs.chain(ui) {
            assert!(painter.has_glyph(sign), "нет знака {sign:?}");
        }
        assert!(!painter.has_glyph('\u{e001}'));
    }
}
