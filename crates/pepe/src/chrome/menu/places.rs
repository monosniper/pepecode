//! Список мест с их строками кода: чтение строк в фоне, виды мест использования и их скрытие.

use crate::app::ChromeEvent;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use pepe_core::Cursor;

use super::{Item, Kind, Menu};
use crate::paint;
use crate::text::{Text, t};
use crate::{
    app::App,
    editor::layout::scale,
    lsp::language_servers::{Places, Spot},
};

/// Номер следующего списка мест: по нему приходят прочитанные строки кода.
static PLACE_LISTS: AtomicU64 = AtomicU64::new(0);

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

/// Строка кода места, прочитанная в фоне: номер строки списка, текст без отступа, участки
/// подсветки, найденное имя и виды места использования.
pub struct PlaceLine {
    pub(crate) row: usize,
    pub(crate) text: String,
    pub(crate) colors: Vec<crate::lang::syntax::Span>,
    pub(crate) found: (usize, usize),
    pub(crate) kinds: u8,
}

impl Menu {
    /// Строки кода мест пришли: встают в свои строки, скрытые обращения через сам объект
    /// уходят из списка.
    pub(crate) fn place_lines(&mut self, lines: Vec<PlaceLine>) {
        for line in lines {
            if let Some(item) = self.all.get_mut(line.row) {
                item.text = line.text;
                item.code = Some((line.colors, line.found));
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

impl App {
    /// Несколько мест - ответ на вопрос `question` вида `method` об имени `name`: список у
    /// точки `at`, без неё - под курсором; выбранное открывается. Строки кода мест читаются
    /// в фоне и дорисовываются по приходу.
    pub(crate) fn choose_place(
        &mut self,
        places: Vec<(PathBuf, Cursor)>,
        (method, name, question): (Places, String, u64),
        at: Spot,
    ) {
        let Some(cursor) = self.tabs.shown().map(pepe_core::Editor::cursor) else {
            return;
        };
        let Some((x, y)) = self.spot(cursor) else {
            return;
        };
        let rows = self.place_rows(&places);
        let id = PLACE_LISTS.fetch_add(1, Ordering::Relaxed);
        let (x, y) = at.unwrap_or((x, y));
        self.read_places(id, &places, &name);
        let kind = Kind::Places {
            places,
            method,
            name,
            id,
            question,
        };
        let mut menu = Menu::new((x.max(0.0), y.max(0.0)), rows, kind);
        menu.hidden = self.chrome.usages_hidden;
        self.show_menu(menu);
    }

    /// Свежий ответ `places` на вопрос `question`: открытый им список получает новые места,
    /// набранное и выбранное место остаются. Закрытый список не открывается снова.
    pub(crate) fn refresh_places(&mut self, places: Vec<(PathBuf, Cursor)>, question: u64) {
        let Some(Menu {
            kind:
                Kind::Places {
                    places: before,
                    method,
                    name,
                    question: open,
                    ..
                },
            ..
        }) = &self.chrome.menu
        else {
            return;
        };
        if *open != question {
            return;
        }
        let (method, name) = (*method, name.clone());
        let menu = self.chrome.menu.as_ref();
        let picked = menu.and_then(|menu| menu.original(menu.picked));
        let picked = picked.and_then(|row| before.get(row).cloned());
        let rows = self.place_rows(&places);
        let id = PLACE_LISTS.fetch_add(1, Ordering::Relaxed);
        self.read_places(id, &places, &name);
        let row = picked.and_then(|picked| places.iter().position(|place| *place == picked));
        let kind = Kind::Places {
            places,
            method,
            name,
            id,
            question,
        };
        if let Some(menu) = &mut self.chrome.menu {
            menu.reload(rows, kind);
            if let Some(row) = row.and_then(|row| menu.origin.iter().position(|&at| at == row)) {
                menu.picked = row;
                menu.scroll.show(row, super::FEW);
            }
        }
        self.redraw();
    }

    /// Строки списка мест: имя файла и папка от корня с номером строки.
    fn place_rows(&self, places: &[(PathBuf, Cursor)]) -> Vec<Item> {
        let root = self.files.tree().root();

        (places.iter())
            .map(|(file, place)| {
                let (name, dir) = (
                    crate::infra::util::name(file),
                    crate::infra::util::folder(file, root),
                );
                let sub = match dir.is_empty() {
                    true => format!(":{}", place.line + 1),
                    false => format!("{dir}:{}", place.line + 1),
                };
                Item {
                    text: name,
                    sub,
                    ..Item::default()
                }
            })
            .collect()
    }

    /// Читает в фоне строки кода мест `places` списка `id` (открытые во вкладках - из их
    /// текста): они приходят событием `PlaceLines`.
    fn read_places(&mut self, id: u64, places: &[(PathBuf, Cursor)], name: &str) {
        let known: Vec<Option<String>> = (places.iter())
            .map(|(file, place)| {
                let editor = &self.tabs[self.tabs.index_of(file)?];
                let buffer = editor.buffer();
                (place.line < buffer.line_count()).then(|| {
                    buffer
                        .line(place.line, 0..buffer.line_len(place.line))
                        .into_owned()
                })
            })
            .collect();
        let (places, name) = (places.to_vec(), name.chars().count());
        let enabled = self.chrome.settings.languages;
        self.proxy.clone().spawn(move || {
            let mut files: std::collections::HashMap<PathBuf, Option<String>> = Default::default();
            let lines = (places.iter().zip(known).enumerate())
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

                    Some(place_line(row, file, &line, place.column, (name, &enabled)))
                })
                .collect();

            crate::app::Event::Chrome(ChromeEvent::PlaceLines(id, lines))
        });
    }

    /// Точка редактора под местом `cursor` показанного файла: там встаёт всплывающий список.
    pub(crate) fn spot(&mut self, cursor: Cursor) -> Option<(f64, f64)> {
        let (screen, editor) = (self.screen()?, self.tabs.get(self.tabs.active())?);
        let scale = scale(screen, self.split);
        let column = editor.row_column(cursor) as f64 - editor.left();
        let cell = f64::from(self.painter.cell_width(scale));
        let x = f64::from(self.painter.gutter(editor, scale)) + column * cell;
        let y =
            (editor.row_at(cursor) as f64 - editor.top() + 1.0) * paint::line_height(scale) as f64;

        Some((x, y))
    }

    /// Скрывает или возвращает в списке использований места вида `bit` (`USAGES`); выбор
    /// помнится до закрытия редактора.
    pub(super) fn toggle_usage(&mut self, bit: usize) {
        if let Some(menu) = &mut self.chrome.menu {
            menu.hidden ^= 1 << bit;
            self.chrome.usages_hidden = menu.hidden;
            menu.refilter();
            self.redraw();
        }
    }
}

impl crate::chrome::Chrome {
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

/// Строка кода места в строке `row` списка: `line` файла `file`, имя длиной `name` символов
/// в позиции `units` (UTF-16, как считает сервер); подсветка - если модуль языка включён.
fn place_line(
    row: usize,
    file: &std::path::Path,
    line: &str,
    units: usize,
    (name, enabled): (usize, &[bool]),
) -> PlaceLine {
    let column = crate::lsp::column(line, units);
    let indent = line.chars().take_while(|sign| sign.is_whitespace()).count();
    let text: String = line.chars().skip(indent).take(MAX_CODE).collect::<String>();
    let text = text.trim_end().to_owned();
    let start = column.saturating_sub(indent);
    let before: String = line.chars().take(column).collect();
    let after: String = line.chars().skip(column + name).collect();

    PlaceLine {
        row,
        colors: crate::lang::syntax::line_colors(file, &text, enabled),
        found: (start, start + name),
        kinds: usage_kinds(&before, &after),
        text,
    }
}

/// Сколько символов строки кода места остаётся в списке.
const MAX_CODE: usize = 300;

#[cfg(test)]
mod tests {
    use super::super::Item;
    use super::super::Kind;
    use super::super::Menu;
    use super::*;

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
        let place = place_line(
            3,
            std::path::Path::new("a.txt"),
            "    $this->revokeAll();",
            11,
            (9, &[]),
        );
        assert_eq!(
            (place.row, place.text.as_str(), place.found, place.kinds),
            (3, "$this->revokeAll();", (7, 16), this | read)
        );
        // Скрытые виды уходят из списка, набранное фильтрует поверх.
        let row = |sub: &str, kinds| Item {
            sub: sub.into(),
            code: Some((Vec::new(), (0, 1))),
            kinds,
            ..Item::default()
        };
        let rows = vec![
            row("a/One.php:1", this | read),
            row("b/Two.php:2", write),
            row("c/Two.php:3", read),
        ];
        let mut menu = Menu::new((0.0, 0.0), rows, Kind::Projects(Vec::new()));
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
}
