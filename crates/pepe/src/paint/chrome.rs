//! Раскладка окна на части, отрисовка панели файлов и вкладок.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use pepe_core::{Editor, Tree};

use super::{Area, Canvas, Face, Hover, Painter, icons};

/// Ширина полосы на границе панели файлов, за которую панель тянут мышью.
const GRIP: f32 = 6.0;

/// Ячейки значка типа файла с промежутком после него: во всплывающем списке.
pub(super) const ICON_CELLS: usize = 3;

/// Наибольшее число рядов вкладок на экране.
pub const TAB_ROWS: usize = 3;
/// Вкладка при масштабе 1: высота (стоит на нижней кромке ряда высотой `size-head`), отступы
/// слева и справа, место знака закрытия.
const TAB: f32 = 30.0;
const TAB_LEFT: f32 = 12.0;
const TAB_RIGHT: f32 = 4.0;
const CLOSE: f32 = 18.0;
/// Место значка в строке и промежуток после значка или стрелки.
const ICON: f32 = 16.0;
const GAP: f32 = 6.0;
/// Левый край строк панели (отступ острова и строки) и шаг уровня вложенности дерева.
const ROW_LEFT: f32 = 14.0;
const LEVEL: f32 = 22.0;
/// Кнопка настроек в подвале панели: левый край и сторона квадрата.
const FOOTER_BUTTON: (f32, f32) = (8.0, 28.0);

/// Левый и правый край кнопки настроек.
fn footer_button(scale: f32) -> (f32, f32) {
    let (left, side) = FOOTER_BUTTON;

    (left * scale, (left + side) * scale)
}

/// Части окна.
pub struct Layout {
    /// Заголовок окна: сверху, во всю ширину.
    pub title: Area,
    /// Панель файлов: слева, во всю высоту под заголовком.
    pub panel: Area,
    /// Полоса вкладок: над редактором.
    pub tabs: Area,
    /// Колонка авторов строк: слева от редактора; без неё ширина нулевая.
    pub blame: Area,
    /// Редактор: текст и строка статуса.
    pub pane: Area,
    /// Предпросмотр Markdown справа от редактора; без него ширина нулевая.
    pub preview: Area,
}

/// Раскладка окна при панели файлов шириной `panel` (ноль - панель спрятана), вкладках
/// в `tab_rows` рядов и колонке авторов строк шириной `blame` (ноль - колонки нет); в узком окне
/// панель занимает не больше его половины.
pub fn layout(
    width: usize,
    height: usize,
    scale: f32,
    panel: f32,
    tab_rows: usize,
    blame: f32,
    preview: f32,
) -> Layout {
    let title = super::title_height(scale).min(height);
    let height = height - title;
    let panel = ((panel * scale) as usize).min(width / 2);
    let blame = ((blame * scale) as usize).min((width - panel) / 2);
    let tabs = (tab_height(scale) * tab_rows).min(height);
    // Предпросмотр Markdown занимает долю `preview` места редактора справа.
    let rest = width - panel - blame;
    let aside = (rest as f32 * preview.clamp(0.0, 1.0)) as usize;
    let editor = rest - aside;
    let area = |left, top, width, height| Area {
        left,
        top,
        width,
        height,
    };

    Layout {
        title: area(0, 0, width, title),
        panel: area(0, title, panel, height),
        tabs: area(panel, title, width - panel, tabs),
        blame: area(panel, title + tabs, blame, height - tabs),
        pane: area(panel + blame, title + tabs, editor, height - tabs),
        preview: area(panel + blame + editor, title + tabs, aside, height - tabs),
    }
}

/// Стоит ли точка в `x` пикселях от левого края окна на границе панели шириной `panel` пикселей.
pub fn on_grip(x: f64, panel: usize, scale: f32) -> bool {
    panel > 0 && (x - panel as f64).abs() <= f64::from(GRIP * scale) / 2.0
}

/// Высота ряда вкладок.
fn tab_height(scale: f32) -> usize {
    super::size(super::HEAD, scale)
}

