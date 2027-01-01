//! Сценарии Git LFS: заглушка вместо указателя, скачивание и его отмена, нехватка программы, метка
//! в дереве.

use pepe_lib::{infra::util::size, platform::requirements::Installable};
use pepe_ui::{
    draw::{
        layout::MIN_PANE_HEIGHT,
        parts::{LfsButton, Tone, ViewerSpot},
    },
    text::{Phrase, UiText, Wording, shown, t},
};

use super::{
    git_diffs::page_words,
    harness::Harness,
    probes::ObserverProbeMsg,
    resets::hold,
    vcs::{both_repo, git, refresh, words, write},
};
use crate::{
    config::view::ToolCommands,
    diffs::msg::{CompareRequest, ComparedSource, DiffsMsg, StartAt},
    exec::{
        ComponentId,
        input::{Button, CursorIcon, HitSpot},
        view::{AreaId, AreaKey, Point, PointerTarget, Tooltip},
    },
    files::view::TREE,
    popup::view::Dialog,
    preview::view::preview_area,
    requirements::msg::{Purpose, RequirementQuestion, RequirementsMsg},
    status::view::STATUS_AREA,
    system::InstallResult,
    vcs::view::{LfsPointers, LfsPull, STATUS_DELAY},
    viewers::view::{LfsStateView, ViewerContent, ViewerContentView, viewer_area},
};

/// Картинка PNG 1x1.
fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[1, 2, 3]).unwrap();
    writer.finish().unwrap();

    bytes
}

const POINTER: &str = "version https://git-lfs.github.com/spec/v1\n\
    oid sha256:4d7a2b91e0c3f5a8b6d1e9c07f2a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c\n\
    size 421806\n";
const SIZE: u64 = 421_806;

const FILES: &[(&str, &str)] = &[
    ("img/empty.png", POINTER),
    ("table.md", POINTER),
    ("a.txt", "а\n"),
];

fn content(h: &Harness, name: &str) -> Option<ViewerContentView> {
    h.see::<ViewerContent>(&h.path(name)).cloned()
}

fn state(h: &Harness, name: &str) -> Option<LfsStateView> {
    match content(h, name)? {
        ViewerContentView::Lfs { state, .. } => Some(state),
        _ => None,
    }
}

fn viewer(h: &Harness, name: &str) -> AreaKey {
    viewer_area(h.path(name))
}

fn shows(h: &Harness, area: &AreaKey, text: &str) -> bool {
    words(h, area).iter().any(|it| it == text)
}

fn click(h: &mut Harness, name: &str, label: UiText) {
    let area = viewer(h, name);
    h.click_label(&area, t(label));
}

/// Команды `git lfs`, которыми скачивали.
fn pulls(h: &Harness) -> Vec<String> {
    let calls = h.git(|git| git.calls.clone());

    calls
        .into_iter()
        .filter(|call| call.contains("lfs fetch"))
        .collect()
}

/// Проверяет окружение заново так, будто программы `git-lfs` нет.
fn without_program(h: &mut Harness) {
    h.set_missing_programs(&["git-lfs"]);
    h.exec.send(RequirementsMsg::Recheck);
    h.settle();
}

#[test]
fn pointer_opens_as_a_stub_whatever_the_file_is() {
    both_repo(FILES, |h| {
        // Текст указателя виден только в достаточно высоком окне.
        h.resize(800.0, 600.0);
        for (name, kind) in [
            ("img/empty.png", "картинка на сервере: PNG"),
            ("table.md", "файл на сервере: MD"),
        ] {
            h.open(name, false);
            h.settle();
            let expected = ViewerContentView::Lfs {
                size: SIZE,
                state: LfsStateView::Missing,
            };
            assert_eq!(content(h, name), Some(expected));
            let area = viewer(h, name);
            let texts = words(h, &area).join(" ");
            for text in [
                t(UiText::LfsMissingTitle),
                kind,
                &size(SIZE),
                t(UiText::LfsDownload),
                &format!("git lfs pull --include={name}"),
                "size 421806",
                t(UiText::ViewOnly),
            ] {
                assert!(texts.contains(text), "{text}: {texts}");
            }
            // Текста указателя в редакторе нет, и набор его не портит.
            h.type_in("x");
            h.key("Ctrl+S");
            h.settle();
            assert_eq!(h.on_disk(name), POINTER);
        }
        h.open("img/empty.png", false);
        h.settle();
        assert!(shows(h, &STATUS_AREA, "image/png · LFS"));
        h.open("a.txt", false);
        h.settle();
        assert_eq!(content(h, "a.txt"), None);
    });
}

