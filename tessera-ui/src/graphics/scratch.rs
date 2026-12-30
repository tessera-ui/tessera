use std::{ops::Deref, sync::Arc};

use parking_lot::Mutex;
use smallvec::SmallVec;

/// How a scratch texture's size relates to the requested size.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScratchFit {
    /// The texture has exactly the requested size, for attachments that must
    /// match another target.
    Exact,
    /// The texture may be larger, so nearby sizes share pooled textures.
    /// Address it through its actual size.
    Approx,
}

/// Describes a pooled texture requested with
/// [`GraphicsDevice::scratch_texture`](crate::render::GraphicsDevice::scratch_texture).
#[derive(Clone, Copy, Debug)]
pub struct ScratchTextureDescriptor {
    /// Minimum width in texels.
    pub width: u32,
    /// Minimum height in texels.
    pub height: u32,
    /// Texture format.
    pub format: wgpu::TextureFormat,
    /// Required usages.
    pub usage: wgpu::TextureUsages,
    /// MSAA sample count.
    pub sample_count: u32,
    /// Number of mip levels. Values below 1 are treated as 1.
    pub mip_level_count: u32,
    /// Size rounding.
    pub fit: ScratchFit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Key {
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
    sample_count: u32,
    mip_level_count: u32,
}

impl Key {
    fn bytes(self) -> u64 {
        let (bw, bh) = self.format.block_dimensions();
        let copy_size = u64::from(self.format.block_copy_size(None).unwrap_or(8));
        let samples = u64::from(self.sample_count);
        let mut total = 0u64;
        for level in 0..self.mip_level_count {
            let w = (self.width >> level).max(1);
            let h = (self.height >> level).max(1);
            total += u64::from(w.div_ceil(bw)) * u64::from(h.div_ceil(bh)) * copy_size * samples;
        }
        total
    }
}

#[derive(Debug)]
struct Entry {
    key: Key,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    // Per-mip views created only when `mip_level_count > 1`.
    mip_views: SmallVec<[wgpu::TextureView; 6]>,
    last_used: u64,
}

#[derive(Debug, Default)]
pub(crate) struct ScratchPool {
    free: Vec<Entry>,
    frame: u64,
}

// Pooled textures unused for this many frames are released.
const RETAINED_FRAMES: u64 = 60;
const CACHE_BYTES: u64 = 64 << 20;

impl ScratchPool {
    pub(crate) fn begin_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        let frame = self.frame;
        self.free
            .retain(|entry| frame.wrapping_sub(entry.last_used) <= RETAINED_FRAMES);
    }

    fn trim(&mut self, budget: u64) {
        let mut bytes: u64 = self.free.iter().map(|entry| entry.key.bytes()).sum();
        while bytes > budget {
            let oldest = self
                .free
                .iter()
                .enumerate()
                .max_by_key(|(_, entry)| self.frame.wrapping_sub(entry.last_used))
                .map(|(index, _)| index)
                .expect("nonempty scratch cache exceeds budget");
            bytes -= self.free.swap_remove(oldest).key.bytes();
        }
    }
}

/// Rounds a dimension up so nearby sizes share pooled textures: small sizes
/// round to 16, sizes up to 1024 to the next power of two, and larger sizes to
/// the next half step between powers of two.
fn approx_dimension(value: u32) -> u32 {
    const MIN: u32 = 16;
    const POW2_LIMIT: u32 = 1024;
    if value <= MIN {
        return MIN;
    }
    let ceil = value.checked_next_power_of_two().unwrap_or(value);
    if value <= POW2_LIMIT || value == ceil {
        return ceil;
    }
    let mid = (ceil >> 1) + (ceil >> 2);
    if value <= mid { mid } else { ceil }
}

/// A pooled texture. Work recorded after it is dropped may reuse it, so keep
/// it until all work that uses its contents is recorded.
///
/// Returned textures share a 64 MiB idle-cache budget. Active leases are never
/// evicted; oversized textures are released rather than cached when dropped.
pub struct ScratchTexture {
    entry: Option<Entry>,
    pool: Arc<Mutex<ScratchPool>>,
}

impl ScratchTexture {
    /// Returns the underlying texture.
    pub fn texture(&self) -> &wgpu::Texture {
        &self.entry().texture
    }

    /// Returns the actual size, which may exceed the requested size.
    pub fn size(&self) -> (u32, u32) {
        let key = self.entry().key;
        (key.width, key.height)
    }

    /// Returns a single-mip view for `level`.
    pub fn mip_view(&self, level: u32) -> &wgpu::TextureView {
        let entry = self.entry();
        if entry.mip_views.is_empty() {
            assert_eq!(level, 0, "single-mip scratch texture only has level 0");
            &entry.view
        } else {
            &entry.mip_views[level as usize]
        }
    }

    fn entry(&self) -> &Entry {
        self.entry.as_ref().expect("scratch texture is leased")
    }
}

impl Deref for ScratchTexture {
    type Target = wgpu::TextureView;

