//! Раздел "Подключения" экрана настроек: пояснение о токенах, карточка сервера GitLab - шапка с
//! состоянием, проверка ключа SSH, поля адреса и токена со строкой о том, что мешает его записать,
//! кнопка "Отключить" - и под ней карточка
//! GitHub: шапка, проверка ключа SSH и строка о входе в `gh`. Размеры - по доскам "Настройки:
//! подключения".

use super::{
    SettingsPart, SettingsSpot,
    layout::{SettingsColumns, settings_columns},
    view::{BODY_TOP, COLUMN},
};
use crate::draw::{
    FILL_HOVER, Face, FieldLayout, Icon, InputView, PixelRect, Rect, Size,
    canvas::blend,
    parts::{FieldBorder, FieldState, FilledButton, FilledButtonKind, Painter},
};

/// Размеры при масштабе 1: пояснение и промежуток под ним, поля и скругление карточки, шапка и
/// значок в ней, строки названия и подписи.
const LEAD: f32 = 18.0;
const LEAD_GAP: f32 = 16.0;
const BOX_PAD: f32 = 16.0;
const BOX_RADIUS: f32 = 10.0;
const HEAD: f32 = 52.0;
const TILE: f32 = 32.0;
const TILE_RADIUS: f32 = 6.0;
const ITEM_GAP: f32 = 16.0;
const TITLE_LINE: f32 = 18.0;
const CAPTION_LINE: f32 = 16.0;
const CAPTION_GAP: f32 = 2.0;
/// Плашка результата проверки (`conn-res`): промежуток над ней, поля, скругление, промежуток после
/// значка.
const RESULT_GAP: f32 = 16.0;
const RESULT_PAD: f32 = 12.0;
const RESULT_RADIUS: f32 = 6.0;
const RESULT_ICON_GAP: f32 = 8.0;
/// Сетка полей (`form-grid`): поля сверху и снизу, колонка подписей, промежутки, высота поля.
const FORM_PAD: f32 = 12.0;
const LABEL_COLUMN: f32 = 180.0;
const ROW_GAP: f32 = 12.0;
const FIELD: f32 = 28.0;
const FIELD_PAD: f32 = 12.0;
const HINT_GAP: f32 = 4.0;
const HINT_LINE: f32 = 16.0;
const TOKEN_RESULT_GAP: f32 = 8.0;
/// Кнопки: "Проверить снова" (`pc-btn-sm`) и "Отключить" (`pc-btn`) с полями.
const SMALL_BUTTON: f32 = 24.0;
const BUTTON: f32 = 28.0;
const BUTTON_PAD: f32 = 12.0;
/// Промежуток между карточками и над строкой о `gh`.
const CARD_GAP: f32 = 12.0;

/// Нажимаемые части раздела по порядку; номер части - номер строки раздела.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionPart {
    CheckAgain,
    Address,
    Token,
    /// Кнопка в строке под полем токена: поставить программу связки ключей.
    InstallKeyring,
    CreateToken,
    Disconnect,
    CheckGithubAgain,
}

impl ConnectionPart {
    pub const ALL: [ConnectionPart; 7] = [
        ConnectionPart::CheckAgain,
        ConnectionPart::Address,
        ConnectionPart::Token,
        ConnectionPart::InstallKeyring,
        ConnectionPart::CreateToken,
        ConnectionPart::Disconnect,
        ConnectionPart::CheckGithubAgain,
    ];

    fn at(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }
}

/// Чем кончилась проверка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionTone {
    Checking,
    Works,
    Fails,
    /// Сказать нечего плохого: например, токена нет, и это можно.
    Quiet,
}

/// Строка результата проверки и вторая строка под ней.
#[derive(Clone, Debug, PartialEq)]
pub struct ConnectionResult {
    pub tone: ConnectionTone,
    pub text: String,
    pub detail: Option<String>,
}

