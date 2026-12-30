//! Общие элементы интерфейса, которые рисуются списком примитивов: поверхности, кнопки, клавиши,
//! строки списков, поле ввода. Состояние каждого - под указателем ли он, выбран ли - передаёт
//! владелец области.

pub(crate) mod blame;
pub(crate) mod branch_form;
pub(crate) mod branches;
pub(crate) mod breadcrumbs;
pub(crate) mod button;
pub(crate) mod change_card;
pub(crate) mod changes;
pub(crate) mod commit_guard;
pub(crate) mod diff;
pub(crate) mod diff_header;
pub(crate) mod empty;
pub(crate) mod field;
pub(crate) mod files;
pub(crate) mod find;
pub(crate) mod finder;
mod history;
pub(crate) mod key_chip;
pub(crate) mod language_list;
pub(crate) mod list;
pub(crate) mod markdown;
pub(crate) mod merge;
pub(crate) mod modal;
pub(crate) mod output_window;
pub(crate) mod popup;
pub(crate) mod rename_preview;
mod request_panel;
mod requests;
mod segments;
pub(crate) mod settings;
mod spinner;
pub(crate) mod status;
pub(crate) mod surface;
pub(crate) mod table;
pub(crate) mod tabs;
pub(crate) mod text_box;
#[cfg(test)]
mod tight_places;
pub(crate) mod toast;
pub(crate) mod tooltip_card;
pub(crate) mod update;
pub(crate) mod viewer;
pub(crate) mod welcome;
mod window_body;

