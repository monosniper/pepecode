//! Кодировка текста: меню у строки статуса (перечитать в другой, сохранить в другой), окошко
//! о знаке, которого нет в кодировке файла.

use std::path::{Path, PathBuf};

use pepe_core::{Buffer, Encoding};
use pepe_lib::infra::{guard::NOTICE, util::name};
use pepe_ui::text::{Phrase, Text as Label, t};

use super::{
    Disk,
    msg::{DiskMsg, Pick},
};
use crate::{
    exec::{
        Cx, Reply,
        input::{Action, InputSource},
        view::{Origin, Point},
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    panes::view::ShownFiles,
    popup::{
        Popup,
        msg::{Anchor, Ask, Choice, Item, Listing, Picked, Question, Sign, Size},
    },
    status::msg::StatusMsg,
    system::{DiskStamp, System},
    texts::{msg::TextsMsg, view::Text},
};

/// Места вопросов и чтения.
const MENU: &str = "encoding";
const ASKED: &str = "encoding-asked";
const REREAD: &str = "reread";

/// Кнопки окошек: отмена и согласие.
const BACK: usize = 0;
const GO: usize = 1;

/// Файл `path`, прочитанный в кодировке `encoding`; байты не в ней - отказ.
fn read_in(
    world: &dyn System,
    path: &Path,
    encoding: Encoding,
) -> Result<(Buffer, DiskStamp), String> {
    let (buffer, stamp) = world
        .read(path, Some(encoding))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    if buffer.encoding().without_bom() != encoding {
        let (path, encoding) = (&path.display(), &encoding.name());

        return Err(Phrase::NotReadIn { path, encoding }.to_string());
    }

    Ok((buffer, stamp))
}

/// Окошко с отменой и согласием `go` о файле `path`.
fn question(title: String, path: &Path, text: Label, go: Label, size: Size) -> Ask {
    Ask::Question(Question {
        title,
        name: name(path),
        text: t(text).into(),
        options: vec![Choice::new(t(Label::Cancel)), Choice::new(t(go))],
        primary: GO,
        cancel: Some(BACK),
        warning: true,
        size,
        ..Question::default()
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
        let items = [Label::RereadInEncoding, Label::SaveInEncoding].map(|label| Item {
            text: t(label).into(),
            ..Item::default()
        });
        self.menu(path, items.into(), Pick::Menu, cx);
    }

    /// Кодировки, в которые текст `path` перечитывается (`reread`) или сохраняется; нынешняя
    /// отмечена.
    fn encodings(&mut self, path: PathBuf, reread: bool, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        let encoding = text.snapshot.encoding();
        let (now, list): (Encoding, Vec<Encoding>) = match reread {
            true => (encoding.without_bom(), Encoding::readable().collect()),
            false => (encoding, Encoding::writable().collect()),
        };
        let item = |encoding: &Encoding| Item {
            text: encoding.name(),
            sign: (*encoding == now).then_some(Sign::Check),
            ..Item::default()
        };
        let items = list.iter().map(item).collect();
        self.menu(path, items, Pick::Encodings { reread, list }, cx);
    }

    /// Меню над кодировкой; ответ - `pick`.
    fn menu(&mut self, path: PathBuf, items: Vec<Item>, pick: Pick, cx: &mut Cx<Self>) {
        let Some(at) = self.anchor else {
            return;
        };
        let listing = Listing {
            origin: Some(Origin {
                action: Action::Menu,
                source: InputSource::Encoding,
            }),
            anchor: Anchor::Point(at),
            items,
            tall: false,
            places: None,
        };
        self.pick(path, Ask::Menu(listing), MENU, pick, cx);
    }

    fn pick(&mut self, path: PathBuf, ask: Ask, slot: &'static str, pick: Pick, cx: &mut Cx<Self>) {
        let slot = RequestSlot::for_file(slot, &path);
        cx.ask::<Popup>(ask, slot, move |answer| DiskMsg::Picked {
            path: path.clone(),
            pick: pick.clone(),
            answer,
        });
    }

    /// Ответ меню или окошка кодировки.
    pub(super) fn picked(
        &mut self,
        path: PathBuf,
        pick: Pick,
        answer: Reply<Picked>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(answer) = answer else {
            return;
        };
        match (pick, answer) {
            (Pick::Menu, Picked::Item { item, .. }) => self.encodings(path, item == 0, cx),
            (Pick::Encodings { reread, list }, Picked::Item { item, .. }) => {
                match (list.get(item), reread) {
                    (Some(&encoding), true) => self.reread_in(path, encoding, cx),
                    (Some(&encoding), false) => save_in(path, encoding, cx),
                    (None, _) => {}
                }
            }
            (Pick::Unencodable, Picked::Option { option: GO, .. }) => {
                save_in(path, Encoding::UTF8, cx);
            }
            (Pick::Reread(encoding), Picked::Option { option: GO, .. }) => {
                self.reread(path, encoding, cx);
            }
            _ => {}
        }
    }

    /// Перечитать текст `path` в `encoding`: с правками - после вопроса.
    fn reread_in(&mut self, path: PathBuf, encoding: Encoding, cx: &mut Cx<Self>) {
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
            Label::RereadLosesEdits,
            Label::Reread,
            Size::Usual,
        );
        self.pick(path, ask, ASKED, Pick::Reread(encoding), cx);
    }

    /// Чтение файла `path` в `encoding` вместо нынешнего текста.
    fn reread(&mut self, path: PathBuf, encoding: Encoding, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        let (revision, file) = (text.revision(), path.clone());
        let query = Query::new(WorkQueue::Reads, move |world| {
            read_in(world, &file, encoding)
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
        answer: Answer<Result<(Buffer, DiskStamp), String>>,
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

    /// Запись отказала: знака `sign` нет в кодировке текста `path` - окошко, сохранить ли в UTF-8.
    pub(super) fn unencodable(&mut self, path: PathBuf, sign: char, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        let encoding = text.snapshot.encoding().name();
        let title = Phrase::NotInEncoding {
            sign,
            encoding: &encoding,
        };
        let (hint, go) = (Label::UnencodableHint, Label::SaveInUtf8);
        let ask = question(title.to_string(), &path, hint, go, Size::Wide);
        self.pick(path, ask, ASKED, Pick::Unencodable, cx);
    }
}

/// Текст `path` пишется в `encoding`: кодировка - правка текста, затем запись.
fn save_in(path: PathBuf, encoding: Encoding, cx: &mut Cx<Disk>) {
    let paths = vec![path.clone()];
    cx.send(TextsMsg::Encode { path, encoding });
    cx.send(TextsMsg::Save { paths, over: false });
}
