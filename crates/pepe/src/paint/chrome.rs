use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::SystemTime,
};

use cosmic_text::FontSystem;
use pepe_core::{Editor, Tree};

use crate::git::{Blame, ago};

use super::{
    Area, Canvas, Laid, Painter, draw, icons, line_height, shape, shape_with, text_height,
};

/// Ширина полосы на границе панели файлов, за которую панель тянут мышью.
const GRIP: f32 = 6.0;
/// Высота ряда вкладок и наибольшее число рядов на экране.
const TABS_HEIGHT: f32 = 30.0;
pub const TAB_ROWS: usize = 3;
/// Отступ строки дерева на каждый уровень вложенности, в символах.
const INDENT: usize = 2;
/// Ячейки вкладки помимо имени файла: отступ, иконка в две ячейки, пробел, имя, пробел,
/// знак закрытия в две ячейки, отступ.
const TAB_PADDING: usize = 8;
/// Ячейки строки дерева перед именем: знак раскрытия и иконка по две ячейки, пробел.
const ROW_PADDING: usize = 5;
/// Ячейки в конце вкладки, нажатие в которые закрывает её: знак закрытия и отступ.
const CLOSE_WIDTH: usize = 3;
/// Число подписей, после которого кэш подписей сбрасывается.
const LABELS: usize = 2048;
const OPEN: &str = "Открыть папку…    Ctrl+O";
const HEADING: &str = "Недавние проекты";

/// Части окна.
pub struct Layout {
    /// Панель файлов: слева, во всю высоту.
    pub panel: Area,
    /// Полоса вкладок: над редактором.
    pub tabs: Area,
    /// Колонка авторов строк: слева от редактора; без неё ширина нулевая.
    pub blame: Area,
    /// Редактор: текст и строка статуса.
    pub pane: Area,
}

/// Раскладка окна при панели файлов шириной `panel` (ноль - панель спрятана), вкладках
/// в `tab_rows` рядов и колонке авторов строк шириной `blame` (ноль - колонки нет); в узком окне панель занимает не больше его половины.
pub fn layout(
    width: usize,
    height: usize,
    scale: f32,
    panel: f32,
    tab_rows: usize,
    blame: f32,
) -> Layout {
    let panel = ((panel * scale) as usize).min(width / 2);
    let blame = ((blame * scale) as usize).min((width - panel) / 2);
    let tabs = (tab_height(scale) * tab_rows).min(height);
    let area = |left, top, width, height| Area {
        left,
        top,
        width,
        height,
    };

    Layout {
        panel: area(0, 0, panel, height),
        tabs: area(panel, 0, width - panel, tabs),
        blame: area(panel, tabs, blame, height - tabs),
        pane: area(panel + blame, tabs, width - panel - blame, height - tabs),
    }
}

/// Стоит ли точка в `x` пикселях от левого края окна на границе панели шириной `panel` пикселей.
pub fn on_grip(x: f64, panel: usize, scale: f32) -> bool {
    panel > 0 && (x - panel as f64).abs() <= f64::from(GRIP * scale) / 2.0
}

fn tab_height(scale: f32) -> usize {
    (TABS_HEIGHT * scale) as usize
}

/// Ряд, левый и правый край каждой вкладки в полосе шириной `width` пикселей при ширине символа
/// `cell`: вкладка, не поместившаяся в ряд, начинает следующий.
fn places(tabs: &[Editor], cell: f32, width: f32) -> impl Iterator<Item = (usize, f32, f32)> + '_ {
    let (mut row, mut left) = (0, 0.0);
    tabs.iter().map(move |editor| {
        let size = (name(editor).chars().count() + TAB_PADDING) as f32 * cell;
        if left > 0.0 && left + size > width {
            (row, left) = (row + 1, 0.0);
        }
        left += size;

        (row, left - size, left)
    })
}

