//! Рисующие части для перебора: каждая - со всеми своими надписями, и в каждой - данный текст.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{
    Buffer, Command, DiskEntry, Editor, ShownName, Tree, diff::LineChange, shown_name,
};

use crate::{
    blame::Blame,
    draw::{
        DocBlock, DrawList, Face, Fonts, Icon, LineFill, PixelRect, Rect, Signature, TooltipLabel,
        UiStyle,
        buttons::BarButton,
        code::inline_diff::{InlineDiff, InlinePainter, InlinePlace},
        divider, docblock,
        hover_card::{HoverCard, InfoRow},
        label_check::{LabelFault, check_labels},
        layout::{DividerState, SPACE},
        parts::*,
        text_tooltip,
        title::{Heading, HeadingMark, MarkKind, RequestHeading, title_height},
    },
    git_status::{ChangedFile, GitStatus, SubmoduleState},
    keys::KeyAction,
    markdown,
    picture::Picture,
    table::TableColumns,
    text::{Phrase, UiText},
};

/// Окно, в котором части рисуются по одной.
pub(super) struct Stage<'a> {
    style: &'a UiStyle,
    fonts: &'a Fonts,
    window: (usize, usize),
    pub(super) faults: Vec<LabelFault>,
}

impl<'a> Stage<'a> {
    pub(super) fn new((style, fonts): (&'a UiStyle, &'a Fonts), window: (usize, usize)) -> Self {
        Stage {
            style,
            fonts,
            window,
            faults: Vec::new(),
        }
    }

    fn area(&self) -> PixelRect {
        area(self.window)
    }

    /// Рисует через `draw` кадр во всё окно и запоминает отказы проверки надписей.
    fn frame(&mut self, draw: impl FnOnce(&mut Painter)) {
        let mut out = DrawList::default();
        let (style, fonts) = (self.style, self.fonts);
        Painter {
            out: &mut out,
            style,
            fonts,
        }
        .part(self.area(), draw);
        self.faults.extend(check_labels([&out], self.window));
    }

    /// То же, но содержимое сдвигается под окном прокрутки.
    fn scrolled_frame(&mut self, draw: impl FnOnce(&mut Painter)) {
        let area = self.area();
        self.frame(|painter| painter.viewport(area, draw));
    }
}

fn area((width, height): (usize, usize)) -> PixelRect {
    PixelRect {
        width,
        height,
        ..PixelRect::default()
    }
}

fn input(text: &str) -> InputView<'_> {
    InputView {
        text,
        caret: Some(text.chars().count()),
        selection: None,
        preedit: None,
    }
}

macro_rules! define_surfaces {
    ($($surface:ident => $draw:ident,)*) => {
        /// Часть, которая рисует надписи. Перечень полон: `pepe-arch` сверяет его с исходниками.
        #[derive(Clone, Copy, Debug)]
        pub(super) enum Surface {
            $($surface,)*
        }

        impl Surface {
            pub(super) const ALL: &[Surface] = &[$(Surface::$surface,)*];

            /// Рисует часть, в каждой надписи которой стоит `text`.
            pub(super) fn draw(self, stage: &mut Stage, text: &str) {
                match self {
                    $(Surface::$surface => $draw(stage, text),)*
                }
            }
        }
    };
}

define_surfaces! {
    Archive => archive,
    Authors => authors,
    BranchForm => branch_form,
    Branches => branches,
    ChangeCard => change_card,
    Changes => changes,
    CommitGuard => commit_guard,
    Crumbs => crumbs,
    DiffHeader => diff_header,
    DiffView => diff_view,
    Divider => dragged_divider,
    Docblock => doc_block,
    FilesFooter => files_footer,
    FilesHead => files_head,
    Find => find,
    Grep => grep,
    History => history,
    HoverCard => hover_card,
    Image => image,
    InlinePainter => inline_changes,
    KeyChip => key_chip,
    LanguageList => language_list,
    Lfs => lfs,
    Markdown => document,
    MarkdownPage => document_page,
    MergeView => merge,
    Modal => modal,
    NameFinder => name_finder,
    NoFiles => no_files,
    Notice => notice,
    Output => output,
    Popup => popup,
    RenamePreview => rename_preview,
    RequestCommit => request_commit,
    RequestFilter => request_filter,
    RequestFile => request_file,
    Requests => requests,
    RuleMenu => rule_menu,
    ScopeList => scope_list,
    Settings => settings,
    Signature => signature,
    StatusBar => status_bar,
    Svg => svg,
    TabGhost => tab_ghost,
    Table => table,
    Tabs => tabs,
    TextBox => text_box,
    TextTooltip => tooltip,
    TitleBar => title_bar,
    Toasts => toasts,
    TooltipCard => tooltip_card,
    TooltipLabel => tooltip_label,
    Tree => tree,
    UpdateCard => update_card,
    ViewBar => view_bar,
    ViewPill => view_pill,
    Welcome => welcome,
}

impl Surface {
    /// Где показывают фразы с подстановками.
    pub(super) const OF_MESSAGES: &[Surface] = &[
        Surface::Modal,
        Surface::Notice,
        Surface::Output,
        Surface::StatusBar,
        Surface::Toasts,
        Surface::TextTooltip,
        Surface::UpdateCard,
    ];
    /// Где код стоит внутри текста.
    pub(super) const OF_CODE_IN_TEXT: &[Surface] = &[
        Surface::Docblock,
        Surface::HoverCard,
        Surface::Lfs,
        Surface::Markdown,
        Surface::MarkdownPage,
    ];
    /// Где подписи без подстановок стоят в тесноте.
    pub(super) const OF_TEXTS: &[Surface] = &[
        Surface::Branches,
        Surface::Modal,
        Surface::Popup,
        Surface::Settings,
        Surface::StatusBar,
        Surface::Tabs,
        Surface::Toasts,
    ];
}

fn archive(stage: &mut Stage, text: &str) {
    let entries = vec![(text.to_owned(), text.to_owned()); 30];
    let notice = Notice {
        icon: Icon::File,
        is_error: true,
        title: text.into(),
        detail: text.into(),
    };
    for (entries, notice) in [(&entries[..], None), (&[], Some(&notice))] {
        let view = ArchiveView {
            name: text,
            summary: text,
            button: text,
            busy: false,
            entries,
            top: 0.0,
            notice,
        };
        let window = stage.window;
        stage.frame(|painter| painter.archive(window, view, false));
    }
}

fn authors(stage: &mut Stage, text: &str) {
    let blame = Blame {
        author: text.into(),
        time: 1_700_000_000,
        utc_offset: 0,
        summary: text.into(),
        label: text.into(),
    };
    let area = stage.area();
    stage.scrolled_frame(|painter| {
        let line = painter.style.line();
        let rows = (0..4).map(|row| AuthorRow {
            top: (row * line) as i32,
            blame: &blame,
            is_hovered: row == 1,
        });
        painter.authors(area, line, (blame.time - 1000, blame.time), rows);
    });
}