/// Ряд, левый и правый край каждой вкладки шириной из `sizes` в полосе шириной `width`
/// пикселей: вкладка, не поместившаяся в ряд, начинает следующий.
fn places(sizes: Vec<f32>, width: f32) -> impl Iterator<Item = (usize, f32, f32)> {
    let (mut row, mut left) = (0, 0.0);
    sizes.into_iter().map(move |size| {
        if left > 0.0 && left + size > width {
            (row, left) = (row + 1, 0.0);
        }
        left += size;

        (row, left - size, left)
    })
}

/// Строка дерева под точкой на высоте `y` от верха дерева.
pub fn tree_row(y: f64, scale: f32, tree: &Tree) -> usize {
    (y / row_height(scale) as f64 + tree.top()) as usize
}

/// Число строк дерева, помещающихся в панель высотой `height`.
pub fn tree_page(height: usize, scale: f32) -> f64 {
    height as f64 / row_height(scale) as f64
}

/// Высота строки дерева, списка и шапки панели (`size-row`).
pub fn row_height(scale: f32) -> usize {
    super::size(super::ROW, scale)
}

/// Высота подвала панели (`size-head`).
pub fn footer_height(scale: f32) -> usize {
    super::size(super::HEAD, scale)
}

impl Painter {
    /// Ширины вкладок: имя файла начертанием активной вкладки, чтобы вкладка не меняла ширину
    /// при переключении, с отступами, значком и знаком закрытия.
    fn tab_sizes(&mut self, scale: f32, tabs: &[Editor]) -> Vec<f32> {
        let around = (TAB_LEFT + ICON + 2.0 * GAP + CLOSE + TAB_RIGHT) * scale;

        (tabs.iter())
            .map(|editor| self.measure(Face::Strong, name(editor), scale) + around)
            .collect()
    }

    /// Число рядов, которые вкладки занимают в полосе шириной `width` пикселей, не меньше одного.
    pub fn tab_rows(&mut self, scale: f32, tabs: &[Editor], width: usize) -> usize {
        places(self.tab_sizes(scale, tabs), width as f32)
            .last()
            .map_or(1, |(row, ..)| row + 1)
    }