/// В самой низкой панели кнопка заглушки видна целиком и нажимается, а обрезанное пояснение
/// показывает подсказка.
#[test]
fn button_of_the_stub_fits_the_lowest_pane() {
    both_repo(FILES, |h| {
        let name = "img/empty.png";
        h.open(name, false);
        h.settle();
        let area = viewer(h, name);
        let place_of = |h: &Harness| h.exec.views().place(&area).expect("заглушка видна").1.rect;
        h.resize(900.0, 800.0);
        let around = 800.0 - place_of(h).height;
        // Полоса просмотра занимает 36 точек, вкладки над ней - ещё 36.
        let lowest = f64::from(MIN_PANE_HEIGHT) - 36.0;
        for height in [lowest, 120.0, 150.0, 180.0, 210.0, 240.0] {
            h.resize(900.0, around + height);
            assert_eq!(place_of(h).height, height);
            let place = place_of(h);
            let rows = h.rows(&area);
            let label = t(UiText::LfsDownload);
            let (button, _) = (rows.iter()).find(|(_, text)| text == label).unwrap();
            assert!(button.y >= place.y && button.y + button.height <= place.y + height);
            assert!(shows(h, &area, t(UiText::LfsMissingTitle)), "{height}");
        }
        // В узкой и низкой панели пояснению мало строки: целиком оно в подсказке.
        h.resize(560.0, around + lowest);
        let rows = h.rows(&area);
        let (detail, _) = (rows.iter())
            .find(|(_, text)| text.starts_with("на диске") && text.ends_with('…'))
            .unwrap_or_else(|| panic!("{rows:?}"));
        h.exec.move_pointer(Point {
            x: detail.x + detail.width / 2.0,
            y: detail.y + detail.height / 2.0,
        });
        h.wait(2000);
        let tooltip = h.see::<Tooltip>(&()).unwrap().as_ref().expect("подсказка");
        assert!(format!("{tooltip:?}").contains("PNG"), "{tooltip:?}");
        h.resize(900.0, around + lowest);
        click(h, name, UiText::LfsDownload);
        h.settle();
        assert_eq!(pulls(h).len(), 1);
    });
}

#[test]
fn downloaded_picture_replaces_the_stub() {
    both_repo(FILES, |h| {
        let name = "img/empty.png";
        h.click_row("img");
        h.open(name, false);
        refresh(h);
        assert!(shows(h, &TREE, t(UiText::LfsRowMark)));
        h.git(|git| git.lfs.content = Some(png()));
        let area = viewer(h, name);
        let button = h.label(&area, t(UiText::LfsDownload));
        h.exec.move_pointer(button);
        let hovered = h.see::<PointerTarget>(&()).unwrap().hovered.clone();
        let spot = HitSpot::Viewer(ViewerSpot::Lfs(LfsButton::Download));
        assert_eq!(hovered, Some((area, spot)));
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.click_at(button, Button::Left);
        h.settle();
        assert_eq!(pulls(h), ["lfs fetch --include=img/empty.png"]);
        assert!(
            matches!(
                content(h, name),
                Some(ViewerContentView::Picture { size: (1, 1), .. })
            ),
            "{:?}",
            content(h, name)
        );
        let done = Phrase::LfsPulled(shown(name)).to_string();
        assert_eq!(h.notice(), Some((&*done, Tone::Done)));
        h.choose("a.txt");
        h.settle();
        let pointers = h.see::<LfsPointers>(&()).unwrap();
        assert!(!pointers.contains(&h.path(name)), "метка пропала");
        assert!(pointers.contains(&h.path("table.md")));
    });
}

