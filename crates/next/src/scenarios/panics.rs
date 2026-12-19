//! Паника в любом месте любого вызова кода компонента.

use pepe_core::Cursor;
use pepe_lib::config::settings::Check;

use super::{
    completion,
    harness::{CLOSE, Harness, both, owners},
    probes::{Has, Note, WitnessMsg},
    talk,
};
use crate::{
    config::{msg::ConfigMsg, view::Language},
    exec::{
        At, Part,
        fuse::{self, Bomb},
        input::Button,
        view::{AreaId, Point},
    },
    layout::{msg::LayoutMsg, view::PROMPT},
    need::msg::NeedMsg,
    search::view::Prompt,
    servers::msg::Kind,
    status::msg::StatusMsg,
    texts::{
        msg::TextsMsg,
        view::{Caret, Text, Viewport},
    },
};

const FILES: &[(&str, &str)] = &[("a.rs", "alpha\n"), ("b.rs", "beta\n"), ("c.rs", "gamma\n")];

/// Опубликованное согласовано с текстом, правка и отмена работают.
fn sane(h: &mut Harness, text: &str) {
    let path = h.path("a.rs");
    assert_eq!(h.text("a.rs"), text);
    let line = h.see::<Caret>(&path).unwrap().cursor.line;
    assert!(line < h.see::<Text>(&path).unwrap().snapshot.line_count());
    assert!(!h.see::<Viewport>(&path).unwrap().rows.is_empty());
    assert_eq!(h.focus(), h.text_area("a.rs"));
    // Щелчок кончает набор: отмена снимает только следующую букву.
    h.click(&h.text_area("a.rs"), 0, 0);
    h.key("z");
    assert_ne!(h.text("a.rs"), text);
    h.key("Ctrl+Z");
    assert_eq!(h.text("a.rs"), text);
    let area = h.text_area("a.rs");
    assert_eq!(h.rows(&area)[0].1, text.lines().next().unwrap());
}

/// Что делает сценарий: сначала без бомбы, затем с ней.
pub type Way = (fn(&mut Harness), fn(&mut Harness));

fn nothing(_: &mut Harness) {}

fn text(h: &mut Harness) {
    h.open("a.rs", false);
}

fn edited(h: &mut Harness) {
    text(h);
    h.key("x");
}

fn letter(h: &mut Harness) {
    h.key("x");
    h.settle();
}

/// Своя проверка файлов `.rs`, показан `a.rs`.
fn checking(h: &mut Harness) {
    h.configure(|settings| {
        settings.checks.push(Check {
            name: "lint".into(),
            command: "true".into(),
            extensions: vec!["rs".into()],
            enabled: true,
        });
    });
    text(h);
}

/// Набор затих.
fn quiet(h: &mut Harness) {
    letter(h);
    h.wait(1000);
}

fn fixing(h: &mut Harness) {
    h.key("Alt+Enter");
    h.settle();
}

fn opening(h: &mut Harness) {
    h.ask_open("a.rs", false);
    h.settle();
}

fn frame(h: &mut Harness) {
    for x in [5.0, 400.0] {
        h.exec.pointer(Point {
            x,
            y: super::harness::HEAD,
        });
    }
}

fn resize(h: &mut Harness) {
    h.resize(600.0, 300.0);
}

fn search(h: &mut Harness) {
    for key in ["Ctrl+F", "a", "Backspace", "F3", "Ctrl+Shift+N", "b"] {
        h.key(key);
        h.work();
    }
    h.key("Esc");
    grep(h);
    h.key("Esc");
}

fn grep(h: &mut Harness) {
    h.grep("beta");
    h.work();
}

fn line(h: &mut Harness) {
    text(h);
    h.key("Ctrl+F");
}

/// Указатель над строкой ввода под рамкой.
fn over_line(h: &mut Harness) {
    h.exec.pointer(Point { x: 400.0, y: 106.0 });
}

fn quitting(h: &mut Harness) {
    for key in [CLOSE, "Right", "Left", "Esc"] {
        h.act(key);
    }
}

fn quitting_after_save(h: &mut Harness) {
    for key in ["Ctrl+S", CLOSE, "Down"] {
        h.act(key);
    }
}

fn asked(h: &mut Harness) {
    edited(h);
    h.quit();
}

/// Указатель над окошком посреди окна.
fn over_window(h: &mut Harness) {
    h.exec.pointer(Point { x: 400.0, y: 201.0 });
}

fn saving(h: &mut Harness) {
    h.key("Ctrl+S");
    h.settle();
}

fn foreign(h: &mut Harness) {
    h.change_on_disk("a.rs", "с диска\n");
}

fn held(h: &mut Harness) {
    edited(h);
    foreign(h);
}

fn enter(h: &mut Harness) {
    h.key("Enter");
    h.settle();
}

fn pointing(h: &mut Harness) {
    h.point("a.rs", 0, 0);
    h.settle();
}

/// Ctrl+B: определения нет - подсказка у курсора.
fn told(h: &mut Harness) {
    h.key("Ctrl+B");
    h.settle();
}