    /// Ряд вкладки `index` в полосе шириной `width` пикселей.
    pub fn tab_row(&mut self, index: usize, scale: f32, tabs: &[Editor], width: usize) -> usize {
        places(self.tab_sizes(scale, tabs), width as f32)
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
        let (x, row) = (
            x as f32,
            top + y.max(0.0) as usize / tab_height(scale).max(1),
        );
        let close = (CLOSE + TAB_RIGHT) * scale;

        places(self.tab_sizes(scale, tabs), width as f32)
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
        let row_height = tab_height(scale);
        let tab = super::size(TAB, scale);
        let places = places(self.tab_sizes(scale, tabs), width as f32);
        for (index, (editor, (row, left, right))) in tabs.iter().zip(places).enumerate() {
            let Some(row) = row.checked_sub(top).filter(|&row| row < TAB_ROWS) else {
                continue;
            };
            // Вкладка стоит на нижней кромке своего ряда.
            let tab_top = ((row + 1) * row_height - tab) as i32;
            let hovered = matches!(self.hover, Hover::Tab(tab, _) if tab == index);
            let (color, face) = if index == active {
                canvas.fill(left, right, tab_top, tab, theme.background);

                (theme.text, Face::Strong)
            } else if hovered {
                canvas.fill(left, right, tab_top, tab, theme.hover);

                (theme.text, Face::Body)
            } else {
                (theme.muted, Face::Body)
            };
            let name = name(editor);
            let icon_top = Face::Icon.centered(tab_top, tab, scale);
            let sign = icons::file(&name);
            let start = left + TAB_LEFT * scale;
            self.sign(canvas, scale, sign, start, icon_top, theme.dim);
            // Знак закрытия под указателем - на подложке, ярче остального.
            let close = right - (CLOSE + TAB_RIGHT) * scale;
            let closing = self.hover == Hover::Tab(index, true);
            if closing {
                let side = super::size(CLOSE, scale);
                let top = tab_top + (tab as i32 - side as i32) / 2;
                canvas.round(
                    (close, close + CLOSE * scale),
                    top,
                    side,
                    4.0 * scale,
                    theme.active,
                );
            }
            let mark = if editor.is_dirty() {
                icons::DIRTY
            } else {
                icons::CLOSE
            };
            let sign_color = if closing { theme.text } else { color };
            let mark_left = close + (CLOSE * scale - self.sign_width(scale, mark)) / 2.0;
            self.sign(canvas, scale, mark, mark_left, icon_top, sign_color);
            let text_left = start + (ICON + GAP) * scale;
            let text_top = face.centered(tab_top, tab, scale);
            let named = self.write(canvas, scale, face, &*name, (text_left, text_top), color);
            // Имя файла с ошибками подчёркнуто волной.
            let path = editor.buffer().path();
            if self
                .broken
                .binary_search_by(|file| file.as_path().cmp(path))
                .is_ok()
            {
                let bottom = text_top + face.line(scale) as i32;
                super::wave(
                    canvas,
                    text_left,
                    text_left + named,
                    bottom,
                    scale,
                    theme.error,
                );
            }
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
        top: f64,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let row_height = row_height(scale);
        let left = ROW_LEFT * scale;
        // Верх дробный: список едет плавно, как дерево.
        let (first, hidden) = super::rows_from(top, row_height);
        let count = (height + hidden).div_ceil(row_height);
        for (row, (text, path)) in rows.enumerate().skip(first).take(count) {
            let y = ((row - first) * row_height) as i32 - hidden as i32;
            if row == picked {
                canvas.fill(0.0, width as f32, y, row_height, theme.picked);
            } else if self.hover == Hover::Row(row) {
                canvas.fill(0.0, width as f32, y, row_height, theme.hover);
            }
            // Строка о файле начинается с иконки его типа.
            let name = path.file_name().map(|name| name.to_string_lossy());
            let indent = match name {
                Some(name) => {
                    let sign = icons::file(&name);
                    let top = Face::Icon.centered(y, row_height, scale);
                    self.sign(canvas, scale, sign, left, top, theme.dim);

                    left + (ICON + GAP) * scale
                }
                None => left,
            };
            let top = Face::Body.centered(y, row_height, scale);
            self.write(canvas, scale, Face::Body, text, (indent, top), theme.text);
        }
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
        let row_height = row_height(scale);
        let (first, hidden) = super::rows_from(tree.top(), row_height);
        let count = (height + hidden).div_ceil(row_height);
        let selected = focused.then(|| tree.selected()).flatten();
        for (row, node) in tree.nodes().iter().skip(first).take(count).enumerate() {
            let top = (row * row_height) as i32 - hidden as i32;
            if selected == Some(first + row) {
                canvas.fill(0.0, width as f32, top, row_height, theme.picked);
            } else if shown == Some(&node.path) {
                canvas.fill(0.0, width as f32, top, row_height, theme.shown);
            } else if self.hover == Hover::Row(first + row) {
                canvas.fill(0.0, width as f32, top, row_height, theme.hover);
            }
            let name = node.name();
            let sign = match (node.dir, node.open) {
                (true, true) => icons::FOLDER_OPEN,
                (true, false) => icons::FOLDER,
                _ => icons::file(&name),
            };
            let left = (ROW_LEFT + node.depth as f32 * LEVEL) * scale;
            let icon_top = Face::Icon.centered(top, row_height, scale);
            if node.dir {
                let chevron = if node.open {
                    icons::CHEVRON_DOWN
                } else {
                    icons::CHEVRON_RIGHT
                };
                self.sign(canvas, scale, chevron, left, icon_top, theme.dim);
            }
            let step = (ICON + GAP) * scale;
            self.sign(canvas, scale, sign, left + step, icon_top, theme.dim);
            let color = if marked.contains(&node.path) {
                theme.modified
            } else {
                theme.text
            };
            let (text_left, text_top) = (
                left + 2.0 * step,
                Face::Body.centered(top, row_height, scale),
            );
            let named = self.write(
                canvas,
                scale,
                Face::Body,
                &*name,
                (text_left, text_top),
                color,
            );
            // Файл с ошибками и каталоги над ним подчёркнуты волной.
            // Пути по порядку: файлы каталога идут подряд сразу за ним.
            let first = self.broken.partition_point(|file| *file < node.path);
            let broken = self
                .broken
                .get(first)
                .is_some_and(|file| *file == node.path || node.dir && file.starts_with(&node.path));
            if broken {
                let bottom = text_top + Face::Body.line(scale) as i32;
                super::wave(
                    canvas,
                    text_left,
                    text_left + named,
                    bottom,
                    scale,
                    theme.error,
                );
            }
        }
    }
}

impl Painter {
    /// Рисует в верхних строках панели файлов шапку: первая строка `lines` яркая, остальные
    /// приглушены.
    pub fn header(&mut self, canvas: &mut Canvas, scale: f32, lines: &[String]) {
        let theme = self.theme;
        let row_height = row_height(scale);
        canvas.fill(
            0.0,
            canvas.area.width as f32,
            0,
            lines.len() * row_height,
            theme.shown,
        );
        for (row, line) in lines.iter().enumerate() {
            let top = (row * row_height) as i32;
            if self.hover == Hover::Header(row) {
                canvas.fill(0.0, canvas.area.width as f32, top, row_height, theme.active);
            }
            let color = if row == 0 || self.hover == Hover::Header(row) {
                theme.text
            } else {
                theme.muted
            };
            let at = (
                ROW_LEFT * scale,
                Face::Body.centered(top, row_height, scale),
            );
            self.write(canvas, scale, Face::Body, line.as_str(), at, color);
        }
    }

