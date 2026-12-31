use crate::platform::assets::AssetPath;
use crate::style::color::exceeds_srgb;
use crate::style::color::highlights::brightness;
use crate::view::sampled_texture::{ImageAssetId, SampledTextureId};
use crate::view::{ImageSource, PixelFormat};
use half::f16;
use rustc_hash::FxHashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

const IMAGE_CACHE_MAX_ENTRIES: usize = 4096;
const IMAGE_CACHE_EVICT_TO_ENTRIES: usize = 3072;
const IMAGE_CACHE_PRESSURE_BYTES: usize = 64 * 1024 * 1024;
const IMAGE_CACHE_EVICT_TO_BYTES: usize = 48 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct ReadyImage {
    pub(crate) sampled_texture_id: SampledTextureId,
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<[u8]>,
    pub format: PixelFormat,
    /// How many times as bright as white its brightest part is, if it has
    /// colors that sRGB does not have.
    pub(crate) peak: Option<f32>,
    pub generation: u64,
}

#[derive(Clone, Debug)]
pub enum ImageSnapshot {
    Loading,
    Ready(ReadyImage),
    Error(Arc<str>),
}

#[derive(Debug)]
enum ImageState {
    Loading,
    Ready {
        width: u32,
        height: u32,
        pixels: Arc<[u8]>,
        format: PixelFormat,
        peak: Option<f32>,
        generation: u64,
    },
    Error {
        message: Arc<str>,
    },
}

#[derive(Debug)]
struct ImageEntry {
    readers: super::resource_redraw::Readers,
    asset_id: ImageAssetId,
    source_hash: u64,
    source_identity: ImageSourceIdentity,
    state: ImageState,
    ref_count: usize,
    last_access_tick: u64,
    #[cfg(test)]
    test_state_overridden: bool,
}

#[derive(Debug)]
enum ImageSourceIdentity {
    Path(AssetPath),
    InlineRgba {
        width: u32,
        height: u32,
        pixels: Arc<[u8]>,
        format: PixelFormat,
    },
}

impl ImageSourceIdentity {
    fn exactly_matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Path(left), Self::Path(right)) => left == right,
            (
                Self::InlineRgba {
                    width: left_width,
                    height: left_height,
                    pixels: left_pixels,
                    format: left_format,
                },
                Self::InlineRgba {
                    width: right_width,
                    height: right_height,
                    pixels: right_pixels,
                    format: right_format,
                },
            ) => {
                left_width == right_width
                    && left_height == right_height
                    && left_format == right_format
                    && Arc::ptr_eq(left_pixels, right_pixels)
            }
            _ => false,
        }
    }
}

#[derive(Default)]
struct ImageRegistry {
    entries: FxHashMap<ImageAssetId, ImageEntry>,
    source_buckets: FxHashMap<u64, Vec<ImageAssetId>>,
}

impl ImageEntry {
    fn estimated_bytes(&self) -> usize {
        match &self.state {
            ImageState::Loading => 0,
            ImageState::Ready { pixels, .. } => pixels.len(),
            ImageState::Error { message } => message.len(),
        }
    }
}

fn remove_registry_entry(
    registry: &mut ImageRegistry,
    asset_id: ImageAssetId,
) -> Option<ImageEntry> {
    let entry = registry.entries.remove(&asset_id)?;
    if let Some(bucket) = registry.source_buckets.get_mut(&entry.source_hash) {
        bucket.retain(|candidate| *candidate != asset_id);
        if bucket.is_empty() {
            registry.source_buckets.remove(&entry.source_hash);
        }
    }
    Some(entry)
}

fn evict_image_entries_under_pressure(registry: &mut ImageRegistry) {
    let mut estimated_bytes = registry
        .entries
        .values()
        .map(ImageEntry::estimated_bytes)
        .sum::<usize>();
    if registry.entries.len() <= IMAGE_CACHE_MAX_ENTRIES
        && estimated_bytes <= IMAGE_CACHE_PRESSURE_BYTES
    {
        return;
    }

    let mut candidates = registry
        .entries
        .iter()
        .filter_map(|(asset_id, entry)| {
            (entry.ref_count == 0).then_some((
                *asset_id,
                entry.last_access_tick,
                entry.estimated_bytes(),
            ))
        })
        .collect::<Vec<_>>();
    candidates.sort_unstable_by_key(|(_, tick, _)| *tick);

    for (asset_id, _, bytes) in candidates {
        if registry.entries.len() <= IMAGE_CACHE_EVICT_TO_ENTRIES
            && estimated_bytes <= IMAGE_CACHE_EVICT_TO_BYTES
        {
            break;
        }
        if remove_registry_entry(registry, asset_id).is_some() {
            estimated_bytes = estimated_bytes.saturating_sub(bytes);
        }
    }
}

