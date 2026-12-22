//! Кодировка текста: меню у строки статуса (перечитать в другой, сохранить в другой), окошко
//! о символе, которого нет в кодировке файла.

use std::path::{Path, PathBuf};

use pepe_core::{Buffer, FileEncoding};
use pepe_lib::infra::{panics::NOTICE, util::name};
use pepe_ui::text::{Phrase, UiText, t};

use super::{
    Disk,
    msg::{DiskMsg, EncodingQuestion, Overwrite},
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
    status::msg::StatusMsg,
    system::{FileStamp, System},
    texts::{msg::TextsMsg, view::Text},
};

/// Места запросов и чтения.
const MENU: &str = "encoding";
const DIALOG: &str = "encoding-asked";
const REREAD: &str = "reread";

/// Кнопки окошек: отмена и согласие.
const CANCEL_BUTTON: usize = 0;
const CONFIRM_BUTTON: usize = 1;

/// Файл `path`, прочитанный в кодировке `encoding`; байты не в ней - отказ.
fn read_in(
    system: &dyn System,
    path: &Path,
    encoding: FileEncoding,
) -> Result<(Buffer, FileStamp), String> {
    let (buffer, stamp) = system
        .read(path, Some(encoding))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    if buffer.encoding().without_bom() != encoding {
        let (path, encoding) = (&path.display(), &encoding.name());

        return Err(Phrase::NotReadIn { path, encoding }.to_string());
    }

    Ok((buffer, stamp))
}

/// Окошко с отменой и согласием `go` о файле `path`.
fn question(
    title: String,
    path: &Path,
    text: UiText,
    go: UiText,
    size: DialogWidth,
) -> PopupRequest {
    PopupRequest::Question(PopupQuestion {
        title,
        name: name(path),
        text: t(text).into(),
        options: vec![
            QuestionOption::new(t(UiText::Cancel)),
            QuestionOption::new(t(go)),
        ],
        primary: CONFIRM_BUTTON,
        cancel: Some(CANCEL_BUTTON),
        warning: true,
        size,
        ..PopupQuestion::default()
    })
}

impl Disk {
    /// Меню у кодировки показанного текста: перечитать в другой, сохранить в другой.
    pub(super) fn encoding_menu(&mut self, at: Point, cx: &mut Cx<Self>) {
        let shown = cx.read::<ShownFiles>(&()).and_then(|shown| shown.active());
        let Some(path) = shown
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
        self.menu(path, items.into(), EncodingQuestion::Menu, cx);
    }

    /// Кодировки, в которые текст `path` перечитывается (`reread`) или сохраняется; нынешняя
    /// отмечена.
    fn encodings(&mut self, path: PathBuf, reread: bool, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        let encoding = text.snapshot.encoding();
        let (now, list): (FileEncoding, Vec<FileEncoding>) = match reread {
            true => (encoding.without_bom(), FileEncoding::readable().collect()),
            false => (encoding, FileEncoding::writable().collect()),
        };
        let item = |encoding: &FileEncoding| Item {
            text: encoding.name(),
            icon: (*encoding == now).then_some(ItemIcon::Check),
            ..Item::default()
        };
        let items = list.iter().map(item).collect();
        self.menu(
            path,
            items,
            EncodingQuestion::Encodings { reread, list },
            cx,
        );
    }

    /// Меню над кодировкой; ответ - `pick`.
    fn menu(&mut self, path: PathBuf, items: Vec<Item>, pick: EncodingQuestion, cx: &mut Cx<Self>) {
        let Some(at) = self.anchor else {
            return;
        };
        let listing = MenuRequest {
            cause: Some(OpenCause {
                action: Action::Menu,
                spot: HitSpot::Encoding,
            }),
            anchor: Anchor::Point(at),
            items,
            two_line_rows: false,
            locations_header: None,
        };
        self.ask_encoding(path, PopupRequest::Menu(listing), MENU, pick, cx);
    }

    fn ask_encoding(
        &mut self,
        path: PathBuf,
        ask: PopupRequest,
        slot: &'static str,
        pick: EncodingQuestion,
        cx: &mut Cx<Self>,
    ) {
        let slot = RequestSlot::for_file(slot, &path);
        cx.ask::<Popup>(ask, slot, move |answer| DiskMsg::EncodingAnswered {
            path: path.clone(),
            pick: pick.clone(),
            answer,
        });
    }

