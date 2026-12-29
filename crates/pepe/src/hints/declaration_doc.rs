//! Описание объявления для подсказки о слове, в ответе сервера на которую только код: место
//! объявления спрашивается у сервера, как для перехода к определению, а описание берётся из
//! комментария документации над ним - в открытом тексте или в файле на диске.

use pepe_core::{Snapshot, TextPosition};
use pepe_lib::{
    hints::hover::has_description,
    lang::{docblock::above, syntax::Language},
};

use super::{Hints, msg::HintsMsg, msg::HoveredWord};
use crate::{
    config::view::Languages,
    exec::{
        Cx, Reply,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    servers::{
        Servers,
        msg::{QuestionKind, ServerQuestion, ServerResponse},
    },
    system::ServerAnswer,
    texts::view::Text,
};

const DECLARATION_REQUEST: RequestSlot = RequestSlot::new("hover declaration");
const DECLARATION_READ_REQUEST: RequestSlot = RequestSlot::new("hover declaration read");

/// Ответ сервера о слове без описания и описание, найденное над объявлением слова.
pub(super) struct DeclarationDoc {
    word: HoveredWord,
    server_markup: String,
    doc: Option<String>,
}

/// Описание над объявлением в строке `line` текста `text`.
fn doc_in(text: &Snapshot, line: usize, language: Language) -> Option<String> {
    (line < text.line_count()).then(|| above(line, language, |index| text.line(index)))?
}

fn has_doc_comments(language: Language) -> bool {
    language.has_docblocks() || !language.doc_line_comments().is_empty()
}

impl Hints {
    /// Разметка ответа сервера `markup` о слове `word` с описанием над объявлением, если сервер
    /// описания не прислал. Описание, найденное для этого слова раньше, дописывается сразу, а
    /// место объявления спрашивается один раз на слово.
    pub(super) fn with_declaration_doc(
        &mut self,
        word: &HoveredWord,
        markup: String,
        cx: &mut Cx<Self>,
    ) -> String {
        let language = cx.read::<Text>(&word.path).and_then(|text| text.language());
        let needs_doc = language.is_some_and(has_doc_comments)
            && !markup.trim().is_empty()
            && !has_description(&markup);
        if !needs_doc {
            return markup;
        }
        let known = (self.declaration_doc.take()).filter(|known| known.word == *word);
        let doc = known.as_ref().and_then(|known| known.doc.clone());
        if known.is_none() {
            self.ask_declaration(word.clone(), cx);
        }
        self.declaration_doc = Some(DeclarationDoc {
            word: word.clone(),
            server_markup: markup.clone(),
            doc: doc.clone(),
        });

        match doc {
            Some(doc) => format!("{markup}\n\n{doc}"),
            None => markup,
        }
    }

    pub(super) fn forget_declaration_doc(&mut self, cx: &mut Cx<Self>) {
        cx.cancel(DECLARATION_REQUEST);
        cx.cancel(DECLARATION_READ_REQUEST);
        self.declaration_doc = None;
    }

    fn ask_declaration(&mut self, word: HoveredWord, cx: &mut Cx<Self>) {
        let question = ServerQuestion {
            path: word.path.clone(),
            revision: word.revision,
            kind: QuestionKind::Target(TextPosition {
                line: word.line,
                column: word.column,
            }),
        };
        cx.ask::<Servers>(question, DECLARATION_REQUEST, move |reply| {
            HintsMsg::DeclarationFound(word.clone(), reply)
        });
    }

    /// Читает описание над первым местом объявления: из открытого текста сразу, иначе с диска.
    pub(super) fn declaration_found(
        &mut self,
        word: HoveredWord,
        reply: Reply<ServerResponse>,
        cx: &mut Cx<Self>,
    ) {
        let Reply::Answered(ServerResponse::Cached(answer) | ServerResponse::Fresh(answer)) = reply
        else {
            return;
        };
        let ServerAnswer::Locations(locations) = &*answer.answer else {
            return;
        };
        if self.word.as_ref() != Some(&word) || answer.revision != word.revision {
            return;
        }
        let Some((path, line, _)) = locations.first().cloned() else {
            return self.declaration_doc_read(word, Answer::Fresh(None), cx);
        };
        let open_text = cx.read::<Text>(&path);
        let languages = cx.read::<Languages>(&());
        let language = (open_text.and_then(|text| text.language()))
            .or_else(|| languages?.language_of(&path))
            .or_else(|| cx.read::<Text>(&word.path)?.language());
        let Some(language) = language.filter(|language| has_doc_comments(*language)) else {
            return self.declaration_doc_read(word, Answer::Fresh(None), cx);
        };
        if let Some(text) = open_text {
            let doc = doc_in(&text.snapshot, line, language);

            return self.declaration_doc_read(word, Answer::Fresh(doc), cx);
        }
        let query = Query::new(WorkQueue::Reads, move |system| {
            let (buffer, _) = system.read(&path, None).ok()?;

            doc_in(&buffer.snapshot(), line, language)
        });
        cx.query(query.in_slot(DECLARATION_READ_REQUEST), move |answer| {
            HintsMsg::DeclarationRead(word.clone(), answer)
        });
    }

    /// Дописывает найденное описание к показанному ответу сервера о слове.
    pub(super) fn declaration_doc_read(
        &mut self,
        word: HoveredWord,
        answer: Answer<Option<String>>,
        cx: &mut Cx<Self>,
    ) {
        let doc = match answer {
            Answer::Cached(Some(doc)) | Answer::Fresh(Some(doc)) => Some(doc),
            // Сохранённый ответ указывал на прежнее объявление: его описание к новому не относится.
            Answer::Fresh(None) => None,
            Answer::Cached(None) | Answer::Failed => return,
        };
        if self.word.as_ref() != Some(&word) {
            return;
        }
        let Some(known) = (self.declaration_doc.as_mut()).filter(|known| known.word == word) else {
            return;
        };
        if known.doc == doc {
            return;
        }
        let markup = match &doc {
            Some(doc) => format!("{}\n\n{doc}", known.server_markup),
            None => known.server_markup.clone(),
        };
        known.doc = doc;
        self.show_markup(word, markup, cx);
    }
}