/// Подсказка о переходе погасла сроком.
fn told_out(h: &mut Harness) {
    told(h);
    h.wait(2000);
}

fn hinted(h: &mut Harness) {
    text(h);
    pointing(h);
}

/// Указатель ушёл со слова на подсказку под ним.
fn over_tip(h: &mut Harness) {
    let at = h.at(&h.text_area("a.rs"), 0, 0);
    h.exec.pointer(Point {
        y: at.y + super::harness::LINE,
        ..at
    });
    h.settle();
}

fn pause(h: &mut Harness) {
    h.wait(300);
    h.settle();
}

fn language(h: &mut Harness) {
    for _ in 0..2 {
        h.exec.send(ConfigMsg::Flip(Language::Rust));
        h.settle();
    }
}

/// `Disk` сброшен: полная сверка ждёт своего срока.
fn fallen_disk(h: &mut Harness) {
    text(h);
    h.panic_at(Part::Disk, At::On, 0);
    h.key("Down");
    h.assert_fell();
}

fn other_project(h: &mut Harness) {
    let root = h.path("другой");
    std::fs::create_dir_all(&root).unwrap();
    h.exec.project(root);
}

/// Проект стал репозиторием, редактор ещё не знает.
fn unborn(h: &mut Harness) {
    text(h);
    for arguments in [
        &["init", "-q", "-b", "trunk"][..],
        &["add", "-A"],
        &["commit", "-qm", "н"],
    ] {
        super::vcs::git(h, arguments);
    }
}

/// Окно получило фокус: git проекта найден.
fn found(h: &mut Harness) {
    h.focus_window(true);
    h.settle();
}

fn repo(h: &mut Harness) {
    unborn(h);
    found(h);
}

fn two_sides(h: &mut Harness) {
    h.open("a.rs", false);
    h.open("b.rs", true);
}

fn other_side(h: &mut Harness) {
    h.click(&h.text_area("a.rs"), 0, 0);
}

fn hiding(h: &mut Harness) {
    for msg in [LayoutMsg::FlipPanel, LayoutMsg::ShowPanel] {
        h.exec.send(msg);
    }
}

fn back(h: &mut Harness) {
    for key in ["Alt+Left", "Alt+Right"] {
        h.key(key);
    }
}

/// Вкладку правой панели несут в левую и отпускают.
fn dragging(h: &mut Harness) {
    other_side(h);
    let (from, to) = (h.tab("b.rs"), h.tab("a.rs"));
    h.exec.press(from, Button::Left);
    h.exec.pointer(to);
    h.exec.release(to, Button::Left);
}

fn dragged(h: &mut Harness) {
    two_sides(h);
    dragging(h);
}

fn closing(h: &mut Harness) {
    for key in ["Ctrl+W", "Enter"] {
        h.key(key);
        h.settle();
    }
}

/// Вкладка закрыта без сохранения.
fn dropping(h: &mut Harness) {
    for key in ["Ctrl+W", "Right", "Enter"] {
        h.key(key);
    }
    h.settle();
}

/// Отказ записи сказан, знак горит.
fn failing(h: &mut Harness) {
    edited(h);
    h.no_writes(true);
    h.key("Ctrl+S");
    h.settle();
    h.no_writes(false);
    h.exec.send(StatusMsg::Show("сказано".into()));
}

fn speaking(h: &mut Harness) {
    h.exec.send(StatusMsg::Fail("отказ".into()));
}

/// Указатель и нажатие в строке статуса.
fn over_status(h: &mut Harness) {
    let at = Point {
        x: 20.0,
        y: super::harness::HEIGHT - 10.0,
    };
    h.exec.pointer(at);
    h.press(at, Button::Left);
}

/// Окружение проверено снова: нет одной программы.
fn recheck(h: &mut Harness) {
    h.absent(&["ffmpeg"]);
    h.exec.send(NeedMsg::Recheck);
    h.settle();
}

/// Клавиши - дереву и обратно.
fn to_tree(h: &mut Harness) {
    for key in ["Alt+1", "Down", "Esc"] {
        h.key(key);
    }
    h.settle();
}

/// Открытый `b.rs` переименован полем в дереве.
fn renaming(h: &mut Harness) {
    h.key("Alt+1");
    let at = h.row("b.rs");
    h.exec.pointer(at);
    h.exec.press(at, Button::Right);
    for key in ["Esc", "Shift+F6", "d", "Enter"] {
        h.key(key);
        h.settle();
    }
}

/// Поле имени открыто, указатель над ним.
fn naming(h: &mut Harness) {
    h.key("Alt+1");
    let at = h.row("b.rs");
    h.exec.pointer(at);
    h.exec.press(at, Button::Right);
    for key in ["Esc", "Shift+F6"] {
        h.key(key);
    }
    h.press(at, Button::Left);
}

fn folder(h: &mut Harness) {
    text(h);
    std::fs::create_dir_all(h.path("папка")).unwrap();
    h.watched(&["папка"]);
    h.settle();
}

