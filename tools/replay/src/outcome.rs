//! Пишет итог исполнения записи в каталог. В `итог.txt` - наблюдаемое после каждого шага, а на
//! каждый отмеченный кадр - `<имя>.list`: нарисованное по порядку, без мест. У записи, суть которой -
//! пиксели, в списке есть места, а рядом - `<имя>.points`: размер и отпечаток точек.

use std::{
    fmt::{self, Display, Formatter, Write as _},
    fs, io,
    path::{Path, PathBuf},
};

use pepe_ui::draw::draw_log::{DrawnItem, Kind};

/// Нарисованный элемент: что это, где он (левый, верхний, правый, нижний край; `None` - в итоге место
/// не записано) и какого цвета.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnEntry {
    pub what: String,
    pub place: Option<[f32; 4]>,
    pub color: u32,
}

impl From<DrawnItem> for DrawnEntry {
    fn from(
        DrawnItem {
            kind,
            bounds,
            color,
        }: DrawnItem,
    ) -> Self {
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
        let place = Some([bounds.left, bounds.top, bounds.right, bounds.bottom]);

        DrawnEntry { what, place, color }
    }
}

impl Display for DrawnEntry {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        write!(f, "{}\t", self.what)?;
        if let Some([left, top, right, bottom]) = self.place {
            write!(f, "{left} {top} {right} {bottom}\t")?;
        }

        write!(f, "{:08x}", self.color)
    }
}

impl DrawnEntry {
    fn read(line: &str) -> Option<DrawnEntry> {
        let (rest, color) = line.rsplit_once('\t')?;
        let (what, place) = match rest.split_once('\t') {
            Some((what, place)) => {
                let sides = place.split(' ').map(|side| side.parse().ok());
                let sides: Vec<f32> = sides.collect::<Option<_>>()?;

                (what, Some(sides.try_into().ok()?))
            }
            None => (rest, None),
        };

        Some(DrawnEntry {
            what: what.to_owned(),
            place,
            color: u32::from_str_radix(color, 16).ok()?,
        })
    }
}

/// Кадр: точки построчно и список нарисованного.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub points: Vec<u32>,
    pub list: Vec<DrawnEntry>,
}

impl Frame {
    /// Размер кадра и отпечаток точек, посчитанный по их байтам алгоритмом FNV-1a.
    pub fn fingerprint(&self) -> String {
        let hash = (self.points.iter().flat_map(|point| point.to_le_bytes()))
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            });

        format!("{} {} {hash:016x}\n", self.width, self.height)
    }

    /// Читает список нарисованного в кадре `name` из каталога итога.
    pub fn list(directory: &Path, name: &str) -> io::Result<Vec<DrawnEntry>> {
        let entries = fs::read_to_string(directory.join(format!("{name}.list")))?;
        let entries: Option<Vec<DrawnEntry>> = entries.lines().map(DrawnEntry::read).collect();

        entries.ok_or_else(|| io::Error::other(format!("кадр {name} испорчен")))
    }

    /// Пишет в каталог список кадра `name`; отпечаток точек и места - только с `with_points`.
    pub fn write(&self, directory: &Path, name: &str, with_points: bool) -> io::Result<()> {
        if with_points {
            fs::write(directory.join(format!("{name}.points")), self.fingerprint())?;
        }
        let line = |entry: &DrawnEntry| {
            let place = entry.place.filter(|_| with_points);

            format!(
                "{}\n",
                DrawnEntry {
                    place,
                    ..entry.clone()
                }
            )
        };
        let lines: String = self.list.iter().map(line).collect();

        fs::write(directory.join(format!("{name}.list")), lines)
    }
}

/// Пишет итог по ходу исполнения записи.
pub struct Outcome {
    directory: PathBuf,
    /// Пишутся ли точки кадров и места нарисованного.
    checks_points: bool,
    text: String,
    last_observed: Vec<(String, String)>,
}

impl Outcome {
    /// Начинает итог в каталоге `directory`; прежнее содержимое каталога удаляется.
    pub fn new(directory: &Path, checks_points: bool) -> io::Result<Outcome> {
        if directory.exists() {
            fs::remove_dir_all(directory)?;
        }
        fs::create_dir_all(directory)?;

        Ok(Outcome {
            directory: directory.to_owned(),
            checks_points,
            text: String::new(),
            last_observed: Vec::new(),
        })
    }

    /// Записывает шаг `step` и то, что после него изменилось в наблюдаемом `observed` (имя и
    /// значение). О пропавшем пишется "нет".
    pub fn step(&mut self, step: &str, observed: Vec<(String, String)>) {
        let _ = writeln!(self.text, "== {step}");
        for (name, value) in observed
            .iter()
            .filter(|field| !self.last_observed.contains(field))
        {
            let _ = writeln!(self.text, "  {name}: {}", value.replace('\n', "\\n"));
        }
        for (name, _) in &self.last_observed {
            if !observed
                .iter()
                .any(|(current_name, _)| current_name == name)
            {
                let _ = writeln!(self.text, "  {name} - нет");
            }
        }
        self.last_observed = observed;
    }

    pub fn frame(&self, name: &str, frame: &Frame) -> io::Result<()> {
        frame.write(&self.directory, name, self.checks_points)
    }

    pub fn finish(self) -> io::Result<()> {
        fs::write(self.directory.join("итог.txt"), self.text)
    }
}
