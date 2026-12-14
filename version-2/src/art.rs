//! Artwork for the interface, served on the `art` URI scheme.
//!
//! Every image is resized once, on a low-priority worker thread, to the size it is shown
//! at, then cached on disk. The interface never decodes full-size artwork for small tiles.
//! The newest request is served first and repeated requests share one render, so artwork
//! for what is on screen now never waits behind tiles that have already scrolled past.
//!
//! Routes: `/c/<id>` cover tile, `/w/<id>` wide (selected) tile, `/b/<id>` backdrop,
//! `/l/<id>` title logo.

use crate::store::ArtRow;
use image::imageops::FilterType;
use image::{DynamicImage, ImageEncoder, ImageReader};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use tauri::http::Response;

/// Bumped whenever the output of [`render`] changes, so old cache files are not reused.
const RENDER_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Cover,
    Wide,
    Backdrop,
    Logo,
}

impl Kind {
    fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "c" => Kind::Cover,
            "w" => Kind::Wide,
            "b" => Kind::Backdrop,
            "l" => Kind::Logo,
            _ => return None,
        })
    }
    fn tag(self) -> char {
        match self {
            Kind::Cover => 'c',
            Kind::Wide => 'w',
            Kind::Backdrop => 'b',
            Kind::Logo => 'l',
        }
    }
}

/// Parses `/c/12` into a kind and a game id.
pub fn parse_route(path: &str) -> Option<(Kind, i64)> {
    let mut parts = path.trim_start_matches('/').split('/');
    let kind = Kind::parse(parts.next()?)?;
    let id = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some((kind, id))
}

/// Which source file a kind is made from, and how.
#[derive(Debug, Clone, PartialEq)]
enum Recipe {
    /// Fill a box exactly, cropping the overflow (JPEG).
    Fill(PathBuf, u32, u32),
    /// Shrink to fit inside a box, never enlarging (JPEG).
    Fit(PathBuf, u32, u32),
    /// A soft, blurred backdrop made from a cover (JPEG).
    Haze(PathBuf),
    /// Shrink to fit, keeping transparency (PNG).
    Logo(PathBuf, u32, u32),
}

fn recipe(kind: Kind, art: &ArtRow) -> Option<Recipe> {
    let local = |p: &Option<PathBuf>| p.clone().filter(|p| crate::paths::is_drive_path(p));
    let art = &ArtRow {
        id: art.id,
        cover: local(&art.cover),
        background: local(&art.background),
        logo: local(&art.logo),
    };
    match kind {
        Kind::Cover => art.cover.clone().map(|p| Recipe::Fill(p, 268, 402)),
        Kind::Wide => art.background.clone().map(|p| Recipe::Fill(p, 716, 402)),
        Kind::Backdrop => match (&art.background, &art.cover) {
            (Some(b), _) => Some(Recipe::Fit(b.clone(), 1920, 1080)),
            (None, Some(c)) => Some(Recipe::Haze(c.clone())),
            _ => None,
        },
        Kind::Logo => art.logo.clone().map(|p| Recipe::Logo(p, 800, 280)),
    }
}

impl Recipe {
    fn source(&self) -> &Path {
        match self {
            Recipe::Fill(p, ..) | Recipe::Fit(p, ..) | Recipe::Haze(p) | Recipe::Logo(p, ..) => p,
        }
    }
    fn mime(&self) -> &'static str {
        match self {
            Recipe::Logo(..) => "image/png",
            _ => "image/jpeg",
        }
    }
}

/// Artwork files larger than this are not read at all.
const MAX_FILE: u64 = 64 << 20;

fn decode(path: &Path) -> Result<DynamicImage, String> {
    let len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if len > MAX_FILE {
        return Err("image file too large".into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(512 << 20);
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    reader.limits(limits);
    reader.decode().map_err(|e| e.to_string())
}

/// Checks that a file is an image Launched can show (used before the user's own artwork is
/// taken in). A decoder crash on a damaged file counts as "not an image".
pub fn check_image(path: &Path) -> Result<(), String> {
    std::panic::catch_unwind(|| decode(path).map(|_| ()))
        .unwrap_or_else(|_| Err("the image could not be decoded".into()))
}

/// Renders an image, treating a crash inside a decoder (a damaged or hostile file) as a
/// missing image instead of letting it take the app down.
fn render_guarded(recipe: &Recipe) -> Result<Vec<u8>, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render(recipe)))
        .unwrap_or_else(|_| Err("the image could not be decoded".into()))
}