/// Значение поля; `is_placeholder` - это подсказка в пустом поле.
#[derive(Clone, Debug, PartialEq)]
pub struct ConnectionValue {
    pub text: String,
    pub is_placeholder: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TokenView {
    pub value: ConnectionValue,
    /// Строка под полем: почему токен не записан или идёт установка.
    pub notice: Option<TokenNotice>,
    pub hint: String,
    pub link: String,
    pub result: ConnectionResult,
}

/// Строка под полем токена: `Fails` - цветом ошибки, `Checking` - работа идёт; `button` - надпись
/// кнопки справа.
#[derive(Clone, Debug, PartialEq)]
pub struct TokenNotice {
    pub tone: ConnectionTone,
    pub text: String,
    pub button: Option<String>,
}

/// Карточка GitHub: проверка ключа SSH с надписью кнопки повторной проверки и вход в `gh`.
#[derive(Clone, Debug, PartialEq)]
pub struct GithubView {
    pub title: String,
    pub caption: String,
    pub badge: (ConnectionTone, String),
    pub ssh: (ConnectionResult, String),
    pub gh: ConnectionResult,
}

/// Что показывает раздел. Без узла GitLab в его карточке только поле адреса.
#[derive(Clone, Debug, PartialEq)]
pub struct ConnectionsView {
    pub intro: String,
    pub title: String,
    pub caption: String,
    pub badge: Option<(ConnectionTone, String)>,
    /// Проверка ключа SSH и надпись кнопки повторной проверки.
    pub ssh: Option<(ConnectionResult, String)>,
    pub address_label: String,
    pub address: ConnectionValue,
    pub token_label: String,
    pub token: Option<TokenView>,
    pub disconnect: Option<String>,
    pub github: GithubView,
}

/// Места частей раздела от верха содержимого, без прокрутки.
struct ConnectionsLayout {
    lead_top: f32,
    card: Rect,
    /// Края содержимого карточки.
    inner: (f32, f32),
    head_top: i32,
    ssh: Option<Rect>,
    label_left: f32,
    field_left: f32,
    address: Rect,
    token: Option<Rect>,
    notice: Option<Rect>,
    hint_top: i32,
    link_top: i32,
    token_result: Option<Rect>,
    disconnect_top: Option<i32>,
    github_card: Rect,
    github_ssh: Rect,
    gh_top: i32,
    bottom: f32,
}

impl ConnectionsLayout {
    fn new(frame: SettingsColumns, view: &ConnectionsView, ui: f32) -> Self {
        let size = |pixels: f32| pixels * ui;
        let left = frame.left;
        let right = left + frame.column.min(size(COLUMN));
        let inner = (left + size(BOX_PAD), right - size(BOX_PAD));
        let lead_top = size(BODY_TOP);
        let card_top = lead_top + size(LEAD + LEAD_GAP);
        let mut y = card_top + size(HEAD);
        let rect = |top: f32, height: f32, (left, right): (f32, f32)| Rect {
            left,
            top: top as i32,
            width: (right - left).max(0.0),
            height: height as usize,
        };
        let ssh = view.ssh.as_ref().map(|_| {
            y += size(RESULT_GAP);
            let ssh = rect(y, size(result_height(true)), inner);
            y += size(result_height(true));

            ssh
        });
        y += size(FORM_PAD);
        let label_width = size(LABEL_COLUMN).min((inner.1 - inner.0) * 0.3);
        let field_left = inner.0 + label_width + size(ITEM_GAP);
        let address = rect(y, size(FIELD), (field_left, inner.1));
        y += size(FIELD);
        let (mut hint_top, mut link_top, mut token_result, mut notice) = (0, 0, None, None);
        let token = view.token.as_ref().map(|token| {
            y += size(ROW_GAP);
            let field = rect(y, size(FIELD), (field_left, inner.1));
            y += size(FIELD + HINT_GAP);
            notice = token.notice.as_ref().map(|it| {
                let height = size(if it.button.is_some() {
                    SMALL_BUTTON
                } else {
                    HINT_LINE
                });
                let notice = rect(y, height, (field_left, inner.1));
                y += height + size(HINT_GAP);

                notice
            });
            hint_top = y as i32;
            y += size(HINT_LINE + CAPTION_GAP);
            link_top = y as i32;
            y += size(HINT_LINE + TOKEN_RESULT_GAP);
            let height = size(result_height(token.result.detail.is_some()));
            token_result = Some(rect(y, height, (field_left, inner.1)));
            y += height;

            field
        });
        y += size(FORM_PAD);
        let disconnect_top = view.disconnect.as_ref().map(|_| {
            y += size(ROW_GAP);
            let top = y as i32;
            y += size(BUTTON);

            top
        });
        y += size(BOX_PAD);
        let card = rect(card_top, y - card_top, (left, right));
        let github_top = y + size(CARD_GAP);
        y = github_top + size(HEAD + RESULT_GAP);
        let github_ssh = rect(y, size(result_height(true)), inner);
        y += size(result_height(true) + CARD_GAP);
        let gh_top = y as i32;
        y += size(TITLE_LINE + BOX_PAD);
        let github_card = rect(github_top, y - github_top, (left, right));

        ConnectionsLayout {
            lead_top,
            card,
            inner,
            head_top: card_top as i32,
            ssh,
            label_left: inner.0,
            field_left,
            address,
            token,
            notice,
            hint_top,
            link_top,
            token_result,
            disconnect_top,
            github_card,
            github_ssh,
            gh_top,
            bottom: y + size(BODY_TOP),
        }
    }

    /// Место кнопки повторной проверки в плашке ключа SSH `ssh`.
    fn check_button(painter: &Painter, ssh: Rect, label: &str) -> Rect {
        let scale = painter.style.scale;
        let width = painter.solid_width(SMALL_BUTTON, (Some(Icon::RotateCcw), label, None));
        let height = scale.size(SMALL_BUTTON);

        Rect {
            left: ssh.right() - painter.scaled(RESULT_PAD) - width,
            top: ssh.top + (ssh.height as i32 - height as i32) / 2,
            width,
            height,
        }
    }