/// Строки стартового экрана, считая от верха редактора: заголовок, пункт "Открыть папку",
/// подпись списка и первый недавний проект.
/// Строка, с которой начинается список экрана настроек.
const MENU_TOP: usize = 3;
const WELCOME_TITLE: usize = 1;
const WELCOME_OPEN: usize = 3;
const WELCOME_RECENT: usize = 6;
/// Отступ строк стартового экрана от левого края, в символах.
const WELCOME_LEFT: f32 = 4.0;

/// Сколько недавних проектов помещается на стартовом экране в редакторе высотой `height`:
/// строки, не поместившиеся целиком над строкой статуса, не показаны.
pub fn welcome_fit(height: usize, scale: f32) -> usize {
    (text_height(height, scale) / line_height(scale)).saturating_sub(WELCOME_RECENT)
}

/// Строка списка стартового экрана под точкой на высоте `y` от верха редактора высотой `height`:
/// ноль - пункт "Открыть папку", дальше недавние проекты по порядку.
pub fn welcome_row(y: f64, height: usize, scale: f32) -> Option<usize> {
    let row = (y / line_height(scale) as f64) as usize;
    match row {
        // Строка статуса и всё ниже неё - не список.
        _ if row >= text_height(height, scale) / line_height(scale) => None,
        WELCOME_OPEN => Some(0),
        WELCOME_RECENT.. => {
            Some(row - WELCOME_RECENT + 1).filter(|&row| row <= welcome_fit(height, scale))
        }
        _ => None,
    }
}

/// Строка экрана со списком (`Painter::menu`) под точкой на высоте `y` от верха редактора
/// высотой `height`.
pub fn menu_row(y: f64, height: usize, scale: f32) -> Option<usize> {
    let row = (y / line_height(scale) as f64) as usize;
    // Строка статуса и всё ниже неё - не список.
    let listed = row < text_height(height, scale) / line_height(scale);

    row.checked_sub(MENU_TOP).filter(|_| listed)
}

/// Строка дерева под точкой на высоте `y` от верха панели.
pub fn tree_row(y: f64, scale: f32, tree: &Tree) -> usize {
    (y / line_height(scale) as f64 + tree.top()) as usize
}

/// Число строк дерева, помещающихся в панель высотой `height`.
pub fn tree_page(height: usize, scale: f32) -> f64 {
    height as f64 / line_height(scale) as f64
}