    /// Рисует в подвале панели файлов кнопку настроек - значок, подсвеченный под указателем;
    /// подвал лежит поверх дерева и списка.
    pub fn footer(&mut self, canvas: &mut Canvas, scale: f32) {
        let lit = self.hover == Hover::Footer;
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let footer = footer_height(scale);
        let top = height.saturating_sub(footer) as i32;
        canvas.fill(0.0, width as f32, top, footer, theme.chrome);
        let (left, right) = footer_button(scale);
        let side = (right - left).round() as usize;
        let button_top = top + (footer as i32 - side as i32) / 2;
        let color = if lit {
            canvas.round((left, right), button_top, side, 6.0 * scale, theme.hover);

            theme.text
        } else {
            theme.dim
        };
        let sign_left = left + (right - left - self.sign_width(scale, icons::SETTINGS)) / 2.0;
        let sign_top = Face::Icon.centered(top, footer, scale);
        self.sign(canvas, scale, icons::SETTINGS, sign_left, sign_top, color);
    }

    /// Стоит ли точка панели файлов высотой `height` (от её левого верхнего угла) на кнопке
    /// настроек.
    pub fn on_footer(&mut self, x: f64, y: f64, height: usize, scale: f32) -> bool {
        let (left, right) = footer_button(scale);
        let top = height.saturating_sub(footer_height(scale)) as f64;

        y >= top && y < height as f64 && x >= f64::from(left) && x < f64::from(right)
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

#[cfg(test)]
mod tests {
    use pepe_core::Entry;

    use super::{super::tests::editor, *};
    use crate::theme::Theme;

    const BACKGROUND: u32 = Theme::DARK.background;
    const STATUS_BACKGROUND: u32 = Theme::DARK.chrome;
    const SHOWN: u32 = Theme::DARK.shown;

    const WIDTH: usize = 1000;
    const HEIGHT: usize = 200;

    #[test]
    fn layout_splits_the_window_without_gaps() {
        let Layout {
            panel, tabs, pane, ..
        } = layout(1000, 538, 1.0, 260.0, 1, 0.0, 0.0);

        // Заголовок окна - 38 пикселей сверху, ряд вкладок - 36.
        assert_eq!((panel.top, panel.width, panel.height), (38, 260, 500));
        assert_eq!(
            (tabs.left, tabs.top, tabs.width, tabs.height),
            (260, 38, 740, 36)
        );
        assert_eq!(
            (pane.left, pane.top, pane.width, pane.height),
            (260, 74, 740, 464)
        );
        // Узкое и низкое окно: панель не шире половины, заголовок и вкладки не выше окна.
        let Layout {
            title,
            panel,
            tabs,
            pane,
            ..
        } = layout(300, 80, 2.0, 260.0, 1, 0.0, 0.0);
        assert_eq!(
            (title.height, panel.width, tabs.height, pane.height),
            (76, 150, 4, 0)
        );
        let Layout { pane, .. } = layout(0, 0, 1.0, 260.0, 1, 0.0, 0.0);
        assert_eq!((pane.width, pane.height), (0, 0));
        // Спрятанная панель: редактор от левого края, границы для протяжки нет.
        let Layout { panel, pane, .. } = layout(1000, 538, 1.0, 0.0, 3, 0.0, 0.0);
        assert_eq!((panel.width, pane.left, pane.width), (0, 0, 1000));
        assert_eq!((pane.top, pane.height), (146, 392));
        // Предпросмотр Markdown делит место редактора пополам.
        let Layout { pane, preview, .. } = layout(1000, 538, 1.0, 0.0, 1, 0.0, 0.5);
        assert_eq!((pane.width, preview.left, preview.width), (500, 500, 500));
        assert!(!on_grip(1.0, 0, 1.0));
        assert!(on_grip(262.0, 260, 1.0) && on_grip(257.0, 260, 1.0));
        assert!(!on_grip(264.0, 260, 1.0));
    }

    #[test]
    fn tab_is_found_by_the_width_of_its_name() {
        let mut painter = Painter::new();
        let tabs = [editor("ab.rs", ""), editor("c", "")];
        // Имена файлов теста начинаются с общего префикса: ширина считается по полному имени.
        let name = tabs[0]
            .buffer()
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy();
        let first = f64::from(
            painter.measure(Face::Strong, name, 1.0)
                + TAB_LEFT
                + ICON
                + 2.0 * GAP
                + CLOSE
                + TAB_RIGHT,
        );
        let at = |painter: &mut Painter, x: f64| painter.tab_at((x, 5.0), 1.0, &tabs, 5000, 0);

        assert_eq!(at(&mut painter, 1.0), Some((0, false)));
        assert_eq!(at(&mut painter, first - 23.0), Some((0, false)));
        assert_eq!(at(&mut painter, first - 21.0), Some((0, true)));
        assert_eq!(at(&mut painter, first + 1.0), Some((1, false)));
        assert_eq!(at(&mut painter, -1.0), None);
        assert_eq!(at(&mut painter, 1e4), None);

        // Полоса, в которую помещается одна вкладка: вторая уходит во второй ряд.
        let narrow = first as usize + 1;
        assert_eq!(painter.tab_rows(1.0, &tabs, narrow), 2);
        assert_eq!(painter.tab_rows(1.0, &tabs, 5000), 1);
        assert_eq!(painter.tab_rows(1.0, &[], 5000), 1);
        assert_eq!(painter.tab_row(1, 1.0, &tabs, narrow), 1);
        assert_eq!(
            painter.tab_at((5.0, 40.0), 1.0, &tabs, narrow, 0),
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
            // Обе вкладки помещаются в один ряд при любой длине номера процесса в имени файла.
            width: 800,
            height: 36,
        };
        let mut pixels = vec![0; WIDTH * HEIGHT];
        painter.tabs(&mut Canvas::new(&mut pixels, WIDTH, area), 1.0, &tabs, 1, 0);
        let width = painter.tab_sizes(1.0, &tabs)[0] as usize;

        // Вне области ничего не тронуто; ряд на раме, вкладка 30 на его нижней кромке, первая
        // вкладка на раме, вторая - цвета редактора.
        assert_eq!(pixels[49 * WIDTH + 100], 0);
        assert_eq!(pixels[50 * WIDTH + 99], 0);
        assert_eq!(pixels[86 * WIDTH + 100], 0);
        assert_eq!(pixels[50 * WIDTH + 100], STATUS_BACKGROUND);
        assert_eq!(pixels[55 * WIDTH + 100 + width + 12], STATUS_BACKGROUND);
        assert_eq!(pixels[56 * WIDTH + 100 + width + 12], BACKGROUND);
        assert_eq!(pixels[85 * WIDTH + 100 + width + 12], BACKGROUND);
        assert_eq!(pixels[56 * WIDTH + 899], STATUS_BACKGROUND);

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
        let row = row_height(1.0);
        assert_eq!(row, 24);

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