    /// Кнопка справа в строке под полем токена.
    fn notice_button(painter: &Painter, notice: Rect, label: &str) -> Rect {
        let width = painter.solid_width(SMALL_BUTTON, (None, label, None));

        Rect {
            left: notice.right() - width,
            width,
            ..notice
        }
    }

    fn link(&self, painter: &Painter, label: &str) -> Rect {
        Rect {
            left: self.field_left,
            top: self.link_top,
            width: painter.link_width(Face::Caption, label),
            height: painter.style.scale.size(HINT_LINE),
        }
    }

    fn disconnect(&self, painter: &Painter, label: &str) -> Option<Rect> {
        let width = painter.width(Face::Strong, label) + painter.scaled(2.0 * BUTTON_PAD);

        Some(Rect {
            left: self.inner.1 - width,
            top: self.disconnect_top?,
            width,
            height: painter.style.scale.size(BUTTON),
        })
    }

    /// Место нажимаемой части `part`; `None` - её нет.
    fn part(
        &self,
        painter: &Painter,
        view: &ConnectionsView,
        part: ConnectionPart,
    ) -> Option<Rect> {
        match part {
            ConnectionPart::CheckAgain => Some(Self::check_button(
                painter,
                self.ssh?,
                &view.ssh.as_ref()?.1,
            )),
            ConnectionPart::Address => Some(self.address),
            ConnectionPart::Token => self.token,
            ConnectionPart::InstallKeyring => {
                let label = view.token.as_ref()?.notice.as_ref()?.button.as_ref()?;

                Some(Self::notice_button(painter, self.notice?, label))
            }
            ConnectionPart::CreateToken => Some(self.link(painter, &view.token.as_ref()?.link)),
            ConnectionPart::Disconnect => self.disconnect(painter, view.disconnect.as_ref()?),
            ConnectionPart::CheckGithubAgain => Some(Self::check_button(
                painter,
                self.github_ssh,
                &view.github.ssh.1,
            )),
        }
    }
}

/// Высота плашки результата с одной строкой или с двумя.
fn result_height(has_detail: bool) -> f32 {
    let lines = match has_detail {
        true => TITLE_LINE + CAPTION_GAP + CAPTION_LINE,
        false => TITLE_LINE,
    };

    2.0 * RESULT_PAD + lines
}

fn shifted_rect(rect: Rect, shift: i32) -> Rect {
    Rect {
        top: rect.top + shift,
        ..rect
    }
}

/// Высота содержимого раздела в экране `rect` и видимой его части.
pub fn connections_extent(ui: f32, view: &ConnectionsView, rect: PixelRect) -> (f32, f32) {
    let frame = settings_columns(rect.width, ui);
    let layout = ConnectionsLayout::new(frame, view, ui);

    (layout.bottom, rect.height as f32 - frame.body)
}

/// Какой отрезок раздела виден, когда выбрана часть `index`. Первую часть показывает вместе с
/// пояснением сверху, последнюю - с низом карточки.
pub fn connections_span(ui: f32, view: &ConnectionsView, index: usize) -> (f32, f32) {
    let frame = SettingsColumns {
        nav: 0.0,
        left: 0.0,
        column: COLUMN * ui,
        body: 0.0,
    };
    let layout = ConnectionsLayout::new(frame, view, ui);
    let edges = |rect: Option<Rect>| {
        rect.map_or((0.0, 0.0), |rect| {
            (rect.top as f32, (rect.top + rect.height as i32) as f32)
        })
    };
    let margin = 8.0 * ui;
    let bottom_of = |rect: Rect| (rect.top + rect.height as i32) as f32;
    let (top, bottom) = match ConnectionPart::at(index) {
        Some(ConnectionPart::CheckAgain) => (0.0, edges(layout.ssh).1),
        Some(ConnectionPart::Address) => edges(Some(layout.address)),
        Some(ConnectionPart::Token) => edges(layout.token),
        Some(ConnectionPart::InstallKeyring) => edges(layout.notice),
        Some(ConnectionPart::CreateToken) => (
            layout.link_top as f32,
            layout.link_top as f32 + HINT_LINE * ui,
        ),
        Some(ConnectionPart::Disconnect) => (
            bottom_of(layout.card) - (BUTTON + BOX_PAD) * ui,
            bottom_of(layout.card),
        ),
        Some(ConnectionPart::CheckGithubAgain) | None => {
            return (layout.github_card.top as f32 - margin, layout.bottom);
        }
    };

    (top - margin, bottom + margin)
}

/// Что под точкой `at` от угла экрана настроек.
pub(super) fn under(
    painter: &Painter,
    frame: SettingsColumns,
    (view, scroll): (&ConnectionsView, f32),
    at: (f64, f64),
) -> Option<SettingsSpot> {
    let layout = ConnectionsLayout::new(frame, view, painter.style.scale.ui);
    let at = (
        at.0,
        at.1 - f64::from(frame.body.trunc()) + f64::from(scroll),
    );
    let (index, part) = (ConnectionPart::ALL.into_iter().enumerate()).find(|&(_, part)| {
        layout
            .part(painter, view, part)
            .is_some_and(|it| it.contains(at))
    })?;

    Some(match part {
        ConnectionPart::Address | ConnectionPart::Token => SettingsSpot::Field(index),
        _ => SettingsSpot::Spot(SettingsPart::Row(index, None)),
    })
}

/// Поле части `index` от угла экрана настроек; у части без поля - `None`.
pub(super) fn field(
    painter: &Painter,
    frame: SettingsColumns,
    (view, scroll): (&ConnectionsView, f32),
    index: usize,
) -> Option<FieldLayout> {
    let layout = ConnectionsLayout::new(frame, view, painter.style.scale.ui);
    let rect = match ConnectionPart::at(index)? {
        ConnectionPart::Address => layout.address,
        ConnectionPart::Token => layout.token?,
        _ => return None,
    };
    let shift = frame.body as i32 - scroll as i32;

    Some(field_layout(painter, shifted_rect(rect, shift)))
}

fn field_layout(painter: &Painter, rect: Rect) -> FieldLayout {
    let padding = painter.scaled(FIELD_PAD);

    FieldLayout {
        rect,
        text: (rect.left + padding, (rect.width - 2.0 * padding).max(0.0)),
        face: Face::Mono,
        frame: Some(FieldBorder {
            radius: 6.0,
            surface_color: painter.style.theme.background,
        }),
    }
}

/// Рисует раздел в месте размером `size`, прокрученный на `scroll`: `focused` - выбранная часть с
/// видимым кольцом фокуса, `editing` - набираемое в ней поле.
pub(super) fn paint(
    painter: &mut Painter,
    frame: SettingsColumns,
    (view, scroll, focused, editing): (&ConnectionsView, f32, Option<usize>, Option<InputView>),
    (width, height): (usize, usize),
    hovered: Option<SettingsSpot>,
) {
    let body = frame.body as usize;
    let area = PixelRect {
        left: 0,
        top: body,
        width,
        height: height.saturating_sub(body),
    };
    painter.viewport(area, |painter| {
        let layout = ConnectionsLayout::new(frame, view, painter.style.scale.ui);
        let shift = -(scroll as i32);
        let state = |index: usize| {
            let is_hovered = matches!(
                hovered,
                Some(SettingsSpot::Field(it) | SettingsSpot::Spot(SettingsPart::Row(it, None)))
                    if it == index
            );

            (focused == Some(index), is_hovered)
        };
        paint_card(painter, view, &layout, shift);
        if let Some((ssh, rect)) = view.ssh.as_ref().zip(layout.ssh) {
            let check = state(ConnectionPart::CheckAgain as usize);
            paint_ssh(painter, ssh, shifted_rect(rect, shift), check);
        }
        let field_input = |part: ConnectionPart| editing.filter(|_| focused == Some(part as usize));
        let address = (
            ConnectionPart::Address,
            view.address_label.as_str(),
            &view.address,
        );
        paint_field(
            painter,
            &layout,
            (address, layout.address, shift),
            field_input,
            &state,
        );
        if let Some((token, rect)) = view.token.as_ref().zip(layout.token) {
            let field = (
                ConnectionPart::Token,
                view.token_label.as_str(),
                &token.value,
            );
            paint_field(painter, &layout, (field, rect, shift), field_input, &state);
            paint_token_notes(painter, token, &layout, shift, &state);
        }
        if let Some((label, rect)) = view
            .disconnect
            .as_ref()
            .and_then(|label| Some((label, layout.disconnect(painter, label)?)))
        {
            let (focus, hovered) = state(ConnectionPart::Disconnect as usize);
            paint_quiet_danger(painter, label, shifted_rect(rect, shift), (focus, hovered));
        }
        paint_github(painter, &view.github, &layout, shift, &state);
    });
}

/// Рисует плашку проверки ключа SSH в месте `rect` с кнопкой повторной проверки: выбрана ли она и
/// под указателем ли.
fn paint_ssh(
    painter: &mut Painter,
    (result, label): &(ConnectionResult, String),
    rect: Rect,
    (focus, hovered): (bool, bool),
) {
    let button = ConnectionsLayout::check_button(painter, rect, label);
    let text_right = button.left - painter.scaled(RESULT_ICON_GAP);
    paint_result(painter, result, (rect, Some(text_right)));
    painter.solid(FilledButton {
        rect: button,
        kind: FilledButtonKind::Secondary,
        surface: painter.style.theme.background,
        hovered,
        disabled: false,
        focus,
        icon: Some(Icon::RotateCcw),
        label,
        key: None,
    });
}

/// Рисует карточку GitHub: рамку, шапку, проверку ключа SSH и строку о входе в `gh`.
fn paint_github(
    painter: &mut Painter,
    github: &GithubView,
    layout: &ConnectionsLayout,
    shift: i32,
    state: PartState,
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let card = shifted_rect(layout.github_card, shift);
    paint_card_frame(painter, card);
    let head = Head {
        icon: Icon::Globe,
        title: &github.title,
        caption: &github.caption,
        badge: Some(&github.badge),
    };
    paint_head(painter, head, layout.inner, card.top);
    let check = ConnectionPart::CheckGithubAgain;
    let rect = shifted_rect(layout.github_ssh, shift);
    paint_ssh(painter, &github.ssh, rect, state(check as usize));
    let line = Rect {
        top: layout.gh_top + shift,
        height: scale.size(TITLE_LINE),
        ..rect
    };
    let mut text_left = line.left;
    if let Some((icon, color)) = tone_icon(painter, github.gh.tone, false) {
        painter.icon(icon, Size::S16, (text_left, line.top, line.height), color);
        text_left += scale.icon(Size::S16) + painter.scaled(RESULT_ICON_GAP);
    }
    let max_width = (line.right() - text_left).max(0.0);
    let text = painter
        .fonts
        .fit(Face::Body, &github.gh.text, max_width, scale);
    let at = (text_left, scale.centered(Face::Body, line.top, line.height));
    painter.out.text(&text, at, theme.muted);
}

/// Шапка карточки: значок, название с подписью и значок состояния справа.
struct Head<'a> {
    icon: Icon,
    title: &'a str,
    caption: &'a str,
    badge: Option<&'a (ConnectionTone, String)>,
}