/// Текстовый файл после скачивания правится как обычный, вместе с предпросмотром.
#[test]
fn downloaded_text_is_edited() {
    both_repo(FILES, |h| {
        h.open("table.md", false);
        h.settle();
        h.git(|git| git.lfs.content = Some("# строка\n".into()));
        click(h, "table.md", UiText::LfsDownload);
        h.settle();
        assert_eq!(content(h, "table.md"), None);
        let area = viewer(h, "table.md");
        assert!(!h.is_visible(&area), "места просмотра больше нет");
        let preview = preview_area(h.path("table.md"));
        assert!(h.is_visible(&preview), "у Markdown есть предпросмотр");
        assert_eq!(h.text("table.md"), "# строка\n");
        h.focus_text_below("table.md");
        h.type_in("я");
        assert!(h.is_dirty("table.md"));
        // Снова указатель: так бывает после перехода на другую ветку.
        h.key("Ctrl+Z");
        h.change_on_disk("table.md", POINTER);
        h.settle();
        assert_eq!(state(h, "table.md"), Some(LfsStateView::Missing));
        assert!(h.is_visible(&area));
    });
}

#[test]
fn progress_is_shown_and_the_download_can_be_stopped() {
    both_repo(FILES, |h| {
        let name = "img/empty.png";
        h.open(name, false);
        h.settle();
        h.git(|git| {
            git.lfs.content = Some(png());
            git.lfs.percents = vec![10, 36];
        });
        click(h, name, UiText::LfsDownload);
        assert_eq!(state(h, name), Some(LfsStateView::Pulling(0)));
        let finished_works = h.run_works();
        h.receive_all();
        assert_eq!(state(h, name), Some(LfsStateView::Pulling(36)));
        let area = viewer(h, name);
        let texts = words(h, &area).join(" ");
        for text in [
            t(UiText::LfsPullingTitle),
            "148.3 из 411.9 КБ · origin",
            t(UiText::LfsDownloadRunning),
            t(UiText::LfsPulling),
        ] {
            assert!(texts.contains(text), "{text}: {texts}");
        }
        assert!(shows(h, &STATUS_AREA, "git lfs pull"));
        assert!(shows(h, &STATUS_AREA, "36%"));
        // Кнопка идущей работы не нажимается.
        click(h, name, UiText::LfsDownloadRunning);
        assert_eq!(state(h, name), Some(LfsStateView::Pulling(36)));
        h.finish(finished_works);
        h.settle();
        assert_eq!(state(h, name), None, "скачано");

        write(h, name, POINTER);
        refresh(h);
        click(h, name, UiText::LfsDownload);
        click(h, name, UiText::StopDownload);
        h.settle();
        assert_eq!(state(h, name), Some(LfsStateView::Missing));
        assert_eq!(h.on_disk(name), POINTER);
        assert_eq!(h.notice().map(|it| it.0), Some(t(UiText::LfsCanceled)));
    });
}

/// Второе скачивание ждёт первого, и отменить его можно ещё до начала.
#[test]
fn waiting_download_leaves_the_queue() {
    both_repo(FILES, |h| {
        for name in ["table.md", "img/empty.png"] {
            h.open(name, false);
            h.settle();
        }
        h.git(|git| git.lfs.content = Some(png()));
        click(h, "img/empty.png", UiText::LfsDownload);
        h.ask_open("table.md", false);
        click(h, "table.md", UiText::LfsDownload);
        assert_eq!(state(h, "table.md"), Some(LfsStateView::Pulling(0)));
        click(h, "table.md", UiText::StopDownload);
        assert_eq!(state(h, "table.md"), Some(LfsStateView::Missing));
        h.settle();
        assert_eq!(pulls(h), ["lfs fetch --include=img/empty.png"]);
        assert_eq!(h.on_disk("table.md"), POINTER);
    });
}