    /// Ответ меню или окошка кодировки.
    pub(super) fn encoding_answered(
        &mut self,
        path: PathBuf,
        pick: EncodingQuestion,
        answer: Reply<PopupAnswer>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(answer) = answer else {
            return;
        };
        match (pick, answer) {
            (EncodingQuestion::Menu, PopupAnswer::Item { item, .. }) => {
                self.encodings(path, item == 0, cx)
            }
            (EncodingQuestion::Encodings { reread, list }, PopupAnswer::Item { item, .. }) => {
                match (list.get(item), reread) {
                    (Some(&encoding), true) => self.reread_in(path, encoding, cx),
                    (Some(&encoding), false) => save_in(path, encoding, cx),
                    (None, _) => {}
                }
            }
            (
                EncodingQuestion::Unencodable,
                PopupAnswer::Button {
                    option: CONFIRM_BUTTON,
                    ..
                },
            ) => {
                save_in(path, FileEncoding::UTF8, cx);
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

    /// Перечитать текст `path` в `encoding`: с правками - после вопроса.
    fn reread_in(&mut self, path: PathBuf, encoding: FileEncoding, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        if !text.dirty {
            return self.reread(path, encoding, cx);
        }
        let title = Phrase::RereadIn(&encoding.name()).to_string();
        let ask = question(
            title,
            &path,
            UiText::RereadLosesEdits,
            UiText::Reread,
            DialogWidth::Medium,
        );
        self.ask_encoding(path, ask, DIALOG, EncodingQuestion::Reread(encoding), cx);
    }

    /// Чтение файла `path` в `encoding` вместо нынешнего текста.
    fn reread(&mut self, path: PathBuf, encoding: FileEncoding, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        let (revision, file) = (text.revision(), path.clone());
        let query = Query::new(WorkQueue::Reads, move |system| {
            read_in(system, &file, encoding)
        });
        let slot = RequestSlot::for_file(REREAD, &path);
        cx.query(query.in_slot(slot), move |answer| DiskMsg::Reread {
            path: path.clone(),
            revision,
            answer,
        });
    }

    /// Прочитанное в кодировке - тексту, если его не правили с тех пор; на диске то же - только
    /// отметка.
    pub(super) fn reread_done(
        &mut self,
        path: PathBuf,
        revision: u64,
        answer: Answer<Result<(Buffer, FileStamp), String>>,
        cx: &mut Cx<Self>,
    ) {
        let (buffer, stamp) = match answer {
            Answer::Fresh(Ok(read)) => read,
            Answer::Fresh(Err(error)) => return cx.send(StatusMsg::Fail(error)),
            Answer::Cached(_) | Answer::Failed => return cx.send(StatusMsg::Fail(NOTICE.into())),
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
            return cx.send(StatusMsg::Show(
                Phrase::NoLongerText(&path.display()).to_string(),
            ));
        }
        cx.send(TextsMsg::Reload {
            path,
            revision,
            buffer,
            stamp,
        });
    }

    /// Запись отказала: символа `sign` нет в кодировке текста `path` - окошко, сохранить ли в
    /// UTF-8.
    pub(super) fn ask_save_utf8(&mut self, path: PathBuf, sign: char, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        let encoding = text.snapshot.encoding().name();
        let title = Phrase::NotInEncoding {
            sign,
            encoding: &encoding,
        };
        let (hint, go) = (UiText::UnencodableHint, UiText::SaveInUtf8);
        let ask = question(title.to_string(), &path, hint, go, DialogWidth::Wide);
        self.ask_encoding(path, ask, DIALOG, EncodingQuestion::Unencodable, cx);
    }
}

/// Текст `path` пишется в `encoding`: кодировка - правка текста, затем запись.
fn save_in(path: PathBuf, encoding: FileEncoding, cx: &mut Cx<Disk>) {
    let paths = vec![path.clone()];
    cx.send(TextsMsg::SetEncoding { path, encoding });
    cx.send(TextsMsg::Save {
        paths,
        overwrite: Overwrite::default(),
    });
}
