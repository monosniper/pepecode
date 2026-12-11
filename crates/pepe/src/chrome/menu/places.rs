//! Список мест с их строками кода: чтение строк в фоне, виды мест использования и их скрытие.

use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicU64,
};

use pepe_core::Cursor;

use super::{Kind, Menu};
use crate::lang::syntax::{Colors, pieces};
use crate::paint;
use crate::text::{Text, t};

/// Номер следующего списка мест: по нему приходят прочитанные строки кода.
pub(crate) static PLACE_LISTS: AtomicU64 = AtomicU64::new(0);

/// Виды мест списка использований по тексту строки, переключатели в шапке по порядку (цифра -
/// номер + 1): значок кнопки и её подсказка - что она скрывает.
pub(crate) const USAGES: [(paint::Icon, &str); 7] = [
    (paint::Icon::Object, t(Text::ViaThis)),
    (paint::Icon::Class, t(Text::ViaSelf)),
    (paint::Icon::ClassStatic, t(Text::ViaStatic)),
    (paint::Icon::ImplUp, t(Text::ViaParent)),
    (paint::Icon::Import, t(Text::InUseImports)),
    (paint::Icon::Eye, t(Text::Reading)),
    (paint::Icon::Pencil, t(Text::Writing)),
];

/// Виды места использования битами по порядку `USAGES`: `before` - текст строки перед именем,
/// `after` - после него. Обращение через объект или класс: PHP `$this->`, `self::`,
/// `static::`, `parent::`; Rust `self.`, `Self::`; JavaScript, TypeScript, Java `this.`.
/// Строка `use` - импорт; запись - присваивание, `+=` и подобные, `++`, `--`; остальное - чтение.
pub(crate) fn usage_kinds(before: &str, after: &str) -> u8 {
    const THROUGH: [(&str, u8); 9] = [
        ("$this->", 0),
        ("$this?->", 0),
        ("self.", 0),
        ("this.", 0),
        ("self::", 1),
        ("Self::", 1),
        ("static::", 2),
        ("parent::", 3),
        ("super.", 3),
    ];
    let trimmed = before.trim_end();
    // `$self.` и `myself.` - не обращение к себе: перед словом не должно быть буквы.
    let through = THROUGH.iter().find(|(own, _)| {
        trimmed.strip_suffix(own).is_some_and(|rest| {
            own.starts_with('$')
                || !rest.ends_with(|sign: char| sign.is_alphanumeric() || "_$".contains(sign))
        })
    });
    let mut kinds = through.map_or(0, |(_, bit)| 1 << bit);
    // Текст перед получателем: `++` перед `$this->x` - тоже запись.
    let base = through
        .and_then(|(own, _)| trimmed.strip_suffix(own))
        .unwrap_or(trimmed)
        .trim_end();
    let line = before.trim_start();
    if line.starts_with("use ") || line.starts_with("import ") {
        return kinds | 1 << 4;
    }
    let rest = after.trim_start();
    let assigned = rest.starts_with('=') && !rest.starts_with("==") && !rest.starts_with("=>");
    let compound = [
        "+=", "-=", "*=", "/=", ".=", "%=", "??=", "**=", "|=", "&=", "^=", "<<=", ">>=",
    ];
    let write = assigned
        || compound.iter().any(|sign| rest.starts_with(sign))
        || rest.starts_with("++")
        || rest.starts_with("--")
        || base.ends_with("++")
        || base.ends_with("--")
        // `$this->prop[] = ` и `$a['k'] = `: присваивание в элемент.
        || rest.starts_with('[') && rest.split_once(']').is_some_and(|(_, tail)| {
            let tail = tail.trim_start();
            tail.starts_with('=') && !tail.starts_with("==") && !tail.starts_with("=>")
        });
    kinds |= if write { 1 << 6 } else { 1 << 5 };

    kinds
}

/// Строка кода места, прочитанная в фоне: номер строки списка, текст без отступа, его место
/// в строке файла, найденное имя и виды места использования.
pub struct PlaceLine {
    pub(crate) row: usize,
    pub(crate) text: String,
    pub(crate) spot: pieces::Spot,
    pub(crate) found: (usize, usize),
    pub(crate) kinds: u8,
}

impl Menu {
    /// Файлы мест списка мест номер `id`; другой список - ничего.
    pub(crate) fn files(&self, id: u64) -> Vec<PathBuf> {
        match &self.kind {
            Kind::Places {
                places, id: open, ..
            } if *open == id => places.iter().map(|(file, _)| file.clone()).collect(),
            _ => Vec::new(),
        }
    }