/// Проект сменили и вернулись, пока файл скачивался, и попросили скачать его снова: отмена снимает и
/// идущее скачивание, и то, что встало за ним.
#[test]
fn download_asked_twice_is_stopped_as_a_whole() {
    both_repo(FILES, |h| {
        let name = "table.md";
        h.open(name, false);
        h.settle();
        h.git(|git| git.lfs.content = Some(png()));
        click(h, name, UiText::LfsDownload);
        let started = h.exec.take_works();
        let (root, other) = (h.path(""), h.path("другой"));
        std::fs::create_dir_all(&other).unwrap();
        h.exec.set_project(other);
        h.settle();
        h.exec.set_project(root);
        h.settle();
        h.open(name, false);
        h.settle();
        click(h, name, UiText::LfsDownload);
        click(h, name, UiText::StopDownload);
        let finished = started.into_iter().map(|work| work.run(&*h.system));
        h.finish(finished.collect());
        h.settle();
        assert_eq!(h.on_disk(name), POINTER);
        assert_eq!(state(h, name), Some(LfsStateView::Missing));
    });
}

#[test]
fn closed_tab_does_not_stop_the_download() {
    both_repo(FILES, |h| {
        let name = "img/empty.png";
        h.open(name, false);
        h.settle();
        h.git(|git| git.lfs.content = Some(png()));
        click(h, name, UiText::LfsDownload);
        h.key("Ctrl+W");
        assert!(h.see::<LfsPull>(&h.path(name)).is_some());
        h.settle();
        assert_eq!(std::fs::read(h.path(name)).unwrap(), png());
        assert!(h.see::<LfsPull>(&h.path(name)).is_none());
    });
}

/// Отказ сервера показан целиком, а команда, которая ничего не скачала, удачей не считается.
#[test]
fn failed_download_keeps_the_stub_and_shows_why() {
    let output = AreaKey::new(ComponentId::Status, AreaId::Output);
    both_repo(FILES, |h| {
        let name = "img/empty.png";
        h.open(name, false);
        h.settle();
        h.git(|git| git.lfs.refusal = "batch response: 404");
        click(h, name, UiText::LfsDownload);
        h.settle();
        assert!(
            shows(h, &output, "batch response: 404"),
            "{:?}",
            words(h, &output)
        );
        h.key("Esc");
        h.git(|git| git.lfs.refusal = "");
        click(h, name, UiText::LfsDownload);
        h.settle();
        assert!(
            shows(h, &output, t(UiText::LfsStillPointer)),
            "{:?}",
            words(h, &output)
        );
        h.key("Esc");
        assert_eq!(state(h, name), Some(LfsStateView::Missing));
    });
}

/// Ставится другая программа: `git-lfs` всё равно можно поставить.
#[test]
fn installation_of_another_program_does_not_take_the_button() {
    both_repo(FILES, |h| {
        let name = "img/empty.png";
        h.set_missing_programs(&["git-lfs", "ffmpeg"]);
        h.exec.send(RequirementsMsg::Recheck);
        h.settle();
        h.open(name, false);
        h.settle();
        let question = RequirementQuestion::Install {
            program: "ffmpeg",
            purpose: Purpose::Video,
        };
        h.exec
            .send(ObserverProbeMsg::AskRequirements("ffmpeg", question));
        let area = viewer(h, name);
        assert!(h.query_works().contains(&UiText::WorkInstalling));
        assert!(!shows(h, &area, t(UiText::InstallRunning)));
        click(h, name, UiText::Install);
        assert!(shows(h, &area, t(UiText::InstallRunning)));
    });
}