fn branch_form(stage: &mut Stage, text: &str) {
    for (error, fix) in [("", ""), (text, text)] {
        let form = BranchForm {
            title: text,
            base: Some((text, text, text)),
            name_label: text,
            input: input(text),
            error,
            fix,
            check: Some((text, true)),
            note: text,
            cancel: text,
            accept: text,
            can_accept: true,
            focus: BranchFormFocus::Name,
            scroll_top: 0.0,
        };
        let area = stage.area();
        stage.frame(|painter| {
            BranchFormLayout::new(painter, &form, area).paint(painter, &form, None);
        });
    }
}

fn branches(stage: &mut Stage, text: &str) {
    let branch = |is_current, is_in_worktree| {
        BranchLine::Branch(BranchRow {
            name: text,
            marks: &[0, 2],
            is_current,
            is_in_worktree,
            ahead: usize::MAX,
            behind: usize::MAX,
        })
    };
    let lines = [
        BranchLine::Action {
            icon: Icon::Plus,
            label: text,
            key: Some(KeyAction::GitBranches),
            note: text,
        },
        BranchLine::Separator,
        BranchLine::Group(text),
        branch(true, false),
        branch(false, true),
        BranchLine::More(text),
    ];
    let view = BranchesView {
        input: input(text),
        selected: 3,
        counter: text,
        accept: text,
        menu: text,
    };
    let area = stage.area();
    let edges = branch_row_edges(
        stage.style,
        lines
            .iter()
            .map(|line| matches!(line, BranchLine::Separator)),
    );
    let height = edges.last().map_or(0.0, |edges| edges.1);
    stage.frame(|painter| {
        let layout = BranchesLayout::new(painter, area, (40.0, height));
        let rows = lines.iter().zip(&edges).enumerate();
        let rows = rows.map(|(index, (line, edges))| (index, line, edges.0 as i32));
        layout.paint(painter, &view, rows, Some(BranchesSpot::Line(4)));
    });
}

fn change_card(stage: &mut Stage, text: &str) {
    let line = OldLine {
        text: text.lines().next().unwrap_or_default().into(),
        colors: None,
        words: Vec::new(),
    };
    let lines = vec![line; 4];
    let card = ChangeCard {
        title: text,
        note: text,
        lines: &lines,
        first_line: 0,
        tab_width: 4,
        revert_label: text,
        compare_label: text,
    };
    let window = stage.window;
    stage.frame(|painter| {
        let layout = ChangeCardLayout::new(painter, &card, (window.0 as f32, 40.0), 0);
        card.paint(painter, &layout, 0.0, None);
    });
}

fn changes(stage: &mut Stage, text: &str) {
    let file = |status, note| {
        ChangeRow::File(ChangedFileRow {
            name: shown_name(text.as_bytes()),
            dir: shown_name(text.as_bytes()),
            status,
            lines: (usize::MAX, usize::MAX),
            badge: text,
            button: Some(Icon::Plus),
            icon: None,
            note,
        })
    };
    let heights = [
        ChangeRowHeight::Group,
        ChangeRowHeight::File,
        ChangeRowHeight::TallFile,
    ];
    let commit = CommitView {
        input: input(text),
        first_row: 0,
        placeholder: text,
        has_focus: true,
        label: text,
        can_commit: true,
    };
    let empty_commit = CommitView {
        input: input(""),
        ..commit
    };
    let point = FooterContent::Point {
        accept: text,
        revert: text,
        is_empty: false,
    };
    let area = stage.area();
    let edges = change_row_edges(stage.style, heights.into_iter());
    for (content, is_since_point) in [
        (FooterContent::Commit(commit), false),
        (FooterContent::Commit(empty_commit), false),
        (point, true),
    ] {
        let footer = ChangesFooter {
            source: text,
            content,
        };
        let rows = [
            ChangeRow::Group {
                label: text,
                count: usize::MAX,
                button: Some(Icon::Plus),
            },
            file(GitStatus::Modified, ""),
            file(GitStatus::Conflict, text),
        ];
        stage.frame(|painter| {
            let layout = ChangesLayout::new(painter, area, (text, text, is_since_point));
            let rows = rows.into_iter().zip(&edges).enumerate();
            let rows = rows.map(|(index, (row, edges))| (index, row, edges.0 as i32));
            layout.paint(painter, rows, (Some((1, true)), None), &footer);
        });
    }
}

fn commit_guard(stage: &mut Stage, text: &str) {
    let shifts = vec![(text.to_owned(), text.to_owned()); 3];
    let guard = CommitGuard {
        title: text,
        text,
        shifts: &shifts,
        rest: text,
        note: (text, text),
        labels: [text; 3],
        focus: CommitGuardButton::Unstage,
        scroll_top: 0.0,
    };
    let (area, window) = (stage.area(), stage.window);
    stage.frame(|painter| {
        let at = (12.0, window.1 as i32 - 20);
        CommitGuardLayout::new(painter, &guard, at, area).paint(painter, &guard, None);
    });
}

fn crumbs(stage: &mut Stage, text: &str) {
    let parts = [text, "a", text].map(str::to_owned);
    let (width, height) = (stage.window.0, stage.style.scale.size(BREADCRUMBS_HEIGHT));
    stage.frame(|painter| {
        let row = area((width, height));
        painter.part(row, |painter| {
            painter.crumbs((width as f32, height), &parts, Some(1))
        });
    });
}

fn diff_header(stage: &mut Stage, text: &str) {
    for (is_split, button) in [(Some(true), None), (None, Some(text))] {
        let header = DiffHeader {
            dir: shown_name(text.as_bytes()),
            name: shown_name(text.as_bytes()),
            lines: (usize::MAX, usize::MAX),
            position: text,
            is_split,
            note: text,
            button,
        };
        let width = stage.window.0;
        let height = DiffHeaderLayout::height_of(stage.style);
        stage.frame(|painter| {
            painter.part(area((width, height)), |painter| {
                let layout = DiffHeaderLayout::new(painter, &header, width as f32);
                layout.paint(painter, &header, (width as f32, None));
            });
        });
    }
}

/// Прежний и новый текст, в которых `text` стоит и в изменённых строках, и в прочих.
fn versions(text: &str) -> [Buffer; 2] {
    let line = text.lines().next().unwrap_or_default();
    let content = |changed: &str| format!("{line}\n{line} {changed}\n{line}\n\t{line}\n");

    [content("old"), content("new")]
        .map(|content| Buffer::decoded(Path::new("/p/a.txt"), content.as_bytes(), None))
}

fn diff_view(stage: &mut Stage, text: &str) {
    let versions = versions(text).map(|buffer| buffer.snapshot());
    let [old, new] = &versions;
    let changes = [LineChange {
        old: 1..2,
        new: 1..2,
    }];
    let window = stage.window;
    for is_split in [false, true] {
        let mut rows = diff_rows(&changes, (4, 4), is_split, |_| true);
        rows.push(DiffRow::Fold {
            old: 3,
            new: 3,
            count: usize::MAX,
        });
        let edges = diff_row_edges(stage.style, &rows);
        let side = |text| DiffSide { text, colors: None };
        let view = DiffView {
            old: side(old),
            new: side(new),
            first_line: 0,
            rows: &rows,
            edges: &edges,
            is_split,
            top: 0.0,
            left: 0.0,
            tab_width: 4,
            revert_label: Some(text),
            hovered: Some(DiffSpot::Removed { line: 1, change: 0 }),
            removed_note: Some(text),
        };
        stage.frame(|painter| view.paint(painter, window));
    }
}

