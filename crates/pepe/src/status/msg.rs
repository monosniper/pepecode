//! Сообщения строке состояния: что случилось, чьё это дело и что с этим можно сделать. Где и сколько
//! показывать сообщение, решает `status`.

use std::{path::PathBuf, sync::Arc};

use pepe_lib::infra::failure::Failure;
use pepe_ui::{
    draw::parts::{StatusSlot, Tone},
    text::{UiText, Wording},
};

use crate::exec::{
    Component, ComponentId, Cx, Msg,
    view::{Rect, WorkId},
};

/// Дело, о котором сообщение. Новое сообщение о том же деле заменяет прежнее, а начавшаяся работа
/// убирает его.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub component: ComponentId,
    /// Подпись дела - та же, что у его работы.
    pub deed: UiText,
    /// С чем дело, если таких дел бывает несколько сразу: файл или папка.
    pub subject: Option<PathBuf>,
}

impl Origin {
    pub fn new(component: ComponentId, deed: UiText) -> Self {
        Origin {
            component,
            deed,
            subject: None,
        }
    }

    pub fn about(self, subject: impl Into<PathBuf>) -> Self {
        Origin {
            subject: Some(subject.into()),
            ..self
        }
    }
}

/// Сырой текст или файл за сообщением. Показывается, только когда его просят.
#[derive(Clone, Debug, PartialEq)]
pub enum Detail {
    /// Вывод программы или текст ошибки; открывает его кнопка `button`.
    Output { button: UiText, text: Arc<str> },
    /// Файл: открывается вкладкой.
    File { button: UiText, path: PathBuf },
}

impl Detail {
    pub fn button(&self) -> UiText {
        match self {
            Detail::Output { button, .. } | Detail::File { button, .. } => *button,
        }
    }
}

/// Что предлагает уведомление.
#[derive(Clone, Debug, PartialEq)]
pub struct NoticeAction {
    pub label: Wording,
    /// Действие только показывает или копирует: решение остаётся за уведомлением.
    pub keeps_notice: bool,
}

impl NoticeAction {
    pub fn new(label: impl Into<Wording>) -> Self {
        NoticeAction {
            label: label.into(),
            keeps_notice: false,
        }
    }

    pub fn keeping_notice(self) -> Self {
        NoticeAction {
            keeps_notice: true,
            ..self
        }
    }
}

/// Сообщение пользователю.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub origin: Origin,
    pub tone: Tone,
    pub text: Wording,
    pub detail: Option<Detail>,
    pub actions: Vec<NoticeAction>,
}

impl Notice {
    pub fn new(origin: Origin, tone: Tone, text: impl Into<Wording>) -> Self {
        Notice {
            origin,
            tone,
            text: text.into(),
            detail: None,
            actions: Vec::new(),
        }
    }

    /// Неудача; её сырой текст становится подробностями.
    pub fn failure(origin: Origin, failure: impl Into<Failure>) -> Self {
        let Failure { text, detail } = failure.into();
        let button = UiText::Details;

        Notice {
            detail: detail.map(|text| Detail::Output { button, text }),
            ..Notice::new(origin, Tone::Error, text)
        }
    }

    /// Та же неудача, чьи подробности - вывод программы: их открывает кнопка `button`.
    pub fn with_output_button(mut self, output_button: UiText) -> Self {
        if let Some(Detail::Output { button, .. }) = &mut self.detail {
            *button = output_button;
        }

        self
    }

    /// Сообщение готовой строкой.
    pub(super) fn raw(tone: Tone, text: String) -> Self {
        let origin = Origin::new(ComponentId::Status, UiText::Details);

        Notice::new(origin, tone, Wording::Raw(text.into()))
    }
}

/// Действия, предложенные уведомлениями компонента. `status` называет выбранное номером, а что оно
/// делает, знает только тот, кто его предложил.
pub struct Offers<A>(Vec<(Origin, Vec<A>)>);

impl<A> Default for Offers<A> {
    fn default() -> Self {
        Offers(Vec::new())
    }
}

impl<A: Clone> Offers<A> {
    /// Запоминает действия уведомления о деле `origin` взамен прежних.
    pub fn offer(&mut self, origin: &Origin, actions: Vec<A>) {
        self.0.retain(|(offered, _)| offered != origin);
        if !actions.is_empty() {
            self.0.push((origin.clone(), actions));
        }
    }

    pub fn chosen(&self, origin: &Origin, index: usize) -> Option<A> {
        let (_, actions) = self.0.iter().find(|(offered, _)| offered == origin)?;

        actions.get(index).cloned()
    }
}

/// Действие окошка с выводом: надпись и сообщение, которое оно шлёт.
#[derive(Debug)]
pub struct OutputAction {
    pub label: UiText,
    pub make_msg: fn() -> Msg,
}

/// Вывод программы для окошка.
#[derive(Debug)]
pub struct ShownOutput {
    pub title: Wording,
    /// Сведения у правого края шапки.
    pub aside: Option<Wording>,
    pub text: Arc<str>,
    pub note: Option<UiText>,
    pub actions: Vec<OutputAction>,
}

impl ShownOutput {
    pub fn new(title: impl Into<Wording>, text: impl Into<Arc<str>>) -> Self {
        ShownOutput {
            title: title.into(),
            aside: None,
            text: text.into(),
            note: None,
            actions: Vec::new(),
        }
    }
}

#[derive(Debug)]
pub enum StatusMsg {
    Notify(Notice),
    /// Убрать сообщение о деле: оно больше не верно.
    Withdraw(Origin),
    /// Показать вывод программы, не дожидаясь просьбы.
    ShowOutput(ShownOutput),
    /// Показать подробности последней ошибки, даже если сообщения о ней уже нет.
    ShowLastDetail,
    Show(String),
    /// Убрать сообщение.
    Clear,
    /// Сообщение об ошибке или отказе.
    Fail(String),
    /// Сообщение, что действие удалось.
    Done(String),
    /// Запомнить файл журнала: его открывает нажатие на сообщение о внутренней ошибке.
    Journal(PathBuf),
}

#[derive(Debug)]
pub enum StatusEvent {
    /// Пользователь просит остановить работу; останавливает её компонент, который её ведёт.
    StopChosen(WorkId),
    /// Нажаты сведения `slot`, которые публикует `component`; `place` - их место в окне.
    PartChosen {
        component: ComponentId,
        slot: StatusSlot,
        place: Rect,
    },
    /// Выбрано действие с номером `action` в уведомлении о деле `origin`; исполняет его
    /// `origin.component`.
    ActionChosen { origin: Origin, action: usize },
}

/// Сообщения компонента о своих делах. Дело названо подписью - той же, что у его работы.
impl<C: Component> Cx<'_, C> {
    pub fn tell_notice(&mut self, notice: Notice) {
        self.send(StatusMsg::Notify(notice));
    }

    pub fn tell(&mut self, deed: UiText, text: impl Into<Wording>) {
        self.tell_notice(Notice::new(Origin::new(C::ID, deed), Tone::Plain, text));
    }

    /// Говорит, что дело сделано.
    pub fn tell_done(&mut self, deed: UiText, text: impl Into<Wording>) {
        self.tell_notice(Notice::new(Origin::new(C::ID, deed), Tone::Done, text));
    }

    /// Говорит, почему не вышло; сырой текст неудачи достаётся подробностям.
    pub fn tell_failure(&mut self, deed: UiText, failure: impl Into<Failure>) {
        self.tell_notice(Notice::failure(Origin::new(C::ID, deed), failure));
    }
}