/// Рисует пояснение над карточкой, рамку карточки и её шапку.
fn paint_card(
    painter: &mut Painter,
    view: &ConnectionsView,
    layout: &ConnectionsLayout,
    shift: i32,
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let lead_top = layout.lead_top as i32 + shift;
    let at = (
        layout.card.left,
        scale.centered(Face::Body, lead_top, scale.size(LEAD)),
    );
    let intro = (painter.fonts).fit(Face::Body, &view.intro, layout.card.width, scale);
    painter.out.text(&intro, at, theme.muted);
    let card = shifted_rect(layout.card, shift);
    paint_card_frame(painter, card);
    let head = Head {
        icon: Icon::Merge,
        title: &view.title,
        caption: &view.caption,
        badge: view.badge.as_ref(),
    };
    paint_head(painter, head, layout.inner, layout.head_top + shift);
}

/// Рисует шапку `head` карточки между краями `(left, right)` от высоты `head_top`.
fn paint_head(painter: &mut Painter, head: Head, (left, right): (f32, f32), head_top: i32) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let head_height = scale.size(HEAD);
    painter.out.fill(
        (left, right),
        head_top + head_height as i32 - scale.size(1.0) as i32,
        scale.size(1.0),
        theme.hair,
    );
    let tile = scale.size(TILE);
    let tile_top = head_top + (head_height as i32 - tile as i32) / 2;
    painter.out.round(
        (left, left + tile as f32),
        (tile_top, tile),
        painter.scaled(TILE_RADIUS),
        blend(theme.background, theme.text, FILL_HOVER),
    );
    let icon_left = left + (tile as f32 - scale.icon(Size::S16)) / 2.0;
    painter.icon(
        head.icon,
        Size::S16,
        (icon_left, tile_top, tile),
        theme.muted,
    );
    let badge_icon = (head.badge.as_ref()).and_then(|(tone, _)| tone_icon(painter, *tone, true));
    let badge_icon_width = match badge_icon {
        Some(_) => scale.icon(Size::S12) + painter.scaled(6.0),
        None => 0.0,
    };
    let badge_width = head.badge.map_or(0.0, |(_, text)| {
        badge_icon_width + painter.width(Face::Caption, text)
    });
    let text_left = left + tile as f32 + painter.scaled(ITEM_GAP);
    let max_width = (right - badge_width - painter.scaled(ITEM_GAP) - text_left).max(0.0);
    let (title_height, caption_height) = (scale.size(TITLE_LINE), scale.size(CAPTION_LINE));
    let text_height = title_height + scale.size(CAPTION_GAP) + caption_height;
    let title_top = head_top + (head_height as i32 - text_height as i32) / 2;
    let title = painter.fonts.fit(Face::Body, head.title, max_width, scale);
    let at = (
        text_left,
        scale.centered(Face::Body, title_top, title_height),
    );
    painter.out.text(&title, at, theme.text);
    let caption_top = title_top + (title_height + scale.size(CAPTION_GAP)) as i32;
    let caption = (painter.fonts).fit(Face::Caption, head.caption, max_width, scale);
    let at = (
        text_left,
        scale.centered(Face::Caption, caption_top, caption_height),
    );
    painter.out.text(&caption, at, theme.dim);
    if let Some((_, text)) = head.badge {
        let badge_left = right - badge_width;
        if let Some((icon, color)) = badge_icon {
            painter.icon(icon, Size::S12, (badge_left, head_top, head_height), color);
        }
        let at = (
            badge_left + badge_icon_width,
            scale.centered(Face::Caption, head_top, head_height),
        );
        painter.write(Face::Caption, text, at, theme.muted);
    }
}