fn dragged_divider(stage: &mut Stage, text: &str) {
    let window = stage.window;
    let width = stage.style.scale.size(SPACE);
    for left in [0, window.0 / 2, window.0 - width] {
        let gap = PixelRect {
            left,
            width,
            ..area(window)
        };
        let label = TooltipLabel {
            face: Face::Mono,
            text,
            hint: text,
        };
        stage.frame(|painter| {
            let look = (painter.style, painter.fonts);
            let place = (gap, window.0);
            divider(painter.out, look, place, DividerState::Drag, Some(label));
        });
    }
}

fn doc_block(stage: &mut Stage, text: &str) {
    let block = DocBlock {
        head: 0,
        last: 3,
        text: format!(
            "{text}\n\n- `{text}`\n- [{text}](https://example.com)\n\n```\n{text}\n```\n"
        ),
    };
    let [buffer, _] = versions(text);
    let area = stage.area();
    let mut editor = Editor::new(buffer);
    let rows = docblock::rows(
        &editor,
        &block,
        area.width,
        (stage.style.scale, stage.fonts),
    );
    editor.apply(Command::FoldTall {
        head: block.head,
        last: block.last,
        rows,
    });
    stage.scrolled_frame(|painter| {
        let look = (painter.style, painter.fonts);
        docblock::paint(
            painter.out,
            look,
            (&editor, &block),
            (area, 0),
            (40.0, 0.0),
            true,
        );
    });
}

/// Подпись у кнопки одна: её меняет только язык.
fn files_footer(stage: &mut Stage, _: &str) {
    let area = stage.area();
    stage.frame(|painter| painter.files_footer(area, true));
}

fn files_head(stage: &mut Stage, text: &str) {
    let segments = [(text, None), (text, Some(usize::MAX))];
    let segments = segments.map(|(label, count)| (label.to_owned(), count));
    let header = FilesHeader {
        segments: &segments,
        active_segment: 0,
        add: true,
    };
    let width = stage.window.0;
    stage.frame(|painter| painter.files_head(width, &header, None));
}

fn find(stage: &mut Stage, text: &str) {
    for (counter, bad) in [
        (Some((Some(usize::MAX - 1), usize::MAX)), None),
        (None, Some(text)),
    ] {
        let view = FindView {
            input: input(text),
            replace: Some(input(text)),
            on_replace: false,
            focus: true,
            switches: [true; 3],
            counter,
            bad,
        };
        let area = stage.area();
        stage.frame(|painter| FindLayout::new(painter, &view, area).paint(painter, &view, None));
    }
}

fn grep(stage: &mut Stage, text: &str) {
    let line = text.lines().next().unwrap_or_default();
    let row_at = |index: usize| match index {
        0 => GrepRow::File {
            name: line,
            dir: line,
            count: usize::MAX,
            is_checked: Some(true),
        },
        _ => GrepRow::Hit {
            line: usize::MAX - 1,
            text: line.into(),
            colors: (&[]).into(),
            match_range: (0, 4),
        },
    };
    let shown = [
        (5, true, Some(text)),
        (5, false, Some(text)),
        (0, true, Some(text)),
        // Ничего не нашлось, и предложить нечего.
        (0, false, None),
    ];
    for (count, has_replace, suggestion) in shown {
        let shape = GrepShape {
            has_replace,
            has_directory: true,
            status: text,
            summary: text,
        };
        let view = GrepView {
            input: input(text),
            replace: has_replace.then(|| input(text)),
            on_replace: false,
            switches: [true; 3],
            bad: false,
            focus: true,
            count,
            row_at: &row_at,
            top: 0.0,
            selected: 1,
            status: text,
            scope: ScopeView {
                directory: Some(input(text)),
                is_directory_wrong: false,
                is_nested: true,
                mask: input(text),
                is_mask_wrong: false,
                has_vendor: true,
                focus: None,
            },
            summary: text,
            is_scope_pending: false,
            empty: text,
            suggestion,
            truncation_note: text,
            place: Some((line, line, usize::MAX - 1)),
        };
        let area = stage.area();
        stage.frame(|painter| GrepLayout::new(painter, area, shape).paint(painter, &view, None));
    }
}

fn history(stage: &mut Stage, text: &str) {
    let window = stage.window;
    for (note, count) in [("", 5), (text, 0)] {
        let view = HistoryView {
            title: text,
            counter: text,
            input: input(text),
            is_of_lines: false,
            has_lines: true,
            note,
            footer: text,
        };
        stage.frame(|painter| {
            let height = commit_row_height(painter);
            let row = |index: usize| {
                let row = CommitRow {
                    hash: "8e04b7d",
                    subject: text,
                    detail: text,
                };

                (index, row, (index * height) as i32)
            };
            let layout = HistoryLayout::new(painter, window);
            layout.paint(painter, &view, (0..count).map(row), (0, None));
        });
    }
}

fn hover_card(stage: &mut Stage, text: &str) {
    let row = |text, code| InfoRow {
        text,
        colors: &[],
        code,
    };
    let area = stage.area();
    let look = (stage.style.scale, stage.fonts);
    let doc_with_code = format!("{text} `{text}` {text}");
    let rows = [
        row(text, true),
        row(text, false),
        row(&doc_with_code, false),
    ];
    let card = HoverCard::lay(&rows, Some((text, true)), (area.width, area.height), look)
        .expect("карточка помещается и в наименьшем окне");
    let rect = card.rect((20.0, 20.0), area, stage.style);
    stage.scrolled_frame(|painter| card.paint(painter, rect, true, Some(0)));
}

/// Картинка с панелью масштаба: её подписи меняет только язык.
fn image(stage: &mut Stage, _: &str) {
    let picture = Arc::new(Picture {
        width: 4,
        height: 4,
        pixels: vec![0; 16],
        frames: Vec::new(),
    });
    let zoom = ZoomState {
        scale: 16.0,
        center: (0.5, 0.5),
    };
    let window = stage.window;
    stage.frame(|painter| {
        let view = ImageView {
            picture: &picture,
            zoom,
            frame: 0,
            video: false,
        };
        painter.image(window, view, None);
    });
}

fn inline_changes(stage: &mut Stage, text: &str) {
    let [old, new] = versions(text).map(|buffer| buffer.snapshot());
    let change = LineChange {
        old: 1..2,
        new: 1..2,
    };
    let diff = InlineDiff {
        old,
        old_colors: None,
        old_blames: None,
        changes: Arc::new(vec![change.clone()]),
        folds: vec![(2, 3)],
    };
    let (style, fonts, width) = (stage.style, stage.fonts, stage.window.0 as f32);
    let inline_painter = InlinePainter {
        diff: &diff,
        new,
        place: InlinePlace {
            width,
            icons_left: 60.0 * style.scale.ui,
            gutter: 80.0 * style.scale.ui,
            shift: 0.0,
            tab_width: 4,
        },
        style,
        fonts,
    };
    stage.frame(|painter| {
        inline_painter.paint_removed(&change, (0, style.line()), painter.out);
        inline_painter.paint_fold((2, 3), (style.line() as i32 * 2, false), painter.out);
    });
}