    /// Строки кода мест пришли: встают в свои строки, скрытые обращения через сам объект
    /// уходят из списка.
    pub(crate) fn place_lines(&mut self, lines: Vec<PlaceLine>) {
        for line in lines {
            if let Some(item) = self.all.get_mut(line.row) {
                item.text = line.text;
                item.code = Some((Vec::new(), line.found, line.spot));
                item.kinds = line.kinds;
            }
        }
        let picked = self.original(self.picked);
        self.refilter();
        if let Some(row) =
            picked.and_then(|picked| self.origin.iter().position(|&row| row == picked))
        {
            self.picked = row;
        }
    }
}

impl crate::chrome::popup::Popup {
    /// Цвета строк файла `path` готовы: строки кода его мест в открытом списке
    /// перекрашиваются. `true` - такие строки есть.
    pub(crate) fn recolor(&mut self, path: &Path, colors: &Colors) -> bool {
        let Some(Menu {
            kind: Kind::Places { places, .. },
            all,
            ..
        }) = &mut self.menu
        else {
            return false;
        };
        let mut any = false;
        for ((file, place), item) in places.iter().zip(all) {
            if let Some((spans, _, spot)) = item.code.as_mut().filter(|_| file == path) {
                *spans = colors
                    .get(place.line)
                    .map_or_else(Vec::new, |line| spot.cut(line));
                any = true;
            }
        }

        any
    }

    /// Строки кода мест списка `id` прочитаны: встают в список, если он ещё открыт. `true` -
    /// встали.
    pub(crate) fn place_lines(&mut self, id: u64, lines: Vec<PlaceLine>) -> bool {
        let Some(menu) = &mut self.menu else {
            return false;
        };
        if !matches!(menu.kind, Kind::Places { id: open, .. } if open == id) {
            return false;
        }
        menu.place_lines(lines);

        true
    }
}

/// Строка кода места в строке `row` списка: строка файла `line`, имя длиной `name` символов
/// в позиции `units` (UTF-16, как считает сервер).
pub(crate) fn place_line(row: usize, line: &str, units: usize, name: usize) -> PlaceLine {
    let column = crate::lsp::column(line, units);
    let indent = line.chars().take_while(|sign| sign.is_whitespace()).count();
    let text: String = line.chars().skip(indent).take(MAX_CODE).collect::<String>();
    let text = text.trim_end().to_owned();
    let start = column.saturating_sub(indent);
    let before: String = line.chars().take(column).collect();
    let after: String = line.chars().skip(column + name).collect();

    let from = pepe_ui::util::byte(line, indent);
    let spot = pieces::Spot {
        from,
        to: from + text.len(),
        at: 0,
    };

    PlaceLine {
        row,
        spot,
        found: (start, start + name),
        kinds: usage_kinds(&before, &after),
        text,
    }
}

/// Строки списка мест: имя файла и путь файла от корня `root` с номером строки.
pub(crate) fn place_rows(
    places: &[(PathBuf, Cursor)],
    root: &Path,
) -> Vec<crate::chrome::popup::msg::Item> {
    (places.iter())
        .map(|(file, place)| {
            let name = crate::infra::util::name(file);
            let path = crate::infra::util::relative(file, root)
                .display()
                .to_string();
            let sub = format!("{path}:{}", place.line + 1);
            crate::chrome::popup::msg::Item {
                text: name,
                sub,
                ..crate::chrome::popup::msg::Item::default()
            }
        })
        .collect()
}

/// Строки кода мест `places` для имени длиной `name` символов: известные `known` (из текста
/// вкладок) как есть, прочие - из файлов. Для фонового потока.
pub(crate) fn read_lines(
    places: &[(PathBuf, Cursor)],
    known: Vec<Option<String>>,
    name: usize,
) -> Vec<PlaceLine> {
    let mut files: std::collections::HashMap<PathBuf, Option<String>> = Default::default();

    (places.iter().zip(known).enumerate())
        .filter_map(|(row, ((file, place), known))| {
            let line = match known {
                Some(line) => line,
                None => {
                    let text = files
                        .entry(file.clone())
                        .or_insert_with(|| crate::infra::util::read_text(file).ok());
                    text.as_deref()?.lines().nth(place.line)?.to_owned()
                }
            };

            Some(place_line(row, &line, place.column, name))
        })
        .collect()
}

/// Сколько символов строки кода места остаётся в списке.
const MAX_CODE: usize = 300;

