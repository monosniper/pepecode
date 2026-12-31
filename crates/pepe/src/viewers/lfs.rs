//! Заглушка файла Git LFS, содержимое которого не скачано: что на ней написано и что делают её
//! кнопки.

use std::path::{Path, PathBuf};

use pepe_core::visible_path;

use pepe_lib::{
    config::settings::quoted_path,
    infra::{
        failure::Failure,
        util::{part_of_size, size},
    },
    platform::requirements::is_missing,
    vcs::{
        lfs::{self, Pointer},
        path::RepoPath,
    },
    viewers::kind::{ContentKind, format_of},
};
use pepe_ui::{
    draw::{
        Face, Icon, file_icon,
        parts::{LfsButton, LfsButtonLook, LfsView, Run},
    },
    text::{LfsKind, Phrase, UiText, shown, t},
};

use super::{
    Viewers,
    msg::{AfterInstall, ViewersMsg},
    view::LfsStateView,
};
use crate::{
    config::{msg::ConfigMsg, view::ToolCommands},
    exec::{
        Cx, ViewReader,
        view::WorkRank,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    requirements::{
        Requirements,
        msg::{Purpose, RequirementQuestion, RequirementsMsg},
        view::{Environment, Installations},
    },
    vcs::{
        msg::VcsMsg,
        view::{LfsPull, path_in_repository},
    },
};

const CHOOSE_PROGRAM: RequestSlot = RequestSlot::new("choose-program");

/// Ключ настройки с путём программы `git-lfs`.
const PROGRAM_SETTING: &str = "git_lfs";

/// Команда, после которой git сам скачивает и записывает файлы LFS.
const INSTALL_FILTERS: &str = "git lfs install";

/// Скачивается ли файл `path`, а если нет - есть ли чем.
pub(super) fn state(path: &Path, views: &ViewReader) -> LfsStateView {
    if let Some(pull) = views.read::<LfsPull>(&path.to_owned()) {
        return LfsStateView::Pulling(pull.percent);
    }
    let requirements = views.read::<Environment>(&()).and_then(Option::as_ref);

    match requirements.is_some_and(|requirements| is_missing(requirements, lfs::PROGRAM)) {
        true => LfsStateView::NoProgram,
        false => LfsStateView::Missing,
    }
}

impl LfsStateView {
    /// Подпись состояния на полосе над заглушкой.
    pub(super) fn label(self) -> &'static str {
        t(match self {
            LfsStateView::Missing => UiText::LfsMissing,
            LfsStateView::Pulling(_) => UiText::LfsPulling,
            LfsStateView::NoProgram => UiText::LfsNoProgram,
        })
    }
}

/// Что лежит под LFS по имени файла и значок этого.
fn kind_of(path: &Path) -> (LfsKind, Icon) {
    match ContentKind::of(path) {
        ContentKind::Picture => (LfsKind::Picture, Icon::Image),
        ContentKind::Video => (LfsKind::Video, Icon::Film),
        ContentKind::Archive(_) => (LfsKind::Archive, Icon::Archive),
        kind => {
            let name = visible_path(path.file_name().unwrap_or_default());
            let kind = match kind {
                ContentKind::Pdf => LfsKind::Document,
                _ => LfsKind::File,
            };

            (kind, file_icon(&name.text))
        }
    }
}