fn key_chip(stage: &mut Stage, text: &str) {
    let window = stage.window;
    stage.frame(|painter| {
        let max_width = window.0 as f32 - 8.0;
        let chip = KeyChip {
            label: text,
            state: ChipState::Recording,
            at: (4.0, 4),
            surface: 0,
            hovered: true,
            remove_hovered: false,
            removable: true,
            max_width,
        };
        chip.paint(painter);
    });
}

fn languages(text: &str) -> [LanguageRow; 3] {
    let option = |is_chosen| {
        LanguageRow::Language(LanguageOption {
            icon: Icon::File,
            name: text.into(),
            aside: text.into(),
            is_chosen,
        })
    };

    [LanguageRow::Group(text.into()), option(true), option(false)]
}

fn language_list(stage: &mut Stage, text: &str) {
    let rows = languages(text);
    let window = stage.window;
    for (rows, foot) in [
        (&rows[..], LanguageListFoot::Keys),
        (&[], LanguageListFoot::AlwaysOpenAs { is_open: true }),
    ] {
        let view = LanguageListView {
            input: input(text),
            rows,
            selected: Some(1),
            scroll: 0.0,
            foot,
            has_checks: true,
        };
        stage.frame(|painter| {
            let item = Rect {
                left: window.0 as f32 / 2.0,
                top: window.1 as i32 - 24,
                width: 60.0,
                height: 24,
            };
            LanguageListLayout::above(painter, item, rows.len()).paint(painter, &view, None);
        });
    }
}

fn lfs(stage: &mut Stage, text: &str) {
    let command: [Run; 1] = [(Face::Mono, text)];
    let buttons = [
        (LfsButton::Download, LfsButtonLook::Primary, text),
        (LfsButton::Download, LfsButtonLook::Secondary, text),
    ];
    let scale = stage.style.scale;
    // Самая низкая панель без ряда вкладок и полосы просмотра.
    let low_window = (stage.window.0, scale.size(68.0));
    let window = stage.window;
    let sizes = [window, low_window];
    for (percent, size) in [None, Some(100)]
        .into_iter()
        .flat_map(|percent| sizes.map(|size| (percent, size)))
    {
        let view = LfsView {
            icon: Icon::Image,
            title: text,
            detail: text,
            percent,
            buttons: &buttons,
            command: &command,
            pointer_label: text,
            pointer: text,
        };
        stage.frame(|painter| {
            painter.part(area(size), |painter| {
                LfsLayout::new(painter, size, &view).paint(painter, &view, None);
            });
        });
    }
}

/// Разметка со всеми видами блоков, в каждом из которых стоит `text`.
fn markdown_source(text: &str) -> String {
    let cell = text.replace('\n', " ");

    format!(
        "# {cell}\n\n{text} **{cell}** `{cell}` [{cell}](https://example.com)\n\n- {cell}\n  1. {cell}\n\
        - [x] {cell}\n\n> {cell}\n\n```rust\n{text}\n```\n\n| {cell} | b |\n|---|---|\n| a | {cell} |\n"
    )
}

fn document(stage: &mut Stage, text: &str) {
    let blocks = Arc::new(markdown::blocks(&markdown_source(text)));
    let window = stage.window;
    stage.scrolled_frame(|painter| {
        let document = painter.markdown_layout(&blocks, window.0);
        painter.markdown(window, &document, 0.0, None);
    });
}

fn document_page(stage: &mut Stage, text: &str) {
    let blocks = Arc::new(markdown::blocks(&markdown_source(text)));
    let window = stage.window;
    stage.scrolled_frame(|painter| {
        let document = painter.markdown_layout(&blocks, window.0);
        let bottom = document.shift(window.1, 1.0);
        painter.markdown_page(window, &document, bottom, None);
    });
}

fn merge(stage: &mut Stage, text: &str) {
    let tab = |is_solved| MergeTab {
        name: shown_name(text.as_bytes()),
        note: text,
        is_solved,
    };
    let files = [tab(true), tab(false)];
    let view = MergeView {
        title: text,
        note: text,
        files: &files,
        shown_file: 1,
        direction: text,
        position: text,
        take_all: [text; 2],
        legend: [
            LineFill::Added,
            LineFill::Ours,
            LineFill::Conflict,
            LineFill::Edited,
        ]
        .map(|fill| (fill, text)),
        columns: [text; 3],
        abort: text,
        rest: text,
        done: text,
        can_finish: true,
        has_result_focus: true,
        hovered: None,
    };
    let line = |top, mark| MergeLine {
        top,
        number: Some(usize::MAX - 1),
        text: text.lines().next().unwrap_or_default().into(),
        tab_width: 4,
        colors: None,
        fill: None,
        is_refused: false,
        mark,
    };
    let height = stage.style.line() as i32;
    let lines = [
        line(0, Some(MergeMark::Buttons(0))),
        line(height, Some(MergeMark::Taken)),
        line(2 * height, None),
    ];
    let window = stage.window;
    stage.frame(|painter| {
        let layout = MergeLayout::new(painter, &view, window);
        view.paint(painter, &layout, [&lines, &lines], 0.0);
    });
}

fn modal(stage: &mut Stage, text: &str) {
    let checks = [true, false].map(|is_checked| Check {
        name: text,
        dir: text,
        is_checked,
        aside: text,
        is_muted: !is_checked,
    });
    let asides = [
        RowAside::Text(text),
        RowAside::Count(usize::MAX),
        RowAside::Lines(usize::MAX, usize::MAX),
    ];
    let files = asides.map(|aside| ModalFile {
        icon: Some(Icon::File),
        name: text,
        dir: text,
        aside,
    });
    let buttons = [
        (text, ButtonKind::Quiet),
        (text, ButtonKind::Danger),
        (text, ButtonKind::Secondary),
        (text, ButtonKind::Primary),
    ];
    let area = stage.area();
    for (checks, files, name, buttons) in [
        (&checks[..], &files[..0], "", &buttons[2..]),
        (&[], &files, text, &buttons),
        (&[], &[], "", &buttons[3..]),
    ] {
        let dialog = ModalDialog {
            width: 440.0,
            warning: true,
            title: text,
            close: true,
            name,
            text,
            checks,
            files,
            scroll_top: 0.0,
            note: text,
            buttons,
            focus: Focus::Button(0),
            shift: (0.0, 0.0),
        };
        stage.frame(|painter| {
            let look = (painter.style, painter.fonts);
            ModalLayout::new(look, &dialog, area).paint(painter, &dialog, None);
        });
    }
}

fn name_finder(stage: &mut Stage, text: &str) {
    let row_at = |index: usize| match index {
        0..2 => NameRow::File(FoundFileRow {
            path: Path::new("/p/a.rs"),
            name: text,
            dir: text,
            letters: &[0, 1, 7],
            position: None,
        }),
        depth => NameRow::Symbol(FoundSymbolRow {
            icon: Icon::File,
            class: None,
            name: text,
            letters: &[0, 1, 7],
            container: text,
            place: text,
            depth,
        }),
    };
    let area = stage.area();
    for count in [5, 0] {
        let view = NameFinderView {
            title: UiText::FindFile,
            action: KeyAction::FindFile,
            input: input(text),
            count,
            row_at: &row_at,
            top: 0.0,
            selected: 0,
            empty: text,
            total: text,
        };
        stage.frame(|painter| {
            NameFinderLayout::new(painter, area, count).paint(painter, &view, None);
        });
    }
}