/// Файл держат над свёрнутой папкой, затем кладут в неё.
fn carrying(h: &mut Harness) {
    let to = h.row("папка");
    h.exec.press(h.row("c.rs"), Button::Left);
    h.exec.pointer(to);
    h.wait(700);
    h.settle();
    h.exec.release(to, Button::Left);
    h.settle();
}

/// Открыта картинка.
fn picture(h: &mut Harness) {
    std::fs::write(h.path("a.png"), super::viewers::PNG).unwrap();
    h.open("a.png", false);
    h.settle();
}

/// Открыто видео: кадр даёт подложный ffmpeg.
fn video(h: &mut Harness) {
    std::fs::write(h.path("clip.mp4"), "кадр").unwrap();
    h.open("clip.mp4", false);
    h.settle();
}

/// Открыт Markdown с разобранным предпросмотром.
fn markdown(h: &mut Harness) {
    std::fs::write(h.path("a.md"), "# Заголовок\n\nтекст\n").unwrap();
    h.open("a.md", false);
    h.settle();
}

/// Нажатие в текст предпросмотра.
fn into_preview(h: &mut Harness) {
    let area = crate::preview::view::preview_area(h.path("a.md"));
    let at = h.label(&area, "Заголовок");
    h.press(at, Button::Left);
    h.settle();
}