#[test]
fn missing_program_is_installed_from_the_stub() {
    both_repo(FILES, |h| {
        let name = "img/empty.png";
        without_program(h);
        h.open(name, false);
        h.settle();
        assert_eq!(state(h, name), Some(LfsStateView::NoProgram));
        let area = viewer(h, name);
        let texts = words(h, &area).join(" ");
        for text in [
            t(UiText::LfsNoProgramTitle),
            t(UiText::LfsNoProgram),
            "sudo apt install git-lfs",
            "git lfs install",
        ] {
            assert!(texts.contains(text), "{text}: {texts}");
        }
        // Согласие уже дано кнопкой: окошка с вопросом нет.
        click(h, name, UiText::Install);
        assert_eq!(h.title(), None);
        assert!(h.query_works().contains(&UiText::WorkInstalling));
        assert!(shows(h, &area, t(UiText::InstallRunning)));
        h.set_missing_programs(&[]);
        h.settle();
        let package = Installable::Package {
            program: "git-lfs",
            package: "git-lfs",
        };
        assert_eq!(h.installs(), [package]);
        assert_eq!(state(h, name), Some(LfsStateView::Missing));
    });
}

/// Без `pkexec` команда установки копируется для терминала - и во второй раз тоже.
#[test]
fn install_command_for_the_terminal_is_offered_every_time() {
    both_repo(FILES, |h| {
        let name = "img/empty.png";
        without_program(h);
        h.open(name, false);
        h.settle();
        for _ in 0..2 {
            h.install_ends(InstallResult::Terminal("sudo apt install git-lfs".into()));
            click(h, name, UiText::Install);
            h.settle();
            assert_eq!(h.copied_text().as_deref(), Some("sudo apt install git-lfs"));
            let dialog = h.see::<Dialog>(&AreaId::Modal).expect("окошко с командой");
            assert_eq!(dialog.name, "sudo apt install git-lfs");
            h.key("Esc");
            h.settle();
        }
        h.set_missing_programs(&[]);
        click(h, name, UiText::CheckAgain);
        h.settle();
        assert_eq!(state(h, name), Some(LfsStateView::Missing));
    });
}

#[test]
fn program_can_be_chosen_by_its_path() {
    both_repo(FILES, |h| {
        let name = "img/empty.png";
        without_program(h);
        h.open(name, false);
        h.settle();
        h.choose_program(None);
        click(h, name, UiText::ChooseProgramPath);
        h.settle();
        assert_eq!(state(h, name), Some(LfsStateView::NoProgram));
        h.fail_file_dialog(Some("нет портала"));
        click(h, name, UiText::ChooseProgramPath);
        h.settle();
        let message = Wording::from(UiText::NoFileDialog)
            .because(Phrase::NeedsService("служба окон".into()))
            .to_string();
        assert_eq!(h.notice().map(|it| it.0), Some(&*message));
        h.fail_file_dialog(None);
        h.choose_program(Some("/opt/lfs #1/tool".into()));
        click(h, name, UiText::ChooseProgramPath);
        h.settle();
        let program = &h.see::<ToolCommands>(&()).unwrap().git_lfs;
        assert_eq!(program, "/opt/lfs #1/tool");
        let asked_programs = h.asked_programs();
        assert!(
            asked_programs.iter().all(|it| it == "git-lfs"),
            "{asked_programs:?}"
        );
        assert!(!asked_programs.is_empty());
        assert_eq!(state(h, name), Some(LfsStateView::Missing));
        h.git(|git| git.lfs.content = Some(png()));
        click(h, name, UiText::LfsDownload);
        h.settle();
        let [call] = &pulls(h)[..] else {
            panic!("{:?}", pulls(h));
        };
        assert!(
            call.contains("alias.chosen-lfs=!'/opt/lfs #1/tool'"),
            "{call}"
        );
        assert_eq!(state(h, name), None);
    });
}

/// Метки ищут только в показанных директориях, а найденное помнят, пока файлы не сменились.
#[test]
fn only_shown_folders_are_searched_for_pointers() {
    both_repo(FILES, |h| {
        let known = |h: &Harness, name: &str| {
            let pointers = h.see::<LfsPointers>(&()).unwrap();

            pointers.contains(&h.path(name))
        };
        refresh(h);
        assert!(known(h, "table.md"));
        assert!(!known(h, "img/empty.png"), "директория свёрнута");
        h.click_row("img");
        h.settle();
        assert!(known(h, "img/empty.png"));
        // Файл правили на месте: стареет ответ только о его директории.
        write(h, "table.md", "обычный\n");
        h.watched_as(&[("table.md", false)]);
        h.settle();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        assert!(!known(h, "table.md"));
        assert!(known(h, "img/empty.png"));
        write(h, "img/new.png", POINTER);
        h.watched(&["img/new.png"]);
        h.settle();
        h.advance_and_wake(STATUS_DELAY);
        h.settle();
        assert!(known(h, "img/new.png"));
        h.click_row("img");
        h.settle();
        assert!(!known(h, "img/new.png"));
    });
}