impl Painter {
    /// Рисует стартовый экран поверх пустого редактора: пункт "Открыть папку" и недавние
    /// проекты `recent` с подписями; строка `picked` выделена.
    pub fn welcome(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        recent: &[(PathBuf, String)],
        picked: usize,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let width = width as f32;
        let line_height = line_height(scale);
        let recent = &recent[..recent.len().min(welcome_fit(height, scale))];
        let left = WELCOME_LEFT * self.cell_width(scale);
        let heading = (!recent.is_empty()).then_some((WELCOME_RECENT - 1, HEADING, theme.dim));
        let fixed = [
            (WELCOME_TITLE, "PepeCode", theme.dim),
            (WELCOME_OPEN, OPEN, theme.text),
        ];
        let projects = recent.iter().enumerate();
        let projects =
            projects.map(|(index, (_, label))| (WELCOME_RECENT + index, &**label, theme.text));
        let chosen = match picked.checked_sub(1) {
            Some(index) => WELCOME_RECENT + index,
            None => WELCOME_OPEN,
        };
        for (row, text, color) in fixed.into_iter().chain(heading).chain(projects) {
            // Строка, не поместившаяся над строкой статуса, не рисуется.
            if (row + 1) * line_height > text_height(height, scale) {
                continue;
            }
            let top = (row * line_height) as i32;
            if row == chosen {
                canvas.fill(0.0, width, top, line_height, theme.selection);
            }
            let laid = label(&mut self.labels, &mut self.fonts, text, scale);
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                left,
                top,
                color,
            );
        }
    }

    /// Рисует поверх пустого редактора экран со списком: заголовок `title` и строки `rows`,
    /// строка `picked` выделена.
    pub fn menu(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        title: &str,
        rows: &[String],
        picked: usize,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let line_height = line_height(scale);
        let left = WELCOME_LEFT * self.cell_width(scale);
        let rows = rows.iter().enumerate();
        let rows = rows.map(|(index, row)| (MENU_TOP + index, row.as_str(), theme.text));
        for (row, text, color) in [(WELCOME_TITLE, title, theme.dim)].into_iter().chain(rows) {
            // Строка, не поместившаяся над строкой статуса, не рисуется.
            if (row + 1) * line_height > text_height(height, scale) {
                continue;
            }
            let top = (row * line_height) as i32;
            if row == MENU_TOP + picked {
                canvas.fill(0.0, width as f32, top, line_height, theme.selection);
            }
            let laid = label(&mut self.labels, &mut self.fonts, text, scale);
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                left,
                top,
                color,
            );
        }
    }

    /// Число рядов, которые вкладки занимают в полосе шириной `width` пикселей, не меньше одного.
    pub fn tab_rows(&mut self, scale: f32, tabs: &[Editor], width: usize) -> usize {
        let cell = self.cell_width(scale);

        places(tabs, cell, width as f32)
            .last()
            .map_or(1, |(row, ..)| row + 1)
    }

    /// Ряд вкладки `index` в полосе шириной `width` пикселей.
    pub fn tab_row(&mut self, index: usize, scale: f32, tabs: &[Editor], width: usize) -> usize {
        let cell = self.cell_width(scale);

        places(tabs, cell, width as f32)
            .nth(index)
            .map_or(0, |(row, ..)| row)
    }

    /// Вкладка под точкой (`x`, `y`) полосы шириной `width`, верхний видимый ряд которой - `top`,
    /// и то, стоит ли точка на знаке закрытия.
    pub fn tab_at(
        &mut self,
        (x, y): (f64, f64),
        scale: f32,
        tabs: &[Editor],
        width: usize,
        top: usize,
    ) -> Option<(usize, bool)> {
        let cell = self.cell_width(scale);
        let (x, row) = (
            x as f32,
            top + y.max(0.0) as usize / tab_height(scale).max(1),
        );
        let close = CLOSE_WIDTH as f32 * cell;

        places(tabs, cell, width as f32)
            .enumerate()
            .find(|&(_, (at, left, right))| at == row && (left..right).contains(&x))
            .map(|(index, (_, _, right))| (index, x >= right - close))
    }

    /// Рисует ряды вкладок начиная с ряда `top`: имена открытых файлов, вкладка `active`
    /// выделена. У файла с несохранёнными правками вместо знака закрытия точка.
    pub fn tabs(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        tabs: &[Editor],
        active: usize,
        top: usize,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let cell = self.cell_width(scale);
        let row_height = tab_height(scale);
        let inset = (row_height as i32 - line_height(scale) as i32) / 2;
        let places = places(tabs, cell, width as f32);
        for (index, (editor, (row, left, right))) in tabs.iter().zip(places).enumerate() {
            let Some(row) = row.checked_sub(top).filter(|&row| row < TAB_ROWS) else {
                continue;
            };
            let row_top = (row * row_height) as i32;
            let color = if index == active {
                canvas.fill(left, right, row_top, row_height, theme.background);

                theme.text
            } else {
                theme.dim
            };
            let (name, top) = (name(editor), row_top + inset);
            let (sign, tint) = icons::file(&name);
            let mark = if editor.is_dirty() {
                icons::DIRTY
            } else {
                icons::CLOSE
            };
            self.sign(canvas, scale, sign, left + cell, top, tint.unwrap_or(color));
            self.sign(canvas, scale, mark, right - 3.0 * cell, top, color);
            let laid = label(&mut self.labels, &mut self.fonts, &*name, scale);
            let (fonts, glyphs) = (&mut self.fonts, &mut self.glyphs);
            draw(canvas, fonts, glyphs, laid, left + 4.0 * cell, top, color);
        }
    }

    /// Рисует список в панели файлов: строки `rows` (подпись и файл, о котором строка; пустой
    /// путь - строка не о файле) начиная с `top`, строка `picked` выделена.
    pub fn list<'a>(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        rows: impl Iterator<Item = (&'a str, &'a Path)>,
        picked: usize,
        top: usize,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let line_height = line_height(scale);
        let left = self.cell_width(scale);
        let count = height.div_ceil(line_height);
        for (row, (text, path)) in rows.enumerate().skip(top).take(count) {
            let y = ((row - top) * line_height) as i32;
            if row == picked {
                canvas.fill(0.0, width as f32, y, line_height, theme.selection);
            }
            // Строка о файле начинается с иконки его типа.
            let name = path.file_name().map(|name| name.to_string_lossy());
            let indent = match name {
                Some(name) => {
                    let (sign, tint) = icons::file(&name);
                    self.sign(canvas, scale, sign, left, y, tint.unwrap_or(theme.dim));

                    ROW_PADDING as f32 * left
                }
                None => left,
            };
            let laid = label(&mut self.labels, &mut self.fonts, text, scale);
            let (fonts, glyphs) = (&mut self.fonts, &mut self.glyphs);
            draw(canvas, fonts, glyphs, laid, indent, y, theme.text);
        }
    }

    /// Рисует иконку `sign` цветом `color` от точки (`left`, `top`).
    fn sign(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        sign: char,
        left: f32,
        top: i32,
        color: u32,
    ) {
        if self.signs.0 != scale {
            self.signs = (scale, HashMap::new());
        }
        let fonts = &mut self.fonts;
        let laid = (self.signs.1.entry(sign)).or_insert_with(|| {
            shape_with(fonts, sign.encode_utf8(&mut [0; 4]), scale, icons::FAMILY)
        });
        draw(
            canvas,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            left,
            top,
            color,
        );
    }

    /// Рисует панель файлов: видимые строки дерева. Строка файла `shown` подсвечена;
    /// выбранная строка выделена, пока панель принимает клавиши (`focused`); имена из `marked`
    /// написаны цветом изменённого.
    pub fn tree(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        tree: &Tree,
        shown: Option<&Path>,
        focused: bool,
        marked: &HashSet<PathBuf>,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let line_height = line_height(scale);
        let offset = (tree.top() * line_height as f64).round() as usize;
        let (first, hidden) = (offset / line_height, offset % line_height);
        let count = (height + hidden).div_ceil(line_height);
        let selected = focused.then(|| tree.selected()).flatten();
        let cell = self.cell_width(scale);
        for (row, node) in tree.nodes().iter().skip(first).take(count).enumerate() {
            let top = (row * line_height) as i32 - hidden as i32;
            if selected == Some(first + row) {
                canvas.fill(0.0, width as f32, top, line_height, theme.selection);
            } else if shown == Some(&node.path) {
                canvas.fill(0.0, width as f32, top, line_height, theme.shown);
            }
            let name = node.name();
            let (sign, tint) = match (node.dir, node.open) {
                (true, true) => (icons::FOLDER_OPEN, None),
                (true, false) => (icons::FOLDER, None),
                _ => icons::file(&name),
            };
            let left = (1 + node.depth * INDENT) as f32 * cell;
            if node.dir {
                let chevron = if node.open {
                    icons::CHEVRON_DOWN
                } else {
                    icons::CHEVRON_RIGHT
                };
                self.sign(canvas, scale, chevron, left, top, theme.dim);
            }
            self.sign(
                canvas,
                scale,
                sign,
                left + 2.0 * cell,
                top,
                tint.unwrap_or(theme.dim),
            );
            let laid = label(&mut self.labels, &mut self.fonts, &*name, scale);
            let (fonts, glyphs) = (&mut self.fonts, &mut self.glyphs);
            draw(
                canvas,
                fonts,
                glyphs,
                laid,
                left + ROW_PADDING as f32 * cell,
                top,
                if marked.contains(&node.path) {
                    theme.changed
                } else {
                    theme.text
                },
            );
        }
    }
}