/// Своих подстановок у части нет: её подписи меняет только язык.
fn no_files(stage: &mut Stage, _: &str) {
    let area = stage.area();
    stage.frame(|painter| NoFilesLayout::new(painter, area).paint(painter, None, None));
}

fn notice(stage: &mut Stage, text: &str) {
    let notice = Notice {
        icon: Icon::File,
        is_error: true,
        title: text.into(),
        detail: text.into(),
    };
    let window = stage.window;
    stage.frame(|painter| painter.notice(window, &notice));
}

fn output(stage: &mut Stage, text: &str) {
    let lines = vec![text.to_owned(); 40];
    let buttons = [text.to_owned(), text.to_owned()];
    let view = OutputWindow {
        title: text,
        detail: text,
        lines: &lines,
        first_line: 3,
        note: text,
        buttons: &buttons,
        focus: Some(0),
    };
    let window = (stage.window.0 as f32, stage.window.1 as f32);
    stage.frame(|painter| {
        let layout = OutputLayout::new(painter, &view, window);
        let place = layout.place(painter, window.1);
        layout.paint(painter, &view, place, None);
    });
}

fn popup(stage: &mut Stage, text: &str) {
    let line = text.lines().next().unwrap_or_default();
    let row = |is_tall, icon| PopupRow {
        text: line,
        sub: line,
        is_tall,
        key: text,
        marks: (&[0, 1], &[]),
        icon,
        code: None,
        forget: is_tall,
        disabled: false,
    };
    let menu_rows = [
        row(false, RowIcon::Icon(Icon::File)),
        row(true, RowIcon::Warning(Icon::File)),
        row(false, RowIcon::None),
    ];
    let code_rows = [
        PopupRow {
            code: Some((&[], (0, 4))),
            ..row(false, RowIcon::File("a.rs"))
        },
        row(false, RowIcon::Kind('m', 0)),
    ];
    let locations = |is_wide| PopupKind::Locations {
        title: text,
        name: text,
        typed_text: "",
        counter: text,
        filters: &[(Icon::File, "", true)],
        is_wide,
    };
    let menu = PopupKind::Menu {
        is_tall: false,
        tall_rows: 1,
    };
    let area = stage.area();
    for (rows, kind) in [
        (&menu_rows[..], menu),
        (&code_rows, locations(false)),
        (&code_rows, locations(true)),
        (&code_rows, PopupKind::Completion { summary: text }),
    ] {
        let view = PopupView {
            at: (area.width as f64 / 2.0, 20.0),
            scroll_offset: 0.0,
            rows,
            selected: 0,
            kind,
        };
        stage.frame(|painter| {
            let look = (painter.style, painter.fonts);
            PopupLayout::new(look, &view, area).paint(painter, &view, None);
        });
    }
}

fn rename_preview(stage: &mut Stage, text: &str) {
    let line = text.lines().next().unwrap_or_default();
    let rows = [
        RenameRow::Group {
            title: text,
            counts: text.into(),
            check: CheckState::Mixed,
        },
        RenameRow::File {
            name: text,
            dir: text,
            count: usize::MAX,
            is_open: true,
            check: CheckState::On,
        },
        RenameRow::Place {
            line: usize::MAX - 1,
            code: (line, &[], (0, 4)),
            check: CheckState::Off,
        },
    ];
    let is_group = rows
        .iter()
        .map(|row| matches!(row, RenameRow::Group { .. }));
    let edges = rename_row_edges(stage.style, is_group);
    let preview = RenamePreview {
        title: text,
        names: (text, text),
        counter: text,
        rows: &rows,
        edges: &edges,
        selected: 1,
        scroll_offset: 0.0,
        place: (text, text),
        place_hint: text,
        diff: None,
        note: text,
        buttons: [text; 3],
        nothing_checked: false,
        focus: RenameFocus::Tree,
    };
    let area = stage.area();
    stage.frame(|painter| {
        let layout = RenamePreviewLayout::new(painter, preview.buttons, area);
        layout.paint(painter, &preview, None);
    });
}

fn request_commit(stage: &mut Stage, text: &str) {
    let row = CommitRow {
        hash: "8e04b7d",
        subject: text,
        detail: text,
    };
    let width = stage.window.0;
    stage.scrolled_frame(|painter| {
        painter.request_commit(
            (&row, (usize::MAX, usize::MAX)),
            (width, 0),
            (RowState::Selected, false),
        );
    });
}

fn request_file(stage: &mut Stage, text: &str) {
    let rows = [
        RequestPanelRow::Folder {
            path: shown_name(text.as_bytes()),
            is_open: true,
            count: text,
        },
        RequestPanelRow::File {
            name: shown_name(text.as_bytes()),
            status: GitStatus::Modified,
            lines: (usize::MAX, usize::MAX),
        },
    ];
    let width = stage.window.0;
    stage.scrolled_frame(|painter| {
        let height = request_row_heights(painter).0 as i32;
        for (row, top) in rows.iter().zip([0, height]) {
            painter.request_file(row, (width, top), (RowState::Plain, false));
        }
    });
}

fn request_filter(stage: &mut Stage, text: &str) {
    let width = stage.window.0;
    for typed in [text, ""] {
        stage.frame(|painter| painter.request_filter(width, input(typed), true));
    }
}

fn requests(stage: &mut Stage, text: &str) {
    let row = |aside| RequestRow {
        number: "!18446744073709551615",
        matched_length: 3,
        title: text,
        link: text,
        is_new: false,
        aside,
    };
    let rows = [
        row(RequestAside::Refusal(Icon::Error, text)),
        row(RequestAside::Loading(3)),
        row(RequestAside::Cached),
        RequestRow {
            is_new: true,
            ..row(RequestAside::Nothing)
        },
    ];
    let view = RequestsView {
        input: input(text),
        rows: &rows,
        selected: 0,
        group: (text, text),
        error: Some((Icon::Error, text)),
        has_connections: true,
    };
    let area = stage.area();
    stage.frame(|painter| {
        let layout = RequestsLayout::new(painter, area, 40.0, &view);
        layout.paint(painter, &view, 0.0, None);
    });
}

fn rule_menu(stage: &mut Stage, text: &str) {
    let pattern = RulePattern {
        icon: Icon::File,
        label: UiText::OpenRules,
        pattern: text.into(),
    };
    let patterns = vec![pattern; 3];
    let view = RuleMenuView {
        patterns: &patterns,
        selected: Some(1),
        is_for_project: Some(true),
    };
    let window = stage.window;
    stage.frame(|painter| {
        let item = Rect {
            left: window.0 as f32 / 2.0,
            top: window.1 as i32 - 24,
            width: 60.0,
            height: 24,
        };
        let list = LanguageListLayout::above(painter, item, 8);
        RuleMenuLayout::new(painter, list.rect, (patterns.len(), view.selected))
            .paint(painter, &view, None);
    });
}