/// Репозиторий пропал - каталог `.git` унесли: указателей больше нет сразу, а не после следующего
/// известия, и запоздавший ответ о них ничего не возвращает.
#[test]
fn pointers_are_forgotten_with_the_repository() {
    both_repo(FILES, |h| {
        let is_marked = |h: &Harness| shows(h, &TREE, t(UiText::LfsRowMark));
        let (git_dir, moved_dir) = (h.path(".git"), h.path("унесли"));
        refresh(h);
        assert!(is_marked(h));
        // О пропаже узнаёт вопрос о ветках: окно снова получило фокус.
        std::fs::rename(&git_dir, &moved_dir).unwrap();
        h.return_to_window();
        h.check();
        assert_eq!(h.see::<LfsPointers>(&()), None);
        assert!(!is_marked(h));

        std::fs::rename(&moved_dir, &git_dir).unwrap();
        h.return_to_window();
        h.settle();
        assert!(is_marked(h), "репозиторий вернулся");
        // Пока ищут новый указатель, репозиторий снова пропадает.
        write(h, "new.md", POINTER);
        h.watched(&["new.md"]);
        h.settle();
        h.advance_and_wake(STATUS_DELAY);
        let search = hold(h, "lfs-pointers");
        std::fs::rename(&git_dir, &moved_dir).unwrap();
        h.return_to_window();
        h.settle();
        let found = search.run(&*h.system);
        h.finish(vec![found]);
        h.settle();
        assert_eq!(h.see::<LfsPointers>(&()), None);
        assert!(!is_marked(h));
    });
}

/// Указатель, который сменился вместе с содержимым на сервере, сравнивается построчно.
#[test]
fn changed_pointers_are_compared_as_text() {
    both_repo(FILES, |h| {
        write(h, "table.md", &POINTER.replace("421806", "5"));
        refresh(h);
        h.exec.send(DiffsMsg::Compare(CompareRequest {
            source: ComparedSource::WorkingCopy,
            file: None,
            start_at: StartAt::First,
            keeps_focus: false,
        }));
        h.settle();
        let words = page_words(h).join(" ");
        for line in ["size 421806", "size 5"] {
            assert!(words.contains(line), "{line}: {words}");
        }
    });
}

/// Файл подмодуля скачивает его репозиторий: путь в команде - от корня подмодуля.
#[test]
fn file_of_a_submodule_is_pulled_in_its_repository() {
    both_repo(&[("a.txt", "а\n")], |h| {
        let origin = h.path("origin");
        std::fs::create_dir(&origin).unwrap();
        std::fs::write(origin.join("b.png"), POINTER).unwrap();
        let in_origin = |arguments: &[&str]| {
            let output = super::vcs::git_command(&origin, arguments)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        };
        in_origin(&["init", "-q", "-b", "trunk"]);
        in_origin(&["add", "-A"]);
        in_origin(&["commit", "-q", "-m", "первый"]);
        let allow = "protocol.file.allow=always";
        let path = origin.to_string_lossy().into_owned();
        git(
            h,
            &["-c", allow, "submodule", "--quiet", "add", &path, "sub"],
        );
        refresh(h);
        h.open("sub/b.png", false);
        h.settle();
        let area = viewer(h, "sub/b.png");
        assert!(shows(h, &area, "git lfs pull --include=b.png"));
        h.git(|git| git.lfs.content = Some(png()));
        click(h, "sub/b.png", UiText::LfsDownload);
        h.settle();
        assert_eq!(std::fs::read(h.path("sub/b.png")).unwrap(), png());
    });
}
