//! "Сохранить как": окно системы, в котором выбирают файл, и запись текста в этот файл. Окно открыто
//! одно, остальные тексты ждут своей очереди.

use std::path::PathBuf;

use pepe_core::Snapshot;
use pepe_lib::files::untitled::{is_untitled, suggested_name};
use pepe_lib::infra::panics::internal_error;
use pepe_ui::text::Phrase;

use super::{
    Disk, LastWrite, PendingWriteState, SavedContent,
    msg::{DiskEvent, DiskMsg, Overwrite, SaveFailure, SavedAs, WriteResult},
    write_snapshot,
};
use crate::{
    exec::{
        Cx,
        view::{Project, WorkIndicator},
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    status::msg::StatusMsg,
    system::SaveDialog,
    texts::{msg::TextsMsg, view::Text},
};

const SAVE_DIALOG: RequestSlot = RequestSlot::new("save dialog");

/// Путь текста, открытого под номером `opened`: его могли переименовать, пока выбирали файл.
fn path_of(opened: u64, cx: &Cx<Disk>) -> Option<PathBuf> {
    let is_same =
        |path: &&PathBuf| (cx.read::<Text>(path)).is_some_and(|text| text.opened == opened);

    cx.ids::<Text>().find(is_same).cloned()
}

impl Disk {
    /// Спросит, под каким именем записать текст `path`: сразу или после тех, о ком спрашивает
    /// сейчас.
    pub(super) fn save_as(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(opened) = cx.read::<Text>(path).map(|text| text.opened) else {
            return;
        };
        if self.texts_to_place.contains(&opened) {
            return;
        }
        self.texts_to_place.push_back(opened);
        if self.texts_to_place.len() == 1 {
            self.ask_place(cx);
        }
    }

    /// Открывает окно системы для первого в очереди. Закрытые тем временем пропускаются.
    fn ask_place(&mut self, cx: &mut Cx<Self>) {
        while let Some(&opened) = self.texts_to_place.front() {
            let path = path_of(opened, cx);
            let text = path.as_ref().and_then(|path| cx.read::<Text>(path));
            let Some((path, text)) = path.as_ref().zip(text) else {
                self.texts_to_place.pop_front();
                continue;
            };
            let dialog = match is_untitled(path) {
                true => SaveDialog {
                    folder: (cx.read::<Project>(&()).cloned())
                        .filter(|root| !root.as_os_str().is_empty()),
                    name: suggested_name(path, &text.snapshot.line(0)),
                },
                false => SaveDialog::for_file(path),
            };
            let query = Query::new(WorkQueue::Programs, move |system| {
                system.choose_save_path(&dialog)
            });
            let query = query
                .in_slot(SAVE_DIALOG)
                .indicator(WorkIndicator::ChoosingFile);

            return cx.query(query, DiskMsg::PlaceChosen);
        }
    }

    /// Бросает и ждущие тексты: отказ от одного значит отказ от всего, ради чего их сохраняли.
    pub(super) fn cancel_save_as(&mut self, cx: &mut Cx<Self>) {
        self.texts_to_place.clear();
        cx.emit(DiskEvent::SaveAsCancelled);
    }

    /// Файл `target` поверх открытого в другой вкладке с правками не пишется: они бы пропали.
    pub(super) fn place_chosen(
        &mut self,
        answer: Answer<Result<Option<PathBuf>, String>>,
        cx: &mut Cx<Self>,
    ) {
        let chosen = match answer {
            Answer::Fresh(chosen) | Answer::Cached(chosen) => chosen,
            Answer::Failed => Err(internal_error().into()),
        };
        let target = match chosen {
            Ok(Some(target)) => target,
            Ok(None) => return self.cancel_save_as(cx),
            Err(error) => {
                cx.send(StatusMsg::Fail(Phrase::NoSaveDialog(&error).to_string()));

                return self.cancel_save_as(cx);
            }
        };
        let source = self
            .texts_to_place
            .front()
            .and_then(|&opened| path_of(opened, cx));
        let Some(source) = source else {
            self.texts_to_place.pop_front();

            return self.ask_place(cx);
        };
        let is_edited = cx.read::<Text>(&target).is_some_and(|text| text.dirty);
        if target != source && is_edited {
            let message = Phrase::TargetIsEdited(&target.display()).to_string();
            cx.send(StatusMsg::Fail(message));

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
        self.pending_writes
            .insert(source.clone(), PendingWriteState { revision }, cx);
        let query = Query::new(WorkQueue::Writes, move |system| {
            let is_new = matches!(system.stamp(snapshot.path()), Ok(None));
            let result = write_snapshot(system, &snapshot, Overwrite::default());

            SavedAs { result, is_new }
        });
        cx.query(query.indicator(WorkIndicator::Saving), move |answer| {
            DiskMsg::WrittenAs {
                source: source.clone(),
                target: target.clone(),
                revision,
                state,
                answer,
            }
        });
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
        let saved = match answer {
            Answer::Fresh(saved) | Answer::Cached(saved) => Some(saved),
            Answer::Failed => None,
        };
        let is_new = saved.as_ref().is_some_and(|saved| saved.is_new);
        let failure = match saved.map(|saved| saved.result) {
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
            Some(WriteResult::Refused) => Some(SaveFailure::ChangedOutside),
            Some(WriteResult::Unencodable(character)) => Some(SaveFailure::Unencodable(character)),
            Some(WriteResult::Failed(error)) => Some(SaveFailure::Io(error)),
            None => Some(SaveFailure::Panicked),
        };
        let write_ended = DiskMsg::WriteEnded {
            path: source,
            revision,
        };
        if failure.is_some() {
            self.texts_to_place.clear();
            cx.emit(DiskEvent::Written {
                path: target,
                failure,
            });

            return cx.send(write_ended);
        }
        cx.send(write_ended);
        if is_new {
            cx.emit(DiskEvent::Changed {
                paths: vec![target.clone()],
                moved: vec![target.clone()],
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