fn scope_list(stage: &mut Stage, text: &str) {
    let rows = [
        ScopeRow::Title(text),
        ScopeRow::Directory {
            path: text,
            typed_length: 4,
            aside: text,
        },
        ScopeRow::Separator,
        ScopeRow::Mask {
            text,
            aside: text,
            is_current: true,
        },
        ScopeRow::Node {
            name: text,
            depth: 3,
            is_open: Some(true),
        },
        ScopeRow::Note(text),
    ];
    let area = stage.area();
    for footer in [
        ScopeListFooter::Directory,
        ScopeListFooter::Tree,
        ScopeListFooter::Mask,
    ] {
        let view = ScopeListView {
            rows: &rows,
            selected: Some(1),
            footer,
            top: 0.0,
        };
        stage.frame(|painter| {
            let field = Rect {
                left: 20.0,
                top: 10,
                width: area.width as f32 / 2.0,
                height: 24,
            };
            ScopeListLayout::new(painter.style, field, (&rows, footer), area)
                .paint(painter, &view, None);
        });
    }
}

fn settings(stage: &mut Stage, text: &str) {
    let own = || text.to_owned();
    let select = || SelectValue {
        text: own(),
        is_warning: true,
    };
    let rule_select = || RuleSelect {
        icon: Some(Icon::File),
        text: own(),
        is_empty: false,
    };
    let rule = |problem| {
        Control::Rule(RuleView {
            pattern: own(),
            problem,
            language: rule_select(),
            result: Some(rule_select()),
            is_movable: true,
            is_dragged: false,
            drop_line: None,
        })
    };
    let card = Card {
        name: own(),
        note: own(),
        background: 0,
        chrome: 0,
        text: 0,
        sample: Vec::new(),
        code: false,
    };
    let controls = [
        Control::Group,
        Control::Note,
        Control::Toggle(true),
        Control::LockedToggle(own()),
        Control::Select(select()),
        Control::Tile(true),
        Control::Tile(false),
        Control::Button(own()),
        Control::Stepper(own(), [true, false]),
        Control::Segments(vec![own(), own()], 0),
        Control::StatusIcon(true),
        Control::Cards(vec![card; 2], 0),
        Control::RuleSwitch(RuleSwitch {
            counts: [usize::MAX; 2],
            chosen: 0,
            has_project: true,
        }),
        Control::RuleHeads,
        rule(None),
        rule(Some(own())),
        Control::AddRow,
        Control::FilePath(own()),
    ];
    let rows = controls.map(|control| SettingRow {
        label: own(),
        caption: own(),
        control,
        action: (),
    });
    let ui = stage.style.scale.ui;
    settings_page(
        stage,
        text,
        |rect| form_extent(ui, &rows, rect),
        || Body::Rows(&rows),
    );
    for search in key_searches(text) {
        let keys = keys_view(text, search);
        settings_page(
            stage,
            text,
            |rect| keys_extent(ui, &keys, rect),
            || Body::<()>::Keys(&keys),
        );
    }
    let connections = connections_view(text);
    let extent = |rect| connections_extent(ui, &connections, rect);
    settings_page(stage, text, extent, || {
        Body::<()>::Connections(&connections)
    });
    let about = about_view(text);
    let extent = |rect| about_extent(ui, about.rows.len(), rect);
    settings_page(stage, text, extent, || Body::<()>::About(&about));
    settings_lists(stage, text, &rows);
}

/// Экран настроек с содержимым `body`, прокрученный от начала до конца: высота содержимого и
/// видимой его части - `extent`.
fn settings_page<'a, A: 'a>(
    stage: &mut Stage,
    text: &str,
    extent: impl Fn(PixelRect) -> (f32, f32),
    body: impl Fn() -> Body<'a, A>,
) {
    let area = stage.area();
    let rect = settings_area(stage.window, stage.style.scale.ui);
    let (height, page) = extent(rect);
    let mut scroll = 0.0;
    loop {
        let view = settings_view(text, scroll, body());
        stage.frame(|painter| SettingsLayout::new(area, rect).paint(painter, &view, None));
        scroll += page.max(200.0);
        if scroll >= height {
            break;
        }
    }
}

fn settings_view<'a, A>(text: &'a str, scroll: f32, body: Body<'a, A>) -> SettingsView<'a, A> {
    SettingsView {
        sections: &[UiText::Settings, UiText::OpenRules],
        section: 0,
        body,
        selected: 0,
        focus_visible: true,
        scroll,
        file: text,
        editing: None,
        font_list: None,
        languages: None,
    }
}

/// Раскрытые списки шрифтов и языков над строками `rows` и правимый шаблон правила.
fn settings_lists(stage: &mut Stage, text: &str, rows: &[SettingRow]) {
    let area = stage.area();
    let rect = settings_area(stage.window, stage.style.scale.ui);
    let font = |is_chosen| FontOption {
        family: text.into(),
        label: text.into(),
        supports_ligatures: true,
        is_chosen,
    };
    let fonts = [font(true), font(false)];
    let select = rows
        .iter()
        .position(|row| matches!(row.control, Control::Select(_)));
    let fonts = select.map(|row| FontListView {
        row,
        input: input(text),
        fonts: &fonts,
        selected: 1,
        scroll: 0.0,
    });
    let view = SettingsView {
        font_list: fonts,
        ..settings_view(text, 0.0, Body::Rows(rows))
    };
    stage.frame(|painter| SettingsLayout::new(area, rect).paint(painter, &view, None));
    // Правила стоят не с начала: содержимое прокручено к ним.
    let languages = languages(text);
    let is_rule = |row: &SettingRow| matches!(row.control, Control::Rule(_));
    for (row, _) in rows.iter().enumerate().filter(|(_, row)| is_rule(row)) {
        let scroll = form_extent(stage.style.scale.ui, &rows[..row], rect).0;
        let list = || LanguageListView {
            input: input(text),
            rows: &languages,
            selected: Some(1),
            scroll: 0.0,
            foot: LanguageListFoot::Keys,
            has_checks: true,
        };
        let edited = SettingsView {
            selected: row,
            editing: Some(input(text)),
            ..settings_view(text, scroll, Body::Rows(rows))
        };
        let with_list = |part| SettingsView {
            selected: row,
            languages: Some((row, part, list())),
            ..settings_view(text, scroll, Body::Rows(rows))
        };
        for view in [
            edited,
            with_list(RowPart::Language),
            with_list(RowPart::Result),
        ] {
            stage.frame(|painter| SettingsLayout::new(area, rect).paint(painter, &view, None));
        }
    }
}

/// Поле поиска клавиш: нажатое сочетание, ожидание нажатия, набранный текст и пустое поле.
fn key_searches(text: &str) -> [KeySearch; 4] {
    let typed = |text: &str| KeySearch::Text {
        text: text.to_owned(),
        caret: Some(0),
        selection: None,
        preedit: None,
    };

    [
        KeySearch::Press(Some(text.to_owned())),
        KeySearch::Press(None),
        typed(text),
        typed(""),
    ]
}