/// Значок и его цвет для результата `tone`; у значка в шапке (`is_small`) проверка идёт без значка.
fn tone_icon(painter: &Painter, tone: ConnectionTone, is_small: bool) -> Option<(Icon, u32)> {
    let theme = &painter.style.theme;

    Some(match tone {
        ConnectionTone::Works if is_small => (Icon::Check, theme.success),
        ConnectionTone::Works => (Icon::CheckCircle, theme.success),
        ConnectionTone::Fails => (Icon::Error, theme.error),
        ConnectionTone::Checking if is_small => return None,
        ConnectionTone::Checking => (Icon::RotateCcw, theme.dim),
        ConnectionTone::Quiet => (Icon::Info, theme.dim),
    })
}

/// Рисует рамку карточки `card`.
fn paint_card_frame(painter: &mut Painter, card: Rect) {
    let (theme, border) = (painter.style.theme, painter.style.scale.size(1.0) as f32);
    painter.bordered_rect(
        (card.left, card.right()),
        (card.top, card.height),
        (painter.scaled(BOX_RADIUS), border),
        (theme.strong, theme.background),
    );
}

/// Рисует плашку результата проверки в месте `rect`; текст её не правее `text_right`, если он
/// задан.
fn paint_result(
    painter: &mut Painter,
    result: &ConnectionResult,
    (rect, text_right): (Rect, Option<f32>),
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let fill = match result.tone {
        ConnectionTone::Works => theme.tint(theme.success),
        ConnectionTone::Fails => theme.tint(theme.error),
        ConnectionTone::Checking | ConnectionTone::Quiet => {
            blend(theme.background, theme.text, FILL_HOVER)
        }
    };
    painter.out.round(
        (rect.left, rect.right()),
        (rect.top, rect.height),
        painter.scaled(RESULT_RADIUS),
        fill,
    );
    let icon_left = rect.left + painter.scaled(RESULT_PAD);
    if let Some((icon, color)) = tone_icon(painter, result.tone, false) {
        painter.icon(icon, Size::S16, (icon_left, rect.top, rect.height), color);
    }
    let text_left = icon_left + scale.icon(Size::S16) + painter.scaled(RESULT_ICON_GAP);
    let right = text_right.unwrap_or(rect.right() - painter.scaled(RESULT_PAD));
    let max_width = (right - text_left).max(0.0);
    let title_height = scale.size(TITLE_LINE);
    let title_top = rect.top + scale.size(RESULT_PAD) as i32;
    let text = painter
        .fonts
        .fit(Face::Body, &result.text, max_width, scale);
    let at = (
        text_left,
        scale.centered(Face::Body, title_top, title_height),
    );
    painter.out.text(&text, at, theme.text);
    if let Some(detail) = &result.detail {
        let detail_top = title_top + (title_height + scale.size(CAPTION_GAP)) as i32;
        let detail = painter.fonts.fit(Face::Mono, detail, max_width, scale);
        let at = (
            text_left,
            scale.centered(Face::Mono, detail_top, scale.size(CAPTION_LINE)),
        );
        painter.out.text(&detail, at, theme.dim);
    }
}