/// Составляет заглушку файла `path` с указателем `pointer` и передаёт её в `callback`.
pub(super) fn with_view<R>(
    path: &Path,
    pointer: &Pointer,
    views: &ViewReader,
    callback: impl FnOnce(&LfsView) -> R,
) -> R {
    let (kind, icon) = kind_of(path);
    let facts = [format_of(path), size(pointer.size)];
    let facts: Vec<String> = facts.into_iter().filter(|fact| !fact.is_empty()).collect();
    let facts = facts.join(", ");
    let path_in_repository = path_in_repository(path, views)
        // У файла вне проекта от репозитория известно только имя.
        .or_else(|| RepoPath::of(path.parent()?, path));
    let pull_command = path_in_repository.map_or_else(String::new, |it| lfs::pull_command(&it));
    let command = [(Face::Mono, pull_command.as_str())];
    let view = |title, detail| LfsView {
        icon,
        title: t(title),
        detail,
        percent: None,
        buttons: &[],
        command: &command,
        pointer_label: t(UiText::LfsPointer),
        pointer: &pointer.text,
    };

    match state(path, views) {
        LfsStateView::Missing => {
            let detail = Phrase::LfsOnServer {
                kind,
                facts: shown(facts),
            };
            let label = t(UiText::LfsDownload);

            callback(&LfsView {
                buttons: &[(LfsButton::Download, LfsButtonLook::Primary, label)],
                ..view(UiText::LfsMissingTitle, &detail.to_string())
            })
        }
        LfsStateView::Pulling(percent) => {
            let done = u128::from(pointer.size) * percent as u128 / 100;
            let (done, total) = part_of_size(done as u64, pointer.size);
            let pull = views.read::<LfsPull>(&path.to_owned());
            let detail = Phrase::LfsProgress {
                done: shown(done),
                total: shown(total),
                remote: shown(pull.map_or("", |pull| &pull.remote)),
            };
            let running = t(UiText::LfsDownloadRunning);
            let buttons = [
                (LfsButton::Download, LfsButtonLook::Busy, running),
                (
                    LfsButton::Cancel,
                    LfsButtonLook::Quiet,
                    t(UiText::StopDownload),
                ),
            ];

            callback(&LfsView {
                percent: Some(percent),
                buttons: &buttons,
                ..view(UiText::LfsPullingTitle, &detail.to_string())
            })
        }
        LfsStateView::NoProgram => {
            let program = views.read::<ToolCommands>(&());
            let detail = Phrase::LfsNeedsProgram {
                kind,
                facts: shown(facts),
                program: shown(program.map_or("", |tools| &tools.git_lfs)),
            };
            let installations = views.read::<Installations>(&()).into_iter().flatten();
            let is_installing = (installations.into_iter()).any(|it| it.program() == lfs::PROGRAM);
            let install = match is_installing {
                true => (LfsButtonLook::Busy, t(UiText::InstallRunning)),
                false => (LfsButtonLook::Primary, t(UiText::Install)),
            };
            let choose = t(UiText::ChooseProgramPath);
            let buttons = [
                (LfsButton::Install, install.0, install.1),
                (LfsButton::ChooseProgram, LfsButtonLook::Secondary, choose),
                (
                    LfsButton::CheckAgain,
                    LfsButtonLook::Quiet,
                    t(UiText::CheckAgain),
                ),
            ];
            let requirements = views.read::<Environment>(&()).and_then(Option::as_ref);
            let requirement = requirements
                .and_then(|requirements| requirements.iter().find(|it| it.name == lfs::PROGRAM));
            let in_terminal = format!("{} ", t(UiText::LfsInTerminal));
            let then = format!("{} ", t(UiText::LfsThen));
            let command: [Run; 4] = [
                (Face::Caption, &in_terminal),
                (Face::Mono, requirement.map_or("", |it| &it.install)),
                (Face::Caption, &then),
                (Face::Mono, INSTALL_FILTERS),
            ];

            callback(&LfsView {
                icon: Icon::Terminal,
                buttons: &buttons,
                command: &command,
                ..view(UiText::LfsNoProgramTitle, &detail.to_string())
            })
        }
    }
}

impl Viewers {
    pub(super) fn press_lfs_button(&mut self, path: &Path, button: LfsButton, cx: &mut Cx<Self>) {
        match button {
            LfsButton::Download => cx.send(VcsMsg::PullLfs(path.to_owned())),
            LfsButton::Cancel => cx.send(VcsMsg::CancelLfsPull(path.to_owned())),
            LfsButton::CheckAgain => cx.send(RequirementsMsg::Recheck),
            LfsButton::Install => {
                let question = RequirementQuestion::Install {
                    program: lfs::PROGRAM,
                    purpose: Purpose::Lfs,
                };
                let path = path.to_owned();
                let slot = RequestSlot::for_file("need", &path);
                cx.ask::<Requirements>(question, slot, move |reply| {
                    ViewersMsg::RequirementAnswered {
                        path: path.clone(),
                        retry: AfterInstall::Nothing,
                        reply,
                    }
                });
            }
            LfsButton::ChooseProgram => {
                let query = Query::new(WorkQueue::Programs, |system| {
                    system.choose_program(lfs::PROGRAM)
                });
                let query = query
                    .in_slot(CHOOSE_PROGRAM)
                    .shown(UiText::WorkChoosingFile, WorkRank::Requested);
                cx.query(query, ViewersMsg::ProgramChosen);
            }
        }
    }

    /// Выбран файл программы `git-lfs`: путь уходит в настройки, а `Requirements` его проверит.
    pub(super) fn program_chosen(
        &self,
        answer: Answer<Result<Option<PathBuf>, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        match answer {
            Answer::Fresh(Ok(Some(path))) | Answer::Cached(Ok(Some(path))) => {
                // Настройки - текстовый файл: путь не в UTF-8 в нём стал бы другим.
                let Some(path) = path.to_str().map(quoted_path) else {
                    let failure = Failure::from(UiText::PathNotUtf8);
                    let failure = failure.of(Phrase::OfFile(shown(visible_path(&path))));

                    return cx.tell_failure(UiText::WorkPullingLfs, failure);
                };
                cx.send(ConfigMsg::Store(vec![(PROGRAM_SETTING.into(), Some(path))]));
            }
            Answer::Fresh(Err(error)) | Answer::Cached(Err(error)) => {
                cx.tell_failure(UiText::WorkPullingLfs, error.of(UiText::NoFileDialog));
            }
            Answer::Fresh(Ok(None)) | Answer::Cached(Ok(None)) | Answer::Failed => {}
        }
    }
}