fn keys_view(text: &str, search: KeySearch) -> KeysView {
    let own = || text.to_owned();
    let chip = |state| KeyChipView {
        label: own(),
        state,
        tooltip: None,
    };
    let row = |problem| {
        KeyLineView::Act(KeyRow {
            name: own(),
            letters: vec![0, 2],
            is_changed: true,
            problem,
            chips: vec![chip(ChipState::Normal), chip(ChipState::Conflicting)],
        })
    };

    KeysView {
        searches_by_key_press: matches!(search, KeySearch::Press(_)),
        search,
        segments: vec![own(), own(), own()],
        segment: 1,
        can_reset: true,
        lines: vec![
            KeyLineView::Group {
                name: own(),
                context: own(),
            },
            row(None),
            row(Some(own())),
        ],
        selected: Some(1),
        empty: own(),
        popup: Some(RecordPopup {
            line: 1,
            chip: Some(0),
            name: own(),
            chips: vec![chip(ChipState::Recording)],
            focus: Some(0),
            verdict: Some(ShortcutCheckView {
                tone: CheckTone::Error,
                text: own(),
                note: own(),
            }),
            buttons: true,
            confirm: Some((own(), true)),
        }),
    }
}

fn connections_view(text: &str) -> ConnectionsView {
    let own = || text.to_owned();
    let result = || ConnectionResult {
        tone: ConnectionTone::Fails,
        text: own(),
        detail: Some(own()),
    };
    let value = || ConnectionValue {
        text: own(),
        is_placeholder: false,
    };

    ConnectionsView {
        intro: own(),
        title: own(),
        caption: own(),
        badge: Some((ConnectionTone::Works, own())),
        ssh: Some((result(), own())),
        address_label: own(),
        address: value(),
        token_label: own(),
        token: Some(TokenView {
            value: value(),
            notice: Some(TokenNotice {
                tone: ConnectionTone::Fails,
                text: own(),
                button: Some(own()),
            }),
            hint: own(),
            link: own(),
            result: result(),
        }),
        disconnect: Some(own()),
        github: GithubView {
            title: own(),
            caption: own(),
            badge: (ConnectionTone::Works, own()),
            ssh: (result(), own()),
            gh: result(),
        },
    }
}

fn about_view(text: &str) -> AboutView {
    let own = || text.to_owned();
    let row = |control| AboutRow {
        label: own(),
        caption: own(),
        control,
    };

    AboutView {
        name: "PepeCode",
        version: own(),
        logo: None,
        status: AboutStatus {
            tone: UpdateTone::Failure,
            text: own(),
            link: Some("https://example.com/a/very/long/address/of/the/release/page"),
            // Подпись кнопки живёт всю программу; тесту столько и нужно.
            button: Some(UpdateButton::primary(own().leak())),
        },
        rows: vec![
            row(AboutControl::Toggle(true)),
            row(AboutControl::Link(own())),
        ],
    }
}

fn signature(stage: &mut Stage, text: &str) {
    let view = Signature {
        label: text,
        active: Some(2..text.chars().count().min(20)),
        hint: text,
    };
    let area = stage.area();
    stage.frame(|painter| {
        let (style, fonts) = (painter.style, painter.fonts);
        let top = f64::from(100.0 * style.scale.ui);
        let rect = view.rect((area.width as f64 / 2.0, top), area, style, fonts);
        view.paint(painter.out, style, fonts, rect);
    });
}

fn status_bar(stage: &mut Stage, text: &str) {
    let part = |slot| StatusPart {
        has_dot: slot == StatusSlot::Language,
        ..StatusPart::new(slot, Phrase::ShownPath(text.into())).clickable()
    };
    let parts = [
        StatusSlot::Path,
        StatusSlot::Errors,
        StatusSlot::Warnings,
        StatusSlot::Request,
        StatusSlot::UpdateMark,
        StatusSlot::Selection,
        StatusSlot::Language,
        StatusSlot::Encoding,
        StatusSlot::TextLayout,
        StatusSlot::Viewer,
        StatusSlot::Position,
    ]
    .map(part);
    let height = stage.style.scale.size(STATUS_BAR_HEIGHT);
    let width = stage.window.0;
    for look in [WorkLook::Ring, WorkLook::Download] {
        let view = StatusBarView {
            parts: parts.iter().collect(),
            notice: Some(StatusNotice {
                text,
                tone: Tone::Error,
                is_clickable: true,
            }),
            work: Some(StatusWork {
                label: text,
                look,
                percent: Some(100),
                spinner_frame: 0,
                can_stop: true,
            }),
        };
        stage.frame(|painter| {
            painter.part(area((width, height)), |painter| {
                let layout = StatusBarLayout::new(painter, &view, (width, height));
                layout.paint(painter, &view, Some(StatusSpot::StopWork));
            });
        });
    }
}

fn svg(stage: &mut Stage, text: &str) {
    let window = stage.window;
    stage.frame(|painter| painter.svg(window, (None, Some(text)), None));
}

fn tab<'a>(name: &'a ShownName<'a>, rect: Rect, close_hovered: bool) -> Tab<'a> {
    Tab {
        name,
        rect,
        is_dirty: true,
        is_outside_project: true,
        is_untitled: false,
        tint: None,
        problem_is_error: Some(true),
        is_shown: true,
        hovered: true,
        close_hovered,
    }
}

fn tab_ghost(stage: &mut Stage, text: &str) {
    let ui = stage.style.scale.ui;
    let rect = Rect {
        left: 0.0,
        top: 0,
        width: tab_width(1000.0, ui).min(stage.window.0 as f32),
        height: stage.style.scale.size(30.0),
    };
    let name = shown_name(text.as_bytes());
    stage.scrolled_frame(|painter| painter.tab_ghost(tab(&name, rect, false)));
}

fn table(stage: &mut Stage, text: &str) {
    let line = text.lines().next().unwrap_or_default();
    let shape = TableColumns {
        separator: ';',
        widths: vec![60, 4, 60],
        continued_columns: Vec::new(),
    };
    let view = TableText {
        shape: &shape,
        lines: 3,
        line: &|_| format!("{line};1;{line}"),
        rows: 3,
        first: &|row| Some(row),
        position: (0, 0),
        top: 0.0,
    };
    let window = stage.window;
    stage.frame(|painter| painter.table(window, &view));
}

fn tabs(stage: &mut Stage, text: &str) {
    let ui = stage.style.scale.ui;
    let strip = TabStrip {
        scale: ui,
        width: stage.window.0,
        has_arrows: false,
    };
    let name = shown_name(text.as_bytes());
    let name_width = (stage.fonts).width(Face::Body, &name.text, stage.style.scale);
    let rects = tab_rects(strip, &[tab_width(name_width, ui); 3]);
    let area = stage.area();
    stage.scrolled_frame(|painter| {
        let tabs = rects.iter().map(|&(row, left, width)| {
            let rect = Rect {
                left,
                top: tab_row_top(row, ui) as i32,
                width,
                height: (28.0 * ui) as usize,
            };

            tab(&name, rect, true)
        });
        painter.tabs(area, &tabs.collect::<Vec<_>>(), true);
    });
}