pub use crate::draw::Run;
pub use crate::draw::overlays::anchor_by;
pub use blame::{AuthorRow, blame_time_range};
pub use branch_form::{BranchForm, BranchFormFocus, BranchFormLayout, BranchFormSpot};
pub use branches::{
    BranchLine, BranchRow, BranchesLayout, BranchesSpot, BranchesView, branch_row_edges,
};
pub use breadcrumbs::{BREADCRUMBS_HEIGHT, crumb_rects};
pub use button::{CHECK, FilledButton, FilledButtonKind, GhostButton};
pub use change_card::{ChangeCard, ChangeCardLayout, ChangeCardSpot, OldLine};
pub use changes::{
    ChangeRow, ChangeRowHeight, ChangedFileRow, ChangesFooter, ChangesLayout, ChangesSpot,
    CommitView, FooterContent, change_row_edges, status_letter,
};
pub use commit_guard::{CommitGuard, CommitGuardButton, CommitGuardLayout, shown_shift_count};
pub use diff::{DiffRow, DiffSide, DiffSpot, DiffView, diff_row_edges, diff_rows, shown_cells};
pub use diff_header::{DiffHeader, DiffHeaderLayout, DiffHeaderSpot, DiffTabSpot};
pub use empty::NoFilesLayout;
pub use field::{
    FIELD_PAD, FieldBorder, FieldLayout, FieldState, INLINE_FIELD_HEIGHT, InputView, char_at_x,
};
pub use files::tree::{
    FilesHeader, FilesHeaderSpot, NameColors, NodeMark, TreeEdit, TreeMarks, footer_height,
    name_color, row_height, worst_problem_under,
};
pub use files::{
    FilesHeaderLayout, TreeSpot, collapsed_panel_buttons, is_error_row, settings_button_rect,
    tree_field_layout, tree_node, tree_row_field_layout, tree_row_left, tree_rows,
};
pub use find::{FindLayout, FindSpot, FindView, switches::switch_states};
pub use finder::grep::{GrepRow, GrepShape, GrepView, grep_rows};
pub use finder::scope::{DIRECTORY_FIELD, MASK_FIELD, ScopeSpot, ScopeView};
pub use finder::scope_list::{
    ScopeListFooter, ScopeListLayout, ScopeListView, ScopeRow, scope_row_edges,
};
pub use finder::{
    FinderSpot, FoundFileRow, FoundSymbolRow, GrepLayout, ListArea, NameFinderLayout,
    NameFinderView, NameRow, files_rows,
};
pub use history::{CommitRow, HistoryLayout, HistorySpot, HistoryView, commit_row_height};
pub use key_chip::{ChipState, KEY_CHIP_HEIGHT, KeyChip};
pub use language_list::{
    LanguageListFoot, LanguageListLayout, LanguageListSpot, LanguageListView, LanguageOption,
    LanguageRow, RuleMenuLayout, RuleMenuSpot, RuleMenuView, RulePattern,
};
pub use list::{
    EMPTY_LIST_TEXT, LIST_FOOTER_HEIGHT, ROW_BUTTON_ROOM, RowBackground, RowColors, RowState,
    Surface, visible_rows,
};
pub use markdown::select::MarkdownPosition;
pub use markdown::{Document, DocumentSpot, PreviewSpot, WideBlock};
pub use merge::{MergeLayout, MergeLine, MergeMark, MergeSpot, MergeTab, MergeView};
pub use modal::{
    ButtonKind, Check, Focus, ModalDialog, ModalFile, ModalLayout, ModalSpot, RowAside,
    clamp_shifted,
};
pub use output_window::{OutputLayout, OutputSpot, OutputWindow};
pub use popup::PopupLayout;
pub use popup::popup_page;
pub use popup::view::{POPUP_ROWS, PopupKind, PopupRow, PopupSpot, PopupView, RowIcon};
pub use rename_preview::{
    CheckState, RenameFocus, RenamePreview, RenamePreviewLayout, RenamePreviewSpot, RenameRow,
    rename_row_edges,
};
pub use request_panel::{RequestPanelRow, request_filter, request_row_heights};
pub use requests::{
    RequestAside, RequestRow, RequestsLayout, RequestsSpot, RequestsView, request_row_edges,
    request_row_height,
};
pub use settings::about::{
    AboutControl, AboutRow, AboutStatus, AboutView, about_extent, about_span,
};
pub use settings::card::{style_cards, theme_cards};
pub use settings::connections::{
    ConnectionPart, ConnectionResult, ConnectionTone, ConnectionValue, ConnectionsView, GithubView,
    TokenNotice, TokenView, connections_extent, connections_span,
};
pub use settings::font_list::{FontListView, FontOption};
pub use settings::keys::popup::{CheckTone, RecordPopup, ShortcutCheckView};
pub use settings::keys::view::{
    KeyChipView, KeyLineView, KeyRow, KeySearch, KeySpot, KeysView, keys_extent, keys_spans,
};
pub use settings::layout::settings_area;
pub use settings::view::{
    Body, Card, Control, RowPart, RuleSelect, RuleSwitch, RuleView, SETTING_ROW_HEIGHT,
    SETTINGS_MIN_SIZE, SelectValue, SettingRow, SettingsPart, SettingsView, form_extent,
    form_spans,
};
pub use settings::{SettingsLayout, SettingsSpot};
pub use spinner::{SPINNER_FRAMES, spinner};
pub use status::{
    STATUS_BAR_HEIGHT, StatusBarLayout, StatusBarView, StatusItem, StatusNotice, StatusSpot,
    StatusWork, Tone, WorkLook,
};
pub use table::{TableText, table_page_rows};
pub use tabs::{
    TAB_ROWS, Tab, TabArrow, TabStrip, tab_cross, tab_rects, tab_row_top, tab_slot, tab_spread,
    tab_width,
};
pub use text_box::TextBoxLayout;
pub use toast::{Toast, ToastButton, ToastSpot, ToastTone, ToastsLayout};
pub use tooltip_card::{CardLine, CardTone, TooltipCard};
pub use update::{
    UpdateButton, UpdateCard, UpdateCardLayout, UpdateCardSpot, UpdateTone, VISIBLE_CHANGES,
};
pub use viewer::archive::{ArchiveView, archive_rows};
pub use viewer::image::{ImageView, ZoomState, fit_zoom};
pub use viewer::lfs::{LfsButton, LfsButtonLook, LfsLayout, LfsView};
pub use viewer::pdf::{PdfPages, PdfStrip};
pub use viewer::{Notice, ViewerBar, ViewerSpot, is_zoom_disabled};
pub use welcome::{WelcomeLayout, WelcomeSpot};
pub use window_body::WindowBody;

use super::{Align, DrawList, Face, Fit, Fonts, Icon, Item, Rect, Row, Size, UiStyle};

/// Чем рисуют элементы: список, в который складываются примитивы, стиль и шрифты.
pub struct Painter<'a> {
    pub out: &'a mut DrawList,
    pub style: &'a UiStyle,
    pub fonts: &'a Fonts,
}

