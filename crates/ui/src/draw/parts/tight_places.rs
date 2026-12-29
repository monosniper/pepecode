//! Части в тесных местах: надписи не выходят за край и не ложатся друг на друга, каким бы узким или
//! низким место ни было.

use super::{
    DiffHeader, DiffHeaderLayout, FindLayout, FindView, HistoryLayout, HistoryView, InputView,
    LfsButton, LfsButtonLook, LfsLayout, LfsView, NoFilesLayout, Painter, Run,
};
use crate::{
    draw::{
        DEFAULT_STYLE, DrawList, Face, Fonts, Icon, Item, PixelRect, Rect, TooltipLabel, UiStyle,
        divider,
        label_check::{LabelFault, check_labels},
        layout::DividerState,
    },
    keys::{KeyAction, KeyName, Mods, Shortcut, ShortcutLabels},
    text::{UiText, t},
};

/// Размеры места: от одного пикселя до просторного.
const LENGTHS: [usize; 9] = [1, 20, 60, 90, 130, 200, 300, 450, 800];

const EMPTY_INPUT: InputView = InputView {
    text: "",
    caret: None,
    selection: None,
    preedit: None,
};

fn area((width, height): (usize, usize)) -> PixelRect {
    PixelRect {
        left: 0,
        top: 0,
        width,
        height,
    }
}

/// Рисует через `draw` в части размера `size` окна того же размера. Возвращает нарисованное и отказы
/// проверки кадра.
fn drawn(size: (usize, usize), draw: impl FnOnce(&mut Painter)) -> (DrawList, Vec<LabelFault>) {
    let (mut out, fonts) = (DrawList::default(), Fonts::new());
    let style = UiStyle {
        keys: ShortcutLabels::new(
            [KeyAction::ListAccept, KeyAction::FindProject]
                .map(|action| (action, Shortcut::new(Mods::CTRL, KeyName::Enter))),
        ),
        ..DEFAULT_STYLE.clone()
    };
    let mut painter = Painter {
        out: &mut out,
        style: &style,
        fonts: &fonts,
    };
    painter.part(area(size), draw);
    let faults = check_labels([&out], size);

    (out, faults)
}

/// Рисует часть во всех размерах `sizes`: отказов нет, а в последнем, просторном, видны все `texts`.
fn fits_everywhere(
    sizes: impl IntoIterator<Item = (usize, usize)>,
    texts: &[&str],
    draw: impl Fn(&mut Painter, (usize, usize)),
) {
    let mut last_list = DrawList::default();
    for size in sizes {
        let (list, faults) = drawn(size, |painter| draw(painter, size));
        assert!(faults.is_empty(), "{size:?}: {faults:?}");
        last_list = list;
    }
    let shown: Vec<&str> = last_list.texts().iter().map(|text| text.text).collect();
    for text in texts {
        assert!(shown.contains(text), "{text:?} нет среди {shown:?}");
    }
}

#[test]
fn empty_editor_fits_a_small_pane() {
    let sizes = LENGTHS
        .iter()
        .flat_map(|&width| LENGTHS.map(|height| (width, height)));
    let texts = [UiText::NoOpenFiles, UiText::FindFile].map(t);
    fits_everywhere(sizes, &texts, |painter, size| {
        NoFilesLayout::new(painter, area(size)).paint(painter, None, None);
    });
}

#[test]
fn stub_of_an_lfs_file_fits_a_low_pane() {
    let pointer = "version https://git-lfs.github.com/spec/v1\nsize 5";
    let command: [Run; 1] = [(Face::Mono, "git lfs pull --include a.png")];
    let buttons = [(LfsButton::Download, LfsButtonLook::Primary, "Скачать")];
    let view = LfsView {
        icon: Icon::Image,
        title: "Файл LFS не скачан",
        detail: "на диске указатель",
        percent: None,
        buttons: &buttons,
        command: &command,
        pointer_label: "Указатель на диске",
        pointer,
    };
    let sizes = [220, 260, 300, 450, 800].map(|height| (600, height));
    let texts = [view.title, view.pointer_label, "size 5"];
    fits_everywhere(sizes, &texts, |painter, size| {
        LfsLayout::new(painter, size, &view).paint(painter, &view, None);
    });
}

