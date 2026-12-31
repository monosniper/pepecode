//! Части в тесных местах: надписи не выходят за край и не ложатся друг на друга, каким бы узким или
//! низким место ни было.

use super::{
    BranchForm, BranchFormFocus, BranchFormLayout, ButtonKind, CardLine, CardTone, Check,
    CommitGuard, CommitGuardButton, CommitGuardLayout, DiffHeader, DiffHeaderLayout, FindLayout,
    FindView, Focus, HistoryLayout, HistoryView, InputView, LfsButton, LfsButtonLook, LfsLayout,
    LfsView, ModalDialog, ModalFile, ModalLayout, NoFilesLayout, OutputLayout, OutputWindow,
    Painter, RowAside, Run, Toast, ToastButton, ToastsLayout, Tone, TooltipCard, UpdateButton,
    UpdateCard, UpdateCardLayout, UpdateTone,
};
use crate::{
    draw::{
        DEFAULT_STYLE, DrawList, Face, Fonts, Icon, Item, PixelRect, Rect, Signature, TooltipLabel,
        UiStyle, divider,
        label_check::{LabelFault, check_labels},
        layout::DividerState,
    },
    keys::{KeyAction, KeyName, Mods, Shortcut, ShortcutLabels},
    text::{UiText, t},
};
use pepe_core::ShownName;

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
    let heights = [60, 68, 90, 110, 130, 150, 174, 220, 260, 300, 450, 800];
    let sizes = [220, 600]
        .into_iter()
        .flat_map(|width| heights.map(|height| (width, height)));
    let texts = [view.title, view.pointer_label, "size 5"];
    fits_everywhere(sizes, &texts, |painter, size| {
        LfsLayout::new(painter, size, &view).paint(painter, &view, None);
    });
}