#[cfg(test)]
mod tests {
    use super::super::Kind;
    use super::super::Menu;
    use super::*;
    use crate::chrome::popup::msg::Item;
    use crate::lsp::language_servers::Places;
    use pepe_core::Cursor;

    #[test]
    fn usages_are_sorted_by_the_text_of_their_line() {
        let kinds = |before: &str, after: &str| usage_kinds(before, after);
        let (this, own, stat, parent, import, read, write) =
            (1, 1 << 1, 1 << 2, 1 << 3, 1 << 4, 1 << 5, 1 << 6);
        assert_eq!(kinds("        $this->", "->revokeAll();"), this | read);
        assert_eq!(kinds("$this?->", " ?? null"), this | read);
        assert_eq!(kinds("return self::", ";"), own | read);
        assert_eq!(kinds("static::", "();"), stat | read);
        assert_eq!(kinds("parent::", "($a);"), parent | read);
        assert_eq!(kinds("let x = Self::", "::new()"), own | read);
        assert_eq!(kinds("this.", " = 1;"), this | write);
        assert_eq!(kinds("use App\\Models\\", ";"), import);
        assert_eq!(kinds("$this->", " = $value;"), this | write);
        assert_eq!(kinds("$this->", " += 2;"), this | write);
        assert_eq!(kinds("$this->", "++;"), this | write);
        assert_eq!(kinds("++$this->", ";"), this | write);
        assert_eq!(kinds("$a->", "[] = 1;"), write);
        assert_eq!(kinds("if ($a->", " === 1)"), read);
        assert_eq!(kinds("['k' => $", ", 'x' => 1]"), read);
        assert_eq!(kinds("$this->tokens->", "();"), read);
        assert_eq!(kinds("myself.", ""), read);
        assert_eq!(kinds("$self.", ""), read);
        let place = place_line(3, "    $this->revokeAll();", 11, 9);
        assert_eq!(
            (place.row, place.text.as_str(), place.found, place.kinds),
            (3, "$this->revokeAll();", (7, 16), this | read)
        );
        // Скрытые виды уходят из списка, набранное фильтрует поверх.
        let row = |sub: &str, kinds| Item {
            sub: sub.into(),
            code: Some((Vec::new(), (0, 1), Default::default())),
            kinds,
            ..Item::default()
        };
        let rows = vec![
            row("a/One.php:1", this | read),
            row("b/Two.php:2", write),
            row("c/Two.php:3", read),
        ];
        let mut menu = Menu::new(
            (0.0, 0.0),
            rows,
            Kind::Acts {
                acts: Vec::new(),
                context: pepe_ui::keys::Context::Editor,
            },
        );
        menu.hidden = this;
        menu.refilter();
        assert_eq!(menu.origin, [1, 2]);
        menu.hidden = this | write;
        menu.refilter();
        assert_eq!(menu.origin, [2]);
        menu.filter = "b".into();
        menu.refilter();
        assert!(menu.origin.is_empty());
    }

    #[test]
    fn place_line_inside_a_block_comment_is_colored_as_a_comment_of_its_file() {
        use crate::app::{Event, Msg};
        use crate::lang::parse::msg::ParseMsg;
        let dir = crate::infra::util::TempDir::new("place-colors");
        let file = dir.join("a.php");
        std::fs::write(&file, "<?php\n/*\n  $a\n */\n").unwrap();
        let (mut app, events) = crate::app::tests::headless();
        let kind = Kind::Places {
            places: vec![(file, Cursor { line: 2, column: 2 })],
            method: Places::References,
            name: "a".into(),
            id: 7,
            question: 0,
        };
        app.parts.popup.menu = Some(Menu::new((0.0, 0.0), vec![Item::default()], kind));
        let files = app.parts.popup.menu().unwrap().files(7);
        assert!(
            app.parts
                .popup
                .place_lines(7, vec![place_line(0, "  $a", 2, 2)])
        );
        app.send(ParseMsg::Color {
            files,
            from_tabs: true,
        });
        let wait = std::time::Duration::from_secs(10);
        while let Ok(event) = events.recv_timeout(wait) {
            if let Event::Reply(msg @ Msg::Parse(ParseMsg::FileColored(..))) = event {
                app.send(msg);
                break;
            }
        }
        let comment = crate::lang::syntax::Class::of("comment").unwrap();
        let code = app.parts.popup.menu().unwrap().all[0]
            .code
            .as_ref()
            .unwrap();
        assert_eq!(code.0, [(0, 2, comment)]);
    }
}