impl Painter {
    /// Рисует колонку авторов строк слева от редактора, верхняя строка которого - `top`:
    /// у первой строки каждой правки - давность и автор. `blames` - по записи на строку файла.
    pub fn authors(&mut self, canvas: &mut Canvas, scale: f32, blames: &[Option<Blame>], top: f64) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let (line_height, cell) = (line_height(scale), self.cell_width(scale));
        let offset = (top * line_height as f64).round() as usize;
        let (first, hidden) = (offset / line_height, offset % line_height);
        let rows = (text_height(height, scale) + hidden).div_ceil(line_height);
        let fit = ((width as f32 / cell) as usize).saturating_sub(2);
        let now = SystemTime::now();
        let same = |one: &Option<Blame>, other: &Option<Blame>| match (one, other) {
            (Some(one), Some(other)) => one.time == other.time && one.author == other.author,
            _ => false,
        };
        for (row, blame) in blames.iter().enumerate().skip(first).take(rows) {
            let Some(written) = blame else {
                continue;
            };
            // Подпись стоит у первой строки правки и у верхней видимой строки.
            if row > first && same(blame, &blames[row - 1]) {
                continue;
            }
            let text = format!("{} {}", ago(written.time, now), written.author);
            let text: String = text.chars().take(fit).collect();
            let y = ((row - first) * line_height) as i32 - hidden as i32;
            let laid = label(&mut self.labels, &mut self.fonts, &text, scale);
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                cell,
                y,
                theme.dim,
            );
        }
        // Под колонкой продолжается строка статуса.
        let status = text_height(height, scale);
        canvas.fill(
            0.0,
            width as f32,
            status as i32,
            height - status,
            theme.chrome,
        );
    }

    /// Левый верхний угол и ширина всплывающего списка строк `rows` (подпись и пояснение справа)
    /// у точки `at` в области `area`: список целиком остаётся внутри области.
    fn popup_place(
        &mut self,
        at: (f64, f64),
        scale: f32,
        rows: &[(&str, &str)],
        area: Area,
    ) -> (f32, i32, f32) {
        let cell = self.cell_width(scale);
        let longest = rows
            .iter()
            .map(|(label, hint)| label.chars().count() + hint.chars().count());
        let width = (longest.max().unwrap_or(0) + 5) as f32 * cell;
        let height = rows.len() * line_height(scale);
        let left = (at.0 as f32).min(area.width as f32 - width).max(0.0);
        let top = (at.1 as i32)
            .min(text_height(area.height, scale) as i32 - height as i32)
            .max(0);

        (left, top, width)
    }

    /// Строка всплывающего списка, открытого у точки `at`, под точкой `point`.
    pub fn popup_row(
        &mut self,
        point: (f64, f64),
        at: (f64, f64),
        scale: f32,
        rows: &[(&str, &str)],
        area: Area,
    ) -> Option<usize> {
        let (left, top, width) = self.popup_place(at, scale, rows, area);
        let inside = point.0 >= f64::from(left)
            && point.0 < f64::from(left + width)
            && point.1 >= f64::from(top);
        let row = ((point.1 - f64::from(top)) / line_height(scale) as f64) as usize;

        (inside && row < rows.len()).then_some(row)
    }

    /// Рисует всплывающий список у точки `at`: строка `picked` выделена.
    pub fn popup(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        at: (f64, f64),
        rows: &[(&str, &str)],
        picked: usize,
    ) {
        let theme = self.theme;
        let (left, top, width) = self.popup_place(at, scale, rows, canvas.area);
        let (line_height, cell) = (line_height(scale), self.cell_width(scale));
        let height = rows.len() * line_height;
        // Рамка в один пиксель вокруг списка.
        canvas.fill(
            left - 1.0,
            left + width + 1.0,
            top - 1,
            height + 2,
            theme.dim,
        );
        canvas.fill(left, left + width, top, height, theme.chrome);
        for (row, (text, hint)) in rows.iter().enumerate() {
            let y = top + (row * line_height) as i32;
            if row == picked {
                canvas.fill(left, left + width, y, line_height, theme.selection);
            }
            let laid = label(&mut self.labels, &mut self.fonts, *text, scale);
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                left + cell,
                y,
                theme.text,
            );
            let aside = left + width - (hint.chars().count() + 1) as f32 * cell;
            let laid = label(&mut self.labels, &mut self.fonts, *hint, scale);
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                aside,
                y,
                theme.dim,
            );
        }
    }

    /// Рисует в верхних строках панели файлов шапку: первая строка `lines` яркая, остальные
    /// приглушены.
    pub fn header(&mut self, canvas: &mut Canvas, scale: f32, lines: &[String]) {
        let theme = self.theme;
        let (line_height, cell) = (line_height(scale), self.cell_width(scale));
        canvas.fill(
            0.0,
            canvas.area.width as f32,
            0,
            lines.len() * line_height,
            theme.shown,
        );
        for (row, line) in lines.iter().enumerate() {
            let color = if row == 0 { theme.text } else { theme.dim };
            let laid = label(&mut self.labels, &mut self.fonts, line.as_str(), scale);
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                cell,
                (row * line_height) as i32,
                color,
            );
        }
    }

    /// Рисует в нижней строке панели файлов кнопку настроек: она лежит поверх дерева и списка.
    pub fn footer(&mut self, canvas: &mut Canvas, scale: f32) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let line_height = line_height(scale);
        let (top, cell) = (
            height.saturating_sub(line_height) as i32,
            self.cell_width(scale),
        );
        canvas.fill(0.0, width as f32, top, line_height, theme.chrome);
        self.sign(canvas, scale, icons::SETTINGS, cell, top, theme.dim);
        let laid = label(&mut self.labels, &mut self.fonts, "Настройки", scale);
        let (fonts, glyphs) = (&mut self.fonts, &mut self.glyphs);
        draw(
            canvas,
            fonts,
            glyphs,
            laid,
            ROW_PADDING as f32 * cell,
            top,
            theme.dim,
        );
    }
}

