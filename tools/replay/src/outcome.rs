//! Итог исполнения записи - каталог: `итог.txt` (наблюдаемое после каждого шага) и по два файла
//! на отмеченный кадр: `<имя>.points` (точки) и `<имя>.list` (нарисованное по порядку).

use std::{
    fmt::{self, Display, Formatter, Write as _},
    fs,
    io::{self, Read, Write as _},
    path::{Path, PathBuf},
};

use crate::Wait;
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use pepe_ui::paint::drawn::{Drawn, Kind};

/// Чего у проверяемого нет.
pub(crate) const WAITS: &str = "ждёт.txt";

/// Нарисованное: что, где (левый, верхний, правый, нижний край) и каким цветом.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub what: String,
    pub place: [f32; 4],
    pub color: u32,
}

impl From<Drawn> for Entry {
    fn from(Drawn { kind, place, color }: Drawn) -> Self {
        let what = match kind {
            Kind::Rect => "прямоугольник".into(),
            Kind::Text {
                text,
                family,
                weight,
            } => format!("текст {text:?} {family} {weight}"),
            Kind::Icon(icon) => format!("значок {icon:?}"),
            Kind::Picture => "картинка".into(),
            Kind::ColorGlyph => "цветной знак".into(),
        };
        let place = [place.left, place.top, place.right, place.bottom];

        Entry { what, place, color }
    }
}

impl Display for Entry {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let [left, top, right, bottom] = self.place;
        let color = self.color;

        write!(
            f,
            "{}\t{left} {top} {right} {bottom}\t{color:08x}",
            self.what
        )
    }
}

impl Entry {
    fn read(line: &str) -> Option<Entry> {
        let mut parts = line.rsplitn(3, '\t');
        let color = u32::from_str_radix(parts.next()?, 16).ok()?;
        let place: Vec<f32> = (parts.next()?.split(' '))
            .map(|side| side.parse().ok())
            .collect::<Option<_>>()?;

        Some(Entry {
            what: parts.next()?.to_owned(),
            place: place.try_into().ok()?,
            color,
        })
    }
}

/// Кадр: точки построчно и список нарисованного.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub points: Vec<u32>,
    pub list: Vec<Entry>,
}

impl Frame {
    /// Кадр `name` из каталога итога.
    pub fn read(dir: &Path, name: &str) -> io::Result<Frame> {
        let broken = || io::Error::other(format!("кадр {name} испорчен"));
        let bytes = fs::read(dir.join(format!("{name}.points")))?;
        let end = (bytes.iter().position(|&byte| byte == b'\n')).ok_or_else(broken)?;
        let size = std::str::from_utf8(&bytes[..end]).map_err(|_| broken())?;
        let (width, height) = size.split_once(' ').ok_or_else(broken)?;
        let (width, height) = (
            width.parse().map_err(|_| broken())?,
            height.parse().map_err(|_| broken())?,
        );
        let mut points = Vec::new();
        DeflateDecoder::new(&bytes[end + 1..]).read_to_end(&mut points)?;
        let points: Vec<u32> = (points.as_chunks().0.iter())
            .map(|point| u32::from_le_bytes(*point))
            .collect();
        let list = fs::read_to_string(dir.join(format!("{name}.list")))?;
        let list: Option<Vec<Entry>> = list.lines().map(Entry::read).collect();
        if points.len() != width * height {
            return Err(broken());
        }

        Ok(Frame {
            width,
            height,
            points,
            list: list.ok_or_else(broken)?,
        })
    }

    pub fn write(&self, dir: &Path, name: &str) -> io::Result<()> {
        let mut bytes = format!("{} {}\n", self.width, self.height).into_bytes();
        let points: Vec<u8> = (self.points.iter())
            .flat_map(|point| point.to_le_bytes())
            .collect();
        let mut packed = DeflateEncoder::new(Vec::new(), Compression::fast());
        packed.write_all(&points)?;
        bytes.extend(packed.finish()?);
        fs::write(dir.join(format!("{name}.points")), bytes)?;
        let list: String = self.list.iter().map(|entry| format!("{entry}\n")).collect();

        fs::write(dir.join(format!("{name}.list")), list)
    }
}

/// Запись итога по ходу исполнения.
pub struct Outcome {
    dir: PathBuf,
    text: String,
    seen: Vec<(String, String)>,
}

impl Outcome {
    /// Итог в пустом каталоге `dir`.
    pub fn new(dir: &Path) -> io::Result<Outcome> {
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        fs::create_dir_all(dir)?;

        Ok(Outcome {
            dir: dir.to_owned(),
            text: String::new(),
            seen: Vec::new(),
        })
    }

    /// После шага `step` видно `seen` (имя и значение в одну строку): пишется то, что сменилось
    /// с прошлого шага; пропавшее - "нет".
    pub fn step(&mut self, step: &str, seen: Vec<(String, String)>) {
        let _ = writeln!(self.text, "== {step}");
        for (name, value) in seen.iter().filter(|field| !self.seen.contains(field)) {
            let _ = writeln!(self.text, "  {name}: {}", value.replace('\n', "\\n"));
        }
        for (name, _) in &self.seen {
            if !seen.iter().any(|(now, _)| now == name) {
                let _ = writeln!(self.text, "  {name} - нет");
            }
        }
        self.seen = seen;
    }

    pub fn frame(&self, name: &str, frame: &Frame) -> io::Result<()> {
        frame.write(&self.dir, name)
    }

    /// Чего у редактора нет для этой записи.
    pub fn waits(&self, waits: &[Wait]) -> io::Result<()> {
        let text: String = waits.iter().map(|wait| format!("{wait}\n")).collect();

        fs::write(self.dir.join(WAITS), text)
    }

    pub fn finish(self) -> io::Result<()> {
        fs::write(self.dir.join("итог.txt"), self.text)
    }
}