impl Painter<'_> {
    /// Рисует через `draw` внутри `rect` этой области то, что раскладывается в её размер.
    pub fn part(&mut self, rect: super::PixelRect, draw: impl FnOnce(&mut Painter)) {
        let (style, fonts) = (self.style, self.fonts);
        self.out
            .part(rect, |out| draw(&mut Painter { out, style, fonts }));
    }

    /// Рисует через `draw` внутри `rect` этой области то, что под ней сдвигается.
    pub fn viewport(&mut self, rect: super::PixelRect, draw: impl FnOnce(&mut Painter)) {
        let (style, fonts) = (self.style, self.fonts);
        self.out
            .viewport(rect, |out| draw(&mut Painter { out, style, fonts }));
    }

    pub fn width(&self, face: Face, text: &str) -> f32 {
        self.fonts.width(face, text, self.style.scale)
    }

    /// Пишет текст `text` от точки `at`: это верх строки начертания. Возвращает ширину текста.
    pub fn write(&mut self, face: Face, text: &str, at: (f32, i32), color: u32) -> f32 {
        let line = self.fonts.lay(face, text, self.style.scale);
        self.out.text(&line, at, color);

        line.width()
    }

    /// Рисует текст `text` в рамке `frame`: лишнее переносит или заменяет многоточием правило `fit`.
    /// Возвращает ширину нарисованного.
    pub fn write_in(&mut self, (face, text): Run, frame: Rect, fit: Fit, color: u32) -> f32 {
        let label = self.fonts.label(face, text, frame, fit, self.style.scale);
        self.out.label(&label, color);

        label.width()
    }

    /// Рисует текст `text` одной строкой посередине полосы `row` от её левого края. Возвращает
    /// ширину нарисованного.
    pub fn write_row(&mut self, run: Run, row: Row, fit: Fit, color: u32) -> f32 {
        self.write_in(run, self.style.scale.row_frame(run.0, row), fit, color)
    }

    /// То же, что `write_row`, но текст стоит посередине между краями полосы.
    pub fn write_centered(&mut self, (face, text): Run, row: Row, color: u32) {
        let scale = self.style.scale;
        let frame = scale.row_frame(face, row);
        let label = self.fonts.label(face, text, frame, Fit::CutEnd, scale);
        self.out.label(&label.aligned(Align::Center), color);
    }

    /// Ширина текста, укороченного по правилу `fit` до `max_width`: столько займёт он в полосе.
    pub fn fitted_width(&self, (face, text): Run, max_width: f32, fit: Fit) -> f32 {
        let scale = self.style.scale;
        let frame = scale.row_frame(face, ((0.0, max_width), 0, 0));

        self.fonts.label(face, text, frame, fit, scale).width()
    }

    /// Рисует волну под текстом с замечанием, от края до края над нижним краем `bottom`: ошибку -
    /// красным, предупреждение - жёлтым.
    pub fn wave(&mut self, edges: (f32, f32), bottom: i32, is_error: bool) {
        let theme = &self.style.theme;
        let color = if is_error { theme.error } else { theme.warning };
        self.out.push(Item::Squiggle {
            edges,
            bottom,
            color,
        });
    }

    /// Рисует значок посередине полосы с верхом `top` и высотой `height`.
    pub fn icon(
        &mut self,
        icon: Icon,
        size: Size,
        (x, top, height): (f32, i32, usize),
        color: u32,
    ) {
        let at = (x, self.style.scale.icon_top(size, top, height));
        self.out.icon(icon, size, at, color);
    }

    /// Рисует скруглённый прямоугольник цвета `fill`, обведённый линией толщиной `border` и цвета
    /// `border_color`.
    pub fn bordered_rect(
        &mut self,
        (left, right): (f32, f32),
        (top, height): (i32, usize),
        (radius, border): (f32, f32),
        (border_color, fill): (u32, u32),
    ) {
        self.out
            .round((left, right), (top, height), radius, border_color);
        let inner_rows = (
            top + border as i32,
            height.saturating_sub(2 * border as usize),
        );
        let radius = (radius - border).max(0.0);
        self.out
            .round((left + border, right - border), inner_rows, radius, fill);
    }

    /// Пересчитывает размер при масштабе 1 в пиксели, не округляя.
    fn scaled(&self, size: f32) -> f32 {
        size * self.style.scale.ui
    }
}

#[cfg(test)]
pub(super) mod tests {
    use crate::draw::PixelRect;

    pub(in crate::draw) const SIZE: (usize, usize) = (420, 200);

    /// Окно размером `SIZE`.
    pub(super) fn window_area() -> PixelRect {
        PixelRect {
            left: 0,
            top: 0,
            width: SIZE.0,
            height: SIZE.1,
        }
    }
}