/// Сценарий, который доводит до вызова, либо причина, по которой его не бывает.
fn way(part: Part, at: At) -> Result<Way, &'static str> {
    const NO_AREA: &str = "областей нет";
    const NO_DEADLINE: &str = "своего срока нет";
    const NO_WATCH: &str = "ни за чем не следит";

    Ok(match (part, at) {
        // Событие рассылается всем, срок спрашивают у всех.
        (_, At::On) => (edited, saving),
        (_, At::Due) => (text, letter),

        (Part::Layout, At::Handle) => (text, hiding),
        (Part::Files | Part::FileOps, At::Handle | At::Input) => (two_sides, renaming),
        (Part::FileOps, At::View | At::Paint) => (two_sides, renaming),
        (Part::FileOps, At::Under) => (text, naming),
        (Part::Files, At::Under) => (two_sides, renaming),
        (Part::Files, At::Changed | At::View | At::Paint) => (text, to_tree),
        (Part::Files, At::Deadline) => (folder, carrying),
        (Part::History, At::Handle) => (two_sides, back),
        (Part::Config, At::Handle) => (text, language),
        (Part::Panes | Part::Texts, At::Handle) => (nothing, opening),
        (Part::Disk, At::Handle) => (edited, saving),
        (Part::Parse, At::Handle) => (text, letter),
        (Part::Need, At::Handle) => (nothing, recheck),
        (Part::Servers | Part::Hints, At::Handle) => (edited, pointing),
        (Part::Search, At::Handle) => (text, search),
        (Part::Popup, At::Handle) => (edited, quitting),
        (Part::Completion, At::Handle | At::View | At::Paint) => {
            (completion::served, completion::typed)
        }
        (Part::Completion, At::Changed) => (completion::offered, |h| h.key("b")),
        (Part::Completion, At::Input) => (completion::offered, |h| h.key("Down")),
        (Part::Completion, At::Under) => (completion::offered, completion::over_list),
        (Part::Guard, At::Handle) => (edited, closing),
        (Part::Status, At::Handle) => (failing, speaking),
        (Part::Viewers, At::Handle | At::Changed | At::View) => (nothing, video),
        (Part::Viewers, At::Input | At::Paint) => (picture, |h| h.key("Equal")),
        (Part::Viewers, At::Under) => (picture, |h| {
            h.exec.pointer(Point { x: 300.0, y: 200.0 });
            h.settle();
        }),
        (Part::Preview, At::Handle) => (markdown, |h| h.key("Ctrl+Shift+V")),
        (Part::Preview, At::Changed | At::View | At::Paint) => (markdown, letter),
        (Part::Preview, At::Input) => (markdown, into_preview),
        (Part::Preview, At::Under) => (markdown, |h| {
            let area = crate::preview::view::preview_area(h.path("a.md"));
            let at = h.label(&area, "текст");
            h.exec.pointer(at);
            h.settle();
        }),
        (Part::Viewers, At::Deadline) => {
            return Err("срок кадра и доезда - только кадры, доставки у него нет");
        }
        (Part::Vcs, At::Handle | At::View | At::Subscribed) => (unborn, found),
        (Part::Vcs, At::Changed) => (nothing, opening),
        (Part::Vcs, At::Deadline) => (repo, |h| {
            h.focus_window(false);
            h.focus_window(true);
            h.wait(400);
        }),
        (Part::Vcs, At::Paint) => (repo, |h| {
            h.open("a.rs", false);
            h.key("Ctrl+Alt+A");
            h.settle();
        }),
        (Part::Vcs, At::Input | At::Under) => return Err("колонка авторов ввода не берёт"),
        (Part::Diag, At::Handle) => (text, fixing),
        (Part::Nav, At::Handle) => (text, told),
        (Part::Nav, At::Changed) => (nothing, opening),
        (Part::Nav, At::Input | At::Under) => {
            return Err("подсказка о переходе указателя не берёт");
        }
        (Part::Nav, At::Deadline) => (text, told_out),
        (Part::Nav, At::View | At::Paint) => (text, told),
        (Part::Talk, At::Handle) => (text, talk::ask),
        (Part::Talk, At::Changed) => (talk::chatting, |h| h.key("Ctrl+W")),
        (Part::Talk, At::Input) => (talk_line, |h| h.type_in("да")),
        (Part::Talk, At::View | At::Paint) => (text, talk::ask),
        (Part::Talk, At::Under) => (talk_line, over_talk),
        (Part::Talk, At::Subscribed) => (text, |h| talk::tell(h, "да")),

        (Part::Layout | Part::FileOps, At::Changed) => return Err(NO_WATCH),
        (Part::Guard, At::Changed) => (edited, closing),
        (Part::Search, At::Changed) => (text, search),
        (
            Part::Config
            | Part::Panes
            | Part::Texts
            | Part::Need
            | Part::Servers
            | Part::Parse
            | Part::Status
            | Part::Diag,
            At::Changed,
        ) => (nothing, opening),
        (Part::Disk, At::Changed) => (held, dropping),
        (Part::History, At::Changed) => (two_sides, other_project),
        (Part::Hints, At::Changed) => (hinted, letter),
        (Part::Popup, At::Changed) => (edited, foreign),

        (
            Part::Config
            | Part::Need
            | Part::Servers
            | Part::Guard
            | Part::Parse
            | Part::History
            | Part::Diag,
            At::Input,
        ) => {
            return Err(NO_AREA);
        }
        (Part::Layout, At::Input) => (text, frame),
        (Part::Status, At::Input | At::Under) => (failing, over_status),
        (Part::Status, At::View | At::Paint) => (failing, speaking),
        (Part::Panes, At::Input) => (two_sides, dragging),
        (Part::Texts, At::Input) => (text, letter),
        (Part::Disk, At::Input) => (held, enter),
        (Part::Hints, At::Input) => (hinted, over_tip),
        (Part::Search, At::Input) => (text, search),
        (Part::Popup, At::Input) => (edited, quitting),

        (Part::Disk, At::Deadline) => (fallen_disk, pause),
        (Part::Session, At::Deadline) => (text, |h| {
            h.key("x");
            h.wait(2100);
        }),
        (Part::Servers, At::Deadline) => (edited, pause),
        (Part::Diag, At::Deadline) => (checking, quiet),
        (Part::Search, At::Deadline) => (text, grep),
        (Part::Panes, At::Deadline) => (dragged, |h| h.wait(1000)),
        (Part::Texts, At::Deadline) => {
            return Err("срок доезда - только кадры: он всегда впереди, доставки у него нет");
        }
        (Part::Status, At::Deadline) => {
            return Err("срок - только кадр знака, доставлять ему нечего");
        }
        (_, At::Deadline) => return Err(NO_DEADLINE),

        (Part::History, At::View) => return Err("видов нет"),
        (Part::Guard, At::View) => (edited, quitting_after_save),
        (Part::Config, At::View) => (text, language),
        (Part::Layout, At::View) => (text, resize),
        (Part::Panes | Part::Texts | Part::Servers | Part::Parse | Part::Diag, At::View) => {
            (nothing, opening)
        }
        (Part::Disk, At::View) => (edited, foreign),
        (Part::Need, At::View) => (nothing, recheck),
        (Part::Hints, At::View) => (text, pointing),
        (Part::Search, At::View) => (text, search),
        (Part::Popup, At::View) => (edited, quitting),

        (
            Part::Config
            | Part::Disk
            | Part::Need
            | Part::Servers
            | Part::Guard
            | Part::Parse
            | Part::History
            | Part::Diag,
            At::Under | At::Paint,
        ) => {
            return Err(NO_AREA);
        }
        (Part::Layout, At::Under) => (text, frame),
        (Part::Panes, At::Under) => (nothing, |h| {
            h.exec.pointer(Point { x: 300.0, y: 200.0 });
            h.settle();
        }),
        (Part::Texts, At::Under) => (text, pointing),
        (Part::Hints, At::Under) => (hinted, over_tip),
        (Part::Search, At::Under) => (line, over_line),
        (Part::Popup, At::Under) => (asked, over_window),
        (Part::Layout | Part::Panes | Part::Texts, At::Paint) => (text, letter),
        (Part::Hints, At::Paint) => (text, pointing),
        (Part::Search, At::Paint) => (text, search),
        (Part::Popup, At::Paint) => (edited, quitting),
        (Part::Disk, At::Subscribed) => (text, other_project),
        (Part::Servers, At::Subscribed) => (nothing, opening),
        (_, At::Subscribed) => return Err("подписок нет"),
        (Part::Session, At::Handle) => (text, |h| {
            let root = h.path("другой");
            std::fs::create_dir_all(&root).unwrap();
            h.exec.send(crate::session::msg::SessionMsg::Open(root));
            h.settle();
        }),
        (Part::Session, At::Changed) => (two_sides, other_project),
        (Part::Session, At::Input | At::Under | At::Paint) => {
            return Err("область - стартовый экран без проекта: его паники - в session.rs");
        }
        (Part::Session, At::View) => (text, |h| {
            h.key("End");
            h.close("a.rs");
            h.settle();
        }),
        (Part::Setup, At::Handle) => (text, settings),
        (Part::Setup, At::Changed) => (settings, |h| {
            h.resize(700.0, 380.0);
            h.settle();
        }),
        (Part::Setup, At::Input) => (settings, |h| {
            h.key("Down");
            h.settle();
        }),
        (Part::Setup, At::View) => (settings, |h| {
            h.key("Tab");
            h.settle();
        }),
        (Part::Setup, At::Under) => (settings, |h| {
            h.exec.pointer(Point { x: 300.0, y: 200.0 });
            h.settle();
        }),
        (Part::Setup, At::Paint) => (settings, |h| {
            h.key("Down");
            h.settle();
        }),
        (Part::Echo | Part::Witness, _) => return Err("пробный"),
    })
}

