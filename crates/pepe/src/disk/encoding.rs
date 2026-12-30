//! Кодировка текста: меню над строкой статуса, где файл можно перечитать или сохранить в другой
//! кодировке, и окошко о символе, которого в кодировке файла нет.

use pepe_lib::infra::{failure::Failure, util::name};
use std::path::{Path, PathBuf};

use pepe_core::{FileEncoding, IndentationLayer};
use pepe_ui::{
    draw::parts::StatusSlot,
    text::{Phrase, UiText, shown, t},
};

use super::{
    Disk,
    msg::{DiskMsg, EncodingQuestion, Overwrite, RereadFile},
};
use crate::{
    exec::{
        Cx, Reply,
        input::{Action, HitSpot},
        view::{OpenCause, Point},
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    panes::view::ShownFiles,
    popup::{
        Popup,
        msg::{
            Anchor, DialogWidth, Item, ItemIcon, MenuRequest, PopupAnswer, PopupQuestion,
            PopupRequest, QuestionOption,
        },
    },
    system::System,
    texts::{msg::TextsMsg, view::Text},
};

const MENU: &str = "encoding";
const DIALOG: &str = "encoding-asked";
const REREAD: &str = "reread";

const CANCEL_BUTTON: usize = 0;
const CONFIRM_BUTTON: usize = 1;

/// Читает файл `path` в кодировке `encoding`; ошибка, если его байты ей не соответствуют.
fn read_in_encoding(
    system: &dyn System,
    path: &Path,
    encoding: FileEncoding,
) -> Result<RereadFile, Failure> {
    let (buffer, stamp) = system
        .read(path, Some(encoding))
        .map_err(|error| Failure::from(error).of(Phrase::OfFile(shown(path.display()))))?;
    if buffer.encoding().without_bom() != encoding {
        let (path, encoding) = (&path.display(), &encoding.name());

        return Err(Phrase::NotReadIn {
            path: shown(path),
            encoding: shown(encoding),
        }
        .into());
    }

    Ok(RereadFile {
        detected_indentation: IndentationLayer::detect(&buffer.snapshot()),
        buffer,
        stamp,
    })
}

/// Окошко с вопросом о файле `path`: отмена и согласие с надписью `confirm`.
fn encoding_dialog(
    title: String,
    path: &Path,
    text: UiText,
    confirm: UiText,
    size: DialogWidth,
) -> PopupRequest {
    PopupRequest::Question(PopupQuestion {
        title,
        name: name(path),
        text: t(text).into(),
        options: vec![
            QuestionOption::new(t(UiText::Cancel)),
            QuestionOption::new(t(confirm)),
        ],
        primary: CONFIRM_BUTTON,
        cancel: Some(CANCEL_BUTTON),
        warning: true,
        size,
        ..PopupQuestion::default()
    })
}

/// Вопрос, перечитать ли правленый текст `path` в кодировке `encoding`.
pub(super) fn reread_request(path: &Path, encoding: FileEncoding) -> PopupRequest {
    encoding_dialog(
        Phrase::RereadIn(shown(encoding.name())).to_string(),
        path,
        UiText::RereadLosesEdits,
        UiText::Reread,
        DialogWidth::Medium,
    )
}

/// Вопрос, сохранить ли в UTF-8 текст `path`: символа `sign` нет в его кодировке `encoding`.
pub(super) fn unencodable_request(path: &Path, sign: char, encoding: FileEncoding) -> PopupRequest {
    let title = Phrase::NotInEncoding {
        sign,
        encoding: shown(encoding.name()),
    };
    let (hint, confirm) = (UiText::UnencodableHint, UiText::SaveInUtf8);

    encoding_dialog(title.to_string(), path, hint, confirm, DialogWidth::Wide)
}

impl Disk {
    /// Открывает меню кодировки показанного текста: перечитать или сохранить в другой.
    pub(super) fn encoding_menu(&mut self, at: Point, cx: &mut Cx<Self>) {
        let active_path = cx
            .read::<ShownFiles>(&())
            .and_then(|shown_files| shown_files.active());
        let Some(path) = active_path
            .filter(|path| cx.read::<Text>(path).is_some())
            .cloned()
        else {
            return;
        };
        self.anchor = Some(at);
        let items = [UiText::RereadInEncoding, UiText::SaveInEncoding].map(|label| Item {
            text: t(label).into(),
            ..Item::default()
        });
        self.open_encoding_menu(path, items.into(), EncodingQuestion::Menu, cx);
    }

    /// Открывает список кодировок, в которых текст `path` можно перечитать (`reread`) или
    /// сохранить; нынешняя отмечена.
    fn open_encoding_list(&mut self, path: PathBuf, reread: bool, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        let encoding = text.snapshot.encoding();
        let (current, encodings): (FileEncoding, Vec<FileEncoding>) = match reread {
            true => (encoding.without_bom(), FileEncoding::readable().collect()),
            false => (encoding, FileEncoding::writable().collect()),
        };
        let item = |encoding: &FileEncoding| Item {
            text: encoding.name(),
            icon: (*encoding == current).then_some(ItemIcon::Check),
            ..Item::default()
        };
        let items = encodings.iter().map(item).collect();
        self.open_encoding_menu(
            path,
            items,
            EncodingQuestion::Encodings {
                reread,
                list: encodings,
            },
            cx,
        );
    }

    /// Открывает над кодировкой меню; `encoding_question` говорит, о чём оно.
    fn open_encoding_menu(
        &mut self,
        path: PathBuf,
        items: Vec<Item>,
        encoding_question: EncodingQuestion,
        cx: &mut Cx<Self>,
    ) {
        let Some(point) = self.anchor else {
            return;
        };
        let request = MenuRequest {
            cause: Some(OpenCause {
                action: Action::Menu,
                spot: HitSpot::StatusPart(StatusSlot::Encoding),
            }),
            anchor: Anchor::Point(point),
            items,
            two_line_rows: false,
            locations_header: None,
        };
        self.ask_about_encoding(
            path,
            PopupRequest::Menu(request),
            MENU,
            encoding_question,
            cx,
        );
    }

    fn ask_about_encoding(
        &mut self,
        path: PathBuf,
        request: PopupRequest,
        slot: &'static str,
        encoding_question: EncodingQuestion,
        cx: &mut Cx<Self>,
    ) {
        let slot = RequestSlot::for_file(slot, &path);
        cx.ask::<Popup>(request, slot, move |answer| DiskMsg::EncodingAnswered {
            path: path.clone(),
            question: encoding_question.clone(),
            answer,
        });
    }

    /// Пришёл ответ меню или окошка кодировки.
    pub(super) fn encoding_answered(
        &mut self,
        path: PathBuf,
        encoding_question: EncodingQuestion,
        answer: Reply<PopupAnswer>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(answer) = answer else {
            return;
        };
        match (encoding_question, answer) {
            (EncodingQuestion::Menu, PopupAnswer::Item { item, .. }) => {
                self.open_encoding_list(path, item == 0, cx)
            }
            (
                EncodingQuestion::Encodings {
                    reread,
                    list: encodings,
                },
                PopupAnswer::Item { item, .. },
            ) => match (encodings.get(item), reread) {
                (Some(&encoding), true) => self.request_reread(path, encoding, cx),
                (Some(&encoding), false) => save_in_encoding(path, encoding, cx),
                (None, _) => {}
            },
            (
                EncodingQuestion::Unencodable,
                PopupAnswer::Button {
                    option: CONFIRM_BUTTON,
                    ..
                },
            ) => {
                save_in_encoding(path, FileEncoding::UTF8, cx);
            }
            (
                EncodingQuestion::Reread(encoding),
                PopupAnswer::Button {
                    option: CONFIRM_BUTTON,
                    ..
                },
            ) => {
                self.reread(path, encoding, cx);
            }
            _ => {}
        }
    }

    /// Перечитывает текст `path` в кодировке `encoding`; если в нём есть правки, сначала
    /// спрашивает.
    fn request_reread(&mut self, path: PathBuf, encoding: FileEncoding, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        if !text.is_dirty {
            return self.reread(path, encoding, cx);
        }
        let request = reread_request(&path, encoding);
        self.ask_about_encoding(
            path,
            request,
            DIALOG,
            EncodingQuestion::Reread(encoding),
            cx,
        );
    }

    /// Читает файл `path` в кодировке `encoding`, чтобы заменить им текст.
    fn reread(&mut self, path: PathBuf, encoding: FileEncoding, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        let (revision, file) = (text.revision(), path.clone());
        let query = Query::new(WorkQueue::Reads, move |system| {
            read_in_encoding(system, &file, encoding)
        });
        let slot = RequestSlot::for_file(REREAD, &path);
        cx.query(query.in_slot(slot), move |answer| DiskMsg::Reread {
            path: path.clone(),
            revision,
            answer,
        });
    }

    /// Файл прочитан в выбранной кодировке: заменяет им текст, если тот с тех пор не правили. Если
    /// содержимое то же, меняется только отметка файла.
    pub(super) fn reread_finished(
        &mut self,
        path: PathBuf,
        revision: u64,
        answer: Answer<Result<RereadFile, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let RereadFile {
            buffer,
            detected_indentation,
            stamp,
        } = match answer {
            Answer::Fresh(Ok(content)) => content,
            Answer::Fresh(Err(error)) => return cx.tell_failure(UiText::RereadInEncoding, error),
            Answer::Cached(_) | Answer::Failed => {
                return cx.tell_failure(UiText::RereadInEncoding, UiText::InternalError);
            }
        };
        let Some(text) = cx
            .read::<Text>(&path)
            .filter(|text| text.revision() == revision)
        else {
            return;
        };
        let stamp = Some(stamp);
        if buffer.same_as(&text.snapshot) {
            let state = text.state;
            return cx.send(TextsMsg::Saved {
                path,
                revision,
                state,
                stamp,
            });
        }
        if !buffer.is_supported() {
            return cx.tell(
                UiText::RereadInEncoding,
                Phrase::NoLongerText(shown(path.display())),
            );
        }
        cx.send(TextsMsg::Reload {
            path,
            revision,
            buffer,
            detected_indentation,
            stamp,
        });
    }

    /// Записать не удалось: символа `character` нет в кодировке текста `path`. Спрашивает,
    /// сохранить ли в UTF-8.
    pub(super) fn ask_save_utf8(&mut self, path: PathBuf, character: char, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        let request = unencodable_request(&path, character, text.snapshot.encoding());
        self.ask_about_encoding(path, request, DIALOG, EncodingQuestion::Unencodable, cx);
    }
}

/// Меняет кодировку текста `path` на `encoding` и записывает его.
fn save_in_encoding(path: PathBuf, encoding: FileEncoding, cx: &mut Cx<Disk>) {
    let paths = vec![path.clone()];
    cx.send(TextsMsg::SetEncoding { path, encoding });
    cx.send(TextsMsg::Save {
        paths,
        overwrite: Overwrite::default(),
    });
}
