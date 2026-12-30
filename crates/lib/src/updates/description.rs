//! Описание последнего выпуска `latest.json`: его собирает и подписывает `tools/release.sh`.

use std::{ffi::OsStr, path::Path, time::Duration};

use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde_json::Value;

use super::{
    UpdateError,
    changelog::{Release, parse_date},
    download::{TOO_LARGE, curl, refusal},
    public_key::PUBLIC_KEY,
};
use crate::infra::process;

/// Постоянный адрес описания последнего выпуска.
const LATEST_URL: &str =
    "https://github.com/monosniper/pepecode/releases/latest/download/latest.json";

/// Переменная окружения с другим адресом описания. Подпись и запрет прежних версий действуют и с
/// ним.
const URL_VARIABLE: &str = "PEPE_UPDATE_URL";

/// Предел размера описания и подписи в байтах.
const MAX_DESCRIPTION_SIZE: &str = "4000000";

/// Сколько секунд ждать описания.
const DESCRIPTION_TIMEOUT: u64 = 30;

/// Описание выпуска, каким его отдал узел: байты и подпись.
#[derive(Clone, Debug, PartialEq)]
pub struct SignedDescription {
    pub json: Vec<u8>,
    pub signature: Vec<u8>,
}

/// Откуда берутся описания выпусков и чем проверяются.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub url: String,
    /// Открытый ключ; пустой - обновления не настроены.
    pub public_key: String,
}

impl Source {
    /// Выпуски редактора на GitHub, а если задан `PEPE_UPDATE_URL` - по этому адресу.
    pub fn of_releases() -> Self {
        let url = std::env::var(URL_VARIABLE).ok();

        Source {
            url: url
                .filter(|url| !url.is_empty())
                .unwrap_or_else(|| LATEST_URL.into()),
            public_key: PUBLIC_KEY.into(),
        }
    }

    pub fn is_configured(&self) -> bool {
        !self.public_key.is_empty()
    }

    /// Скачивает описание последнего выпуска и проверяет его подпись.
    #[cfg(test)]
    pub fn latest(
        &self,
        find_program: &dyn Fn(&str) -> Option<std::path::PathBuf>,
    ) -> Result<Description, UpdateError> {
        self.open(&self.fetch(find_program)?)
    }

    /// Скачивает описание последнего выпуска; его подпись проверяет `open`.
    pub fn fetch(
        &self,
        find_program: &dyn Fn(&str) -> Option<std::path::PathBuf>,
    ) -> Result<SignedDescription, UpdateError> {
        if !self.is_configured() {
            return Err(UpdateError::NotConfigured);
        }
        let curl = curl(find_program)?;
        let json = fetch(&curl, &self.url)?;
        let signature = fetch(&curl, &format!("{}.minisig", self.url))?;

        Ok(SignedDescription { json, signature })
    }

    /// Проверяет подпись описания и разбирает его.
    pub fn open(&self, signed: &SignedDescription) -> Result<Description, UpdateError> {
        verify(&self.public_key, &signed.json, &signed.signature)?;

        Description::parse(&signed.json).ok_or(UpdateError::BadDescription)
    }
}

/// Небольшой файл по адресу `url`.
fn fetch(curl: &Path, url: &str) -> Result<Vec<u8>, UpdateError> {
    let timeout = DESCRIPTION_TIMEOUT.to_string();
    let arguments: [&OsStr; 6] = [
        "-sSfL".as_ref(),
        "-m".as_ref(),
        timeout.as_ref(),
        "--max-filesize".as_ref(),
        MAX_DESCRIPTION_SIZE.as_ref(),
        url.as_ref(),
    ];
    // Срок программы чуть больше её собственного: о своём она скажет сама.
    let limit = Duration::from_secs(DESCRIPTION_TIMEOUT + 5);
    let output = process::run(curl, &arguments, None, None, limit)
        .inspect_err(|error| log!("загрузка {url}: {}", error.full_text()))
        .map_err(UpdateError::Other)?;
    match (output.success, output.code) {
        (true, _) => Ok(output.output.into_bytes()),
        // Файл больше `MAX_DESCRIPTION_SIZE`.
        (false, Some(TOO_LARGE)) => Err(UpdateError::BadDescription),
        (false, code) => Err(refusal(code, &output.error_output, url)),
    }
}

/// Подписаны ли `bytes` секретным ключом пары `public_key`.
fn verify(public_key: &str, bytes: &[u8], signature: &[u8]) -> Result<(), UpdateError> {
    let is_signed = || {
        let public_key = PublicKey::from_base64(public_key).ok()?;
        let signature = Signature::decode(std::str::from_utf8(signature).ok()?).ok()?;

        public_key.verify(bytes, &signature, false).ok()
    };

    is_signed().ok_or(UpdateError::BadSignature)
}

/// Описание выпуска.
#[derive(Clone, Debug, PartialEq)]
pub struct Description {
    pub version: Version,
    /// Адрес архива.
    pub url: String,
    /// Размер архива в байтах.
    pub size: u64,
    pub sha256: String,
    /// Последние версии и что в них изменилось, новые сверху.
    pub releases: Vec<Release>,
}

impl Description {
    /// Разбирает описание, подпись которого уже проверена.
    pub fn parse(json: &[u8]) -> Option<Self> {
        let value: Value = serde_json::from_slice(json).ok()?;
        let text = |value: &Value, key: &str| Some(value.get(key)?.as_str()?.to_owned());
        let release = |value: &Value| {
            let changes = value.get("changes")?.as_array()?.iter();

            Some(Release {
                number: text(value, "version")?,
                date: parse_date(&text(value, "date")?),
                changes: changes
                    .filter_map(|change| change.as_str().map(Into::into))
                    .collect(),
            })
        };

        Some(Description {
            version: Version::parse(&text(&value, "version")?).ok()?,
            url: text(&value, "url")?,
            size: value.get("size")?.as_u64()?,
            sha256: text(&value, "sha256")?,
            releases: value
                .get("releases")?
                .as_array()?
                .iter()
                .filter_map(release)
                .collect(),
        })
    }

    /// Версии новее `current`, новые сверху.
    pub fn releases_after(&self, current: &Version) -> impl Iterator<Item = &Release> {
        let is_newer = |release: &&Release| {
            Version::parse(&release.number).is_ok_and(|number| number > *current)
        };

        self.releases.iter().filter(is_newer)
    }
}
