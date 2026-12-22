//! Видео во вкладке: кадр-превью и сведения через `ffmpeg` и `ffprobe`; проигрывает системный
//! плеер.

use std::{ffi::OsStr, path::Path, time::Duration};

use crate::text::{Phrase, UiText, t};
use crate::{infra::process::output, viewers::picture::Picture};

/// Сколько ждать ffprobe и ffmpeg: битый или сетевой файл не держит поток вечно.
const VIDEO_TOOL_TIMEOUT: Duration = Duration::from_secs(30);

/// Видео ли файл: по расширению.
pub fn is_video(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    let known = [
        "mp4", "m4v", "mkv", "webm", "mov", "avi", "wmv", "flv", "mpg", "mpeg", "3gp", "ogv",
    ];

    extension.is_some_and(|extension| known.contains(&extension.to_ascii_lowercase().as_str()))
}

/// Кадр-превью и строка сведений ("2:35 · h264"): вызывать не из UI-потока.
pub fn open(path: &Path) -> Result<(Picture, String), String> {
    let video = path.as_os_str();
    let probe = ["ffprobe", "-v", "error", "-select_streams", "v:0"].map(OsStr::new);
    let entries = [
        "-show_entries",
        "stream=codec_name:format=duration",
        "-of",
        "default=nw=1",
    ];
    let probe: Vec<&OsStr> = (probe.into_iter())
        .chain(entries.map(OsStr::new))
        .chain([video])
        .collect();
    let probe = crate::platform::low_priority(&probe);
    let probed = output(&probe[0], &probe[1..], None, VIDEO_TOOL_TIMEOUT).map_err(|error| {
        Phrase::NeedPackage {
            error: &error,
            package: "ffmpeg",
        }
        .to_string()
    })?;
    let text = String::from_utf8_lossy(&probed);
    let value = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(&format!("{key}=")))
            .map(str::to_owned)
    };
    let duration = value("duration")
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or(0.0);
    let codec = value("codec_name").unwrap_or_default();
    // Кадр недалеко от начала: первый кадр часто чёрный.
    let at = (duration * 0.1).min(1.0);
    let at = format!("{at:.2}");
    let grab = ["ffmpeg", "-v", "error", "-ss", &at, "-i"].map(OsStr::new);
    let tail = ["-frames:v", "1", "-f", "image2pipe", "-vcodec", "png", "-"].map(OsStr::new);
    let grab: Vec<&OsStr> = grab.into_iter().chain([video]).chain(tail).collect();
    let grab = crate::platform::low_priority(&grab);
    let frame = output(&grab[0], &grab[1..], None, VIDEO_TOOL_TIMEOUT).map_err(|error| {
        Phrase::NeedPackage {
            error: &error,
            package: "ffmpeg",
        }
        .to_string()
    })?;
    if frame.is_empty() {
        return Err(t(UiText::FfmpegNoFrame).into());
    }
    let decoded = || crate::viewers::picture::png(&frame);
    let picture = crate::infra::panics::guarded(t(UiText::VideoFrameNotParsed), decoded)?;
    let info = [length(duration), codec]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");

    Ok((picture, info))
}

/// Длительность для людей: `2:35`, `1:02:03`.
fn length(seconds: f64) -> String {
    if seconds <= 0.0 {
        return String::new();
    }
    let whole = seconds.round() as u64;
    let (hours, minutes, seconds) = (whole / 3600, whole / 60 % 60, whole % 60);

    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;

    #[test]
    #[ignore = "кодирует видео системным ffmpeg"]
    fn frame_and_info_come_from_ffmpeg() {
        let place = crate::infra::util::TempDir::new("video");
        let file = place.join("test.mp4");
        let made = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=2:size=320x240:rate=10",
            ])
            .arg(&file)
            .stderr(Stdio::null())
            .status();
        let opened = open(&file);

        assert!(made.is_ok_and(|status| status.success()), "нужен ffmpeg");
        let (picture, info) = opened.unwrap();
        assert_eq!((picture.width, picture.height), (320, 240));
        assert!(info.starts_with("0:02 · "), "{info}");
    }

    #[test]
    fn length_reads_like_a_player() {
        assert_eq!(length(155.4), "2:35");
        assert_eq!(length(3723.0), "1:02:03");
        assert_eq!(length(0.0), "");
    }

    #[test]
    fn video_is_known_by_the_extension() {
        assert!(is_video(Path::new("a/B.MP4")) && !is_video(Path::new("a.mp3")));
    }
}