fn jpeg(img: &DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let rgb = img.to_rgb8();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(&rgb)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// Shrinks quickly to roughly twice the target, then filters properly down to it.
fn shrink(img: DynamicImage, w: u32, h: u32) -> DynamicImage {
    if img.width() > w * 3 && img.height() > h * 3 {
        img.thumbnail(w * 2, h * 2)
    } else {
        img
    }
}

fn render(recipe: &Recipe) -> Result<Vec<u8>, String> {
    let img = decode(recipe.source())?;
    match recipe {
        Recipe::Fill(_, w, h) => {
            let (w, h) = (*w, *h);
            // keep the aspect of the box but never upscale small art
            let scale = (img.width() as f32 / w as f32)
                .min(img.height() as f32 / h as f32)
                .min(1.0);
            let (w, h) = (
                ((w as f32 * scale).round() as u32).max(1),
                ((h as f32 * scale).round() as u32).max(1),
            );
            jpeg(
                &shrink(img, w, h).resize_to_fill(w, h, FilterType::Triangle),
                84,
            )
        }
        Recipe::Fit(_, w, h) => {
            let img = if img.width() > *w || img.height() > *h {
                shrink(img, *w, *h).resize(*w, *h, FilterType::Triangle)
            } else {
                img
            };
            jpeg(&img, 86)
        }
        Recipe::Haze(_) => {
            let small = shrink(img, 240, 135).resize_to_fill(240, 135, FilterType::Triangle);
            jpeg(&small.blur(7.0), 94)
        }
        Recipe::Logo(_, w, h) => {
            let img = if img.width() > *w || img.height() > *h {
                shrink(img, *w, *h).resize(*w, *h, FilterType::Triangle)
            } else {
                img
            };
            let mut out = Vec::new();
            let rgba = img.to_rgba8();
            image::codecs::png::PngEncoder::new_with_quality(
                &mut out,
                image::codecs::png::CompressionType::Fast,
                image::codecs::png::FilterType::Adaptive,
            )
            .write_image(
                &rgba,
                rgba.width(),
                rgba.height(),
                image::ExtendedColorType::Rgba8,
            )
            .map_err(|e| e.to_string())?;
            Ok(out)
        }
    }
}

/// Cache file name: kind, game, and a hash of the recipe and the source file's size and age,
/// so replaced artwork is picked up automatically.
fn cache_name(kind: Kind, id: i64, recipe: &Recipe) -> Option<String> {
    let meta = std::fs::metadata(recipe.source()).ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    RENDER_VERSION.hash(&mut h);
    format!("{recipe:?}").hash(&mut h);
    meta.len().hash(&mut h);
    meta.modified().ok().hash(&mut h);
    let ext = if recipe.mime() == "image/png" {
        "png"
    } else {
        "jpg"
    };
    Some(format!("{}{}-{:016x}.{ext}", kind.tag(), id, h.finish()))
}

type Reply = Box<dyn FnOnce(Response<Vec<u8>>) + Send>;

/// One image waiting to be produced, and everyone waiting for it.
struct Job {
    kind: Kind,
    id: i64,
    recipe: Recipe,
    replies: Vec<Reply>,
}

#[derive(Default)]
struct Queue {
    jobs: Mutex<Vec<Job>>,
    ready: Condvar,
}

pub struct Art {
    sources: RwLock<HashMap<i64, ArtRow>>,
    dir: PathBuf,
    queue: Arc<Queue>,
}

impl Art {
    pub fn new(dir: PathBuf, workers: usize) -> Arc<Art> {
        let art = Arc::new(Art {
            sources: RwLock::new(HashMap::new()),
            dir,
            queue: Arc::new(Queue::default()),
        });
        for n in 0..workers.max(1) {
            let me = Arc::clone(&art);
            let _ = std::thread::Builder::new()
                .name(format!("art-{n}"))
                .spawn(move || me.work());
        }
        art
    }

    pub fn set_sources(&self, rows: Vec<ArtRow>) {
        let map = rows.into_iter().map(|r| (r.id, r)).collect();
        if let Ok(mut s) = self.sources.write() {
            *s = map;
        }
    }

    /// Queues a request; `respond` is called from a worker thread.
    pub fn request(
        self: &Arc<Self>,
        path: &str,
        respond: impl FnOnce(Response<Vec<u8>>) + Send + 'static,
    ) {
        let found = parse_route(path).and_then(|(kind, id)| {
            let sources = self.sources.read().ok()?;
            Some((kind, id, recipe(kind, sources.get(&id)?)?))
        });
        let Some((kind, id, recipe)) = found else {
            respond(not_found());
            return;
        };
        let Ok(mut jobs) = self.queue.jobs.lock() else {
            respond(not_found());
            return;
        };
        // the same image asked for again: answer both from one render, and serve it sooner
        if let Some(i) = jobs.iter().position(|j| j.kind == kind && j.id == id) {
            let mut job = jobs.remove(i);
            job.replies.push(Box::new(respond));
            jobs.push(job);
        } else {
            jobs.push(Job {
                kind,
                id,
                recipe,
                replies: vec![Box::new(respond)],
            });
        }
        drop(jobs);
        self.queue.ready.notify_one();
    }

    /// Worker loop: always takes the newest request.
    fn work(&self) {
        lower_priority();
        loop {
            let job = {
                let Ok(mut jobs) = self.queue.jobs.lock() else {
                    return;
                };
                loop {
                    if let Some(job) = jobs.pop() {
                        break job;
                    }
                    jobs = match self.queue.ready.wait(jobs) {
                        Ok(j) => j,
                        Err(_) => return,
                    };
                }
            };
            let result = self.produce(job.kind, job.id, &job.recipe);
            for reply in job.replies {
                reply(match &result {
                    Ok(bytes) => Response::builder()
                        .status(200)
                        .header("Content-Type", job.recipe.mime())
                        // the page reads covers into a canvas (the Play together table)
                        .header("Access-Control-Allow-Origin", "*")
                        .header("Cache-Control", "max-age=31536000, immutable")
                        .body(bytes.clone())
                        .unwrap_or_else(|_| not_found()),
                    Err(_) => not_found(),
                });
            }
        }
    }

    fn produce(&self, kind: Kind, id: i64, recipe: &Recipe) -> Result<Vec<u8>, String> {
        let name = cache_name(kind, id, recipe).ok_or("missing source")?;
        let file = self.dir.join(&name);
        if let Ok(bytes) = std::fs::read(&file) {
            return Ok(bytes);
        }
        let bytes = render_guarded(recipe)?;
        // drop older renders of the same image, then write atomically
        let prefix = format!("{}{}-", kind.tag(), id);
        if let Ok(entries) = std::fs::read_dir(&self.dir) {
            for e in entries.flatten() {
                let n = e.file_name();
                let n = n.to_string_lossy();
                if n.starts_with(&prefix) && n != name {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        let tmp = self
            .dir
            .join(format!("{name}.{:?}.tmp", std::thread::current().id()));
        if std::fs::write(&tmp, &bytes).is_ok() && std::fs::rename(&tmp, &file).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        Ok(bytes)
    }
}

fn not_found() -> Response<Vec<u8>> {
    let mut r = Response::new(Vec::new());
    *r.status_mut() = tauri::http::StatusCode::NOT_FOUND;
    r
}

/// Artwork work must never compete with the interface (or a game) for the CPU.
fn lower_priority() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        // SAFETY: GetCurrentThread returns a pseudo handle that is always valid for this thread.
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes() {
        assert_eq!(parse_route("/c/12"), Some((Kind::Cover, 12)));
        assert_eq!(parse_route("/l/3"), Some((Kind::Logo, 3)));
        assert_eq!(parse_route("/x/3"), None);
        assert_eq!(parse_route("/c/abc"), None);
        assert_eq!(parse_route("/c/1/2"), None);
        assert_eq!(parse_route("/c"), None);
    }

    #[test]
    fn backdrop_falls_back_to_a_haze_of_the_cover() {
        let art = ArtRow {
            id: 1,
            cover: Some("C:/art/c.jpg".into()),
            ..Default::default()
        };
        assert_eq!(
            recipe(Kind::Backdrop, &art),
            Some(Recipe::Haze("C:/art/c.jpg".into()))
        );
        assert_eq!(recipe(Kind::Wide, &art), None);
        assert_eq!(recipe(Kind::Backdrop, &ArtRow::default()), None);
    }

    #[test]
    fn network_and_device_paths_are_never_read() {
        let art = ArtRow {
            id: 1,
            cover: Some("\\\\server\\share\\c.jpg".into()),
            background: Some("\\\\?\\UNC\\server\\b.jpg".into()),
            logo: Some("C:/art/l.png".into()),
        };
        assert_eq!(recipe(Kind::Cover, &art), None);
        assert_eq!(recipe(Kind::Backdrop, &art), None);
        assert!(recipe(Kind::Logo, &art).is_some());
    }

    #[test]
    fn damaged_images_are_refused_without_crashing() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("broken.jpg");
        std::fs::write(&src, b"\xff\xd8\xff\xe0 not really a jpeg").unwrap();
        let cache = dir.path().join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let art = Art::new(cache, 1);
        assert!(art
            .produce(Kind::Cover, 1, &Recipe::Fill(src, 268, 402))
            .is_err());
    }

    #[test]
    fn thumbnails_are_small_and_cached() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("big.png");
        image::RgbImage::from_fn(1200, 1800, |x, y| {
            image::Rgb([(x % 255) as u8, (y % 255) as u8, 90])
        })
        .save(&src)
        .unwrap();
        let cache = dir.path().join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let art = Art::new(cache.clone(), 1);
        let recipe = Recipe::Fill(src.clone(), 268, 402);
        let bytes = art.produce(Kind::Cover, 7, &recipe).unwrap();
        let img = image::load_from_memory(&bytes).unwrap();
        assert_eq!((img.width(), img.height()), (268, 402));
        let files: Vec<_> = std::fs::read_dir(&cache).unwrap().flatten().collect();
        assert_eq!(files.len(), 1);
        // served from the cache the second time
        assert_eq!(art.produce(Kind::Cover, 7, &recipe).unwrap(), bytes);
    }
}