#[test]
fn header_of_a_comparison_fits_a_narrow_pane() {
    let header = DiffHeader {
        dir: "src/очень/длинная/директория/",
        name: "сравнение.rs",
        lines: (1200, 34),
        position: "1 / 2",
        is_split: Some(false),
        note: "правка заголовка",
        button: None,
    };
    let texts = [header.name, "+1200", "-34", header.note];
    let sizes = LENGTHS[4..].iter().chain(&[1200]).map(|&width| (width, 36));
    fits_everywhere(sizes, &texts, |painter, size| {
        let layout = DiffHeaderLayout::new(painter, &header, size.0 as f32);
        layout.paint(painter, &header, (size.0 as f32, None));
    });
}

#[test]
fn lines_of_a_list_window_fit_its_width() {
    let sizes = LENGTHS[1..].iter().map(|&width| (width, 100));
    let keys = [
        (KeyAction::ListAccept, "открыть"),
        (KeyAction::FindProject, "в проекте"),
    ];
    let texts = [
        "Поиск по проекту",
        "открыть",
        "в проекте",
        "1 из 25",
        "ничего не найдено",
    ];
    fits_everywhere(sizes, &texts, |painter, (width, _)| {
        let edges = (0.0, width as f32);
        let title = (Face::Title, "Поиск по проекту", KeyAction::FindProject);
        painter.window_title(title, (edges, 0, 30), 8.0);
        let list = PixelRect {
            left: 0,
            top: 30,
            width,
            height: 34,
        };
        painter.viewport(list, |painter| {
            painter.list_empty((edges, 0, 30), "ничего не найдено")
        });
        let foot = Rect {
            left: 0.0,
            top: 64,
            width: width as f32,
            height: 30,
        };
        painter.list_foot(foot, &keys, "1 из 25");
    });
}

#[test]
fn error_of_a_search_fits_a_narrow_pane() {
    let view = FindView {
        input: EMPTY_INPUT,
        replace: Some(EMPTY_INPUT),
        on_replace: false,
        focus: true,
        switches: [false; 3],
        counter: None,
        bad: Some("знак 3: ошибка в выражении"),
    };
    let sizes = LENGTHS[3..].iter().map(|&width| (width, 100));
    fits_everywhere(
        sizes,
        &["знак 3: ошибка в выражении"],
        |painter, size| {
            FindLayout::new(painter, &view, area(size)).paint(painter, &view, None);
        },
    );
}

#[test]
fn history_fits_a_small_pane() {
    let view = HistoryView {
        title: "История",
        counter: "2",
        input: EMPTY_INPUT,
        is_of_lines: false,
        has_lines: true,
        note: "",
        footer: "все ветки",
    };
    let texts = [UiText::WholeFile, UiText::SelectedLines, UiText::FindCommit].map(t);
    let sizes = (LENGTHS[2..].iter())
        .flat_map(|&height| LENGTHS[3..].iter().map(move |&width| (width, height)));
    fits_everywhere(sizes, &texts, |painter, size| {
        let layout = HistoryLayout::new(painter, size);
        layout.paint(painter, &view, std::iter::empty(), (0, None));
    });
}

/// Подсказка размера у границы, которую дотянули до правого края, отступает от него.
#[test]
fn size_of_a_dragged_divider_stays_in_the_window() {
    let window = (400, 100);
    for left in [0, 200, 390] {
        let gap = PixelRect {
            left,
            width: 6,
            ..area(window)
        };
        let (list, faults) = drawn(window, |painter| {
            let label = TooltipLabel {
                face: Face::Mono,
                text: "320 px",
                hint: "двойной щелчок - поровну",
            };
            let look = (painter.style, painter.fonts);
            divider(
                painter.out,
                look,
                (gap, window.0),
                DividerState::Drag,
                Some(label),
            );
        });
        assert!(faults.is_empty(), "{left}: {faults:?}");
        let has_surface = |item: &Item| matches!(item, Item::Text(_));
        assert_eq!(
            list.items().iter().filter(|item| has_surface(item)).count(),
            2
        );
    }
}
