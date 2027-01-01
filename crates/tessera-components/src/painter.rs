//! Unified painter content for vector and raster imagery.
//!
//! ## Usage
//!
//! Pass one painter value into image-like and icon-like components.
use std::{cell::RefCell, io, num::NonZeroUsize, sync::Arc};

use lru::LruCache;
use tessera_ui::{Asset, LoadState, Resource, Source, asset::Bytes, runtime_resource};

use crate::{
    image::{ImageData, decode_raster},
    image_vector::{ImageVectorData, decode_vector},
};

const MAX_CACHED_PAINTERS: usize = 128;
const MAX_CACHED_PAINTER_BYTES: usize = 32 * 1024 * 1024;

struct CachedPainterEntry {
    decoded: Decoded,
    bytes: usize,
}

struct DecodedPainterCache {
    entries: LruCache<Source, CachedPainterEntry>,
    bytes: usize,
}

impl Default for DecodedPainterCache {
    fn default() -> Self {
        Self {
            entries: LruCache::new(
                NonZeroUsize::new(MAX_CACHED_PAINTERS).expect("nonzero painter cache capacity"),
            ),
            bytes: 0,
        }
    }
}

impl DecodedPainterCache {
    fn get(&mut self, source: &Source) -> Option<Painter> {
        let entry = self.entries.get(source)?;
        Some(entry.decoded.clone().into_painter())
    }

    fn insert(&mut self, source: Source, decoded: Decoded) {
        let bytes = decoded.estimated_bytes();
        if bytes > MAX_CACHED_PAINTER_BYTES {
            return;
        }
        if let Some(old) = self.entries.pop(&source) {
            self.bytes -= old.bytes;
        }
        while self.bytes + bytes > MAX_CACHED_PAINTER_BYTES
            || self.entries.len() == self.entries.cap().get()
        {
            let Some((_, oldest)) = self.entries.pop_lru() else {
                break;
            };
            self.bytes -= oldest.bytes;
        }
        self.bytes += bytes;
        self.entries
            .put(source, CachedPainterEntry { decoded, bytes });
    }
}

/// Shared visual content that can be rendered by image-like components.
///
/// Encoded SVG or raster sources are decoded off the UI thread and show
/// nothing until they are ready.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Painter {
    /// Content decoded from a source.
    Source(PainterSource),
    /// Vector content backed by decoded vector geometry.
    Vector(ImageVectorData),
    /// Raster content backed by decoded image pixels.
    Raster(ImageData),
}

/// A painter source that is decoded on demand.
#[derive(Debug, Clone)]
pub struct PainterSource {
    source: Source,
    resource: Resource<Decoded>,
}

impl PartialEq for PainterSource {
    fn eq(&self, other: &Self) -> bool {
        self.resource == other.resource
    }
}

impl Eq for PainterSource {}

#[derive(Clone)]
enum Decoded {
    Vector(ImageVectorData),
    Raster(ImageData),
}

impl Decoded {
    fn into_painter(self) -> Painter {
        match self {
            Self::Vector(data) => Painter::Vector(data),
            Self::Raster(data) => Painter::Raster(data),
        }
    }

    fn estimated_bytes(&self) -> usize {
        match self {
            Self::Raster(data) => data.data.len(),
            Self::Vector(data) => {
                data.vertices.len()
                    * std::mem::size_of::<crate::pipelines::image_vector::command::ImageVectorVertex>(
                    )
                    + data.indices.len() * std::mem::size_of::<u32>()
            }
        }
    }
}

impl From<ImageVectorData> for Painter {
    fn from(data: ImageVectorData) -> Self {
        Self::Vector(data)
    }
}

impl From<ImageData> for Painter {
    fn from(data: ImageData) -> Self {
        Self::Raster(data)
    }
}

fn painter_from_source(source: Source) -> Painter {
    let cache = runtime_resource::<RefCell<DecodedPainterCache>>();
    if let Some(painter) = cache.borrow_mut().get(&source) {
        return painter;
    }
    let resource = Resource::load(source.clone(), decode);
    Painter::Source(PainterSource { source, resource })
}

macro_rules! painter_from_source {
    ($($ty:ty),* $(,)?) => {$(
        impl From<$ty> for Painter {
            fn from(source: $ty) -> Self {
                painter_from_source(Source::from(source))
            }
        }
    )*};
}

painter_from_source!(Source, Asset, &[u8], Vec<u8>, Arc<[u8]>);

impl Painter {
    pub(crate) fn resolve(self) -> Option<Self> {
        match self {
            Self::Source(PainterSource { source, resource }) => match resource.get() {
                LoadState::Ready(decoded) => {
                    runtime_resource::<RefCell<DecodedPainterCache>>()
                        .borrow_mut()
                        .insert(source, decoded.clone());
                    Some(decoded.into_painter())
                }
                LoadState::Loading | LoadState::Failed(_) => None,
            },
            painter => Some(painter),
        }
    }
}

fn is_raster_magic(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || bytes.starts_with(b"GIF8")
        || bytes.starts_with(b"BM")
        || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
}

fn decode(bytes: Bytes) -> io::Result<Decoded> {
    if is_raster_magic(&bytes) {
        return decode_raster(&bytes)
            .map(Decoded::Raster)
            .map_err(|raster| io::Error::other(format!("invalid raster image ({raster})")));
    }
    decode_vector(&bytes)
        .map(Decoded::Vector)
        .or_else(|vector| {
            decode_raster(&bytes)
                .map(Decoded::Raster)
                .map_err(|raster| {
                    io::Error::other(format!("not SVG ({vector}) or raster ({raster})"))
                })
        })
}