fn name(editor: &Editor) -> std::borrow::Cow<'_, str> {
    editor
        .buffer()
        .path()
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
}

/// Разложенная подпись из кэша: подписи вкладок и строк дерева повторяются из кадра в кадр.
pub(super) fn label<'a>(
    labels: &'a mut (f32, HashMap<String, Laid>),
    fonts: &mut FontSystem,
    text: impl Into<String>,
    scale: f32,
) -> &'a Laid {
    if labels.0 != scale || labels.1.len() > LABELS {
        *labels = (scale, HashMap::new());
    }

    labels
        .1
        .entry(text.into())
        .or_insert_with_key(|text| shape(fonts, text, scale))
}

#[cfg(test)]
mod tests {
    use pepe_core::Entry;

    use super::{super::tests::editor, *};
    use crate::theme::Theme;

    const BACKGROUND: u32 = Theme::DARK.background;
    const STATUS_BACKGROUND: u32 = Theme::DARK.chrome;
    const SELECTION: u32 = Theme::DARK.selection;
    const SHOWN: u32 = Theme::DARK.shown;

    const WIDTH: usize = 600;
    const HEIGHT: usize = 200;

    #[test]
    fn layout_splits_the_window_without_gaps() {
        let Layout {
            panel, tabs, pane, ..
        } = layout(1000, 500, 1.0, 260.0, 1, 0.0);

        assert_eq!((panel.width, panel.height), (260, 500));
        assert_eq!(
            (tabs.left, tabs.top, tabs.width, tabs.height),
            (260, 0, 740, 30)
        );
        assert_eq!(
            (pane.left, pane.top, pane.width, pane.height),
            (260, 30, 740, 470)
        );
        // Узкое и низкое окно: панель не шире половины, вкладки не выше окна.
        let Layout {
            panel, tabs, pane, ..
        } = layout(300, 20, 2.0, 260.0, 1, 0.0);
        assert_eq!((panel.width, tabs.height, pane.height), (150, 20, 0));
        let Layout { pane, .. } = layout(0, 0, 1.0, 260.0, 1, 0.0);
        assert_eq!((pane.width, pane.height), (0, 0));
        // Спрятанная панель: редактор от левого края, границы для протяжки нет.
        let Layout { panel, pane, .. } = layout(1000, 500, 1.0, 0.0, 3, 0.0);
        assert_eq!((panel.width, pane.left, pane.width), (0, 0, 1000));
        assert_eq!((pane.top, pane.height), (90, 410));
        assert!(!on_grip(1.0, 0, 1.0));
        assert!(on_grip(262.0, 260, 1.0) && on_grip(257.0, 260, 1.0));
        assert!(!on_grip(264.0, 260, 1.0));
    }

