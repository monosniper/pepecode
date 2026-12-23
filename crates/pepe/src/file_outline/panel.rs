//! Панель структуры файла: видимые строки дерева символов, свёртка, выбор клавишами и указателем,
//! строка символа под курсором.

use std::{collections::BTreeSet, path::PathBuf, time::Instant};

use pepe_core::TextPosition;
use pepe_lib::{
    hints::breadcrumbs::{Symbol, innermost_symbol, outer_symbols},
    keymap::Gesture,
    nav::symbols::symbol_icon,
};
use pepe_ui::{
    draw::{
        DrawList, UiStyle,
        parts::{OutlineRow, OutlineView, Painter, is_outline_arrow, row_height},
    },
    text::{UiText, t},
};
use winit::event::{MouseScrollDelta, TouchPhase};

use super::{
    FileOutline,
    msg::FileOutlineMsg,
    view::{FileSymbolsView, OUTLINE_PANEL, file_symbols},
};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        input::{Button, Context, CursorIcon, HitInfo, HitSpot, Input, KeyAction},
        view::{Area, AreaKind, AreaView, EDITOR, KeyHandling, Point, Stack},
    },
    files::view::{PanelList, PanelListView},
    panes::view::ShownFiles,
    texts::view::Caret,
    widget::list::{List, Rows},
};

const ACTIONS: &[KeyAction] = &[
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListPageUp,
    KeyAction::ListPageDown,
    KeyAction::ListFirst,
    KeyAction::ListLast,
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::TreeCollapse,
    KeyAction::TreeExpand,
    KeyAction::CommonCancel,
];

/// Имена символа и всех, в которых он лежит, от него к внешнему: так свёрнутый символ узнаётся и
/// после правки. Число - какой он среди соседей с тем же именем.
pub(super) type SymbolPath = Vec<(String, usize)>;

fn symbol_path(symbols: &[Symbol], index: usize) -> SymbolPath {
    let outer = outer_symbols(symbols, index);

    std::iter::once(index)
        .chain(outer)
        .map(|index| {
            let symbol = &symbols[index];
            let namesakes = (symbols[..index].iter().rev())
                .take_while(|it| it.depth >= symbol.depth)
                .filter(|it| it.depth == symbol.depth && it.name == symbol.name);

            (symbol.name.clone(), namesakes.count())
        })
        .collect()
}

/// Открытая панель структуры.
#[derive(Default)]
pub(super) struct OutlinePanel {
    path: Option<PathBuf>,
    symbols: Option<FileSymbolsView>,
    /// Номера символов, чьи строки видны, и развёрнуты ли они; `None` - внутри ничего нет.
    rows: Vec<(usize, Option<bool>)>,
    pub(super) list: List,
    /// Строка символа под курсором.
    current: Option<usize>,
}

impl ComputeView<PanelList> for OutlinePanel {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PanelListView {
        PanelListView {
            label: UiText::Outline,
            count: None,
        }
    }
}

impl ComputeView<Area> for OutlinePanel {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Tree,
                accepts_text: false,
                sees_unhandled: false,
            }),
            actions: ACTIONS,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl OutlinePanel {
    fn symbols(&self) -> &[Symbol] {
        self.symbols.as_ref().map_or(&[], |it| &it.symbols)
    }

    /// Составляет видимые строки: внутренность символов из `collapsed` в них не входит.
    fn update_rows(&mut self, collapsed: Option<&BTreeSet<SymbolPath>>) {
        let symbols = self.symbols();
        let mut rows = Vec::new();
        let mut hidden_below = None;
        for (index, symbol) in symbols.iter().enumerate() {
            if hidden_below.is_some_and(|depth| symbol.depth > depth) {
                continue;
            }
            let has_inner = symbols
                .get(index + 1)
                .is_some_and(|next| next.depth > symbol.depth);
            let is_collapsed =
                has_inner && collapsed.is_some_and(|it| it.contains(&symbol_path(symbols, index)));
            hidden_below = is_collapsed.then_some(symbol.depth);
            rows.push((index, has_inner.then_some(!is_collapsed)));
        }
        self.rows = rows;
    }

    /// Строка символа под курсором `caret`, а внутри свёрнутого - строка свёрнутого.
    fn row_at_caret(&self, caret: TextPosition) -> Option<usize> {
        let symbols = self.symbols();
        let innermost = innermost_symbol(symbols, caret)?;
        let mut enclosing = std::iter::once(innermost).chain(outer_symbols(symbols, innermost));

        enclosing.find_map(|index| self.rows.iter().position(|row| row.0 == index))
    }

    fn selected(&self) -> Option<(usize, Option<bool>)> {
        self.rows.get(self.list.selected()).copied()
    }

    /// Строка символа, в котором лежит символ строки `row`.
    fn outer_row(&self, row: usize) -> Option<usize> {
        let outer = outer_symbols(self.symbols(), self.rows.get(row)?.0).next()?;

        self.rows.iter().position(|(index, _)| *index == outer)
    }
}

