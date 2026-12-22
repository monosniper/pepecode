//! Пишет итог исполнения записи в каталог. В `итог.txt` - наблюдаемое после каждого шага, а на
//! каждый отмеченный кадр - два файла: `<имя>.points` (размер и отпечаток точек) и `<имя>.list`
//! (нарисованное по порядку).

use std::{
    fmt::{self, Display, Formatter, Write as _},
    fs, io,
    path::{Path, PathBuf},
};

use pepe_ui::draw::draw_log::{DrawnItem, Kind};

/// Нарисованный элемент: что это, где он (левый, верхний, правый, нижний край) и какого цвета.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnEntry {
    pub what: String,
    pub place: [f32; 4],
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
        let place = [bounds.left, bounds.top, bounds.right, bounds.bottom];

        DrawnEntry { what, place, color }
    }
}

impl Display for DrawnEntry {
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

impl DrawnEntry {
    fn read(line: &str) -> Option<DrawnEntry> {
        let mut parts = line.rsplitn(3, '\t');
        let color = u32::from_str_radix(parts.next()?, 16).ok()?;
        let place: Vec<f32> = (parts.next()?.split(' '))
            .map(|side| side.parse().ok())
            .collect::<Option<_>>()?;

        Some(DrawnEntry {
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

    pub fn write(&self, directory: &Path, name: &str) -> io::Result<()> {
        fs::write(directory.join(format!("{name}.points")), self.fingerprint())?;
        let lines: String = self.list.iter().map(|entry| format!("{entry}\n")).collect();

        fs::write(directory.join(format!("{name}.list")), lines)
    }
}

/// Пишет итог по ходу исполнения записи.
pub struct Outcome {
    directory: PathBuf,
    text: String,
    last_observed: Vec<(String, String)>,
}

impl Outcome {
    /// Начинает итог в каталоге `directory`; прежнее содержимое каталога удаляется.
    pub fn new(directory: &Path) -> io::Result<Outcome> {
        if directory.exists() {
            fs::remove_dir_all(directory)?;
        }
        fs::create_dir_all(directory)?;

        Ok(Outcome {
            directory: directory.to_owned(),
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
        frame.write(&self.directory, name)
    }

    pub fn finish(self) -> io::Result<()> {
        fs::write(self.directory.join("итог.txt"), self.text)
    }
}
