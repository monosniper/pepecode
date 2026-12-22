//! Итог исполнения записи - каталог: `итог.txt` (наблюдаемое после каждого шага) и по два файла
//! на отмеченный кадр: `<имя>.points` (размер и отпечаток точек) и `<имя>.list` (нарисованное по
//! порядку).

use std::{
    fmt::{self, Display, Formatter, Write as _},
    fs, io,
    path::{Path, PathBuf},
};

use pepe_ui::draw::draw_log::{DrawnItem, Kind};

/// Нарисованное: что, где (левый, верхний, правый, нижний край) и каким цветом.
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
    /// Размер и отпечаток точек: FNV-1a по байтам точек.
    pub fn fingerprint(&self) -> String {
        let hash = (self.points.iter().flat_map(|point| point.to_le_bytes()))
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            });

        format!("{} {} {hash:016x}\n", self.width, self.height)
    }

    /// Список нарисованного кадра `name` из каталога итога.
    pub fn list(dir: &Path, name: &str) -> io::Result<Vec<DrawnEntry>> {
        let list = fs::read_to_string(dir.join(format!("{name}.list")))?;
        let list: Option<Vec<DrawnEntry>> = list.lines().map(DrawnEntry::read).collect();

        list.ok_or_else(|| io::Error::other(format!("кадр {name} испорчен")))
    }

    pub fn write(&self, dir: &Path, name: &str) -> io::Result<()> {
        fs::write(dir.join(format!("{name}.points")), self.fingerprint())?;
        let list: String = self.list.iter().map(|entry| format!("{entry}\n")).collect();

        fs::write(dir.join(format!("{name}.list")), list)
    }
}

/// Запись итога по ходу исполнения.
pub struct Outcome {
    dir: PathBuf,
    text: String,
    last_observed: Vec<(String, String)>,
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
            last_observed: Vec::new(),
        })
    }

    /// После шага `step` видно `observed` (имя и значение в одну строку): пишется то, что сменилось
    /// с прошлого шага; пропавшее - "нет".
    pub fn step(&mut self, step: &str, observed: Vec<(String, String)>) {
        let _ = writeln!(self.text, "== {step}");
        for (name, value) in observed
            .iter()
            .filter(|field| !self.last_observed.contains(field))
        {
            let _ = writeln!(self.text, "  {name}: {}", value.replace('\n', "\\n"));
        }
        for (name, _) in &self.last_observed {
            if !observed.iter().any(|(now, _)| now == name) {
                let _ = writeln!(self.text, "  {name} - нет");
            }
        }
        self.last_observed = observed;
    }

    pub fn frame(&self, name: &str, frame: &Frame) -> io::Result<()> {
        frame.write(&self.dir, name)
    }

    pub fn finish(self) -> io::Result<()> {
        fs::write(self.dir.join("итог.txt"), self.text)
    }
}
