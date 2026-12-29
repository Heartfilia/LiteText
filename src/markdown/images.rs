//! Limit image work across all tabs, including workers for views just closed.
use super::{
    Block, DecodedImage, ImageEntry, Kind, State, checked_dimensions, egui, fetch_remote_image,
    is_remote_image, resolve_image_path, upload_image,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

const WORKERS: usize = 3;
const TEXTURES: usize = 64;
const CACHE_BYTES: usize = 64 * 1024 * 1024;
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

struct Slot;

pub(super) fn read_limited(input: impl std::io::Read, limit: usize) -> Result<Vec<u8>, ()> {
    use std::io::Read;
    let mut bytes = Vec::new();
    input
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    if bytes.is_empty() || bytes.len() > limit {
        return Err(());
    }
    Ok(bytes)
}

#[test]
fn unknown_length_body_stops_at_limit_plus_one() {
    let mut stream = std::io::Cursor::new([0_u8; 128]);
    assert!(read_limited(&mut stream, 32).is_err());
    assert_eq!(stream.position(), 33);
    assert_eq!(read_limited(&[1, 2, 3][..], 3).unwrap(), [1, 2, 3]);
    assert!(read_limited(std::io::empty(), 3).is_err());
}

impl Drop for Slot {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

pub(super) fn decoded(image: image::DynamicImage) -> Result<DecodedImage, ()> {
    if !checked_dimensions(image.width(), image.height()) {
        return Err(());
    }
    let image = if image.width().max(image.height()) > 2048 {
        image.thumbnail(2048, 2048)
    } else {
        image
    };
    let rgba = image.into_rgba8();
    Ok(DecodedImage {
        size: [rgba.width() as usize, rgba.height() as usize],
        rgba: rgba.into_raw(),
    })
}

fn local(base: &Path, src: &str) -> Result<DecodedImage, ()> {
    let path = resolve_image_path(base, src).ok_or(())?;
    #[cfg(windows)]
    if matches!(path.components().next(), Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::UNC(..) | std::path::Prefix::VerbatimUNC(..)))
    {
        return Err(());
    }
    let file = std::fs::File::open(&path).map_err(|_| ())?;
    if !file.metadata().map_err(|_| ())?.is_file() {
        return Err(());
    }
    let mut input = std::io::BufReader::new(file);
    let reader = image::ImageReader::new(&mut input)
        .with_guessed_format()
        .map_err(|_| ())?;
    let format = reader.format().ok_or(())?;
    let (w, h) = reader.into_dimensions().map_err(|_| ())?;
    if !checked_dimensions(w, h) {
        return Err(());
    }
    std::io::Seek::rewind(&mut input).map_err(|_| ())?;
    decoded(
        image::ImageReader::with_format(input, format)
            .decode()
            .map_err(|_| ())?,
    )
}

fn start(
    ctx: &egui::Context,
    base: &Path,
    src: &str,
    size: Option<[usize; 2]>,
) -> Option<ImageEntry> {
    let n = ACTIVE.fetch_add(1, Ordering::Relaxed);
    let slot = Slot;
    if n >= WORKERS {
        return None;
    }
    let (tx, rx) = mpsc::channel();
    let base = base.to_owned();
    let src = src.to_owned();
    let ctx = ctx.clone();
    let job = std::thread::Builder::new()
        .name("markdown-image".into())
        .spawn(move || {
            let _slot = slot;
            let result = if is_remote_image(&src) {
                fetch_remote_image(&src)
            } else {
                local(&base, &src)
            };
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    Some(if job.is_err() {
        ImageEntry::Failed
    } else {
        ImageEntry::Loading {
            size,
            receiver: Arc::new(Mutex::new(rx)),
        }
    })
}

pub(super) fn collect_image<'a>(
    ui: &egui::Ui,
    block: &'a Block,
    rect: egui::Rect,
    visible: &mut Vec<&'a str>,
) {
    if let Kind::Image { src, .. } = &block.kind
        && ui.clip_rect().expand(120.0).intersects(rect)
        && visible.len() < TEXTURES
        && !visible.contains(&src.as_str())
    {
        visible.push(src);
    }
}

// Poll after layout so both halves of Split view use the same image sizes.
pub(super) fn ensure_images(
    ctx: &egui::Context,
    state: &mut State,
    base: PathBuf,
    visible: Vec<&str>,
) {
    let remote = ctx
        .data(|d| d.get_temp::<bool>(egui::Id::new("markdown_remote_images")))
        .unwrap_or(false);
    let images = &mut state.images;
    if state.image_root.as_ref().is_some_and(|root| root != &base) {
        images.clear();
        state.image_lru.clear();
    }
    state.image_root = Some(base.clone());
    let mut remaining = CACHE_BYTES;
    let mut slots = TEXTURES;
    let mut pending = 0;
    let mut retained = 0;
    images.retain(|src, entry| {
        if !remote && is_remote_image(src) {
            return false;
        }
        if !visible.contains(&src.as_str())
            && matches!(entry, ImageEntry::Failed | ImageEntry::Evicted(_))
        {
            retained += 1;
            if retained > 512 {
                return false;
            }
        }
        match entry {
            ImageEntry::Ready { size, .. } => {
                remaining = remaining.saturating_sub(size[0] * size[1] * 4);
                slots = slots.saturating_sub(1);
            }
            ImageEntry::Loading { .. } => pending += 1,
            _ => {}
        }
        true
    });
    let lru = &mut state.image_lru;
    lru.retain(|key| {
        matches!(images.get(key), Some(ImageEntry::Ready { .. }))
            && !visible.contains(&key.as_str())
    });
    let offscreen: Vec<_> = images
        .iter()
        .filter(|(src, entry)| {
            !visible.contains(&src.as_str()) && matches!(entry, ImageEntry::Loading { .. })
        })
        .map(|(src, _)| src.clone())
        .collect();
    let mut evictable = lru.len();
    for src in visible
        .iter()
        .copied()
        .chain(offscreen.iter().map(String::as_str))
    {
        if !remote && is_remote_image(src) {
            continue;
        }
        let next = match images.get(src) {
            Some(ImageEntry::Loading { receiver, .. }) => {
                let result = receiver.lock().ok().map(|rx| rx.try_recv());
                match result {
                    Some(Ok(Ok(image))) => {
                        while evictable > 0 && (image.rgba.len() > remaining || slots == 0) {
                            let Some(old) = lru.pop_front() else { break };
                            evictable -= 1;
                            if let Some(entry) = images.get_mut(&old)
                                && let ImageEntry::Ready { size, .. } = entry
                            {
                                remaining += size[0] * size[1] * 4;
                                slots += 1;
                                *entry = ImageEntry::Evicted(*size);
                            }
                        }
                        if image.rgba.len() > remaining || slots == 0 {
                            images.insert(src.to_owned(), ImageEntry::Evicted(image.size));
                            continue;
                        }
                        remaining -= image.rgba.len();
                        slots -= 1;
                        lru.push_back(src.to_owned());
                        upload_image(ctx, src, image)
                    }
                    Some(Err(mpsc::TryRecvError::Empty)) => continue,
                    _ => ImageEntry::Failed,
                }
            }
            Some(ImageEntry::Ready { .. }) => {
                lru.push_back(src.to_owned());
                continue;
            }
            None | Some(ImageEntry::Evicted(_))
                if pending < WORKERS && ((slots > 0 && remaining > 0) || evictable > 0) =>
            {
                let size = match images.get(src) {
                    Some(ImageEntry::Evicted(size)) => Some(*size),
                    _ => None,
                };
                if evictable == 0 && size.is_some_and(|s| s[0] * s[1] * 4 > remaining) {
                    continue;
                }
                let Some(entry) = start(ctx, &base, src, size) else {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    continue;
                };
                pending += 1;
                entry
            }
            _ => continue,
        };
        images.insert(src.to_owned(), next);
        ctx.request_repaint();
    }
}

impl State {
    pub(crate) fn release_images(&mut self) {
        if !self.images.is_empty() {
            self.images.clear();
            self.image_lru.clear();
        }
    }
}

#[test]
fn scrolling_back_reuses_texture_and_budget_evicts_the_oldest_offscreen_entry() {
    let ctx = egui::Context::default();
    let mut state = State::default();
    let base = PathBuf::from(".");
    let dot = || DecodedImage {
        rgba: vec![255; 4],
        size: [1, 1],
    };
    for i in 0..TEXTURES {
        let name = format!("{i}.png");
        state
            .images
            .insert(name.clone(), upload_image(&ctx, &name, dot()));
        state.image_lru.push_back(name);
    }
    let texture_id = |s: &State| match &s.images["0.png"] {
        ImageEntry::Ready { texture, .. } => texture.id(),
        _ => panic!("recent image lost"),
    };
    let id = texture_id(&state);
    ensure_images(&ctx, &mut state, base.clone(), vec!["0.png"]);
    ensure_images(&ctx, &mut state, base.clone(), vec![]);
    ensure_images(&ctx, &mut state, base.clone(), vec!["0.png"]);
    assert_eq!(texture_id(&state), id);
    let (tx, rx) = mpsc::channel();
    assert!(tx.send(Ok(dot())).is_ok());
    state.images.insert(
        "new.png".into(),
        ImageEntry::Loading {
            receiver: Arc::new(Mutex::new(rx)),
            size: None,
        },
    );
    ensure_images(&ctx, &mut state, base, vec!["new.png"]);
    assert!(matches!(state.images["1.png"], ImageEntry::Evicted(_)));
    assert_eq!(texture_id(&state), id);
    assert_eq!(state.image_lru.len(), TEXTURES);
}
