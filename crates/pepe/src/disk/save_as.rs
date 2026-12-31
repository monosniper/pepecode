//! "Сохранить как": окно системы, в котором выбирают файл, и запись текста в этот файл. Окно открыто
//! одно, остальные тексты ждут своей очереди.

use std::path::PathBuf;

use pepe_core::{Snapshot, visible_path};
use pepe_lib::{
    files::untitled::{is_untitled, suggested_name},
    infra::failure::Failure,
};
use pepe_ui::text::{Phrase, UiText, shown};

use super::{
    Disk, LastWrite, SavedContent,
    msg::{DiskEvent, DiskMsg, Overwrite, SaveFailure, SavedAs, WriteResult},
    write_snapshot,
};
use crate::{
    exec::{
        Cx,
        view::{Project, WorkRank},
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    system::SaveDialog,
    texts::{msg::TextsMsg, view::Text},
    vcs::view::{OpenedRequest, is_in_request},
};

const SAVE_DIALOG: RequestSlot = RequestSlot::new("save dialog");

/// Путь текста, открытого под номером `opening_id`: его могли переименовать, пока выбирали файл.
fn path_of(opening_id: u64, cx: &Cx<Disk>) -> Option<PathBuf> {
    let is_same =
        |path: &&PathBuf| (cx.read::<Text>(path)).is_some_and(|text| text.opening_id == opening_id);

    cx.ids::<Text>().find(is_same).cloned()
}

/// Директория, с которой открывается окно: проект, а у открытого запроса на слияние - тот, из
/// которого его открыли.
fn project_folder(cx: &Cx<Disk>) -> Option<PathBuf> {
    let home = cx.read::<OpenedRequest>(&()).map(|request| &request.home);

    home.or_else(|| cx.read::<Project>(&())).cloned()
}

impl Disk {
    /// Спросит, под каким именем записать текст `path`: сразу или после тех, о ком спрашивает
    /// сейчас.
    pub(super) fn save_as(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(opening_id) = cx.read::<Text>(path).map(|text| text.opening_id) else {
            return;
        };
        if self.texts_to_place.contains(&opening_id) {
            return;
        }
        self.texts_to_place.push_back(opening_id);
        if self.texts_to_place.len() == 1 {
            self.ask_place(cx);
        }
    }

    /// Открывает окно системы для первого в очереди. Закрытые тем временем пропускаются.
    fn ask_place(&mut self, cx: &mut Cx<Self>) {
        while let Some(&opening_id) = self.texts_to_place.front() {
            let path = path_of(opening_id, cx);
            let text = path.as_ref().and_then(|path| cx.read::<Text>(path));
            let Some((path, text)) = path.as_ref().zip(text) else {
                self.texts_to_place.pop_front();
                continue;
            };
            let dialog = match is_untitled(path) {
                true => SaveDialog {
                    folder: (text.save_folder.clone())
                        .or_else(|| project_folder(cx))
                        .filter(|folder| !folder.as_os_str().is_empty()),
                    name: suggested_name(path, &text.snapshot.line(0)),
                },
                false => SaveDialog::for_file(path),
            };
            let query = Query::new(WorkQueue::Programs, move |system| {
                system.choose_save_path(&dialog)
            });
            let query = query
                .in_slot(SAVE_DIALOG)
                .shown(UiText::WorkChoosingFile, WorkRank::Requested);

            return cx.query(query, DiskMsg::PlaceChosen);
        }
    }

    /// Бросает и ждущие тексты: отказ от одного значит отказ от всего, ради чего их сохраняли.
    pub(super) fn cancel_save_as(&mut self, cx: &mut Cx<Self>) {
        self.texts_to_place.clear();
        cx.emit(DiskEvent::SaveAsCancelled);
    }

    /// Файл `target` поверх открытого в другой вкладке с правками не пишется: они бы пропали. Не
    /// пишется он и в копию просмотра запроса на слияние.
    pub(super) fn place_chosen(
        &mut self,
        answer: Answer<Result<Option<PathBuf>, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let dialog_answer = match answer {
            Answer::Fresh(dialog_answer) | Answer::Cached(dialog_answer) => dialog_answer,
            Answer::Failed => Err(UiText::InternalError.into()),
        };
        let target = match dialog_answer {
            Ok(Some(target)) => target,
            Ok(None) => return self.cancel_save_as(cx),
            Err(error) => {
                cx.tell_failure(UiText::SaveAsDots, error.of(UiText::NoSaveDialog));

                return self.cancel_save_as(cx);
            }
        };
        if is_in_request(&target, &cx.views()) {
            cx.refuse(UiText::RequestReadOnly);

            return self.cancel_save_as(cx);
        }
        let source = self
            .texts_to_place
            .front()
            .and_then(|&opening_id| path_of(opening_id, cx));
        let Some(source) = source else {
            self.texts_to_place.pop_front();

            return self.ask_place(cx);
        };
        let is_edited = cx.read::<Text>(&target).is_some_and(|text| text.is_dirty);
        if target != source && is_edited {
            let message = Phrase::TargetIsEdited(shown(visible_path(&target)));
            cx.tell_failure(UiText::SaveAsDots, message);

            return self.cancel_save_as(cx);
        }
        cx.send(TextsMsg::WriteAs { source, target });
    }

    /// Пишет снимок текста `source` в выбранный файл: на замену существующего согласились в окне
    /// системы.
    pub(super) fn write_as(
        &mut self,
        source: PathBuf,
        snapshot: Snapshot,
        state: u64,
        cx: &mut Cx<Self>,
    ) {
        let (target, revision) = (snapshot.path().to_owned(), snapshot.revision());
        let content = Some(SavedContent {
            snapshot: snapshot.clone(),
            state,
        });
        let last_write = LastWrite {
            at: cx.now,
            content,
            stamp: None,
        };
        self.last_writes.insert(target.clone(), last_write);
        self.write_started(source.clone(), revision, cx);
        let query = Query::new(WorkQueue::Writes, move |system| {
            let is_new = matches!(system.stamp(snapshot.path()), Ok(None));
            let result = write_snapshot(system, &snapshot, Overwrite::default(), None);

            SavedAs { result, is_new }
        });
        cx.query(
            query.shown(UiText::WorkSaving, WorkRank::Requested),
            move |answer| DiskMsg::WrittenAs {
                source: source.clone(),
                target: target.clone(),
                revision,
                state,
                answer,
            },
        );
    }

    /// Запись под новым именем кончилась: текст становится этим файлом, а следующий в очереди
    /// получает своё окно.
    pub(super) fn written_as(
        &mut self,
        (source, target): (PathBuf, PathBuf),
        (revision, state): (u64, u64),
        answer: Answer<SavedAs>,
        cx: &mut Cx<Self>,
    ) {
        let saved_as = match answer {
            Answer::Fresh(saved_as) | Answer::Cached(saved_as) => Some(saved_as),
            Answer::Failed => None,
        };
        let is_new = saved_as.as_ref().is_some_and(|saved_as| saved_as.is_new);
        let failure = match saved_as.map(|saved_as| saved_as.result) {
            Some(WriteResult::Done(stamp)) => {
                if let Some(last_write) = self.last_writes.get_mut(&target) {
                    (last_write.at, last_write.stamp) = (cx.now, Some(stamp));
                }
                cx.send(TextsMsg::SavedAs {
                    source: source.clone(),
                    target: target.clone(),
                    revision,
                    state,
                    stamp,
                });

                None
            }
            Some(WriteResult::ReadOnly { .. }) => Some(SaveFailure::ReadOnly),
            Some(WriteResult::Refused(_)) => Some(SaveFailure::ChangedOutside),
            Some(WriteResult::Unencodable(character)) => Some(SaveFailure::Unencodable(character)),
            Some(WriteResult::Failed(error)) => Some(SaveFailure::Io(error)),
            None => Some(SaveFailure::Panicked),
        };
        let write_ended = DiskMsg::WriteEnded {
            path: source,
            revision,
        };
        if let Some(failure) = &failure {
            self.write_failed(&target, failure);
        }
        if failure.is_some() {
            self.texts_to_place.clear();
            cx.emit(DiskEvent::Written {
                path: target,
                failure,
            });
            // Тексты остались при прежних именах.
            cx.emit(DiskEvent::SaveAsCancelled);

            return cx.send(write_ended);
        }
        cx.send(write_ended);
        if is_new {
            cx.emit(DiskEvent::Changed {
                paths: vec![target.clone()],
                created_or_deleted: vec![target.clone()],
                all: false,
            });
        }
        cx.emit(DiskEvent::Written {
            path: target,
            failure: None,
        });
        self.texts_to_place.pop_front();
        self.ask_place(cx);
    }
}