type PartState<'a> = &'a dyn Fn(usize) -> (bool, bool);

/// Рисует подпись и поле части `part`; набираемое в нём даёт `input`.
fn paint_field<'a>(
    painter: &mut Painter,
    layout: &ConnectionsLayout,
    ((part, label, value), rect, shift): ((ConnectionPart, &str, &ConnectionValue), Rect, i32),
    input: impl Fn(ConnectionPart) -> Option<InputView<'a>>,
    state: PartState,
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let rect = shifted_rect(rect, shift);
    let label_width = (layout.field_left - painter.scaled(ITEM_GAP) - layout.label_left).max(0.0);
    let label = painter.fonts.fit(Face::Body, label, label_width, scale);
    let at = (
        layout.label_left,
        scale.centered(Face::Body, rect.top, rect.height),
    );
    painter.out.text(&label, at, theme.muted);
    let (focus, hovered) = state(part as usize);
    let field = field_layout(painter, rect);
    let field_state = FieldState {
        focus,
        hovered,
        is_error: false,
    };
    match input(part) {
        Some(input) => painter.field(field, input, field_state),
        None => {
            let shown_text = match value.is_placeholder {
                true => "",
                false => &value.text,
            };
            let input = InputView {
                text: shown_text,
                caret: None,
                selection: None,
                preedit: None,
            };
            painter.field(field, input, field_state);
            if value.is_placeholder {
                let text = (painter.fonts).fit(Face::Mono, &value.text, field.text.1, scale);
                let at = (
                    field.text.0,
                    scale.centered(Face::Mono, rect.top, rect.height),
                );
                painter.out.text(&text, at, theme.dim);
            }
        }
    }
}

