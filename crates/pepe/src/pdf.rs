//! PDF во вкладке: страницы друг под другом во всю ширину. Документ разбирает и страницы рисует
//! hayro в отдельном потоке на каждый файл; UI держит только размеры страниц и готовые картинки
//! видимых.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Sender},
    },
    thread,
};

use hayro::{
    PixmapSettings, RenderCache, RenderSettings, hayro_syntax::Pdf,
    vello_cpu::color::palette::css::WHITE,
};

use crate::{picture::Picture, proxy::Proxy};

/// Нарисованная страница или миниатюра: файл, что просили нарисовать, и картинка.
pub type Page = (PathBuf, Job, Arc<Picture>);

/// Файл крупнее этого не открывается.
const MAX_FILE: u64 = 256 << 20;
/// Наибольшая сторона нарисованной страницы: hayro рисует в холст со сторонами до 65535.
const MAX_SIDE: f32 = 16_384.0;

/// Просьба нарисовать страницу `page` шириной `width` пикселей: для документа или для полосы
/// миниатюр (`thumb`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Job {
    pub page: usize,
    pub width: usize,
    pub thumb: bool,
}

/// Открытый документ: размеры страниц в пунктах, очередь просьб потоку отрисовки и то, что
/// нужно экрану сейчас: поток рисует только это.
pub struct Document {
    pub pages: Vec<(f32, f32)>,
    jobs: Sender<Job>,
    wanted: Arc<Mutex<HashSet<Job>>>,
}

impl Document {
    /// Просит нарисовать страницу: придёт нарисованная страница `Page`, если к тому времени она ещё нужна
    /// (`want`).
    pub fn ask(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// Просьбы, нужные экрану: прочие поток пропускает.
    pub fn want(&self, wanted: HashSet<Job>) {
        if let Ok(mut now) = self.wanted.lock() {
            *now = wanted;
        }
    }
}

impl Drop for Document {
    /// Вкладка закрыта: поток не дорисовывает очередь.
    fn drop(&mut self) {
        self.want(HashSet::new());
    }
}

pub fn is_pdf(path: &Path) -> bool {
    (path.extension()).is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

/// Разбирает файл и запускает его поток отрисовки: вызывать не из UI-потока. Поток живёт,
/// пока жив `Document`.
pub fn open(path: &Path, proxy: Proxy<Page>) -> Result<Document, String> {
    let size = std::fs::metadata(path)
        .map_err(|error| error.to_string())?
        .len();
    if size > MAX_FILE {
        return Err(format!("PDF больше {} МБ", MAX_FILE >> 20));
    }
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    // Кривой файл не роняет поток открытия: вкладка появляется с ошибкой.
    let parsed = crate::util::guarded("PDF не разобран", || {
        let pdf = Pdf::new(bytes).map_err(|error| format!("PDF не разобран: {error:?}"))?;
        let pages = (pdf.pages().iter())
            .map(|page| page.render_dimensions())
            .collect::<Vec<_>>();

        Ok((pdf, pages))
    });
    let (pdf, pages) = parsed?;
    if pages.is_empty() {
        return Err("в PDF нет страниц".into());
    }
    let (jobs, queue) = mpsc::channel::<Job>();
    let wanted = Arc::new(Mutex::new(HashSet::new()));
    let (path, still) = (path.to_owned(), Arc::clone(&wanted));
    thread::spawn(move || {
        let cache = RenderCache::new();
        while let Ok(job) = queue.recv() {
            // Всё, что накопилось, пока рисовалась прошлая: свежие просьбы первыми, и только
            // те, что экрану ещё нужны.
            let mut jobs: Vec<Job> = std::iter::once(job).chain(queue.try_iter()).collect();
            jobs.reverse();
            let mut seen = HashSet::new();
            jobs.retain(|job| seen.insert(*job));
            for job in jobs {
                let needed = still.lock().is_ok_and(|wanted| wanted.contains(&job));
                if needed && render(&pdf, &cache, job, &path, &proxy).is_err() {
                    return;
                }
            }
        }
    });

    Ok(Document {
        pages,
        jobs,
        wanted,
    })
}

/// Рисует страницу и отдаёт её циклу событий; `Err` - цикл событий завершён.
fn render<'a>(
    pdf: &'a Pdf,
    cache: &RenderCache<'a>,
    job: Job,
    path: &Path,
    proxy: &Proxy<Page>,
) -> Result<(), ()> {
    let Some(picture) = draw(pdf, cache, job.page, job.width) else {
        return Ok(());
    };
    let page = (PathBuf::from(path), job, Arc::new(picture));

    proxy.send_event(page).map_err(|_| ())
}

/// Страница `page` шириной `width` пикселей; `None` - страницы нет или hayro на ней упал.
fn draw<'a>(pdf: &'a Pdf, cache: &RenderCache<'a>, page: usize, width: usize) -> Option<Picture> {
    let source = pdf.pages().get(page)?;
    let (points, tall) = source.render_dimensions();
    let scale = (width as f32 / points)
        .min(MAX_SIDE / tall.max(1.0))
        .min(MAX_SIDE / points);
    let settings = PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
    };
    // Кривой файл не роняет редактор: страница просто не появится.
    let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let render = RenderSettings::default();
        hayro::render(source, cache, &Default::default(), &render, &settings)
    }));
    let pixmap = drawn.ok()?;
    let pixels = (pixmap.data_as_u8_slice().as_chunks::<4>().0.iter())
        .map(|&[red, green, blue, _]| u32::from_be_bytes([0, red, green, blue]))
        .collect();

    Some(Picture {
        width: pixmap.width() as usize,
        height: pixmap.height() as usize,
        pixels,
        frames: Vec::new(),
    })
}

/// Расположение страниц шириной `width` пикселей с промежутком `gap`: верх и высота каждой.
pub fn layout(pages: &[(f32, f32)], width: usize, gap: usize) -> Vec<(usize, usize)> {
    let mut top = gap;
    (pages.iter())
        .map(|&(points, tall)| {
            let height = (width as f32 * tall / points.max(1.0)).round() as usize;
            let placed = (top, height);
            top += height + gap;
            placed
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_is_drawn_white_with_a_black_box() {
        // Страница 100x50 пунктов с чёрным прямоугольником в левом нижнем углу.
        let content = "0 0 0 rg 0 0 20 20 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 50] /Contents 4 0 R >>".to_owned(),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
        ];
        let mut file = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(file.len());
            file += &format!("{} 0 obj\n{object}\nendobj\n", index + 1);
        }
        let table = file.len();
        file += &format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
        for offset in offsets {
            file += &format!("{offset:010} 00000 n \n");
        }
        file += &format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n",
            objects.len() + 1
        );
        let pdf = Pdf::new(file.into_bytes()).unwrap();
        let cache = RenderCache::new();
        let picture = draw(&pdf, &cache, 0, 200).unwrap();
        assert_eq!((picture.width, picture.height), (200, 100));
        // Верх справа - белый, низ слева - чёрный.
        assert_eq!(picture.pixels[150], 0xffffff);
        assert_eq!(picture.pixels[99 * 200 + 5], 0);
        assert!(draw(&pdf, &cache, 1, 200).is_none());
    }

    #[test]
    fn pages_stack_with_gaps_at_the_given_width() {
        let pages = [(100.0, 200.0), (200.0, 100.0)];
        assert_eq!(layout(&pages, 50, 10), [(10, 100), (120, 25)]);
    }
}