/// RAII handle for a cached image asset. Holds a ref on the entry for its
/// lifetime; dropping the handle decrements the ref count so the entry can be
/// evicted under memory pressure.
#[derive(Debug)]
pub struct ImageHandle {
    asset_id: ImageAssetId,
}

impl ImageHandle {
    pub(crate) fn asset_id(&self) -> ImageAssetId {
        self.asset_id
    }
}

impl Drop for ImageHandle {
    fn drop(&mut self) {
        release_image_entry(self.asset_id);
    }
}

fn image_registry() -> &'static Mutex<ImageRegistry> {
    static REGISTRY: OnceLock<Mutex<ImageRegistry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(ImageRegistry::default()))
}

fn next_generation() -> u64 {
    static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);
    NEXT_GENERATION
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
            current.checked_add(1)
        })
        .expect("image generation ID space exhausted")
}

fn next_asset_id() -> ImageAssetId {
    static NEXT_ASSET_ID: AtomicU64 = AtomicU64::new(1);
    let raw = NEXT_ASSET_ID
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
            current.checked_add(1)
        })
        .expect("image asset ID space exhausted");
    ImageAssetId::new(raw).expect("image asset ID allocator emitted zero")
}

fn next_access_tick() -> u64 {
    static ACCESS_TICK: AtomicU64 = AtomicU64::new(1);
    ACCESS_TICK.fetch_add(1, Ordering::Relaxed)
}

fn rgba_key(width: u32, height: u32, pixels: &Arc<[u8]>) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    width.hash(&mut hasher);
    height.hash(&mut hasher);
    Arc::as_ptr(pixels).hash(&mut hasher);
    pixels.len().hash(&mut hasher);
    hasher.finish()
}

fn find_source_asset_id(
    registry: &ImageRegistry,
    source_hash: u64,
    identity: &ImageSourceIdentity,
) -> Option<ImageAssetId> {
    registry
        .source_buckets
        .get(&source_hash)?
        .iter()
        .copied()
        .find(|asset_id| {
            registry
                .entries
                .get(asset_id)
                .is_some_and(|entry| entry.source_identity.exactly_matches(identity))
        })
}

fn insert_source_entry(
    registry: &mut ImageRegistry,
    source_hash: u64,
    source_identity: ImageSourceIdentity,
    state: ImageState,
    tick: u64,
) -> ImageAssetId {
    let asset_id = next_asset_id();
    registry.entries.insert(
        asset_id,
        ImageEntry {
            readers: Default::default(),
            asset_id,
            source_hash,
            source_identity,
            state,
            ref_count: 1,
            last_access_tick: tick,
            #[cfg(test)]
            test_state_overridden: false,
        },
    );
    registry
        .source_buckets
        .entry(source_hash)
        .or_default()
        .push(asset_id);
    asset_id
}

fn acquire_source_entry(
    registry: &mut ImageRegistry,
    source_hash: u64,
    source_identity: ImageSourceIdentity,
    initial_state: impl FnOnce() -> ImageState,
    tick: u64,
) -> (ImageAssetId, bool) {
    if let Some(asset_id) = find_source_asset_id(registry, source_hash, &source_identity) {
        let entry = registry
            .entries
            .get_mut(&asset_id)
            .expect("source index must reference a live image entry");
        entry.ref_count += 1;
        entry.last_access_tick = tick;
        (asset_id, false)
    } else {
        (
            insert_source_entry(
                registry,
                source_hash,
                source_identity,
                initial_state(),
                tick,
            ),
            true,
        )
    }
}

struct Pixels {
    width: u32,
    height: u32,
    pixels: Arc<[u8]>,
    format: PixelFormat,
}