/// Рисует под полем токена пояснение, ссылку на создание токена и что известно о токене.
fn paint_token_notes(
    painter: &mut Painter,
    token: &TokenView,
    layout: &ConnectionsLayout,
    shift: i32,
    state: PartState,
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let hint_width = (layout.inner.1 - layout.field_left).max(0.0);
    let hint = painter
        .fonts
        .fit(Face::Caption, &token.hint, hint_width, scale);
    let hint_top = layout.hint_top + shift;
    let at = (
        layout.field_left,
        scale.centered(Face::Caption, hint_top, scale.size(HINT_LINE)),
    );
    painter.out.text(&hint, at, theme.dim);
    if let Some((notice, rect)) = token.notice.as_ref().zip(layout.notice) {
        let state = state(ConnectionPart::InstallKeyring as usize);
        paint_notice(painter, notice, shifted_rect(rect, shift), state);
    }
    let link = shifted_rect(layout.link(painter, &token.link), shift);
    let (focus, hovered) = state(ConnectionPart::CreateToken as usize);
    if focus {
        painter.focus_ring(link, painter.scaled(4.0), theme.background);
        painter.out.fill(
            (link.left, link.right()),
            link.top,
            link.height,
            theme.background,
        );
    }
    painter.link(Face::Caption, &token.link, link, hovered);
    if let Some(rect) = layout.token_result {
        paint_result(painter, &token.result, (shifted_rect(rect, shift), None));
    }
}

/// Рисует строку под полем токена в месте `rect` и кнопку в ней: выбрана ли она и под указателем
/// ли.
fn paint_notice(
    painter: &mut Painter,
    notice: &TokenNotice,
    rect: Rect,
    (focus, hovered): (bool, bool),
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let mut text_right = rect.right();
    if let Some(label) = &notice.button {
        let button = ConnectionsLayout::notice_button(painter, rect, label);
        text_right = button.left - painter.scaled(RESULT_ICON_GAP);
        painter.solid(FilledButton {
            rect: button,
            kind: FilledButtonKind::Secondary,
            surface: painter.style.theme.background,
            hovered,
            disabled: false,
            focus,
            icon: None,
            label,
            key: None,
        });
    }
    let color = match notice.tone {
        ConnectionTone::Fails => theme.error,
        _ => theme.dim,
    };
    let max_width = (text_right - rect.left).max(0.0);
    let text = (painter.fonts).fit(Face::Caption, &notice.text, max_width, scale);
    let at = (
        rect.left,
        scale.centered(Face::Caption, rect.top, rect.height),
    );
    painter.out.text(&text, at, color);
}