/// Экран настроек над текстом.
fn settings(h: &mut Harness) {
    text(h);
    h.key("Ctrl+Comma");
    h.settle();
}

fn talk_line(h: &mut Harness) {
    text(h);
    talk::ask(h);
}

fn over_talk(h: &mut Harness) {
    h.exec.pointer(Point {
        x: 300.0,
        y: super::harness::HEIGHT - 10.0,
    });
    h.settle();
}

/// Редактор цел: правда одна у всех, файл открывается, клавиши доходят до текста.
pub(super) fn whole(h: &mut Harness, name: &str) {
    h.settle();
    h.wait(20_000);
    h.check();
    assert!(!h.exec.closed(), "{name}");
    for _ in 0..3 {
        h.key("Esc");
    }
    if h.questions() > 0 {
        h.open("a.rs", false);
        h.key("Enter");
        h.settle();
        assert_eq!(h.questions(), 0, "{name}");
    }
    h.open("a.rs", false);
    h.click(&h.text_area("a.rs"), 0, 0);
    assert_eq!(h.focus(), h.text_area("a.rs"), "{name}");
    let before = h.text("a.rs");
    h.key("z");
    assert_eq!(h.text("a.rs"), format!("z{before}"), "{name}");
    h.key("Ctrl+Z");
    assert_eq!(h.text("a.rs"), before, "{name}");
    h.check();
}

/// Паника в каждой точке каждого вызова `at`, до которого доводит `way`; сколько их случилось.
pub fn sweep(part: Part, at: At, way: Way, after: impl Fn(&mut Harness, &str)) -> usize {
    sweep_in(FILES, (part, at), way, after)
}

/// То же в проекте из файлов `files`.
pub fn sweep_in(
    files: &[(&str, &str)],
    (part, at): (Part, At),
    (setup, act): Way,
    after: impl Fn(&mut Harness, &str),
) -> usize {
    let mut fell = 0;
    for reversed in [false, true] {
        for call in 0.. {
            let mut step = 0;
            loop {
                pepe_core::local_revisions(1);
                let mut h = Harness::new(files, reversed);
                setup(&mut h);
                let times = 1;
                fuse::arm(Some(Bomb {
                    part,
                    at,
                    call,
                    step,
                    times,
                }));
                act(&mut h);
                if fuse::armed().is_some() {
                    fuse::arm(None);
                    break;
                }
                after(
                    &mut h,
                    &format!("{part:?}.{at:?} вызов {call} точка {step}"),
                );
                (fell, step) = (fell + 1, step + 1);
            }
            if step == 0 {
                break;
            }
        }
    }

    fell
}

fn every_owner_survives(at: At) {
    for part in owners() {
        match way(part, at) {
            Ok(way) => {
                let fell = sweep(part, at, way, whole);
                println!("{part:?}.{at:?}: {fell}");
                assert!(fell > 0, "{part:?}.{at:?}: паника не случилась");
            }
            Err(why) => {
                for other in owners() {
                    let Ok((setup, act)) = way(other, at) else {
                        continue;
                    };
                    let mut h = Harness::new(FILES, false);
                    setup(&mut h);
                    h.panic_at(part, at, 0);
                    act(&mut h);
                    assert!(
                        fuse::armed().is_some(),
                        "{part:?}.{at:?} бывает, а сказано: {why}"
                    );
                    fuse::arm(None);
                }
            }
        }
    }
}

macro_rules! every_call {
    ($($name:ident: $at:ident),+ $(,)?) => {
        $(#[test]
        fn $name() {
            every_owner_survives(At::$at);
        })+

        #[test]
        fn every_call_is_swept() {
            assert_eq!([$(At::$at),+], At::ALL);
        }
    };
}

every_call! {
    every_owner_survives_a_panic_in_handle: Handle,
    every_owner_survives_a_panic_in_on: On,
    every_owner_survives_a_panic_in_changed: Changed,
    every_owner_survives_a_panic_in_input: Input,
    every_owner_survives_a_panic_in_deadline: Deadline,
    every_owner_survives_a_panic_in_view: View,
    every_owner_survives_a_panic_in_under: Under,
    every_owner_survives_a_panic_in_paint: Paint,
    every_owner_survives_a_panic_in_next_deadline: Due,
    every_owner_survives_a_panic_before_the_sub_is_kept: Subscribed,
}