fn page_rows(views: &ViewReader) -> usize {
    let height = views
        .place(&OUTLINE_PANEL)
        .map_or(0.0, |it| it.1.rect.height);

    (height / row_height(views.style().scale.ui) as f64)
        .floor()
        .max(1.0) as usize
}

/// Есть ли у панели структуры фокус.
fn has_focus(views: &ViewReader) -> bool {
    views
        .read::<Stack>(&())
        .is_some_and(|stack| stack.focused_area == OUTLINE_PANEL)
}

impl FileOutline {
    fn panel_rows(&self, views: &ViewReader) -> Rows<'static> {
        Rows::Even {
            count: self.panel.get(&()).map_or(0, |panel| panel.rows.len()),
            page: page_rows(views),
        }
    }

    /// Показывает структуру файла активной панели, если показана не она.
    pub(super) fn update_panel(&mut self, cx: &mut Cx<Self>) {
        let Some(panel) = self.panel.get(&()) else {
            return;
        };
        let path = cx
            .read::<ShownFiles>(&())
            .and_then(|it| it.active())
            .cloned();
        let symbols = file_symbols(path.as_ref(), &cx.views()).ok().cloned();
        if panel.path != path || panel.symbols != symbols {
            let collapsed = path.as_ref().and_then(|path| self.collapsed.get(path));
            if let Some(panel) = self.panel.get_mut(&(), cx) {
                if panel.path != path {
                    (panel.list, panel.path) = (List::default(), path);
                }
                panel.symbols = symbols;
                panel.update_rows(collapsed);
            }
        }
        self.follow_caret(cx);
    }

    /// Отмечает строку символа под курсором. Пока фокус не у панели, она прокручивается к этой
    /// строке, а выбор клавишами начнётся с неё.
    pub(super) fn follow_caret(&mut self, cx: &mut Cx<Self>) {
        let (rows, now, has_focus) = (self.panel_rows(&cx.views()), cx.now, has_focus(&cx.views()));
        let Some(panel) = self.panel.get(&()) else {
            return;
        };
        let caret = panel.path.as_ref().and_then(|path| cx.read::<Caret>(path));
        let current = caret.and_then(|caret| panel.row_at_caret(caret.position));
        let last_row = panel.rows.len().saturating_sub(1);
        let selected = match current {
            Some(row) if !has_focus => row,
            _ => panel.list.selected().min(last_row),
        };
        if (panel.current, panel.list.selected()) != (current, selected)
            && let Some(panel) = self.panel.get_mut(&(), cx)
        {
            panel.current = current;
            panel.list.select(selected, rows, now);
        }
    }

    /// Сворачивает или разворачивает символ строки `row`; строки без вложенных не меняются.
    fn toggle_row(&mut self, row: usize, cx: &mut Cx<Self>) {
        let (page, now) = (page_rows(&cx.views()), cx.now);
        let Some(panel) = self.panel.get_mut(&(), cx) else {
            return;
        };
        let (Some(&(index, Some(is_open))), Some(path)) = (panel.rows.get(row), &panel.path) else {
            return;
        };
        let collapsed = self.collapsed.entry(path.clone()).or_default();
        let symbol = symbol_path(panel.symbols(), index);
        match is_open {
            true => _ = collapsed.insert(symbol),
            false => _ = collapsed.remove(&symbol),
        }
        let selected = panel.selected().map(|(index, _)| index);
        panel.update_rows(Some(collapsed));
        // Выбранный символ, который скрыла свёртка, уступает выбор свёрнутому.
        let kept_row = panel
            .rows
            .iter()
            .position(|(index, _)| Some(*index) == selected);
        let count = panel.rows.len();
        panel
            .list
            .select(kept_row.unwrap_or(row), Rows::Even { count, page }, now);
        self.follow_caret(cx);
    }

    /// Переходит к символу строки `row`.
    fn go_to_row(&self, row: usize, aside: bool, cx: &mut Cx<Self>) {
        let Some(panel) = self.panel.get(&()) else {
            return;
        };
        let symbol = panel
            .rows
            .get(row)
            .map(|(index, _)| &panel.symbols()[*index]);
        if let (Some(symbol), Some(path), Some(view)) = (symbol, &panel.path, &panel.symbols) {
            cx.send(FileOutlineMsg::GoTo {
                path: path.clone(),
                revision: view.revision,
                at: symbol.name_start,
                aside,
            });
        }
    }

    fn select_row(&mut self, row: usize, cx: &mut Cx<Self>) {
        let (rows, now) = (self.panel_rows(&cx.views()), cx.now);
        if let Some(panel) = self.panel.get_mut(&(), cx) {
            panel.list.select(row, rows, now);
        }
    }

    /// Место панели сменилось: строка, показанная при прежней высоте, показывается заново.
    pub(super) fn show_selected(&mut self, cx: &mut Cx<Self>) {
        let selected = self.panel.get(&()).map(|panel| panel.list.selected());
        if let Some(row) = selected {
            self.select_row(row, cx);
        }
    }

    /// Esc возвращает фокус тексту, а панель остаётся. Сегмент "Файлы" в шапке панели её убирает;
    /// строка поиска файла, которая закрывает другие списки панели, структуре не мешает.
    fn cancel(&mut self, spot: HitSpot, cx: &mut Cx<Self>) {
        match spot {
            HitSpot::Keyboard => cx.focus(EDITOR),
            HitSpot::FilesPanelHeader(_) => _ = self.panel.remove(&(), cx),
            _ => {}
        }
    }

    fn run_panel_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let rows = self.panel_rows(&cx.views());
        let Some(panel) = self.panel.get(&()) else {
            return;
        };
        let row = panel.list.selected();
        match (action, panel.selected()) {
            (KeyAction::ListAccept | KeyAction::ListOpenAside, _) => {
                self.go_to_row(row, action == KeyAction::ListOpenAside, cx)
            }
            // Как в дереве файлов: вправо - развернуть или войти внутрь, влево - свернуть или
            // выйти к внешнему.
            (KeyAction::TreeExpand, Some((_, Some(false))))
            | (KeyAction::TreeCollapse, Some((_, Some(true)))) => self.toggle_row(row, cx),
            (KeyAction::TreeExpand, Some((_, Some(true)))) => self.select_row(row + 1, cx),
            (KeyAction::TreeCollapse, _) => {
                if let Some(outer) = panel.outer_row(row) {
                    self.select_row(outer, cx);
                }
            }
            _ => {
                if let Some(target) = panel.list.step(action, rows, true, |_| false) {
                    self.select_row(target, cx);
                }
            }
        }
    }

    pub(super) fn panel_input(&mut self, input: Input, cx: &mut Cx<Self>) {
        match input {
            Input::Action(KeyAction::CommonCancel, spot) => self.cancel(spot, cx),
            Input::Action(action, _) => self.run_panel_action(action, cx),
            Input::Pointer {
                button: Button::Left,
                spot: HitSpot::RowArrow(row),
                ..
            } => self.toggle_row(row, cx),
            Input::Pointer {
                button: Button::Left,
                spot: HitSpot::Row(row),
                ..
            } => {
                let aside = cx.views().are_modifiers_held(Gesture::Aside.mods());
                if let Some(panel) = self.panel.get_mut(&(), cx) {
                    panel.list.select_without_scroll(row);
                }
                self.go_to_row(row, aside, cx);
            }
            Input::Wheel { delta, phase, .. } => self.panel_wheel((delta, phase), cx),
            _ => {}
        }
    }

    pub(super) fn panel_wheel(&mut self, wheel: (MouseScrollDelta, TouchPhase), cx: &mut Cx<Self>) {
        let (rows, now) = (self.panel_rows(&cx.views()), cx.now);
        let line = cx.style().line() as f64;
        if let Some(panel) = self.panel.get_mut(&(), cx) {
            panel.list.wheel(wheel, line, rows, now);
        }
    }

    pub(super) fn panel_hit_test(&self, at: Point, now: Instant, views: &ViewReader) -> HitInfo {
        let place = views.place(&OUTLINE_PANEL).map(|(_, place)| place.rect);
        let hit = place.zip(self.panel.get(&())).and_then(|(rect, panel)| {
            let sizes = (row_height(views.style().scale.ui), rect.height as usize);
            let row = panel
                .list
                .row_at(at.y - rect.y, sizes, panel.rows.len(), now)?;
            let (index, is_open) = panel.rows[row];
            let depth = panel.symbols()[index].depth;
            let is_arrow =
                is_open.is_some() && is_outline_arrow(views.style(), depth, (at.x - rect.x) as f32);

            Some((row, is_arrow))
        });
        let Some((row, is_arrow)) = hit else {
            return HitInfo::default();
        };

        HitInfo {
            spot: match is_arrow {
                true => HitSpot::RowArrow(row),
                false => HitSpot::Row(row),
            },
            cursor_icon: CursorIcon::Pointer,
            ..HitInfo::default()
        }
    }

    pub(super) fn paint_panel(
        &self,
        now: Instant,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let place = views.place(&OUTLINE_PANEL).map(|(_, place)| place.rect);
        let Some((rect, panel)) = place.zip(self.panel.get(&())) else {
            return;
        };
        let hovered = match views.hovered_spot(&OUTLINE_PANEL) {
            Some(HitSpot::Row(row) | HitSpot::RowArrow(row)) => Some(row),
            _ => None,
        };
        let symbols = panel.symbols();
        let row_at = |row: usize| {
            let (index, is_open) = panel.rows[row];
            let (icon, class) = symbol_icon(symbols[index].kind);

            OutlineRow {
                name: &symbols[index].name,
                icon,
                class,
                depth: symbols[index].depth,
                is_open,
            }
        };
        let reason = file_symbols(panel.path.as_ref(), views).err();
        let view = OutlineView {
            count: panel.rows.len(),
            row_at: &row_at,
            top: panel.list.drawn_top(now),
            selected: has_focus(views).then(|| panel.list.selected()),
            current: panel.current,
            hovered,
            empty: reason.map_or("", t),
        };
        let mut painter = Painter {
            out,
            style,
            fonts: views.fonts(),
        };
        let area = rect.area();
        painter.part(area, |painter| painter.outline(area, &view));
    }
}