/// Кнопка опасного действия без рамки (`pc-btn-danger-quiet`): надпись цвета ошибки, под
/// указателем - подкраска ошибки.
fn paint_quiet_danger(
    painter: &mut Painter,
    label: &str,
    rect: Rect,
    (focus, hovered): (bool, bool),
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let radius = painter.scaled(6.0);
    if focus {
        painter.focus_ring(rect, radius, theme.background);
    }
    if hovered {
        let fill = theme.tint(theme.error);
        painter.out.round(
            (rect.left, rect.right()),
            (rect.top, rect.height),
            radius,
            fill,
        );
    }
    let at = (
        rect.left + painter.scaled(BUTTON_PAD),
        scale.centered(Face::Strong, rect.top, rect.height),
    );
    painter.write(Face::Strong, label, at, theme.error);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts};

    const SIZE: PixelRect = PixelRect {
        left: 0,
        top: 0,
        width: 1100,
        height: 760,
    };

    fn result(tone: ConnectionTone) -> ConnectionResult {
        ConnectionResult {
            tone,
            text: "Ключ SSH работает".into(),
            detail: Some("ssh -T git@git.example.ru".into()),
        }
    }

    fn view() -> ConnectionsView {
        let value = |text: &str| ConnectionValue {
            text: text.into(),
            is_placeholder: false,
        };

        ConnectionsView {
            intro: "Токены хранятся в связке ключей".into(),
            title: "GitLab · git.example.ru".into(),
            caption: "git по SSH".into(),
            badge: Some((ConnectionTone::Works, "подключён".into())),
            ssh: Some((result(ConnectionTone::Works), "Проверить снова".into())),
            address_label: "Адрес".into(),
            address: value("git.example.ru"),
            token_label: "Токен доступа".into(),
            token: Some(TokenView {
                value: value("glpat-••••3f9a"),
                notice: None,
                hint: "Необязательно".into(),
                link: "Создать токен в GitLab".into(),
                result: ConnectionResult {
                    detail: None,
                    ..result(ConnectionTone::Works)
                },
            }),
            disconnect: Some("Отключить".into()),
            github: GithubView {
                title: "GitHub".into(),
                caption: "git по SSH".into(),
                badge: (ConnectionTone::Works, "подключён".into()),
                ssh: (result(ConnectionTone::Works), "Проверить снова".into()),
                gh: ConnectionResult {
                    detail: None,
                    ..result(ConnectionTone::Works)
                },
            },
        }
    }

    /// Места - из макета: пояснение 18 через 16, шапка 52, плашка ключа 60 через 16, поля 28 через
    /// 12 в сетке с полями 12, кнопка "Отключить" 28 через 12, поля карточки 16.
    #[test]
    fn parts_stand_where_the_board_puts_them() {
        let frame = settings_columns(SIZE.width, 1.0);
        let layout = ConnectionsLayout::new(frame, &view(), 1.0);
        assert_eq!(layout.card.top, 24 + 18 + 16);
        assert_eq!(
            layout.ssh.map(|it| (it.top, it.height)),
            Some((58 + 52 + 16, 60))
        );
        assert_eq!(layout.address.top, 186 + 12);
        assert_eq!(layout.token.map(|it| it.top), Some(198 + 28 + 12));
        assert_eq!(layout.hint_top, 238 + 28 + 4);
        assert_eq!(
            layout.token_result.map(|it| (it.top, it.height)),
            Some((270 + 18 + 24, 42))
        );
        assert_eq!(layout.disconnect_top, Some(354 + 12 + 12));
        assert_eq!(layout.card.height, 378 + 28 + 16 - 58);
        assert_eq!(layout.field_left - layout.label_left, 180.0 + 16.0);
        assert_eq!(layout.github_card.top, 422 + 12);
        assert_eq!(layout.github_ssh.top, 434 + 52 + 16);
        assert_eq!(layout.gh_top, 502 + 60 + 12);
        assert_eq!(layout.github_card.height, 574 + 18 + 16 - 434);
    }

    /// Поля отвечают полем, кнопки и ссылка - своей частью; без токена его частей нет.
    #[test]
    fn parts_are_found_by_a_point() {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());
        let painter = Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let frame = settings_columns(SIZE.width, 1.0);
        let view = view();
        let layout = ConnectionsLayout::new(frame, &view, 1.0);
        let spot_at = |view: &ConnectionsView, rect: Rect| {
            let at = (
                f64::from(rect.left + 2.0),
                f64::from(frame.body) + f64::from(rect.top + 2),
            );

            under(&painter, frame, (view, 0.0), at)
        };
        let part = |part: ConnectionPart| layout.part(&painter, &view, part).unwrap();
        let row = |index| Some(SettingsSpot::Spot(SettingsPart::Row(index, None)));
        assert_eq!(spot_at(&view, part(ConnectionPart::CheckAgain)), row(0));
        assert_eq!(
            spot_at(&view, part(ConnectionPart::Address)),
            Some(SettingsSpot::Field(1))
        );
        assert_eq!(
            spot_at(&view, part(ConnectionPart::Token)),
            Some(SettingsSpot::Field(2))
        );
        assert_eq!(spot_at(&view, part(ConnectionPart::CreateToken)), row(4));
        assert_eq!(spot_at(&view, part(ConnectionPart::Disconnect)), row(5));
        assert_eq!(
            spot_at(&view, part(ConnectionPart::CheckGithubAgain)),
            row(6)
        );
        assert!(
            layout
                .part(&painter, &view, ConnectionPart::InstallKeyring)
                .is_none()
        );
        let mut with_notice = view.clone();
        let token = with_notice.token.as_mut().unwrap();
        token.notice = Some(TokenNotice {
            tone: ConnectionTone::Fails,
            text: "Связке ключей нужна программа".into(),
            button: Some("Установить".into()),
        });
        let notice_layout = ConnectionsLayout::new(frame, &with_notice, 1.0);
        assert_eq!(
            notice_layout.notice.map(|it| (it.top, it.height)),
            Some((238 + 28 + 4, 24))
        );
        assert_eq!(notice_layout.hint_top, 270 + 24 + 4);
        let button = notice_layout.part(&painter, &with_notice, ConnectionPart::InstallKeyring);
        assert_eq!(spot_at(&with_notice, button.unwrap()), row(3));
        assert_eq!(spot_at(&view, layout.ssh.unwrap()), None);
        let bare = ConnectionsView {
            ssh: None,
            token: None,
            disconnect: None,
            ..view.clone()
        };
        let bare_layout = ConnectionsLayout::new(frame, &bare, 1.0);
        assert_eq!(bare_layout.address.top, 58 + 52 + 12);
        let field = field(&painter, frame, (&bare, 0.0), 1).unwrap();
        assert_eq!(field.rect.top, bare_layout.address.top + frame.body as i32);
        assert!(super::field(&painter, frame, (&bare, 0.0), 2).is_none());
    }

    /// Пока связь проверяют, значка у метки нет, и надпись стоит у правого края карточки.
    #[test]
    fn badge_ends_at_the_right_edge_with_and_without_its_icon() {
        let fonts = Fonts::new();
        for tone in [ConnectionTone::Works, ConnectionTone::Checking] {
            let mut out = DrawList::default();
            let mut painter = Painter {
                out: &mut out,
                style: &DEFAULT_STYLE,
                fonts: &fonts,
            };
            let badge = (tone, "проверяется".to_owned());
            let head = Head {
                icon: Icon::Folder,
                title: "GitHub",
                caption: "git по SSH",
                badge: Some(&badge),
            };
            paint_head(&mut painter, head, (0.0, 400.0), 0);
            let texts = out.texts();
            let text = texts.iter().find(|it| it.text == badge.1).unwrap();
            assert!(
                (text.left + text.width - 400.0).abs() < 1.0,
                "{}",
                text.left
            );
        }
    }
}