#[test]
fn texts_keep_the_edit_made_before_the_panic() {
    let fell = sweep(Part::Texts, At::Input, (text, letter), |h, name| {
        let text = h.text("a.rs");
        assert!(["alpha\n", "xalpha\n"].contains(&&*text), "{name}");
        sane(h, &text);
        // Правка упавшей доставки - в истории.
        h.key("Ctrl+Z");
        assert_eq!((h.text("a.rs"), h.dirty("a.rs")), ("alpha\n".into(), false));
    });
    assert!(fell > 4, "{fell}");
}

/// Между паникой вида и сбросом опубликованное прежнее: вид соседа исчезновения не видел.
#[test]
fn panic_in_a_view_keeps_the_former_until_the_reset_and_then_agrees() {
    fn watched(h: &mut Harness) {
        text(h);
        h.key("Ctrl+F");
        h.below("a.rs");
        h.exec.send(WitnessMsg::Has(h.path("a.rs")));
        VERSION.set(has(h));
    }
    thread_local! {
        static VERSION: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    }
    fn has(h: &Harness) -> Option<u64> {
        h.exec.seen().version::<Has>(&h.path("a.rs"))
    }
    let mut h = Harness::new(FILES, false);
    watched(&mut h);
    let before = h.exec.seen().version::<Text>(&h.path("a.rs"));
    h.key("x");
    assert_ne!(h.exec.seen().version::<Text>(&h.path("a.rs")), before);
    let fell = sweep(
        Part::Texts,
        At::View,
        (watched, |h| h.key("x")),
        |h, name| {
            assert_eq!(has(h), VERSION.get(), "{name}");
            assert!(h.see::<Prompt>(&()).is_some(), "остальные целы");
            h.key("Esc");
            sane(h, "xalpha\n");
        },
    );
    assert!(fell > 4, "{fell}");
}

#[test]
fn panic_in_under_cancels_this_press_only() {
    both(FILES, |h| {
        text(h);
        h.panic_at(Part::Texts, At::Under, 0);
        h.click(&h.text_area("a.rs"), 0, 3);
        h.assert_fell();
        assert_eq!(h.see::<Caret>(&h.path("a.rs")).unwrap().cursor.column, 0);
        h.click(&h.text_area("a.rs"), 0, 3);
        assert_eq!(h.see::<Caret>(&h.path("a.rs")).unwrap().cursor.column, 3);
        sane(h, "alpha\n");
    });
}

#[test]
fn panic_in_paint_resets_the_owner_and_the_next_frame_is_whole() {
    both(FILES, |h| {
        text(h);
        h.panic_at(Part::Texts, At::Paint, 0);
        h.key("x");
        h.assert_fell();
        assert_eq!(
            h.exec.drawn(&h.text_area("a.rs")).count(),
            1,
            "кадр целый сразу"
        );
        sane(h, "xalpha\n");
        h.key("Ctrl+F");
        h.panic_at(Part::Search, At::Paint, 0);
        h.key("f");
        h.assert_fell();
        assert!(h.see::<Prompt>(&()).is_none(), "сброшен");
        assert!(!h.visible(&PROMPT));
        sane(h, "xalpha\n");
    });
}

/// Паника в рисовании, после которой опубликовано то же, что было: следующий кадр всё равно целый.
#[test]
fn panic_in_paint_without_news_gives_a_whole_frame() {
    use crate::layout::view::{EDGES, FRAME, LABEL, RIM};
    both(FILES, |h| {
        text(h);
        let count =
            |h: &Harness| [FRAME, RIM, LABEL, EDGES].map(|area| h.exec.drawn(&area).count());
        let before = count(h);
        assert_ne!(before, [0; 4]);
        h.panic_at(Part::Layout, At::Paint, 0);
        h.key("Right");
        h.assert_fell();
        assert_eq!(count(h), before);
        // Сбой уже сказан, а указатель клавишей не считается: падение ничего нового не публикует.
        h.panic_at(Part::Layout, At::Paint, 0);
        let tab = h.tab("a.rs");
        h.exec.pointer(tab);
        h.assert_fell();
        assert_eq!(count(h), before);
    });
}

#[test]
fn panic_of_the_popup_is_a_refusal_for_the_asker() {
    let fell = sweep(
        Part::Popup,
        At::Handle,
        (edited, |h| h.quit()),
        |h, name| {
            h.settle();
            assert!(!h.popup(AreaId::Modal) && !h.exec.closed(), "{name}");
            sane(h, "xalpha\n");
            h.quit();
            assert!(h.popup(AreaId::Modal), "следующее окошко открывается");
        },
    );
    assert!(fell > 0);
}