#[test]
fn header_of_a_comparison_fits_a_narrow_pane() {
    let header = DiffHeader {
        dir: ShownName::plain("src/очень/длинная/директория/"),
        name: ShownName::plain("сравнение.rs"),
        lines: (1200, 34),
        position: "1 / 2",
        is_split: Some(false),
        note: "правка заголовка",
        button: None,
    };
    let texts = [&header.name.text, "+1200", "-34", header.note];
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

/// Подпись функции шире окна переносится, а подпись под указателем и подсказка кнопки кончаются
/// многоточием.
#[test]
fn long_tooltips_stay_in_the_window() {
    let label = "разобрать(путь: &Path, содержимое: String, наблюдатель: &mut Watcher) -> Разбор";
    let active = label.find('с').map(|byte| label[..byte].chars().count());
    let signature = Signature {
        label,
        active: active.map(|start| start..start + 18),
        hint: "1 из 3",
    };
    let shown_text = |list: &DrawList| -> String {
        let is_letter = |ch: &char| !ch.is_whitespace();
        let texts = list.texts().into_iter();

        texts
            .flat_map(|it| it.text.chars().filter(is_letter).collect::<Vec<_>>())
            .collect()
    };
    for width in [150, 260, 500, 900] {
        let window = (width, 300);
        let (list, faults) = drawn(window, |painter| {
            let look = (painter.style, painter.fonts);
            let rect = signature.rect((200.0, 200.0), area(window), look.0, look.1);
            signature.paint(painter.out, look.0, look.1, rect);
        });
        assert!(faults.is_empty(), "{width}: {faults:?}");
        let whole: String = label.chars().filter(|ch| !ch.is_whitespace()).collect();
        assert!(shown_text(&list).starts_with(&whole), "{width}");
        let tooltip = TooltipLabel {
            face: Face::Body,
            text: LONG_NAME,
            hint: "· Ctrl+P",
        };
        for left in [0, width / 2, width - 10] {
            let (list, faults) = drawn(window, |painter| {
                let look = (painter.style, painter.fonts);
                tooltip.paint(painter.out, look, (left as f32, 20), width);
            });
            assert!(faults.is_empty(), "{width}, {left}: {faults:?}");
            assert_eq!(shown_text(&list).contains('…'), width < 900);
        }
    }
}

const LONG_NAME: &str =
    "очень_длинное_имя_файла_без_единого_пробела_которое_не_помещается_ни_в_одно_окошко.rs";
const LONG_TEXT: &str = "Файл изменён на диске, а во вкладке есть несохранённые правки: их можно \
    записать поверх или взять текст с диска вместо них.";

/// Размеры окна для окошек: от едва пригодного до просторного.
fn window_sizes() -> impl Iterator<Item = (usize, usize)> {
    let heights = [180, 240, 330, 800];

    heights
        .into_iter()
        .flat_map(|height| [130, 200, 300, 450, 800].map(|width| (width, height)))
}

#[test]
fn dialogs_fit_a_small_window() {
    let checks = [true, false].map(|is_checked| Check {
        name: LONG_NAME,
        dir: "src/очень/длинная/директория",
        is_checked,
        aside: "нет на диске",
        is_muted: false,
    });
    let file = ModalFile {
        icon: None,
        name: LONG_NAME,
        dir: "src/очень/длинная/директория",
        aside: RowAside::Lines(1200, 34),
    };
    let files = [file; 20];
    let buttons = [
        ("Не сохранять", ButtonKind::Danger),
        ("Отменить", ButtonKind::Secondary),
        ("Сохранить все отмеченные файлы", ButtonKind::Primary),
    ];
    for (checks, files) in [(&checks[..], &files[..0]), (&[], &files), (&[], &[])] {
        for (title, name, scroll_top) in [("Правки", "", 0.0), (LONG_TEXT, LONG_NAME, 40.0)] {
            let dialog = ModalDialog {
                width: 560.0,
                warning: true,
                title,
                close: true,
                name,
                text: LONG_TEXT,
                checks,
                files,
                scroll_top,
                note: LONG_TEXT,
                buttons: &buttons,
                focus: Focus::Button(2),
                shift: (0.0, 0.0),
            };
            let texts = buttons.map(|(label, _)| label);
            fits_everywhere(window_sizes(), &texts, |painter, size| {
                let look = (painter.style, painter.fonts);
                ModalLayout::new(look, &dialog, area(size)).paint(painter, &dialog, None);
            });
        }
    }
}

#[test]
fn branch_form_fits_a_small_window() {
    for (scroll_top, error, fix) in [(0.0, "", ""), (60.0, LONG_TEXT, "Заменить пробелы")]
    {
        let form = BranchForm {
            title: "Новая ветка от выбранной",
            base: Some(("От ветки", LONG_NAME, "свежая с сервера")),
            name_label: "Имя",
            input: EMPTY_INPUT,
            error,
            fix,
            check: Some(("Переключиться на неё", true)),
            note: LONG_TEXT,
            cancel: "Отменить",
            accept: "Создать",
            can_accept: true,
            focus: BranchFormFocus::Name,
            scroll_top,
        };
        fits_everywhere(
            window_sizes(),
            &["Отменить", "Создать"],
            |painter, size| {
                BranchFormLayout::new(painter, &form, area(size)).paint(painter, &form, None);
            },
        );
    }
}

#[test]
fn commit_guard_fits_a_small_window() {
    let shifts = vec![(LONG_NAME.to_owned(), "3f9a1c2 → 8e04b7d".to_owned()); 6];
    for scroll_top in [0.0, 30.0, 1000.0] {
        let guard = CommitGuard {
            title: "Сдвиг подмодуля в индексе",
            text: "В коммит попадёт сдвиг подмодулей",
            shifts: &shifts,
            rest: "и ещё 2",
            note: ("Так бывает после обновления ветки:", "8e04b7d"),
            labels: ["Отмена", "Коммит со сдвигом", "Убрать подмодули из индекса"],
            focus: CommitGuardButton::Unstage,
            scroll_top,
        };
        let texts = [guard.title, "Коммит со сдвигом"];
        fits_everywhere(window_sizes(), &texts, |painter, size| {
            let at = (12.0, size.1 as i32 - 20);
            CommitGuardLayout::new(painter, &guard, at, area(size)).paint(painter, &guard, None);
        });
    }
}

#[test]
fn output_window_fits_a_small_window() {
    let lines = vec![LONG_TEXT.to_owned(); 40];
    let buttons = ["Повторить без проверки".to_owned(), "Закрыть".to_owned()];
    let window = OutputWindow {
        title: LONG_TEXT,
        detail: "код 128",
        lines: &lines,
        first_line: 3,
        note: LONG_TEXT,
        buttons: &buttons,
        focus: Some(0),
    };
    fits_everywhere(
        window_sizes(),
        &["Закрыть", "код 128"],
        |painter, size| {
            let layout = OutputLayout::new(painter, &window, (size.0 as f32, size.1 as f32));
            let place = layout.place(painter, size.1 as f32);
            layout.paint(painter, &window, place, None);
        },
    );
}

/// Уведомления, плашка обновления и карточка подсказки одной ширины, а тексты в них длинные.
#[test]
fn cards_hold_long_texts() {
    let size = (420, 700);
    let toast_buttons = ["Слить и отправить", LONG_TEXT].map(|label| ToastButton {
        label: label.into(),
        icon: Some(Icon::Merge),
    });
    let toast = Toast {
        tone: Tone::Error,
        title: LONG_NAME,
        note: LONG_TEXT,
        buttons: &toast_buttons,
    };
    let changes = [LONG_TEXT.to_owned(), LONG_NAME.to_owned()];
    let update = UpdateCard {
        tone: UpdateTone::News,
        title: LONG_TEXT,
        note: LONG_NAME,
        changes: &changes,
        progress: Some(0.5),
        total_changes: Some(1_000_000),
        has_close: true,
        buttons: vec![
            UpdateButton::secondary(LONG_NAME),
            UpdateButton::primary("Да"),
        ],
    };
    let card = TooltipCard {
        icon: Icon::LogoGit,
        title: ("Подмодуль", LONG_NAME.into()),
        aside: "не скачан",
        lines: vec![CardLine {
            label: "Очень длинное название",
            value: LONG_NAME.into(),
            tone: CardTone::Code,
        }],
        note: vec![(false, LONG_TEXT)],
    };
    for draw in [
        &(|painter: &mut Painter| {
            let toasts = [toast.clone(), toast.clone()];
            let layout = ToastsLayout::new(painter, &toasts, (430.0, 700.0));
            layout.paint(painter, &toasts, (10, 10), None);
        }) as &dyn Fn(&mut Painter),
        &|painter| {
            let layout = UpdateCardLayout::new(painter, &update, (440.0, 700.0));
            layout.paint(painter, &update, (10, 10), None);
        },
        &|painter| card.draw_below(painter, area((200, 20)), area(size)),
    ] {
        let (list, faults) = drawn(size, draw);
        assert_eq!(faults, []);
        assert!(list.texts().len() > 3);
    }
}