#[cfg(feature = "image-codecs")]
fn decode(source: &AssetPath, bytes: Vec<u8>) -> image::ImageResult<Pixels> {
    use crate::platform::image_decode::{KeptColors, decode};
    let image = decode(&bytes, Some(source.path()), KeptColors::All)?;
    Ok(Pixels {
        width: image.width,
        height: image.height,
        pixels: image.pixels.into(),
        format: image.format,
    })
}

#[cfg(not(feature = "image-codecs"))]
fn decode(_: &AssetPath, _: Vec<u8>) -> Result<Pixels, &'static str> {
    Err("rfgui was built without its `image-codecs` feature")
}

fn finish_image(asset_id: ImageAssetId, source: &AssetPath, bytes: Result<Vec<u8>, Arc<str>>) {
    let state = match bytes.and_then(|bytes| {
        decode(source, bytes).map_err(|err| {
            Arc::<str>::from(format!(
                "Failed to decode image {}: {err}",
                source.path().display()
            ))
        })
    }) {
        Ok(image) => ImageState::Ready {
            width: image.width,
            height: image.height,
            peak: peak(&image.pixels, image.format),
            pixels: image.pixels,
            format: image.format,
            generation: next_generation(),
        },
        Err(message) => ImageState::Error { message },
    };
    let mut registry = image_registry().lock().unwrap();
    let Some(entry) = registry.entries.get_mut(&asset_id) else {
        return;
    };
    #[cfg(test)]
    if entry.test_state_overridden {
        return;
    }
    entry.state = state;
    let readers = std::mem::take(&mut entry.readers);
    evict_image_entries_under_pressure(&mut registry);
    drop(registry);
    readers.notify();
}

pub fn acquire_image_resource(source: &ImageSource) -> ImageHandle {
    match source {
        ImageSource::Path(path) => {
            let loader = crate::ui::current_asset_loader();
            let path_key = loader.key(path);
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            path_key.hash(&mut hasher);
            let (asset_id, inserted) = acquire_source_entry(
                &mut image_registry().lock().unwrap(),
                hasher.finish(),
                ImageSourceIdentity::Path(path_key.clone()),
                || ImageState::Loading,
                next_access_tick(),
            );
            if inserted {
                loader.request(path_key.clone(), move |bytes| {
                    finish_image(asset_id, &path_key, bytes)
                });
            }
            ImageHandle { asset_id }
        }
        ImageSource::Rgba {
            width,
            height,
            pixels,
        } => acquire_pixels(*width, *height, pixels, PixelFormat::Srgb),
        ImageSource::Pixels {
            width,
            height,
            pixels,
            format,
        } => acquire_pixels(*width, *height, pixels, *format),
    }
}

/// How many times as bright as white the brightest part is, or `None` if sRGB
/// has all the colors.
fn peak(pixels: &[u8], format: PixelFormat) -> Option<f32> {
    match format {
        PixelFormat::Srgb => return None,
        PixelFormat::DisplayP3 => return Some(1.0),
        PixelFormat::LinearSrgbF16 => {}
    }
    let read = |[low, high]: [u8; 2]| f16::from_le_bytes([low, high]);
    // Without its sign, a larger float is a larger integer. Most pictures end
    // here, after no more than comparing integers.
    let one = f16::ONE.to_bits();
    let parts = pixels.as_chunks::<8>().0;
    let is_within = parts.iter().fold(true, |is_within, pixel| {
        let [r, g, b, _] = [0, 2, 4, 6].map(|at| u16::from_le_bytes([pixel[at], pixel[at + 1]]));
        is_within & (r <= one) & (g <= one) & (b <= one)
    });
    if is_within {
        return None;
    }
    let (mut peak, mut exceeds) = (1.0_f32, false);
    for pixel in parts {
        let [r, g, b, a] = [0, 2, 4, 6].map(|at| read([pixel[at], pixel[at + 1]]).to_f32());
        exceeds |= exceeds_srgb([r, g, b, a]);
        peak = peak.max(brightness([r, g, b]));
    }
    exceeds.then_some(peak)
}