    #[test]
    fn welcome_rows_are_found_and_the_picked_one_is_highlighted() {
        let row = line_height(1.0) as f64;
        // Редактор в 10 строк: девять строк текста и строка статуса.
        let height = line_height(1.0) * 10;
        let at = |rows: f64| welcome_row(row * rows, height, 1.0);
        assert_eq!(at(1.5), None);
        assert_eq!(at(3.5), Some(0));
        assert_eq!(at(5.5), None);
        assert_eq!(at(6.5), Some(1));
        assert_eq!(at(8.5), Some(3));
        // Строка статуса и всё ниже неё - не список.
        assert_eq!(at(9.5), None);
        assert_eq!(welcome_fit(height, 1.0), 3);
        assert_eq!(welcome_fit(line_height(1.0) * 4, 1.0), 0);
        // Редактор в 4 строки: на строке пункта "Открыть папку" стоит строка статуса.
        assert_eq!(welcome_row(row * 3.5, line_height(1.0) * 4, 1.0), None);

        let area = Area {
            left: 0,
            top: 0,
            width: WIDTH,
            height: HEIGHT,
        };
        let recent = [
            ("/p/a".into(), "~/a".to_owned()),
            ("/p/b".into(), "~/b".to_owned()),
        ];
        let mut pixels = vec![0; WIDTH * HEIGHT];
        Painter::new().welcome(&mut Canvas::new(&mut pixels, WIDTH, area), 1.0, &recent, 2);
        let row = line_height(1.0);

        // Выделен второй недавний проект, а не пункт "Открыть папку" и не первый проект.
        // В области в 200 пикселей над строкой статуса помещаются оба проекта.
        assert_eq!(pixels[7 * row * WIDTH], SELECTION);
        assert_eq!(pixels[8 * row * WIDTH], 0);
        assert_eq!(pixels[6 * row * WIDTH], 0);
        assert_eq!(pixels[3 * row * WIDTH], 0);
        let open = &pixels[3 * row * WIDTH..4 * row * WIDTH];
        assert!(open.iter().any(|&pixel| pixel != 0));
    }

