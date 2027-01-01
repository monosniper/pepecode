//! Видео во вкладке: редактор показывает один кадр и сведения, которые берёт у `ffmpeg` и
//! `ffprobe`, а проигрывает видео системный плеер.

use std::{ffi::OsStr, path::Path, time::Duration};

use super::program_error;
use crate::{
    infra::{failure::Failure, process::output},
    text::UiText,
    viewers::picture::Picture,
};

/// Сколько ждать ffprobe и ffmpeg: на битом или сетевом файле они могут зависнуть.
const VIDEO_TOOL_TIMEOUT: Duration = Duration::from_secs(30);

pub fn is_video(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    let video_extensions = [
        "mp4", "m4v", "mkv", "webm", "mov", "avi", "wmv", "flv", "mpg", "mpeg", "3gp", "ogv",
    ];

    extension.is_some_and(|extension| {
        video_extensions.contains(&extension.to_ascii_lowercase().as_str())
    })
}

/// Кадр видео и строка сведений ("2:35 · h264"). Вызывать не из UI-потока.
pub fn open(path: &Path) -> Result<(Picture, String), Failure> {
    let video = path.as_os_str();
    let probe_command = ["ffprobe", "-v", "error", "-select_streams", "v:0"].map(OsStr::new);
    let probe_options = [
        "-show_entries",
        "stream=codec_name:format=duration",
        "-of",
        "default=nw=1",
    ];
    let probe_command: Vec<&OsStr> = (probe_command.into_iter())
        .chain(probe_options.map(OsStr::new))
        .chain([video])
        .collect();
    let probe_command = crate::platform::low_priority(&probe_command);
    let probe_output = output(
        &probe_command[0],
        &probe_command[1..],
        None,
        VIDEO_TOOL_TIMEOUT,
    )
    .map_err(|error| program_error(error, "ffprobe"))?;
    let text = String::from_utf8_lossy(&probe_output);
    let field_value = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(&format!("{key}=")))
            .map(str::to_owned)
    };
    let duration = field_value("duration")
        .and_then(|text| text.parse::<f64>().ok())
        .unwrap_or(0.0);
    let codec = field_value("codec_name").unwrap_or_default();
    // Первый кадр часто чёрный, поэтому берётся кадр чуть дальше от начала.
    let frame_time = (duration * 0.1).min(1.0);
    let frame_time = format!("{frame_time:.2}");
    let frame_command = ["ffmpeg", "-v", "error", "-ss", &frame_time, "-i"].map(OsStr::new);
    let frame_options =
        ["-frames:v", "1", "-f", "image2pipe", "-vcodec", "png", "-"].map(OsStr::new);
    let frame_command: Vec<&OsStr> = frame_command
        .into_iter()
        .chain([video])
        .chain(frame_options)
        .collect();
    let frame_command = crate::platform::low_priority(&frame_command);
    let frame = output(
        &frame_command[0],
        &frame_command[1..],
        None,
        VIDEO_TOOL_TIMEOUT,
    )
    .map_err(|error| program_error(error, "ffmpeg"))?;
    if frame.is_empty() {
        return Err(UiText::FfmpegNoFrame.into());
    }
    let decode_frame = || crate::viewers::picture::png(&frame);
    let picture = crate::infra::panics::guarded(UiText::DecoderFailed, decode_frame)
        .map_err(|error| error.of(UiText::VideoFrameNotParsed))?;
    let info = [duration_text(duration), codec]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");

    Ok((picture, info))
}

/// Длительность в виде `2:35` или `1:02:03`; не известна - пустая строка.
fn duration_text(seconds: f64) -> String {
    if seconds <= 0.0 {
        return String::new();
    }
    let total_seconds = seconds.round() as u64;
    let (hours, minutes, seconds) = (
        total_seconds / 3600,
        total_seconds / 60 % 60,
        total_seconds % 60,
    );

    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;
    use crate::{infra::util::write_program, text::Phrase};

    #[test]
    fn package_is_named_only_for_a_missing_program() {
        let name = "viewers::video::tests::package_is_named_only_for_a_missing_program";
        let programs = crate::infra::util::TempDir::new("video-programs");
        let nice = crate::infra::process::tool("nice", Path::new("")).unwrap();
        crate::platform::symlink(nice, programs.join("nice")).unwrap();
        // Пакет называют только там, где есть чем его поставить.
        write_program(&programs.join("apt"), "exit 1");
        if !crate::infra::util::is_rerun(&format!("PATH={}", programs.display()), name) {
            return;
        }
        let programs = std::path::PathBuf::from(std::env::var_os("PATH").unwrap());
        let error = || open(Path::new("a.mp4")).unwrap_err();
        let package = "(пакет ffmpeg)";
        assert!(error().to_string().contains(package), "нет ffprobe");
        write_program(
            &programs.join("ffprobe"),
            "echo 'видео повреждено' >&2; exit 1",
        );
        let failed = |program: &str, message: &str| {
            Failure::new(Phrase::ProgramFailed(program.into()), message)
        };
        assert_eq!(error(), failed("ffprobe", "видео повреждено"));
        write_program(&programs.join("ffprobe"), "echo duration=2");
        assert!(error().to_string().contains(package), "нет ffmpeg");
        write_program(&programs.join("ffmpeg"), "echo 'кадра нет' >&2; exit 1");
        assert_eq!(error(), failed("ffmpeg", "кадра нет"));
    }

    #[test]
    #[ignore = "кодирует видео системным ffmpeg"]
    fn frame_and_info_come_from_ffmpeg() {
        let directory = crate::infra::util::TempDir::new("video");
        let file = directory.join("test.mp4");
        let status = Command::new("ffmpeg")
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
        let result = open(&file);

        assert!(status.is_ok_and(|status| status.success()), "нужен ffmpeg");
        let (picture, info) = result.unwrap();
        assert_eq!((picture.width, picture.height), (320, 240));
        assert!(info.starts_with("0:02 · "), "{info}");
    }

    #[test]
    fn length_reads_like_a_player() {
        assert_eq!(duration_text(155.4), "2:35");
        assert_eq!(duration_text(3723.0), "1:02:03");
        assert_eq!(duration_text(0.0), "");
    }

    #[test]
    fn video_is_known_by_the_extension() {
        assert!(is_video(Path::new("a/B.MP4")) && !is_video(Path::new("a.mp3")));
    }
}
