//! Кадр файла запроса на слияние: 10 тыс. строк, изменена каждая пятая, прежние строки стоят в
//! тексте.

use std::{path::Path, sync::Arc};

use pepe_core::Command;
use pepe_lib::{
    infra::process::LOCAL_TIMEOUT,
    vcs::{
        args::GitArgs,
        merge_requests::{PreparedRequest, RequestInfo},
        review_copies::ReviewCopy,
        user_command::call,
    },
};
use pepe_ui::measure::{self, BUDGET, FRAMES, Measure, Percentile, php_class};

use super::MeasuredWindow;
use crate::{
    exec::work::Answer,
    texts::view::{LineGaps, Viewport},
    vcs::msg::VcsMsg,
};

const SIZE: (usize, usize) = (1920, 1013);
const LINES: usize = 10_000;
const FILE: &str = "a.php";

fn git(directory: &Path, arguments: &[&str]) -> Option<String> {
    let author = ["user.name=pepe", "user.email=pepe@localhost"];
    let args = GitArgs::of_words(arguments).with_settings(&author);

    (call(directory, &args, LOCAL_TIMEOUT).ok()).map(|output| output.trim().to_owned())
}

/// Делает каталог `root` репозиторием, в котором записаны все его файлы.
pub(super) fn commit_all(root: &Path) -> Option<()> {
    git(root, &["init", "-q"])?;
    git(root, &["add", "-A"])?;
    git(root, &["commit", "-q", "-m", "a"])?;

    Some(())
}

/// Окно с открытым запросом, который меняет `FILE`.
fn open_request() -> Option<MeasuredWindow> {
    let old = php_class(LINES);
    let (root, state) = measure::create_project("request", &[(FILE, &old)]);
    let (home, _) = measure::create_project("request-home", &[("b.txt", "б\n")]);
    commit_all(&root)?;
    let base = git(&root, &["rev-parse", "HEAD"])?;
    let new: String = (old.lines().enumerate())
        .map(|(index, line)| match index % 5 {
            0 => format!("{line} // {index}\n"),
            _ => format!("{line}\n"),
        })
        .collect();
    std::fs::write(root.join(FILE), new).ok()?;
    git(&root, &["commit", "-q", "-am", "b"])?;
    let request = PreparedRequest {
        // Без ссылки запрос не обновляется с сервера: замер в сеть не ходит.
        link: String::new(),
        number: 1,
        info: RequestInfo::default(),
        repository: root.clone(),
        head: git(&root, &["rev-parse", "HEAD"])?,
        base,
    };
    let mut window = MeasuredWindow::new(&home, &state, SIZE);
    window.run_until_idle();
    let copy = Arc::new(ReviewCopy::unlocked(root.clone()));
    let laid_out = VcsMsg::RequestLaidOut(request, Answer::Fresh(Ok(copy)));
    window.headless.exec.send(laid_out);
    let path = root.join(FILE);
    let id = (crate::exec::ComponentId::Changes, path);
    let is_compared = |window: &MeasuredWindow| {
        let gaps = window.headless.exec.read::<LineGaps>(&id);

        gaps.is_some_and(|gaps| gaps.old_line_count.is_some())
    };
    if !window.run_until(is_compared) {
        return None;
    }
    window.run_until_idle();

    Some(window)
}

pub(super) fn rows() -> Vec<Measure> {
    let Some(mut window) = open_request() else {
        super::report_incomplete(format_args!("запрос на слияние не открыт"));
        return Vec::new();
    };
    let shown_files = window
        .headless
        .exec
        .read::<crate::panes::view::ShownFiles>(&());
    let path = shown_files.and_then(|shown| shown.active()).cloned();
    let shown_file = path.and_then(|path| {
        let viewport = window.headless.exec.read::<Viewport>(&path).cloned()?;

        Some((path, viewport))
    });
    let Some((path, viewport)) = shown_file else {
        super::report_incomplete(format_args!("файл запроса не показан"));
        return Vec::new();
    };
    let (end, page) = (viewport.max_top, viewport.rows.len() as f64);
    let steps = [("скролл", 3.3), ("страница", page)];
    let measures = steps.into_iter().map(|(name, step)| {
        let times = (0..FRAMES).map(|_| {
            let top = window.top(&path);
            let target = (top + step) % end;
            window.timed(|window| window.edit(&path, Command::Scroll(target - top)))
        });
        let name = format!("файл запроса, {name}");

        Measure::of(name, times.collect(), BUDGET, Percentile::P99)
    });

    measures.collect()
}