/// Вопрос заказан, но службе ещё не доставлен: спросивший упал на виде, который им же тронут.
#[test]
fn question_of_the_fallen_asker_does_not_reach_the_service() {
    both(FILES, |h| {
        text(h);
        h.panic_at(Part::Witness, At::View, 0);
        h.exec.send(WitnessMsg::Window);
        h.assert_fell();
        assert!(!h.popup(AreaId::Modal));
        h.exec.send(WitnessMsg::Window);
        assert!(h.popup(AreaId::Modal), "без паники окошко открыто");
        h.key("Enter");
    });
}

#[test]
fn reset_of_the_asker_takes_its_question_off() {
    both(FILES, |h| {
        asked(h);
        h.panic_at(Part::Guard, At::On, 0);
        h.key("Left");
        h.assert_fell();
        assert!(!h.popup(AreaId::Modal));
        sane(h, "xalpha\n");
    });
}

#[test]
fn disk_questions_outlive_the_reset_of_disk_and_of_popup() {
    both(FILES, |h| {
        for name in ["c.rs", "b.rs", "a.rs"] {
            h.open(name, false);
            h.key("x");
        }
        for name in ["a.rs", "b.rs", "c.rs"] {
            h.change_on_disk(name, "с диска");
        }
        assert_eq!(h.questions(), 3);
        h.panic_at(Part::Disk, At::Handle, 0);
        h.change_on_disk("a.rs", "с диска 2");
        h.assert_fell();
        assert_eq!(h.questions(), 3);
        assert!(h.visible(&h.question("a.rs")));
        h.panic_at(Part::Popup, At::Input, 0);
        h.key("Left");
        h.assert_fell();
        assert_eq!(h.questions(), 3);
        assert!(h.visible(&h.question("a.rs")));
        enter(h);
        assert_eq!((h.questions(), h.text("a.rs")), (2, "с диска 2".into()));
    });
}

#[test]
fn watch_survives_the_reset_and_lost_changes_are_checked() {
    let foreign: fn(&mut Harness) = |h| h.change_on_disk("a.rs", "один\n");
    let fell = sweep(Part::Disk, At::Handle, (text, foreign), |h, name| {
        // Доставка упала вместе с заказанной сверкой: полная сверка по сроку.
        h.wait(0);
        h.settle();
        assert_eq!(h.text("a.rs"), "один\n", "{name}");
        h.change_on_disk("a.rs", "два\n");
        assert_eq!(h.text("a.rs"), "два\n", "{name}");
    });
    assert!(fell > 0);
}

#[test]
fn servers_reset_stops_the_process_and_opens_the_texts_anew() {
    both(FILES, |h| {
        h.open("a.rs", false);
        h.open("b.rs", false);
        assert_eq!(h.started(), 1);
        h.panic_at(Part::Servers, At::Changed, 0);
        h.key("x");
        h.assert_fell();
        h.settle();
        assert_eq!((h.started(), h.servers().len()), (2, 1));
        h.point("b.rs", 0, 1);
        h.settle();
        assert!(h.hint().unwrap().starts_with("xbeta"));
    });
}

/// Слежка заказана, а её значение до поля не дошло: край о ней не знает.
#[test]
fn watch_ordered_and_not_kept_is_never_opened() {
    for reversed in [false, true] {
        let mut h = Harness::unstarted(FILES, reversed);
        h.panic_at(Part::Disk, At::Subscribed, 0);
        h.exec.start();
        h.assert_fell();
        h.settle();
        h.check();
        assert_eq!(h.watches(), 1);
    }
}

/// Слежка заказана и записана в поле, а доставка упала до, между и после.
#[test]
fn watch_ordered_by_a_fallen_delivery_is_opened_once() {
    for reversed in [false, true] {
        let mut step = 0;
        loop {
            let mut h = Harness::unstarted(FILES, reversed);
            h.panic_at(Part::Disk, At::Changed, step);
            h.exec.start();
            if fuse::armed().is_some() {
                fuse::arm(None);
                break;
            }
            h.settle();
            h.check();
            text(&mut h);
            h.change_on_disk("a.rs", "один\n");
            assert_eq!(h.text("a.rs"), "один\n", "точка {step}");
            assert_eq!(h.watches(), 1, "край не знал о заказанной и брошенной");
            step += 1;
        }
        assert!(step > 3, "{step}");
    }
}

/// Общая сверка `whole` требует ровно одну слежку - за нынешним корнем.
#[test]
fn changed_root_moves_the_watch_wherever_disk_falls() {
    assert!(sweep(Part::Disk, At::Changed, (text, other_project), whole) > 3);
}

#[test]
fn tabs_follow_the_texts_wherever_panes_falls() {
    for at in [At::Handle, At::Changed] {
        let close: fn(&mut Harness) = |h| {
            h.close("b.rs");
            h.settle();
        };
        for way in [
            (nothing as fn(&mut Harness), opening as fn(&mut Harness)),
            (two_sides, close),
        ] {
            let fell = sweep(Part::Panes, at, way, |h, name| {
                h.check();
                whole(h, name);
            });
            assert!(fell > 0 || at == At::Handle);
        }
    }
}