fn text_box(stage: &mut Stage, text: &str) {
    let scale = stage.style.scale;
    let pad = scale.size(8.0);
    let rect = Rect {
        left: pad as f32,
        top: pad as i32,
        width: (stage.window.0 - 2 * pad) as f32,
        height: scale.size(90.0),
    };
    for typed in [text, ""] {
        stage.frame(|painter| {
            let layout = TextBoxLayout::new(painter, rect, typed);
            let state = FieldState {
                focus: true,
                hovered: false,
                is_error: false,
            };
            layout.paint(painter, input(typed), (0, text), state);
        });
    }
}

/// Кнопка у правого края: подсказке над ней тесно.
fn corner_button(stage: &Stage) -> PixelRect {
    let size = |size| stage.style.scale.size(size);

    PixelRect {
        left: stage.window.0 - size(30.0),
        top: size(10.0),
        width: size(24.0),
        height: size(24.0),
    }
}

fn tooltip(stage: &mut Stage, text: &str) {
    let places = (corner_button(stage), stage.area());
    stage.frame(|painter| {
        text_tooltip(painter.out, (painter.style, painter.fonts), text, places);
    });
}

fn title_bar(stage: &mut Stage, text: &str) {
    let marks = [MarkKind::Ahead, MarkKind::Behind, MarkKind::Merging].map(|kind| HeadingMark {
        text: text.into(),
        kind,
    });
    let request = RequestHeading {
        number: "!18446744073709551615",
        title: text,
        branches: text,
        refresh_label: text,
        refresh_mark: text,
        has_unseen_commits: true,
    };
    let bar = area((stage.window.0, title_height(stage.style.scale.ui)));
    for (marks, request, is_switching) in [
        (&marks[..], None, false),
        (&[], None, true),
        (&[], Some(request), false),
    ] {
        let heading = Heading {
            project: text,
            branch: text,
            is_switching,
            marks,
            request,
        };
        stage.frame(|painter| {
            let title_bar = TitleBar {
                heading,
                maximized: false,
                area: bar,
                style: painter.style,
                fonts: painter.fonts,
            };
            title_bar.paint(None, None, 0, painter.out);
        });
    }
}

fn toasts(stage: &mut Stage, text: &str) {
    let buttons = [Some(Icon::Merge), None].map(|icon| ToastButton {
        label: text.into(),
        icon,
    });
    let toast = |note, buttons| Toast {
        tone: Tone::Error,
        title: text,
        note,
        buttons,
    };
    let toasts = [toast(text, &buttons[..]), toast("", &buttons[..0])];
    let (width, height) = stage.window;
    stage.frame(|painter| {
        let window = (width as f32, height as f32);
        let layout = ToastsLayout::new(painter, &toasts, window);
        let place = layout.place(painter, window);
        layout.paint(painter, &toasts, (place.left, place.top), None);
    });
}

fn tooltip_card(stage: &mut Stage, text: &str) {
    let card = TooltipCard {
        icon: Icon::LogoGit,
        title: ("Подмодуль", text.into()),
        aside: "не скачан",
        lines: [CardTone::Code, CardTone::Changed]
            .map(|tone| CardLine {
                label: "Очень длинное название",
                value: text.into(),
                tone,
            })
            .into(),
        note: vec![(
            false,
            "Содержимое подмодуля лежит на сервере и ещё не скачано",
        )],
    };
    let places = (corner_button(stage), stage.area());
    stage.frame(|painter| card.draw_below(painter, places.0, places.1));
}

fn tooltip_label(stage: &mut Stage, text: &str) {
    let label = TooltipLabel {
        face: Face::Caption,
        text,
        hint: text,
    };
    let (target, window) = (corner_button(stage), stage.area());
    stage.frame(|painter| {
        let (style, fonts) = (painter.style, painter.fonts);
        label.draw_beside(painter.out, style, fonts, target, window);
    });
    stage.frame(|painter| {
        let look = (painter.style, painter.fonts);
        label.paint(
            painter.out,
            look,
            (window.width as f32 / 2.0, 20),
            window.width,
        );
    });
}

fn tree(stage: &mut Stage, text: &str) {
    let name = text.replace(['/', '\n'], "_");
    let root = PathBuf::from("/p");
    let entry = |name: &str, dir| DiskEntry {
        name: OsString::from(name),
        dir,
    };
    let mut tree = Tree::new(root.clone());
    tree.list(
        &root,
        vec![entry(&name, true), entry(&format!("{name}.rs"), false)],
    );
    let file = root.join(format!("{name}.rs"));
    let statuses = ChangedFile(&file, GitStatus::Conflict);
    let names = NameColors {
        root: &root,
        statuses: &statuses,
        colors_folders: true,
    };
    let area = stage.area();
    let edit = TreeEdit {
        at: 0,
        creates_folder: false,
        depth: 1,
        input: input(text),
        error: Some(text),
    };
    for (edit, mark) in [
        (None, NodeMark::Submodule(SubmoduleState::Shifted)),
        (Some(edit), NodeMark::LfsPointer),
    ] {
        let node_mark = |_: &Path| Some(mark);
        let marks = TreeMarks {
            shown_path: Some(&file),
            revealed_path: None,
            focused: true,
            drop: None,
            cut_paths: &[],
            node_mark: &node_mark,
        };
        let problems = [(file.clone(), true)];
        stage.scrolled_frame(|painter| {
            painter.tree(
                area,
                (&tree, 0.0, Some(names), &problems),
                edit,
                marks,
                None,
            );
        });
    }
}

fn update_card(stage: &mut Stage, text: &str) {
    let changes = [text.to_owned(), text.to_owned()];
    let (width, height) = stage.window;
    for (changes, progress, total_changes) in [
        (&changes[..], None, Some(crate::text::samples::COUNT)),
        (&[], Some(0.5), None),
    ] {
        let card = UpdateCard {
            tone: UpdateTone::News,
            title: text,
            note: text,
            changes,
            progress,
            total_changes,
            has_close: true,
            buttons: vec![UpdateButton::secondary(text), UpdateButton::primary(text)],
        };
        stage.frame(|painter| {
            let window = (width as f32, height as f32);
            let layout = UpdateCardLayout::new(painter, &card, window);
            let place = layout.place(painter, window);
            layout.paint(painter, &card, (place.left, place.top), None);
        });
    }
}

fn view_bar(stage: &mut Stage, text: &str) {
    let bar = ViewerBar {
        name: text,
        details: &[text, text],
        aside: text,
        actions: &[(BarButton::Player, Icon::Play, text)],
    };
    let window = stage.window;
    stage.frame(|painter| {
        let (bar_area, _) = painter.viewer_parts(area(window));
        painter.part(bar_area, |painter| {
            painter.view_bar((bar_area.width, bar_area.height), &bar, None);
        });
    });
}

fn view_pill(stage: &mut Stage, text: &str) {
    let width = stage.window.0;
    stage.frame(|painter| painter.view_pill(text, width));
}

fn welcome(stage: &mut Stage, text: &str) {
    let recent = vec![(PathBuf::from(text), text.to_owned()); 4];
    let area = stage.area();
    stage.frame(|painter| {
        let layout = WelcomeLayout::new(painter, area, recent.len());
        layout.paint(painter, (&recent, 1), None, None, text);
    });
}