    #[test]
    fn tab_is_found_by_its_cells() {
        let mut painter = Painter::new();
        let tabs = [editor("ab.rs", ""), editor("c", "")];
        let cell = f64::from(painter.cell_width(1.0));
        // Имена файлов теста начинаются с общего префикса: ширина считается по полному имени.
        let first = (tabs[0].buffer().path().file_name().unwrap().len() + TAB_PADDING) as f64;
        let at = |painter: &mut Painter, cells: f64| {
            painter.tab_at((cells * cell, 5.0), 1.0, &tabs, 5000, 0)
        };

        assert_eq!(at(&mut painter, 0.5), Some((0, false)));
        assert_eq!(at(&mut painter, first - 3.5), Some((0, false)));
        assert_eq!(at(&mut painter, first - 2.5), Some((0, true)));
        assert_eq!(at(&mut painter, first + 0.5), Some((1, false)));
        assert_eq!(at(&mut painter, -1.0), None);
        assert_eq!(at(&mut painter, 1e4), None);

        // Полоса, в которую помещается одна вкладка: вторая уходит во второй ряд.
        let narrow = (first * cell) as usize + 1;
        assert_eq!(painter.tab_rows(1.0, &tabs, narrow), 2);
        assert_eq!(painter.tab_rows(1.0, &tabs, 5000), 1);
        assert_eq!(painter.tab_rows(1.0, &[], 5000), 1);
        assert_eq!(painter.tab_row(1, 1.0, &tabs, narrow), 1);
        assert_eq!(
            painter.tab_at((5.0, 35.0), 1.0, &tabs, narrow, 0),
            Some((1, false))
        );
        assert_eq!(
            painter.tab_at((5.0, 5.0), 1.0, &tabs, narrow, 1),
            Some((1, false))
        );
        // Вкладка шире полосы занимает свой ряд одна.
        assert_eq!(painter.tab_rows(1.0, &tabs, 1), 2);
        assert_eq!(at(&mut painter, 1e4), None);
    }