/// Закрыты сразу два текста под вопросом: вторая половина доставки не потеряна.
#[test]
fn question_of_a_closed_file_does_not_return_with_it() {
    fn two_held(h: &mut Harness) {
        for name in ["b.rs", "a.rs"] {
            h.open(name, false);
            h.key("x");
            h.change_on_disk(name, "с диска\n");
        }
        assert_eq!(h.questions(), 2);
    }
    let close: fn(&mut Harness) = |h| {
        let paths = ["a.rs", "b.rs"].map(|name| h.path(name)).into();
        h.exec.send(TextsMsg::Drop { paths });
    };
    let fell = sweep(Part::Disk, At::Changed, (two_held, close), |h, name| {
        h.settle();
        h.wait(1000);
        h.settle();
        for file in ["a.rs", "b.rs"] {
            h.open(file, false);
            assert_eq!((h.questions(), h.dirty(file)), (0, false), "{name}");
        }
    });
    assert!(fell > 8, "{fell}");
}

/// Вопрос снят, а перечитывание пропало вместе с доставкой.
#[test]
fn file_taken_from_disk_is_taken_or_asked_about_again() {
    let fell = sweep(Part::Disk, At::Handle, (held, enter), |h, name| {
        h.settle();
        h.wait(0);
        h.settle();
        let taken = h.text("a.rs") == "с диска\n";
        assert_eq!(h.questions(), usize::from(!taken), "{name}");
    });
    assert!(fell > 2, "{fell}");
}

/// Текст отправлен, вопрос передан, - и между ними.
#[test]
fn question_to_the_fallen_servers_is_refused_and_the_process_is_one() {
    fn asking(h: &mut Harness) {
        text(h);
        h.exec
            .send(WitnessMsg::Ask(Kind::Info(Cursor { line: 0, column: 0 })));
    }
    let fell = sweep(Part::Servers, At::Handle, (asking, letter), |h, name| {
        h.settle();
        assert_eq!(h.see::<Note>(&()).unwrap().answers.len(), 1, "{name}");
        assert_eq!(h.servers(), [Language::Rust], "{name}");
        h.point("a.rs", 0, 0);
        h.settle();
        assert!(h.hint().unwrap().starts_with("xalpha"), "{name}");
    });
    assert!(fell > 3, "{fell}");
}

/// "Читаю" записано, а чтение пропало.
#[test]
fn file_is_opened_again_after_the_fallen_opening() {
    let ask: fn(&mut Harness) = |h| h.ask_open("a.rs", false);
    let fell = sweep(Part::Texts, At::Handle, (nothing, ask), |h, name| {
        h.settle();
        h.ask_open("a.rs", false);
        h.settle();
        assert_eq!(h.text("a.rs"), "alpha\n", "{name}");
    });
    assert!(fell > 1, "{fell}");
}

/// Оборванное возвращают сброшенному, и он падает на нём снова.
#[test]
fn second_panic_in_a_row_is_survived() {
    both(FILES, |h| {
        text(h);
        h.ask_open("b.rs", false);
        let read = h.start();
        fuse::arm(Some(Bomb {
            part: Part::Panes,
            at: At::Changed,
            call: 0,
            step: 0,
            times: 2,
        }));
        h.finish(read);
        h.assert_fell();
        h.settle();
        assert!(!h.exec.closed());
        let before = h.text("a.rs");
        h.key("z");
        assert_eq!(h.text("a.rs"), before, "клавиши у b.rs");
    });
}

/// Счёт паник общий: три за десять секунд - выход, чьи бы они ни были.
#[test]
fn third_panic_of_anyone_is_the_exit() {
    for (pause, exits) in [(0, true), (6_000, false)] {
        both(FILES, |h| {
            text(h);
            for part in [Part::Search, Part::Hints, Part::Servers] {
                assert!(!h.exec.closed());
                h.wait(pause);
                h.panic_at(part, At::On, 0);
                h.key("Left");
                h.assert_fell();
            }
            h.settle();
            assert_eq!(h.exec.closed(), exits);
        });
    }
}

#[test]
fn press_works_after_the_owner_of_the_window_fell() {
    both(FILES, |h| {
        asked(h);
        h.panic_at(Part::Popup, At::Paint, 0);
        h.key("Right");
        h.assert_fell();
        assert!(!h.popup(AreaId::Modal) && !h.exec.closed());
        h.press(h.at(&h.text_area("a.rs"), 0, 2), Button::Left);
        assert_eq!(h.see::<Caret>(&h.path("a.rs")).unwrap().cursor.column, 2);
    });
}

/// Сброс `Disk` выбросил итог записи, а файл ею уже сменён.
#[test]
fn own_write_lost_with_the_reset_is_not_a_foreign_change() {
    both(FILES, |h| {
        edited(h);
        h.key("Ctrl+S");
        let written = h.start();
        h.panic_at(Part::Disk, At::On, 0);
        h.key("Down");
        h.assert_fell();
        h.finish(written);
        h.wait(0);
        h.settle();
        assert_eq!(h.on_disk("a.rs"), "xalpha\n");
        assert_eq!(h.questions(), 0, "спрошено о своей записи");
    });
}