fn acquire_pixels(width: u32, height: u32, pixels: &Arc<[u8]>, format: PixelFormat) -> ImageHandle {
    let source_hash = rgba_key(width, height, pixels);
    let source_identity = ImageSourceIdentity::InlineRgba {
        width,
        height,
        pixels: pixels.clone(),
        format,
    };
    let tick = next_access_tick();
    let mut registry = image_registry().lock().unwrap();
    let (asset_id, _) = acquire_source_entry(
        &mut registry,
        source_hash,
        source_identity,
        || ImageState::Ready {
            // Preserve the public dimensions exactly. Zero extent
            // is malformed input and must fail PreparedImage upload
            // validation rather than becoming a synthetic 1x1.
            width,
            height,
            pixels: pixels.clone(),
            format,
            peak: peak(pixels, format),
            generation: next_generation(),
        },
        tick,
    );
    evict_image_entries_under_pressure(&mut registry);
    ImageHandle { asset_id }
}

fn release_image_entry(asset_id: ImageAssetId) {
    let tick = next_access_tick();
    let mut registry = image_registry().lock().unwrap();
    release_source_entry(&mut registry, asset_id, tick);
    evict_image_entries_under_pressure(&mut registry);
}

fn release_source_entry(registry: &mut ImageRegistry, asset_id: ImageAssetId, tick: u64) {
    let Some(entry) = registry.entries.get_mut(&asset_id) else {
        return;
    };
    if entry.ref_count > 0 {
        entry.ref_count -= 1;
    }
    entry.last_access_tick = tick;
}

pub fn snapshot_image(asset_id: ImageAssetId) -> Option<ImageSnapshot> {
    let mut registry = image_registry().lock().unwrap();
    let entry = registry.entries.get_mut(&asset_id)?;
    entry.last_access_tick = next_access_tick();
    match &entry.state {
        ImageState::Loading => {
            entry.readers.subscribe();
            Some(ImageSnapshot::Loading)
        }
        ImageState::Ready {
            width,
            height,
            pixels,
            format,
            peak,
            generation,
            ..
        } => Some(ImageSnapshot::Ready(ReadyImage {
            sampled_texture_id: SampledTextureId::Image(entry.asset_id),
            width: *width,
            height: *height,
            pixels: pixels.clone(),
            format: *format,
            peak: *peak,
            generation: *generation,
        })),
        ImageState::Error { message } => Some(ImageSnapshot::Error(message.clone())),
    }
}

#[cfg(test)]
pub(crate) fn replace_ready_image_for_test(
    asset_id: ImageAssetId,
    width: u32,
    height: u32,
    pixels: Arc<[u8]>,
) -> u64 {
    let generation = next_generation();
    let mut registry = image_registry().lock().unwrap();
    let entry = registry
        .entries
        .get_mut(&asset_id)
        .expect("test image entry must exist");
    entry.state = ImageState::Ready {
        width,
        height,
        pixels,
        format: PixelFormat::Srgb,
        peak: None,
        generation,
    };
    entry.test_state_overridden = true;
    generation
}

#[cfg(test)]
pub(crate) fn set_image_loading_for_test(asset_id: ImageAssetId) {
    let mut registry = image_registry().lock().unwrap();
    let entry = registry
        .entries
        .get_mut(&asset_id)
        .expect("test image entry must exist");
    entry.state = ImageState::Loading;
    entry.test_state_overridden = true;
}

#[cfg(test)]
pub(crate) fn set_image_error_for_test(asset_id: ImageAssetId, message: &'static str) {
    let mut registry = image_registry().lock().unwrap();
    let entry = registry
        .entries
        .get_mut(&asset_id)
        .expect("test image entry must exist");
    entry.state = ImageState::Error {
        message: Arc::from(message),
    };
    entry.test_state_overridden = true;
}

#[cfg(test)]
pub(crate) fn remove_image_entry_for_test(asset_id: ImageAssetId) {
    let mut registry = image_registry().lock().unwrap();
    let ref_count = registry
        .entries
        .get(&asset_id)
        .expect("test image entry must exist")
        .ref_count;
    assert_eq!(
        ref_count, 0,
        "test registry eviction requires every ImageHandle to be dropped"
    );
    remove_registry_entry(&mut registry, asset_id).expect("test image entry removed");
}

#[cfg(test)]
mod tests;