    fn deref(&self) -> &Self::Target {
        &self.entry().view
    }
}

impl Drop for ScratchTexture {
    fn drop(&mut self) {
        if let Some(mut entry) = self.entry.take() {
            let mut pool = self.pool.lock();
            entry.last_used = pool.frame;
            pool.free.push(entry);
            pool.trim(CACHE_BYTES);
        }
    }
}

impl crate::render::GraphicsDevice {
    /// Leases a pooled texture for work recorded in the current frame.
    pub fn scratch_texture(&self, descriptor: ScratchTextureDescriptor) -> ScratchTexture {
        let limit = self.device.limits().max_texture_dimension_2d;
        assert!(
            descriptor.width <= limit && descriptor.height <= limit,
            "scratch texture exceeds the device dimension limit"
        );
        let (width, height) = match descriptor.fit {
            ScratchFit::Exact => (descriptor.width.max(1), descriptor.height.max(1)),
            ScratchFit::Approx => (
                approx_dimension(descriptor.width).min(limit),
                approx_dimension(descriptor.height).min(limit),
            ),
        };
        let mip_level_count = descriptor.mip_level_count.max(1);
        let key = Key {
            width,
            height,
            format: descriptor.format,
            usage: descriptor.usage,
            sample_count: descriptor.sample_count,
            mip_level_count,
        };
        let reused = {
            let mut pool = self.scratch.lock();
            pool.free
                .iter()
                .position(|entry| entry.key == key)
                .map(|index| pool.free.swap_remove(index))
        };
        let entry = reused.unwrap_or_else(|| {
            let texture = self.create_texture(
                "scratch_textures",
                &wgpu::TextureDescriptor {
                    label: Some("Scratch Texture"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: key.mip_level_count,
                    sample_count: key.sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format: key.format,
                    usage: key.usage,
                    view_formats: &[],
                },
            );
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let mip_views = if key.mip_level_count > 1 {
                (0..key.mip_level_count)
                    .map(|level| {
                        texture.create_view(&wgpu::TextureViewDescriptor {
                            base_mip_level: level,
                            mip_level_count: Some(1),
                            ..Default::default()
                        })
                    })
                    .collect()
            } else {
                SmallVec::new()
            };
            Entry {
                key,
                texture,
                view,
                mip_views,
                last_used: 0,
            }
        });
        ScratchTexture {
            entry: Some(entry),
            pool: Arc::clone(&self.scratch),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::approx_dimension;

    #[test]
    fn approximate_sizes_share_buckets_without_wasting_large_targets() {
        assert_eq!(approx_dimension(1), 16);
        assert_eq!(approx_dimension(17), 32);
        assert_eq!(approx_dimension(1000), 1024);
        assert_eq!(approx_dimension(1025), 1536);
        assert_eq!(approx_dimension(1536), 1536);
        assert_eq!(approx_dimension(1537), 2048);
        assert_eq!(approx_dimension(2048), 2048);
    }

    #[cfg(all(feature = "headless", not(target_family = "wasm")))]
    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn leases_reuse_buckets_without_aliasing_and_budget_evicts_only_idle_textures() {
        use super::*;

        let session = crate::RuntimeSession::new();
        let _scope = session.enter();
        let core = pollster::block_on(crate::renderer::core::RenderCore::new_offscreen(
            winit::dpi::PhysicalSize::new(1, 1),
            wgpu::TextureFormat::Rgba8Unorm,
            1,
            crate::renderer::DEFAULT_MAX_NON_SAMPLER_BINDINGS,
        ));
        let graphics = core.resources().graphics;
        let descriptor = ScratchTextureDescriptor {
            width: 17,
            height: 17,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            sample_count: 1,
            mip_level_count: 1,
            fit: ScratchFit::Approx,
        };
        let first = graphics.scratch_texture(descriptor);
        let identity = first.texture().clone();
        let active = graphics.scratch_texture(descriptor);
        assert_ne!(identity, *active.texture(), "active leases cannot alias");
        assert_eq!(first.size(), (32, 32));
        drop(first);
        let reused = graphics.scratch_texture(ScratchTextureDescriptor {
            width: 18,
            ..descriptor
        });
        assert_eq!(identity, *reused.texture(), "nearby sizes share a bucket");
        drop(reused);
        graphics.scratch.lock().trim(0);
        let replacement = graphics.scratch_texture(descriptor);
        assert_ne!(
            identity,
            *replacement.texture(),
            "trim evicts idle textures"
        );
        assert_ne!(
            active.texture(),
            replacement.texture(),
            "trim cannot evict an active lease"
        );
        let allocation = graphics.diagnostics();
        drop(replacement);
        for _ in 0..=RETAINED_FRAMES {
            graphics.begin_frame();
        }
        let _expired = graphics.scratch_texture(descriptor);
        assert_eq!(
            graphics
                .diagnostics()
                .since(&allocation)
                .group("scratch_textures")
                .texture_allocations,
            1,
            "unused buckets expire without requiring another allocation first"
        );
    }
}