    #[test]
    fn active_tab_and_active_tree_row_are_highlighted() {
        let mut painter = Painter::new();
        let tabs = [editor("one", ""), editor("two", "")];
        let area = Area {
            left: 100,
            top: 50,
            width: 500,
            height: 30,
        };
        let mut pixels = vec![0; WIDTH * HEIGHT];
        painter.tabs(&mut Canvas::new(&mut pixels, WIDTH, area), 1.0, &tabs, 1, 0);
        let name = tabs[0].buffer().path().file_name().unwrap().len();
        let width = ((name + TAB_PADDING) as f32 * painter.cell_width(1.0)) as usize;

        // Вне области ничего не тронуто; первая вкладка тёмная, вторая - цвета редактора.
        assert_eq!(pixels[49 * WIDTH + 100], 0);
        assert_eq!(pixels[50 * WIDTH + 99], 0);
        assert_eq!(pixels[80 * WIDTH + 100], 0);
        assert_eq!(pixels[50 * WIDTH + 100], STATUS_BACKGROUND);
        assert_eq!(pixels[50 * WIDTH + 100 + width + 12], BACKGROUND);
        assert_eq!(pixels[50 * WIDTH + 599], STATUS_BACKGROUND);

        let mut tree = Tree::new("/p".into());
        let entry = |name: &str, dir| Entry {
            name: name.into(),
            dir,
        };
        tree.list(
            Path::new("/p"),
            vec![entry("src", true), entry("a.rs", false)],
        );
        let area = Area {
            left: 0,
            top: 0,
            width: 200,
            height: HEIGHT,
        };
        let mut pixels = vec![0; WIDTH * HEIGHT];
        let active = Some(Path::new("/p/a.rs"));
        painter.tree(
            &mut Canvas::new(&mut pixels, WIDTH, area),
            1.0,
            &tree,
            active,
            false,
            &HashSet::new(),
        );
        let row = line_height(1.0);

        assert_eq!(pixels[0], STATUS_BACKGROUND);
        assert_eq!(pixels[row * WIDTH], SHOWN);
        assert_eq!(pixels[2 * row * WIDTH], STATUS_BACKGROUND);
        assert_eq!(pixels[200], 0);
        // В первой строке есть текст.
        assert!(
            pixels[10 * WIDTH..][..200]
                .iter()
                .any(|&pixel| pixel != STATUS_BACKGROUND)
        );
        assert_eq!(tree_row(row as f64 * 1.5, 1.0, &tree), 1);
    }
}
