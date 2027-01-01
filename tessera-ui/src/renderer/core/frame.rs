use std::any::TypeId;

use smallvec::SmallVec;
use tracing::{debug, error, warn};

use crate::{
    LocalToWindow, Px, PxPosition, PxRect, PxSize,
    render::{
        DrawBlendSpace, DrawCommand, SampleRegion, ScratchFit, ScratchTexture,
        ScratchTextureDescriptor,
        compute::{ErasedComputeBatchItem, ErasedDispatchContext},
        drawer::{ErasedDrawContext, ErasedDrawPreparationContext},
    },
    render_graph::{DrawGeometry, RenderGraph},
    render_pass::{ClipOps, ComputePlanItem, DrawOrClip, RenderPassGraph, RenderPassRef},
    time::Instant,
};

use super::*;

struct FilteredScene {
    texture: ScratchTexture,
    rect: PxRect,
}

struct RenderPassParams<'a, 'commands> {
    msaa_view: Option<&'a wgpu::TextureView>,
    resolve_msaa: bool,
    stencil_view: &'a wgpu::TextureView,
    clipper: &'a mut super::clip::ShapeClipper,
    clear_target: bool,
    damage: PxRect,
    encoder: &'a mut wgpu::CommandEncoder,
    write_target: &'a wgpu::TextureView,
    commands_in_pass: &'a [DrawOrClip<'commands>],
    scene: Option<(&'a wgpu::TextureView, Option<&'a wgpu::TextureView>, PxRect)>,
    blend_space: DrawBlendSpace,
    drawer: &'a mut Drawer,
    graphics: &'a crate::render::GraphicsDevice,
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    config: &'a wgpu::SurfaceConfiguration,
    target_size: PxSize,
    clip_stack: &'a mut SmallVec<[PxRect; 16]>,
}

struct BlitParams<'a> {
    encoder: &'a mut wgpu::CommandEncoder,
    graphics: &'a crate::render::GraphicsDevice,
    source: &'a wgpu::TextureView,
    target: &'a wgpu::TextureView,
    bind_group_layout: &'a wgpu::BindGroupLayout,
    sampler: &'a wgpu::Sampler,
    pipeline: &'a wgpu::RenderPipeline,
    /// Source position of the target's first texel.
    source_origin: PxPosition,
}

enum SurfaceOutput<'a> {
    Acquired {
        view: &'a wgpu::TextureView,
        direct_texture: Option<&'a wgpu::Texture>,
        acquire: std::time::Duration,
    },
    Deferred {
        transactional: bool,
    },
}

struct RenderCoreFrameState<'a> {
    graphics: &'a crate::render::GraphicsDevice,
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    config: &'a wgpu::SurfaceConfiguration,
    targets: &'a FrameTargets,
    pipelines: &'a mut RenderPipelines,
    blit: &'a BlitState,
}

impl RenderCoreFrameState<'_> {
    fn target_size(&self) -> PxSize {
        PxSize::new(Px(self.config.width as i32), Px(self.config.height as i32))
    }
}

struct SubmitContext<'a> {
    graphics: &'a crate::render::GraphicsDevice,
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    config: &'a wgpu::SurfaceConfiguration,
}

struct SubmitBatchParams<'a, 'b> {
    drawer: &'a mut Drawer,
    resources: SubmitContext<'a>,
    scene: (&'a wgpu::TextureView, PxRect),
    target_size: PxSize,
    clip_stack: &'b [PxRect],
    current_batch_draw_rect: &'a mut Option<PxRect>,
    damage: PxRect,
    blend_space: DrawBlendSpace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RenderSurfaceOutcome {
    Presented,
    Retry,
    Occluded,
    Dropped,
}

impl RenderCore {
    #[cfg(all(feature = "headless", not(target_family = "wasm")))]
    pub(crate) fn invalidate_previous_graph(&mut self) {
        self.previous_graph = None;
    }

    fn acquire_surface_frame(
        &mut self,
        transactional: bool,
    ) -> Result<(wgpu::SurfaceTexture, bool, std::time::Duration), RenderSurfaceOutcome> {
        let acquire_start = Instant::now();
        let surface = self
            .surface
            .as_ref()
            .expect("surface presence checked above");
        #[cfg(target_os = "ios")]
        if self.ios_platform_views.is_some() {
            // WGPU reads this flag when acquiring a drawable, not when presenting it.
            // SAFETY: The live surface owns the layer; changing its presentation flag
            // on the UIKit thread does not change WGPU's configuration or ownership.
            let metal = unsafe { surface.as_hal::<wgpu::hal::api::Metal>() }
                .expect("UIKit platform views require a Metal surface");
            let layer = metal.render_layer().lock();
            if layer.presentsWithTransaction() != transactional {
                layer.setPresentsWithTransaction(transactional);
            }
        }
        #[cfg(target_os = "macos")]
        if self.macos_platform_views.is_some() {
            let metal = unsafe { surface.as_hal::<wgpu::hal::api::Metal>() }
                .expect("AppKit platform views require a Metal surface");
            let layer = metal.render_layer().lock();
            if layer.presentsWithTransaction() != transactional {
                layer.setPresentsWithTransaction(transactional);
            }
        }
        #[cfg(not(any(target_os = "ios", target_os = "macos")))]
        let _ = transactional;
        let (frame, reconfigure_after_present) = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => (frame, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                debug!("Surface suboptimal, rendering frame before reconfiguring...");
                (frame, true)
            }
            wgpu::CurrentSurfaceTexture::Timeout => {
                warn!("Surface timeout. Frame will be dropped.");
                return Err(RenderSurfaceOutcome::Retry);
            }
            wgpu::CurrentSurfaceTexture::Occluded => {
                warn!("Surface occluded. Frame will be dropped.");
                return Err(RenderSurfaceOutcome::Occluded);
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                debug!("Surface outdated, reconfiguring...");
                self.resize_surface();
                return Err(RenderSurfaceOutcome::Retry);
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                warn!("Surface lost, recreating surface...");
                self.recreate_surface();
                return Err(RenderSurfaceOutcome::Retry);
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                error!("Surface validation error. Frame will be dropped.");
                return Err(RenderSurfaceOutcome::Dropped);
            }
        };
        Ok((frame, reconfigure_after_present, acquire_start.elapsed()))
    }

    pub(crate) fn render(
        &mut self,
        graph: RenderGraph,
        #[cfg(feature = "debug-dirty-overlay")] dirty_overlay_rects: &[PxRect],
    ) -> RenderSurfaceOutcome {
        if self.surface.is_none() {
            let output_view = self.offscreen_copy().clone();
            self.render_into_view(
                graph,
                &output_view,
                None,
                #[cfg(feature = "debug-dirty-overlay")]
                dirty_overlay_rects,
                std::time::Duration::ZERO,
            );
            return RenderSurfaceOutcome::Presented;
        }

        #[cfg(all(
            any(
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ),
            not(feature = "debug-dirty-overlay")
        ))]
        {
            #[cfg(target_os = "android")]
            let composition_active = self
                .android_platform_view_host
                .as_ref()
                .is_some_and(|host| host.has_composition());
            #[cfg(target_os = "ios")]
            let composition_active = self.ios_composition_active;
            #[cfg(target_os = "macos")]
            let composition_active = self.macos_composition_active;
            #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "macos")))]
            let composition_active = false;
            if !self.size_changed
                && !graph.has_platform_views()
                && !composition_active
                && let Some(damage) = graph.damage_since(self.previous_graph.as_ref())
                && (damage.width <= Px::ZERO || damage.height <= Px::ZERO)
            {
                self.frame_index = self.frame_index.wrapping_add(1);
                self.previous_graph = Some(graph);
                self.last_render_breakdown = Some(RenderTimingBreakdown::default());
                return RenderSurfaceOutcome::Presented;
            }
        }

        self.last_render_breakdown = None;
        #[cfg(target_os = "android")]
        let android_host = self
            .android_platform_view_host
            .clone()
            .filter(|host| graph.has_platform_views() || host.has_composition());
        #[cfg(target_os = "android")]
        let android_slot = if let (Some(host), Some(window)) = (&android_host, &self.window) {
            let Some(slot) = host.next_slice_slot(window) else {
                return RenderSurfaceOutcome::Retry;
            };
            slot
        } else {
            0
        };
        #[cfg(target_os = "android")]
        if let Some(host) = android_host.as_ref() {
            self.render_android_transaction(
                host,
                android_slot,
                graph,
                #[cfg(feature = "debug-dirty-overlay")]
                dirty_overlay_rects,
            );
            return RenderSurfaceOutcome::Presented;
        }
        #[cfg(target_os = "ios")]
        let ios_host = self
            .ios_platform_views
            .clone()
            .filter(|_| graph.has_platform_views() || self.ios_composition_active);
        #[cfg(target_os = "macos")]
        let macos_host = self
            .macos_platform_views
            .clone()
            .filter(|_| graph.has_platform_views() || self.macos_composition_active);
        #[cfg(target_os = "windows")]
        let windows_host = self
            .windows_platform_views
            .clone()
            .filter(|_| graph.has_platform_views() || self.windows_composition_active);
        #[cfg(target_os = "linux")]
        let linux_host = self
            .linux_platform_views
            .clone()
            .filter(|_| graph.has_platform_views() || self.linux_composition_active);
        #[cfg(target_family = "wasm")]
        let web_host = self
            .web_platform_views
            .clone()
            .filter(|_| graph.has_platform_views() || self.web_composition_active);
        #[cfg(target_os = "ios")]
        let has_platform_host = ios_host.is_some();
        #[cfg(target_os = "macos")]
        let has_platform_host = macos_host.is_some();
        #[cfg(target_os = "windows")]
        let has_platform_host = windows_host.is_some();
        #[cfg(target_os = "linux")]
        let has_platform_host = linux_host.is_some();
        #[cfg(target_family = "wasm")]
        let has_platform_host = web_host.is_some();
        #[cfg(not(any(
            target_os = "ios",
            target_os = "macos",
            target_os = "windows",
            target_os = "linux",
            target_family = "wasm"
        )))]
        let has_platform_host = false;

        if !has_platform_host && !cfg!(target_family = "wasm") {
            // Defer swapchain acquisition for offscreen frames so drawable waits
            // do not stall pass planning, compute work, or offscreen encoding.
            let (output_frame, reconfigure_after_present) = match self.render_into_view_inner(
                graph,
                SurfaceOutput::Deferred {
                    transactional: false,
                },
                #[cfg(feature = "debug-dirty-overlay")]
                dirty_overlay_rects,
            ) {
                Ok(Some(acquired)) => acquired,
                Ok(None) => return RenderSurfaceOutcome::Presented,
                Err(outcome) => return outcome,
            };
            let present_start = Instant::now();
            self.queue.present(output_frame);
            if reconfigure_after_present {
                self.resize_surface();
            }
            if let Some(breakdown) = self.last_render_breakdown.as_mut() {
                breakdown.present = present_start.elapsed();
            }
            return RenderSurfaceOutcome::Presented;
        }

        #[cfg(any(target_os = "ios", target_os = "macos"))]
        let transactional = {
            #[cfg(target_os = "ios")]
            {
                ios_host.is_some()
            }
            #[cfg(target_os = "macos")]
            {
                macos_host.is_some()
            }
        };
        #[cfg(not(any(target_os = "ios", target_os = "macos")))]
        let transactional = false;
        let (output_frame, reconfigure_after_present, acquire) =
            match self.acquire_surface_frame(transactional) {
                Ok(acquired) => acquired,
                Err(outcome) => return outcome,
            };
        #[cfg(target_os = "ios")]
        let (graph, ios_transaction) = if let Some(host) = ios_host {
            use crate::ios::platform_views::IosCompositionTransaction;

            let main_thread =
                objc2::MainThreadMarker::new().expect("iOS rendering must run on the main thread");
            let transaction = IosCompositionTransaction::begin();
            let mut placements = Vec::new();
            let mut blockers = Vec::new();
            let mut overlays_after = Vec::new();
            let graph = if graph.has_platform_views() {
                let slices = graph.platform_view_slices();
                let overlays = slices.overlays_after();
                if slices.draws.iter().any(|slice| slice.samples_native_scene) {
                    warn!("Tessera cannot sample across a native platform-view boundary");
                    graph
                } else if let Err(error) = self.ensure_ios_slice_surfaces(overlays.len()) {
                    warn!(%error, "Failed to initialize Core Animation scene slices");
                    graph
                } else {
                    let frames: Option<Vec<_>> = self.ios_slice_surfaces[..overlays.len()]
                        .iter()
                        .map(|target| acquire_scene_slice(&target.surface))
                        .collect();
                    let Some(frames) = frames else {
                        warn!("Dropping incomplete Core Animation platform-view frame");
                        if let Some(window) = &self.window {
                            window.request_redraw();
                        }
                        return RenderSurfaceOutcome::Retry;
                    };
                    for (frame, &index) in frames.into_iter().zip(&overlays) {
                        self.present_scene_slice(frame, slices.draws[index + 1].render_graph());
                    }
                    placements = slices.views;
                    overlays_after = overlays;
                    blockers.extend_from_slice(graph.platform_input_blockers());
                    self.previous_graph = None;
                    slices.draws[0].render_graph()
                }
            } else {
                graph
            };
            let scale = self
                .window
                .as_ref()
                .map_or(1.0, |window| window.scale_factor()) as f32;
            host.borrow_mut().apply_composition(
                &placements,
                &blockers,
                &overlays_after,
                &self.ios_compositor_layers(),
                [
                    self.config.width as f32 / scale,
                    self.config.height as f32 / scale,
                ],
                main_thread,
            );
            self.ios_composition_active = !placements.is_empty();
            (graph, Some(transaction))
        } else {
            (graph, None)
        };
        #[cfg(target_os = "macos")]
        let (graph, macos_transaction) = if let Some(host) = macos_host {
            let transaction = crate::macos_platform_views::MacosCompositionTransaction::begin();
            let mut placements = Vec::new();
            let mut blockers = Vec::new();
            let mut overlays_after = Vec::new();
            let graph = if graph.has_platform_views() {
                let slices = graph.platform_view_slices();
                let overlays = slices.overlays_after();
                if slices.draws.iter().any(|slice| slice.samples_native_scene) {
                    warn!("Tessera cannot sample across a native platform-view boundary");
                    graph
                } else if let Err(error) = self.ensure_macos_slice_surfaces(overlays.len()) {
                    warn!(%error, "Failed to initialize Core Animation scene slices");
                    graph
                } else {
                    let frames: Option<Vec<_>> = self.macos_slice_surfaces[..overlays.len()]
                        .iter()
                        .map(|target| acquire_scene_slice(&target.surface))
                        .collect();
                    let Some(frames) = frames else {
                        warn!("Dropping incomplete AppKit platform-view frame");
                        if let Some(window) = &self.window {
                            window.request_redraw();
                        }
                        return RenderSurfaceOutcome::Retry;
                    };
                    for (frame, &index) in frames.into_iter().zip(&overlays) {
                        self.present_scene_slice(frame, slices.draws[index + 1].render_graph());
                    }
                    placements = slices.views;
                    blockers.extend_from_slice(graph.platform_input_blockers());
                    overlays_after = overlays;
                    self.previous_graph = None;
                    slices.draws[0].render_graph()
                }
            } else {
                graph
            };
            let main_thread = objc2::MainThreadMarker::new()
                .expect("macOS rendering must run on the main thread");
            host.borrow_mut().apply_composition(
                &placements,
                &blockers,
                &overlays_after,
                &self.macos_compositor_layers(),
                [self.config.width as f32, self.config.height as f32],
                main_thread,
            );
            self.macos_composition_active = !placements.is_empty();
            (graph, Some(transaction))
        } else {
            (graph, None)
        };
        #[cfg(target_os = "windows")]
        let graph = if let Some(host) = windows_host.as_ref() {
            let mut placements = Vec::new();
            let mut blockers = Vec::new();
            let mut overlays_after = Vec::new();
            let graph = if graph.has_platform_views() {
                let slices = graph.platform_view_slices();
                let overlays = slices.overlays_after();
                if slices.draws.iter().any(|slice| slice.samples_native_scene) {
                    warn!("Tessera cannot sample across a native platform-view boundary");
                    graph
                } else if let Err(error) = self.ensure_windows_slice_surfaces(overlays.len()) {
                    warn!(%error, "Failed to initialize DirectComposition scene slices");
                    graph
                } else {
                    let frames: Option<Vec<_>> = self.windows_slice_surfaces[..overlays.len()]
                        .iter()
                        .map(|target| acquire_scene_slice(&target.surface))
                        .collect();
                    let Some(frames) = frames else {
                        warn!("Dropping incomplete DirectComposition platform-view frame");
                        if let Some(window) = &self.window {
                            window.request_redraw();
                        }
                        return RenderSurfaceOutcome::Retry;
                    };
                    for (frame, &index) in frames.into_iter().zip(&overlays) {
                        self.present_scene_slice(frame, slices.draws[index + 1].render_graph());
                    }
                    placements = slices.views;
                    blockers.extend_from_slice(graph.platform_input_blockers());
                    overlays_after = overlays;
                    self.previous_graph = None;
                    slices.draws[0].render_graph()
                }
            } else {
                graph
            };
            if let Err(error) = host.borrow_mut().apply_composition(
                &placements,
                &blockers,
                &overlays_after,
                [self.config.width, self.config.height],
            ) {
                warn!(%error, "Failed to apply DirectComposition view order");
            }
            self.windows_composition_active = !placements.is_empty();
            graph
        } else {
            graph
        };
        #[cfg(target_os = "linux")]
        let graph = if let Some(host) = linux_host.as_ref() {
            let scale = self
                .window
                .as_ref()
                .map_or(1.0, |window| window.scale_factor());
            let mut placements = Vec::new();
            let mut blockers = Vec::new();
            let mut overlays_after = Vec::new();
            let mut overlay_input_regions = Vec::new();
            let graph = if graph.has_platform_views() {
                let slices = graph.platform_view_slices();
                let overlays = slices.overlays_after();
                if slices.draws.iter().any(|slice| slice.samples_native_scene) {
                    warn!("Tessera cannot sample across a native platform-view boundary");
                    graph
                } else if let Err(error) = self.ensure_linux_slice_surfaces(overlays.len(), scale) {
                    warn!(%error, "Failed to prepare Linux scene slices");
                    graph
                } else {
                    let frames: Option<Vec<_>> = self.linux_slice_surfaces[..overlays.len()]
                        .iter()
                        .map(|surface| acquire_scene_slice(surface))
                        .collect();
                    let Some(frames) = frames else {
                        warn!("Dropping incomplete Linux platform-view frame");
                        if let Some(window) = &self.window {
                            window.request_redraw();
                        }
                        return RenderSurfaceOutcome::Retry;
                    };
                    for (frame, &index) in frames.into_iter().zip(&overlays) {
                        self.present_scene_slice(frame, slices.draws[index + 1].render_graph());
                    }
                    placements = slices.views;
                    blockers.extend_from_slice(graph.platform_input_blockers());
                    overlays_after = overlays;
                    overlay_input_regions = overlays_after
                        .iter()
                        .map(|&index| slices.draws[index + 1].coverage_bounds())
                        .collect();
                    self.previous_graph = None;
                    slices.draws[0].render_graph()
                }
            } else {
                graph
            };
            host.borrow_mut().apply_composition(
                &placements,
                &blockers,
                &overlays_after,
                &overlay_input_regions,
                [self.config.width, self.config.height],
                scale,
            );
            self.linux_composition_active = !placements.is_empty();
            graph
        } else {
            graph
        };
        #[cfg(target_family = "wasm")]
        let graph = if let Some(host) = web_host.as_ref() {
            let scale = self
                .window
                .as_ref()
                .map_or(1.0, |window| window.scale_factor());
            let mut placements = Vec::new();
            let mut overlays_after = Vec::new();
            let graph = if graph.has_platform_views() {
                let slices = graph.platform_view_slices();
                let overlays = slices.overlays_after();
                if slices.draws.iter().any(|slice| slice.samples_native_scene) {
                    warn!("Tessera cannot sample across a DOM platform-view boundary");
                    graph
                } else if let Err(error) = self.ensure_web_slice_surfaces(overlays.len()) {
                    warn!(%error, "Failed to prepare Web scene slices");
                    graph
                } else {
                    let frames: Option<Vec<_>> = self.web_slice_surfaces[..overlays.len()]
                        .iter()
                        .map(|surface| acquire_scene_slice(surface))
                        .collect();
                    let Some(frames) = frames else {
                        warn!("Dropping incomplete Web platform-view frame");
                        return RenderSurfaceOutcome::Retry;
                    };
                    for (frame, &index) in frames.into_iter().zip(&overlays) {
                        self.present_scene_slice(frame, slices.draws[index + 1].render_graph());
                    }
                    placements = slices.views;
                    overlays_after = overlays;
                    self.previous_graph = None;
                    slices.draws[0].render_graph()
                }
            } else {
                graph
            };
            if let Err(error) = host.borrow_mut().apply_composition(
                &placements,
                &overlays_after,
                [self.config.width, self.config.height],
                scale,
            ) {
                warn!(%error, "Failed to apply Web DOM scene order");
            }
            self.web_composition_active = !placements.is_empty();
            graph
        } else {
            graph
        };
        let output_view = output_frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let allow_direct = !graph.has_platform_views();

        self.render_into_view(
            graph,
            &output_view,
            allow_direct.then_some(&output_frame.texture),
            #[cfg(feature = "debug-dirty-overlay")]
            dirty_overlay_rects,
            acquire,
        );

        let present_start = Instant::now();
        self.queue.present(output_frame);
        #[cfg(target_os = "ios")]
        drop(ios_transaction);
        #[cfg(target_os = "macos")]
        drop(macos_transaction);
        #[cfg(target_os = "windows")]
        if let Some(host) = &self.windows_platform_views
            && let Err(error) = host.borrow().commit()
        {
            warn!(%error, "Failed to commit DirectComposition frame");
        }
        if reconfigure_after_present {
            self.resize_surface();
        }
        if let Some(breakdown) = self.last_render_breakdown.as_mut() {
            breakdown.present = present_start.elapsed();
        }
        RenderSurfaceOutcome::Presented
    }

    #[cfg(target_os = "android")]
    fn render_android_transaction(
        &mut self,
        host: &crate::android::platform_views::PlatformViewHost,
        slot: usize,
        graph: RenderGraph,
        #[cfg(feature = "debug-dirty-overlay")] dirty_overlay_rects: &[PxRect],
    ) {
        let slices = graph
            .has_platform_views()
            .then(|| graph.platform_view_slices());
        let slices = slices.filter(|slices| {
            if slices.draws.iter().any(|slice| slice.samples_native_scene) {
                warn!("Tessera cannot sample across a native platform-view boundary");
                return false;
            }
            true
        });
        let overlays = slices
            .as_ref()
            .map_or_else(Vec::new, |slices| slices.overlays_after());
        let count = 1 + overlays.len();
        let acquire_start = Instant::now();
        if let Err(error) = self.ensure_android_slice_surfaces(count) {
            warn!(%error, "Failed to initialize Android scene slice surfaces");
            return;
        }
        if self.android_egl.is_some() {
            let mut graphs = overlays
                .iter()
                .map(|&index| {
                    slices.as_ref().expect("populated overlay").draws[index + 1].render_graph()
                })
                .collect::<Vec<_>>();
            graphs.push(
                slices
                    .as_ref()
                    .map_or_else(|| graph.clone(), |slices| slices.draws[0].render_graph()),
            );
            if let Err(error) = self.render_android_egl(
                slot,
                graphs,
                #[cfg(feature = "debug-dirty-overlay")]
                dirty_overlay_rects,
                acquire_start.elapsed(),
            ) {
                warn!(%error, "Failed to present Android EGL scene slices");
                return;
            }
            let (views, blockers) = slices.as_ref().map_or((&[][..], &[][..]), |slices| {
                (slices.views.as_slice(), graph.platform_input_blockers())
            });
            host.update(views, blockers, &overlays, slot);
            return;
        }
        let frames: Option<Vec<_>> = self.android_slice_surfaces[..count]
            .iter()
            .map(|slots| match &slots[slot].output {
                AndroidSliceOutput::Wgpu(surface) => acquire_scene_slice(surface),
                AndroidSliceOutput::Egl(_) => unreachable!("EGL slices are already handled"),
            })
            .collect();
        let Some(frames) = frames else {
            warn!("Dropping incomplete Android platform-view frame");
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            return;
        };
        let acquire = acquire_start.elapsed();
        let mut frames = frames.into_iter();
        let base = frames
            .next()
            .expect("the compositor always has a base slice");
        let base_graph = if let Some(slices) = &slices {
            for (frame, &index) in frames.zip(&overlays) {
                self.present_scene_slice(frame, slices.draws[index + 1].render_graph());
            }
            self.previous_graph = None;
            slices.draws[0].render_graph()
        } else {
            graph.clone()
        };
        self.render_into_view(
            base_graph,
            &base
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default()),
            None,
            #[cfg(feature = "debug-dirty-overlay")]
            dirty_overlay_rects,
            acquire,
        );
        self.queue.present(base);
        let (views, blockers) = slices.as_ref().map_or((&[][..], &[][..]), |slices| {
            (slices.views.as_slice(), graph.platform_input_blockers())
        });
        host.update(views, blockers, &overlays, slot);
    }

    #[cfg(target_os = "android")]
    fn render_android_egl(
        &mut self,
        slot: usize,
        graphs: Vec<RenderGraph>,
        #[cfg(feature = "debug-dirty-overlay")] dirty_overlay_rects: &[PxRect],
        acquire: std::time::Duration,
    ) -> Result<(), String> {
        self.android_egl
            .as_ref()
            .expect("EGL presentation enabled")
            .wait_before_rendering();
        let count = graphs.len();
        // Render the base last, just as on the WGPU path, for retained frame bookkeeping.
        for (index, graph) in (1..count).chain([0]).zip(graphs) {
            let AndroidSliceOutput::Egl(surface) = &self.android_slice_surfaces[index][slot].output
            else {
                unreachable!("EGL scene requires EGL surfaces");
            };
            let view = surface
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            self.previous_graph = None;
            self.render_into_view(
                graph,
                &view,
                None,
                #[cfg(feature = "debug-dirty-overlay")]
                if index == 0 { dirty_overlay_rects } else { &[] },
                acquire,
            );
        }
        let surfaces = self.android_slice_surfaces[..count]
            .iter()
            .map(|slots| match &slots[slot].output {
                AndroidSliceOutput::Egl(surface) => surface,
                AndroidSliceOutput::Wgpu(_) => unreachable!("EGL scene requires EGL surfaces"),
            })
            .collect::<Vec<_>>();
        self.android_egl
            .as_ref()
            .expect("EGL presentation enabled")
            .present(&surfaces)
    }

    #[cfg(any(
        target_os = "ios",
        target_os = "android",
        target_os = "macos",
        target_os = "windows",
        target_os = "linux",
        target_family = "wasm"
    ))]
    fn present_scene_slice(&mut self, output_frame: wgpu::SurfaceTexture, graph: RenderGraph) {
        let output_view = output_frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.previous_graph = None;
        self.render_into_view(
            graph,
            &output_view,
            None,
            #[cfg(feature = "debug-dirty-overlay")]
            &[],
            std::time::Duration::ZERO,
        );
        self.queue.present(output_frame);
    }

    fn render_into_view(
        &mut self,
        graph: RenderGraph,
        output_view: &wgpu::TextureView,
        direct_texture: Option<&wgpu::Texture>,
        #[cfg(feature = "debug-dirty-overlay")] dirty_overlay_rects: &[PxRect],
        acquire: std::time::Duration,
    ) {
        let _ = self.render_into_view_inner(
            graph,
            SurfaceOutput::Acquired {
                view: output_view,
                direct_texture,
                acquire,
            },
            #[cfg(feature = "debug-dirty-overlay")]
            dirty_overlay_rects,
        );
    }

    fn render_into_view_inner(
        &mut self,
        graph: RenderGraph,
        output: SurfaceOutput<'_>,
        #[cfg(feature = "debug-dirty-overlay")] dirty_overlay_rects: &[PxRect],
    ) -> Result<Option<(wgpu::SurfaceTexture, bool)>, RenderSurfaceOutcome> {
        let current_frame = self.frame_index;
        self.last_render_breakdown = None;
        let mut acquire = match output {
            SurfaceOutput::Acquired { acquire, .. } => acquire,
            SurfaceOutput::Deferred { .. } => std::time::Duration::ZERO,
        };

        let texture_size = wgpu::Extent3d {
            width: self.draw_config.width,
            height: self.draw_config.height,
            depth_or_array_layers: 1,
        };
        let build_start = Instant::now();
        let target_rect = PxRect::new(
            Px::ZERO,
            Px::ZERO,
            Px(texture_size.width as i32),
            Px(texture_size.height as i32),
        );
        let raw_damage = graph.damage_since(self.previous_graph.as_ref());
        let damage = if self.offscreen_valid || self.surface.is_none() {
            raw_damage
        } else {
            None
        };
        let has_damage =
            damage.is_some_and(|damage| damage.width > Px::ZERO && damage.height > Px::ZERO);
        let local_graph = damage
            .filter(|_| has_damage)
            .and_then(|damage| damage.intersection(&target_rect))
            .and_then(|damage| graph.for_damage(damage));
        let damage = if has_damage {
            damage.filter(|_| {
                local_graph
                    .as_ref()
                    .is_none_or(RenderGraph::supports_partial_redraw)
            })
        } else {
            damage
        };
        let mut full_redraw = damage.is_none();
        // Scrolling screens with fixed chrome typically damage >80% of the
        // viewport. Upgrading large damage to a full redraw avoids a separate
        // `Damage Clear Pass` and lets non-sampling frames render directly to
        // the swapchain without an intermediate offscreen blit.
        if !cfg!(feature = "debug-dirty-overlay")
            && !full_redraw
            && let Some(rect) = damage.and_then(|d| d.intersection(&target_rect))
            && rect_area(rect) * 2 >= rect_area(target_rect)
        {
            full_redraw = true;
        }
        let damage = if full_redraw {
            target_rect
        } else {
            damage
                .unwrap_or(target_rect)
                .intersection(&target_rect)
                .unwrap_or(PxRect::ZERO)
        };
        let local_graph = local_graph.as_ref().filter(|_| !full_redraw);
        #[cfg(not(feature = "debug-dirty-overlay"))]
        if self.surface.is_none()
            && !full_redraw
            && (damage.width <= Px::ZERO || damage.height <= Px::ZERO)
        {
            self.frame_index = self.frame_index.wrapping_add(1);
            self.previous_graph = Some(graph);
            self.last_render_breakdown = Some(RenderTimingBreakdown {
                acquire,
                build_passes: build_start.elapsed(),
                encode: std::time::Duration::ZERO,
                submit: std::time::Duration::ZERO,
                present: std::time::Duration::ZERO,
                #[cfg(feature = "profiling")]
                render_passes: 0,
                #[cfg(feature = "profiling")]
                srgb_passes: 0,
                #[cfg(feature = "profiling")]
                reads_scene_passes: 0,
            });
            return Ok(None);
        }
        let srgb_blend_enabled = self.targets.srgb_blend_format.is_some();
        let mut pass_graph = if damage.width > Px::ZERO && damage.height > Px::ZERO {
            RenderPassGraph::build(
                local_graph.unwrap_or(&graph).ordered_ops(
                    self.previous_graph
                        .as_ref()
                        .filter(|_| local_graph.is_none()),
                ),
                texture_size,
                (!full_redraw).then_some(damage),
                srgb_blend_enabled,
            )
        } else {
            RenderPassGraph::default()
        };
        self.initialize_used_pipelines(&pass_graph);
        self.pipelines.clipper.prepare(
            &self.device,
            &self.queue,
            pass_graph.draws_mut(),
            [
                self.draw_config.width as f32,
                self.draw_config.height as f32,
            ],
        );
        let build_passes = build_start.elapsed();

        let has_reads_scene = pass_graph.iter_passes().any(|pass| {
            matches!(
                pass,
                RenderPassRef::Draw {
                    reads_scene: true,
                    ..
                }
            )
        });
        #[cfg(feature = "profiling")]
        let (render_passes, srgb_passes, reads_scene_passes) = {
            let mut total = 0u32;
            let mut srgb = 0u32;
            let mut reads = 0u32;
            for pass in pass_graph.iter_passes() {
                if let RenderPassRef::Draw {
                    reads_scene,
                    blend_space,
                    ..
                } = pass
                {
                    total = total.saturating_add(1);
                    if blend_space == DrawBlendSpace::Srgb {
                        srgb = srgb.saturating_add(1);
                    }
                    if reads_scene {
                        reads = reads.saturating_add(1);
                    }
                }
            }
            (total, srgb, reads)
        };
        let has_srgb_blend = pass_graph.iter_passes().any(|pass| {
            matches!(
                pass,
                RenderPassRef::Draw {
                    blend_space: DrawBlendSpace::Srgb,
                    ..
                }
            )
        });
        let has_scene_read_or_compute = has_reads_scene
            || pass_graph
                .iter_passes()
                .any(|pass| matches!(pass, RenderPassRef::Compute(_)));
        if has_reads_scene && self.targets.scene_copy.is_none() {
            let (linear, srgb_blend) = Self::create_scene_copy(
                &self.device,
                self.targets.offscreen.texture().size(),
                self.draw_config.format,
                self.targets.srgb_blend_format,
            );
            self.targets.scene_copy = Some(linear);
            self.targets.scene_copy_srgb_blend = srgb_blend;
        }
        let can_target_swapchain = match output {
            SurfaceOutput::Acquired { direct_texture, .. } => direct_texture.is_some(),
            SurfaceOutput::Deferred { .. } => self.surface.is_some() && !graph.has_platform_views(),
        };
        let direct_srgb_ok = !has_srgb_blend || self.surface_supports_srgb_blend_view;
        let use_direct = !cfg!(feature = "debug-dirty-overlay")
            && self.surface_supports_draw_format_view
            && direct_srgb_ok
            && self.targets.msaa_view.is_none()
            && self.config.width == self.draw_config.width
            && self.config.height == self.draw_config.height
            && (full_redraw || damage == target_rect)
            && !has_scene_read_or_compute
            && can_target_swapchain;

        let mut acquired_frame: Option<(wgpu::SurfaceTexture, bool)> = None;
        let mut deferred_output_view: Option<wgpu::TextureView> = None;
        if use_direct && let SurfaceOutput::Deferred { transactional } = output {
            let (frame, reconfigure, elapsed) = self.acquire_surface_frame(transactional)?;
            acquire = elapsed;
            deferred_output_view = Some(
                frame
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default()),
            );
            acquired_frame = Some((frame, reconfigure));
        }

        let direct_view = if use_direct && self.draw_config.format != self.config.format {
            let tex = match output {
                SurfaceOutput::Acquired { direct_texture, .. } => direct_texture,
                SurfaceOutput::Deferred { .. } => {
                    acquired_frame.as_ref().map(|(frame, _)| &frame.texture)
                }
            };
            tex.map(|tex| {
                tex.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(self.draw_config.format),
                    ..Default::default()
                })
            })
        } else {
            None
        };
        let direct_srgb_view = if use_direct
            && has_srgb_blend
            && let Some(srgb_format) = self.targets.srgb_blend_format
            && srgb_format != self.config.format
        {
            let tex = match output {
                SurfaceOutput::Acquired { direct_texture, .. } => direct_texture,
                SurfaceOutput::Deferred { .. } => {
                    acquired_frame.as_ref().map(|(frame, _)| &frame.texture)
                }
            };
            tex.map(|tex| {
                tex.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(srgb_format),
                    ..Default::default()
                })
            })
        } else {
            None
        };
        if use_direct
            && self.targets.stencil.texture().size() != texture_size
            && self
                .targets
                .direct_stencil
                .as_ref()
                .is_none_or(|view| view.texture().size() != texture_size)
        {
            if let Some(old) = self.targets.direct_stencil.take() {
                old.texture().destroy();
            }
            self.targets.direct_stencil =
                Some(Self::create_stencil(&self.device, &self.draw_config, 1));
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Render Encoder"),
            });

        let encode_start = Instant::now();
        #[cfg(all(feature = "profiling", not(target_arch = "wasm32")))]
        if let Some(timing) = &mut self.gpu_timing {
            timing.begin(
                &self.device,
                &mut encoder,
                pass_graph.passes().len(),
                current_frame,
            );
        }

        let encode_before_acquire = {
            let mut state = RenderCoreFrameState {
                graphics: &self.graphics,
                device: &self.device,
                queue: &self.queue,
                config: &self.draw_config,
                targets: &self.targets,
                pipelines: &mut self.pipelines,
                blit: &self.blit,
            };
            let direct_target = use_direct.then(|| {
                let output_view = match output {
                    SurfaceOutput::Acquired { view, .. } => view,
                    SurfaceOutput::Deferred { .. } => deferred_output_view
                        .as_ref()
                        .expect("direct surface view acquired before encoding"),
                };
                let color = direct_view.as_ref().unwrap_or(output_view);
                let srgb_color =
                    has_srgb_blend.then(|| direct_srgb_view.as_ref().unwrap_or(output_view));
                let stencil = if state.targets.stencil.texture().size() == texture_size {
                    &state.targets.stencil
                } else {
                    state
                        .targets
                        .direct_stencil
                        .as_ref()
                        .expect("direct stencil allocated when sizes differ")
                };
                (color, srgb_color, stencil)
            });
            // Sampling must see this frame's empty scene, not the retained predecessor.
            let clear_before_sampling = !use_direct
                && full_redraw
                && pass_graph
                    .iter_passes()
                    .next()
                    .is_none_or(|pass| match pass {
                        RenderPassRef::Compute(_) => true,
                        RenderPassRef::Draw { reads_scene, .. } => reads_scene,
                    });
            if (!use_direct && !full_redraw && damage.width > Px::ZERO && damage.height > Px::ZERO)
                || clear_before_sampling
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Damage Clear Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: state
                            .targets
                            .msaa_view
                            .as_ref()
                            .unwrap_or(&state.targets.offscreen),
                        resolve_target: state
                            .targets
                            .msaa_view
                            .as_ref()
                            .map(|_| &state.targets.offscreen),
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: if full_redraw {
                                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                            } else {
                                wgpu::LoadOp::Load
                            },
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                if !full_redraw {
                    pass.set_pipeline(&state.blit.clear_pipeline);
                    set_scissor_rect_from_pxrect(&mut pass, damage);
                    pass.draw(0..3, 0..1);
                    if state.targets.msaa_view.is_some() {
                        set_scissor_rect_from_pxrect(&mut pass, target_rect);
                    }
                }
            }
            state.pipelines.drawer.pipeline_registry.begin_all_frames(
                state.device,
                state.queue,
                state.config,
                state.graphics,
            );

            let mut filtered_scene = None;
            let mut scene_written = (!use_direct && !full_redraw) || clear_before_sampling;
            let mut clip_stack: SmallVec<[PxRect; 16]> = SmallVec::new();
            let mut passes = pass_graph.iter_passes().peekable();
            while let Some(pass) = passes.next() {
                let resolve_msaa = match passes.peek() {
                    None => true,
                    Some(RenderPassRef::Compute(_)) => true,
                    Some(RenderPassRef::Draw { reads_scene, .. }) => *reads_scene,
                };
                let timing = tracing::enabled!(tracing::Level::DEBUG).then(Instant::now);
                Self::execute_render_pass(
                    &mut state,
                    &mut encoder,
                    &mut filtered_scene,
                    &mut scene_written,
                    pass,
                    resolve_msaa,
                    &mut clip_stack,
                    damage,
                    direct_target,
                );
                #[cfg(all(feature = "profiling", not(target_arch = "wasm32")))]
                if let Some(timing) = &mut self.gpu_timing {
                    timing.mark(&mut encoder, || match pass {
                        RenderPassRef::Draw { reads_scene, .. } => {
                            format!("Draw reads_scene={reads_scene}")
                        }
                        RenderPassRef::Compute(_) => "Compute".to_owned(),
                    });
                }
                if let Some(timing) = timing {
                    debug!(
                        elapsed_us = timing.elapsed().as_micros(),
                        frame_nanos = crate::runtime::frame_nanos_since_origin(),
                        "render_pass_cpu"
                    );
                }
            }
            drop(passes);
            drop(filtered_scene);

            if use_direct && !scene_written {
                // An empty direct frame still needs to clear the acquired swapchain image.
                let (color, _, _) = direct_target.expect("direct target present");
                let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Direct Clear Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: color,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
            }
            encode_start.elapsed()
        };

        let mut encode = encode_before_acquire;
        let submit = if !use_direct && let SurfaceOutput::Deferred { transactional } = output {
            self.pipelines.drawer.pipeline_registry.end_all_frames(
                &self.device,
                &self.queue,
                &self.draw_config,
                &self.graphics,
            );
            #[cfg(all(feature = "profiling", not(target_arch = "wasm32")))]
            if let Some(timing) = &mut self.gpu_timing {
                timing.finish(&mut encoder);
            }

            let submit_offscreen_start = Instant::now();
            self.graphics.upload_frame_buffers();
            let offscreen_cb = encoder.finish();
            let finish_time =
                tracing::enabled!(target: "tessera_ui::frame_cost", tracing::Level::DEBUG)
                    .then(|| submit_offscreen_start.elapsed());
            self.queue.submit(
                self.graphics
                    .finish_prelude()
                    .into_iter()
                    .chain([offscreen_cb]),
            );
            let submit_offscreen = submit_offscreen_start.elapsed();
            if let Some(finish_time) = finish_time {
                debug!(
                    target: "tessera_ui::frame_cost",
                    frame_index = current_frame,
                    encoder_finish_ns = finish_time.as_nanos(),
                    queue_submit_ns = submit_offscreen.saturating_sub(finish_time).as_nanos(),
                    "render_submit_cpu"
                );
            }

            match self.acquire_surface_frame(transactional) {
                Ok((frame, reconfigure, elapsed)) => {
                    acquire = elapsed;
                    deferred_output_view = Some(
                        frame
                            .texture
                            .create_view(&wgpu::TextureViewDescriptor::default()),
                    );
                    acquired_frame = Some((frame, reconfigure));
                }
                Err(outcome) => {
                    self.offscreen_valid = false;
                    return Err(outcome);
                }
            }

            let finalize_encode_start = Instant::now();
            let mut present_encoder =
                self.device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("Present Blit Encoder"),
                    });
            let target_view = deferred_output_view
                .as_ref()
                .expect("surface view acquired before present blit");
            RenderCore::blit_to_view(BlitParams {
                encoder: &mut present_encoder,
                graphics: &self.graphics,
                source: &self.targets.offscreen,
                target: target_view,
                bind_group_layout: &self.blit.bind_group_layout,
                sampler: &self.blit.sampler,
                pipeline: &self.blit.present_pipeline,
                source_origin: PxPosition::ZERO,
            });
            self.offscreen_valid = true;
            #[cfg(feature = "debug-dirty-overlay")]
            Self::render_dirty_overlay(
                &mut present_encoder,
                target_view,
                &self.blit.dirty_overlay_pipeline,
                PxSize::new(
                    Px(self.draw_config.width as i32),
                    Px(self.draw_config.height as i32),
                ),
                dirty_overlay_rects,
            );
            encode += finalize_encode_start.elapsed();

            let submit_present_start = Instant::now();
            let present_cb = present_encoder.finish();
            self.queue.submit([present_cb]);
            submit_offscreen + submit_present_start.elapsed()
        } else {
            let finalize_encode_start = Instant::now();
            {
                let target_view = match output {
                    SurfaceOutput::Acquired { view, .. } => view,
                    SurfaceOutput::Deferred { .. } => deferred_output_view
                        .as_ref()
                        .expect("surface view acquired before present blit"),
                };
                if !use_direct {
                    RenderCore::blit_to_view(BlitParams {
                        encoder: &mut encoder,
                        graphics: &self.graphics,
                        source: &self.targets.offscreen,
                        target: target_view,
                        bind_group_layout: &self.blit.bind_group_layout,
                        sampler: &self.blit.sampler,
                        pipeline: &self.blit.present_pipeline,
                        source_origin: PxPosition::ZERO,
                    });
                }
                self.offscreen_valid = !use_direct;
                #[cfg(feature = "debug-dirty-overlay")]
                Self::render_dirty_overlay(
                    &mut encoder,
                    target_view,
                    &self.blit.dirty_overlay_pipeline,
                    PxSize::new(
                        Px(self.draw_config.width as i32),
                        Px(self.draw_config.height as i32),
                    ),
                    dirty_overlay_rects,
                );

                self.pipelines.drawer.pipeline_registry.end_all_frames(
                    &self.device,
                    &self.queue,
                    &self.draw_config,
                    &self.graphics,
                );
            }
            encode = encode_before_acquire + finalize_encode_start.elapsed();

            #[cfg(all(feature = "profiling", not(target_arch = "wasm32")))]
            if let Some(timing) = &mut self.gpu_timing {
                timing.finish(&mut encoder);
            }

            let submit_start = Instant::now();
            self.graphics.upload_frame_buffers();
            let command_buffer = encoder.finish();
            let finish_time =
                tracing::enabled!(target: "tessera_ui::frame_cost", tracing::Level::DEBUG)
                    .then(|| submit_start.elapsed());
            self.queue.submit(
                self.graphics
                    .finish_prelude()
                    .into_iter()
                    .chain([command_buffer]),
            );
            let submit = submit_start.elapsed();
            if let Some(finish_time) = finish_time {
                debug!(
                    target: "tessera_ui::frame_cost",
                    frame_index = current_frame,
                    encoder_finish_ns = finish_time.as_nanos(),
                    queue_submit_ns = submit.saturating_sub(finish_time).as_nanos(),
                    "render_submit_cpu"
                );
            }
            submit
        };

        self.frame_index = self.frame_index.wrapping_add(1);
        self.previous_graph = Some(graph);
        self.last_render_breakdown = Some(RenderTimingBreakdown {
            acquire,
            build_passes,
            encode,
            submit,
            present: std::time::Duration::ZERO,
            #[cfg(feature = "profiling")]
            render_passes,
            #[cfg(feature = "profiling")]
            srgb_passes,
            #[cfg(feature = "profiling")]
            reads_scene_passes,
        });
        Ok(acquired_frame)
    }

    /// Reads the last offscreen-rendered frame back as tightly packed RGBA8
    /// pixels in row-major order with a top-left origin.
    ///
    /// The returned buffer has `width * height * 4` bytes and no row padding.
    /// RGBA8 presentation bytes are sRGB-encoded even when the output texture
    /// uses a non-sRGB format, matching PNG and most image consumers.
    pub fn read_offscreen_rgba(&self) -> Result<Vec<u8>, OffscreenReadbackError> {
        self.read_texture_rgba(self.offscreen_copy().texture())
    }

    fn offscreen_copy(&self) -> &wgpu::TextureView {
        self.targets
            .offscreen_copy
            .as_ref()
            .expect("offscreen cores own a copy target")
    }

    fn read_texture_rgba(
        &self,
        texture: &wgpu::Texture,
    ) -> Result<Vec<u8>, OffscreenReadbackError> {
        let width = self.config.width;
        let height = self.config.height;
        if width == 0 || height == 0 {
            return Err(OffscreenReadbackError::EmptyTarget);
        }

        let unpadded_bytes_per_row = width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = unpadded_bytes_per_row.div_ceil(align) * align;
        let buffer_size = (padded_bytes_per_row as u64) * (height as u64);

        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Offscreen Readback Buffer"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Offscreen Readback Encoder"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));

        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|err| OffscreenReadbackError::Poll(err.to_string()))?;
        match rx.recv() {
            Ok(Ok(())) => {}
            Ok(Err(err)) => return Err(OffscreenReadbackError::Map(err.to_string())),
            Err(err) => return Err(OffscreenReadbackError::Map(err.to_string())),
        }

        let mut pixels = Vec::with_capacity((unpadded_bytes_per_row * height) as usize);
        {
            let mapped = slice
                .get_mapped_range()
                .map_err(|err| OffscreenReadbackError::Map(err.to_string()))?;
            for row in 0..height {
                let start = (row * padded_bytes_per_row) as usize;
                let end = start + unpadded_bytes_per_row as usize;
                pixels.extend_from_slice(&mapped[start..end]);
            }
        }
        buffer.unmap();
        Ok(pixels)
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_render_pass(
        state: &mut RenderCoreFrameState<'_>,
        encoder: &mut wgpu::CommandEncoder,
        filtered_scene: &mut Option<FilteredScene>,
        scene_written: &mut bool,
        pass: RenderPassRef<'_, '_>,
        resolve_msaa: bool,
        clip_stack: &mut SmallVec<[PxRect; 16]>,
        damage: PxRect,
        direct_target: Option<(
            &wgpu::TextureView,
            Option<&wgpu::TextureView>,
            &wgpu::TextureView,
        )>,
    ) {
        match pass {
            RenderPassRef::Compute(items) => {
                if let Some(filtered) = Self::filter_scene(state, encoder, items) {
                    *filtered_scene = Some(filtered);
                }
            }
            RenderPassRef::Draw {
                draws,
                reads_scene,
                blend_space,
            } => {
                if draws.is_empty() {
                    return;
                }
                let target_size = state.target_size();
                let sampled = if reads_scene {
                    Some(match filtered_scene.as_ref() {
                        Some(FilteredScene { texture, rect }) => (&**texture, None, *rect),
                        None => {
                            let (rect, copy_rects) = collect_scene_copy_rects(draws, target_size);
                            let scene_copy = state
                                .targets
                                .scene_copy
                                .as_ref()
                                .expect("scene copy initialized for reads_scene passes");
                            Self::copy_scene_region(
                                &state.targets.offscreen,
                                scene_copy,
                                encoder,
                                rect,
                                &copy_rects,
                            );
                            (
                                scene_copy,
                                state.targets.scene_copy_srgb_blend.as_ref(),
                                rect,
                            )
                        }
                    })
                } else {
                    None
                };
                let (write_target, stencil_view, msaa_view) = match blend_space {
                    DrawBlendSpace::Linear => match direct_target {
                        Some((color, _, stencil)) => (color, stencil, None),
                        None => (
                            &state.targets.offscreen,
                            &state.targets.stencil,
                            state.targets.msaa_view.as_ref(),
                        ),
                    },
                    DrawBlendSpace::Srgb => match direct_target {
                        Some((_, Some(srgb_color), stencil)) => (srgb_color, stencil, None),
                        _ => (
                            state
                                .targets
                                .offscreen_srgb_blend
                                .as_ref()
                                .expect("sRGB blend target initialized"),
                            &state.targets.stencil,
                            state.targets.msaa_srgb_blend.as_ref(),
                        ),
                    },
                };
                render_current_pass(RenderPassParams {
                    msaa_view,
                    resolve_msaa,
                    stencil_view,
                    clipper: &mut state.pipelines.clipper,
                    clear_target: !*scene_written,
                    damage,
                    encoder,
                    write_target,
                    commands_in_pass: draws,
                    scene: sampled,
                    blend_space,
                    drawer: &mut state.pipelines.drawer,
                    graphics: state.graphics,
                    device: state.device,
                    queue: state.queue,
                    config: state.config,
                    target_size,
                    clip_stack,
                });
                *scene_written = true;
                *filtered_scene = None;
            }
        }
    }

    fn initialize_used_pipelines(&mut self, pass_graph: &RenderPassGraph<'_>) {
        if self.pipeline_factories.is_empty() {
            return;
        }
        let mut last = None;
        let mut initialize = |key| {
            if last != Some(key) {
                last = Some(key);
                if let Some(factory) = self.pipeline_factories.remove(&key) {
                    factory(self);
                }
            }
        };
        for op in pass_graph.draws() {
            if let DrawOrClip::Draw(draw) = op {
                initialize((PipelineKind::Draw, draw.type_id));
            }
        }
        for item in pass_graph.computes() {
            initialize((PipelineKind::Compute, item.command.as_any().type_id()));
        }
    }

    /// Copies the scene pixels that a sampling pass reads into the persistent
    /// `scene_copy` texture anchored at `rect`. Disjoint `copy_rects` skip
    /// unused regions inside the bounding box.
    fn copy_scene_region(
        offscreen: &wgpu::TextureView,
        scene_copy: &wgpu::TextureView,
        encoder: &mut wgpu::CommandEncoder,
        rect: PxRect,
        copy_rects: &[PxRect],
    ) {
        let size = wgpu::Extent3d {
            width: rect.width.positive(),
            height: rect.height.positive(),
            depth_or_array_layers: 1,
        };
        if size.width > 0 && size.height > 0 {
            for &copy in copy_rects {
                if copy.width <= Px::ZERO || copy.height <= Px::ZERO {
                    continue;
                }
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: offscreen.texture(),
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: copy.x.positive(),
                            y: copy.y.positive(),
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: scene_copy.texture(),
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: (copy.x - rect.x).positive(),
                            y: (copy.y - rect.y).positive(),
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width: copy.width.positive(),
                        height: copy.height.positive(),
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
    }

    /// Runs compute items over the scene region they read and write. Each batch
    /// starts from a copy of the previous result, so pixels a batch does not
    /// write keep their prior values.
    fn filter_scene(
        state: &mut RenderCoreFrameState<'_>,
        encoder: &mut wgpu::CommandEncoder,
        items: &[ComputePlanItem<'_>],
    ) -> Option<FilteredScene> {
        let target_size = state.target_size();
        let region = items
            .iter()
            .map(|item| item.sampling_rect.union(&item.target_rect))
            .reduce(|a, b| a.union(&b))?
            .intersection(&PxRect::from_position_size(PxPosition::ZERO, target_size))?;
        if region.width <= Px::ZERO || region.height <= Px::ZERO {
            return None;
        }
        let origin = PxPosition::new(region.x, region.y);
        let descriptor = ScratchTextureDescriptor {
            width: region.width.positive(),
            height: region.height.positive(),
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            sample_count: 1,
            mip_level_count: 1,
            fit: ScratchFit::Approx,
        };
        let mut front = state.graphics.scratch_texture(descriptor);
        let mut back = state.graphics.scratch_texture(descriptor);
        Self::blit_to_view(BlitParams {
            encoder,
            graphics: state.graphics,
            source: &state.targets.offscreen,
            target: &front,
            bind_group_layout: &state.blit.bind_group_layout,
            sampler: &state.blit.sampler,
            pipeline: &state.blit.pipeline_rgba,
            source_origin: origin,
        });

        let translate = |rect: PxRect| PxRect {
            x: rect.x - region.x,
            y: rect.y - region.y,
            ..rect
        };
        let items: Vec<ComputePlanItem<'_>> = items
            .iter()
            .map(|item| ComputePlanItem {
                command: item.command,
                geometry: DrawGeometry::new(
                    item.geometry.local_size,
                    LocalToWindow::new(
                        item.geometry.local_to_window.scale(),
                        item.geometry.local_to_window.translation() - origin,
                    )
                    .expect("finite compute geometry"),
                ),
                target_rect: translate(item.target_rect),
                sampling_rect: translate(item.sampling_rect),
            })
            .collect();
        let extent = wgpu::Extent3d {
            width: descriptor.width,
            height: descriptor.height,
            depth_or_array_layers: 1,
        };

        let mut index = 0;
        while index < items.len() {
            let type_id = items[index].command.as_any().type_id();
            let mut batch: SmallVec<[ErasedComputeBatchItem<'_>; 8]> = SmallVec::new();
            let mut sampling: SmallVec<[PxRect; 8]> = SmallVec::new();
            let mut cursor = index;
            // Items in one batch read the same input, so their reads must not
            // depend on each other's writes.
            while let Some(item) = items.get(cursor) {
                if item.command.as_any().type_id() != type_id
                    || (!batch.is_empty()
                        && sampling
                            .iter()
                            .any(|rect| rects_overlap(*rect, item.sampling_rect)))
                {
                    break;
                }
                sampling.push(item.sampling_rect);
                batch.push(ErasedComputeBatchItem {
                    command: item.command,
                    geometry: item.geometry,
                    target_area: item.target_rect,
                });
                cursor += 1;
            }

            encoder.copy_texture_to_texture(
                front.texture().as_image_copy(),
                back.texture().as_image_copy(),
                extent,
            );
            {
                let mut compute_pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("Compute Pass"),
                    timestamp_writes: None,
                });
                state.pipelines.compute_registry.dispatch_erased(
                    ErasedDispatchContext {
                        graphics: state.graphics,
                        device: state.device,
                        queue: state.queue,
                        config: state.config,
                        target_size: PxSize::new(region.width, region.height),
                        compute_pass: &mut compute_pass,
                        input_view: &front,
                        output_view: &back,
                    },
                    &batch,
                );
            }
            std::mem::swap(&mut front, &mut back);
            index = cursor;
        }

        Some(FilteredScene {
            texture: front,
            rect: region,
        })
    }

    fn blit_to_view(params: BlitParams<'_>) {
        let BlitParams {
            encoder,
            graphics,
            source,
            target,
            bind_group_layout,
            sampler,
            pipeline,
            source_origin,
        } = params;
        let bind_group = graphics.cached_bind_group(&wgpu::BindGroupDescriptor {
            layout: bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
            label: Some("Blit Bind Group"),
        });

        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Blit Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    // Replace the destination. Blending against an undefined
                    // or stale target turns opaque scene colors black.
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            ..Default::default()
        });

        rpass.set_pipeline(pipeline);
        rpass.set_bind_group(0, &bind_group, &[]);
        // Mapping the whole source onto a shifted viewport copies texels one to
        // one starting at `source_origin`.
        rpass.set_viewport(
            -source_origin.x,
            -source_origin.y,
            source.texture().width() as f32,
            source.texture().height() as f32,
            0.0,
            1.0,
        );
        rpass.draw(0..3, 0..1);
    }

    #[cfg(feature = "debug-dirty-overlay")]
    fn render_dirty_overlay(
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        pipeline: &wgpu::RenderPipeline,
        target_size: PxSize,
        dirty_rects: &[PxRect],
    ) {
        if dirty_rects.is_empty() {
            return;
        }

        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Dirty Overlay Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            ..Default::default()
        });
        rpass.set_pipeline(pipeline);
        for rect in dirty_rects {
            let Some(clamped) = clamp_rect_to_target(*rect, target_size) else {
                continue;
            };
            if clamped.width <= Px::ZERO || clamped.height <= Px::ZERO {
                continue;
            }
            set_scissor_rect_from_pxrect(&mut rpass, clamped);
            rpass.draw(0..3, 0..1);
        }
    }
}

#[cfg(any(
    target_os = "android",
    target_os = "ios",
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_family = "wasm"
))]
fn acquire_scene_slice(surface: &wgpu::Surface<'_>) -> Option<wgpu::SurfaceTexture> {
    match surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(frame)
        | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => Some(frame),
        _ => None,
    }
}

fn rects_overlap(a: PxRect, b: PxRect) -> bool {
    let a_left = a.x.0;
    let a_top = a.y.0;
    let a_right = a_left + a.width.0;
    let a_bottom = a_top + a.height.0;

    let b_left = b.x.0;
    let b_top = b.y.0;
    let b_right = b_left + b.width.0;
    let b_bottom = b_top + b.height.0;

    !(a_right <= b_left || b_right <= a_left || a_bottom <= b_top || b_bottom <= a_top)
}

fn render_current_pass(params: RenderPassParams<'_, '_>) {
    let RenderPassParams {
        msaa_view,
        resolve_msaa,
        stencil_view,
        clipper,
        clear_target,
        damage,
        encoder,
        write_target,
        commands_in_pass,
        scene,
        blend_space,
        drawer,
        graphics,
        device,
        queue,
        config,
        target_size,
        clip_stack,
    } = params;

    let (view, resolve_target) = match msaa_view {
        Some(msaa_view) => (msaa_view, resolve_msaa.then_some(write_target)),
        None => (write_target, None),
    };
    let load_ops = if clear_target {
        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
    } else {
        wgpu::LoadOp::Load
    };

    let timing = tracing::enabled!(tracing::Level::DEBUG).then(Instant::now);
    let (prepare_scene, draw_scene) = match scene {
        Some((linear, srgb_blend, rect)) => {
            let view = if blend_space == DrawBlendSpace::Srgb {
                srgb_blend.unwrap_or(linear)
            } else {
                linear
            };
            ((view, rect), (view, rect))
        }
        None => {
            let full = (
                write_target,
                PxRect::from_position_size(PxPosition::ZERO, target_size),
            );
            (full, full)
        }
    };
    let mut prepared_pipelines: SmallVec<[std::any::TypeId; 4]> = SmallVec::new();
    for op in commands_in_pass.iter() {
        if let DrawOrClip::Draw(draw) = op
            && draw.draw_rect.intersection(&damage).is_some()
        {
            let type_id = draw.command.as_any().type_id();
            if !prepared_pipelines.contains(&type_id) {
                prepared_pipelines.push(type_id);
            }
            drawer.pipeline_registry.prepare(
                ErasedDrawPreparationContext {
                    graphics,
                    device,
                    queue,
                    config,
                    target_size,
                    encoder,
                    scene_texture_view: prepare_scene.0,
                    scene_rect: prepare_scene.1,
                },
                draw.command,
                draw.geometry,
            );
        }
    }
    for type_id in prepared_pipelines {
        drawer.pipeline_registry.finish_prepare_pass(
            type_id,
            ErasedDrawPreparationContext {
                graphics,
                device,
                queue,
                config,
                target_size,
                encoder,
                scene_texture_view: prepare_scene.0,
                scene_rect: prepare_scene.1,
            },
        );
    }
    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Render Pass"),
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: stencil_view,
            depth_ops: None,
            stencil_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(0),
                store: wgpu::StoreOp::Discard,
            }),
        }),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target,
            ops: wgpu::Operations {
                load: load_ops,
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });

    rpass.set_viewport(
        0.0,
        0.0,
        target_size.width.to_f32(),
        target_size.height.to_f32(),
        0.0,
        1.0,
    );
    clipper.restore(&mut rpass, target_size, blend_space);

    let mut buffer: SmallVec<[(&dyn DrawCommand, DrawGeometry); 16]> = SmallVec::new();
    let mut last_command_type_id = None;
    let mut current_batch_draw_rect: Option<PxRect> = None;
    macro_rules! flush {
        () => {
            submit_buffered_commands(
                &mut rpass,
                SubmitBatchParams {
                    drawer: &mut *drawer,
                    resources: SubmitContext {
                        graphics,
                        device,
                        queue,
                        config,
                    },
                    scene: draw_scene,
                    target_size,
                    clip_stack: clip_stack.as_slice(),
                    current_batch_draw_rect: &mut current_batch_draw_rect,
                    damage,
                    blend_space,
                },
                &mut buffer,
            )
        };
    }
    for cmd in commands_in_pass.iter() {
        let cmd = match cmd {
            DrawOrClip::Clip(clip_ops) => {
                if !buffer.is_empty() {
                    flush!();
                    last_command_type_id = None;
                }
                match *clip_ops {
                    ClipOps::Push(rect) => {
                        clip_stack.push(rect);
                        clipper.push(&mut rpass, target_size, None, blend_space);
                    }
                    ClipOps::ShapePush { region, index } => {
                        clip_stack.push(region.bounds());
                        clipper.push(&mut rpass, target_size, Some(index), blend_space);
                    }
                    ClipOps::Pop => {
                        clip_stack.pop();
                        clipper.pop(&mut rpass, target_size, blend_space);
                    }
                }
                continue;
            }
            DrawOrClip::Draw(cmd) => cmd,
        };

        if cmd.draw_rect.intersection(&damage).is_none() {
            continue;
        }

        if !can_merge_into_batch(&last_command_type_id, cmd.type_id) && !buffer.is_empty() {
            flush!();
        }
        buffer.push((cmd.command, cmd.geometry));
        last_command_type_id = Some(cmd.type_id);
        current_batch_draw_rect = Some(merge_batch_rect(current_batch_draw_rect, cmd.draw_rect));
    }
    if !buffer.is_empty() {
        flush!();
    }
    // WGPU's GLES resolve is a framebuffer blit. GL scissor can otherwise leave
    // stale pixels outside the final batch in the single-sample target.
    if resolve_target.is_some() {
        set_scissor_rect_from_pxrect(
            &mut rpass,
            PxRect::from_position_size(PxPosition::ZERO, target_size),
        );
    }

    drop(buffer);
    let record_us = timing.map(|start| start.elapsed().as_micros());
    let finalize_start = timing.map(|_| Instant::now());
    drop(rpass);
    if let Some(finalize_start) = finalize_start {
        debug!(
            record_us,
            finalize_us = finalize_start.elapsed().as_micros(),
            frame_nanos = crate::runtime::frame_nanos_since_origin(),
            "draw_pass_cpu"
        );
    }
}

fn submit_buffered_commands(
    rpass: &mut wgpu::RenderPass<'_>,
    params: SubmitBatchParams<'_, '_>,
    buffer: &mut SmallVec<[(&dyn DrawCommand, DrawGeometry); 16]>,
) {
    let SubmitBatchParams {
        drawer,
        resources,
        scene,
        target_size,
        clip_stack,
        current_batch_draw_rect,
        damage,
        blend_space,
    } = params;
    let (current_clip_rect, anything_to_submit) =
        apply_clip_to_batch_rect(clip_stack, current_batch_draw_rect, target_size);
    if anything_to_submit
        && let Some(rect) = current_batch_draw_rect.and_then(|rect| rect.intersection(&damage))
    {
        set_scissor_rect_from_pxrect(rpass, rect);
        drawer.submit(
            ErasedDrawContext {
                graphics: resources.graphics,
                device: resources.device,
                queue: resources.queue,
                config: resources.config,
                target_size,
                render_pass: rpass,
                scene_texture_view: scene.0,
                scene_rect: scene.1,
                clip_rect: Some(
                    current_clip_rect
                        .and_then(|clip| clip.intersection(&damage))
                        .unwrap_or(damage),
                ),
                blend_space,
            },
            buffer.as_slice(),
        );
    }
    buffer.clear();
    *current_batch_draw_rect = None;
}

fn set_scissor_rect_from_pxrect(rpass: &mut wgpu::RenderPass<'_>, rect: PxRect) {
    rpass.set_scissor_rect(
        rect.x.positive(),
        rect.y.positive(),
        rect.width.positive(),
        rect.height.positive(),
    );
}

fn clamp_rect_to_target(rect: PxRect, target_size: PxSize) -> Option<PxRect> {
    let target_rect = PxRect::from_position_size(PxPosition::ZERO, target_size);
    rect.intersection(&target_rect)
}

/// Apply clip_stack to current_batch_draw_rect. Returns false if intersection
/// yields nothing (meaning there is nothing to submit), true otherwise.
///
/// Also returns the current clipping rectangle (if any) for potential use by
/// the caller.
fn apply_clip_to_batch_rect(
    clip_stack: &[PxRect],
    current_batch_draw_rect: &mut Option<PxRect>,
    target_size: PxSize,
) -> (Option<PxRect>, bool) {
    let clipped_rect = if clip_stack.is_empty() {
        None
    } else {
        clip_stack.iter().copied().try_fold(
            PxRect::from_position_size(PxPosition::ZERO, target_size),
            |current, rect| {
                let clamped = clamp_rect_to_target(rect, target_size)?;
                current.intersection(&clamped)
            },
        )
    };

    let Some(current_rect) = current_batch_draw_rect.as_ref() else {
        return (clipped_rect, false);
    };

    let Some(mut final_rect) = clamp_rect_to_target(*current_rect, target_size) else {
        *current_batch_draw_rect = None;
        return (clipped_rect, false);
    };

    if !clip_stack.is_empty() && clipped_rect.is_none() {
        *current_batch_draw_rect = None;
        return (None, false);
    }

    if let Some(clip_rect) = clipped_rect {
        if let Some(intersection) = final_rect.intersection(&clip_rect) {
            final_rect = intersection;
        } else {
            *current_batch_draw_rect = None;
            return (Some(clip_rect), false);
        }
    }

    *current_batch_draw_rect = Some(final_rect);
    (clipped_rect, true)
}

/// Whether `next_type_id` can join the current batch.
fn can_merge_into_batch(last_command_type_id: &Option<TypeId>, next_type_id: TypeId) -> bool {
    match last_command_type_id {
        Some(l) => *l == next_type_id,
        None => true,
    }
}

/// Merge the existing optional batch rect with a new command rect.
fn merge_batch_rect(current: Option<PxRect>, next: PxRect) -> PxRect {
    current.map(|dr| dr.union(&next)).unwrap_or(next)
}

fn rect_area(rect: PxRect) -> i64 {
    i64::from(rect.width.0.max(0)) * i64::from(rect.height.0.max(0))
}

fn collect_scene_copy_rects(
    commands: &[DrawOrClip<'_>],
    target_size: PxSize,
) -> (PxRect, SmallVec<[PxRect; 32]>) {
    const MAX_COPY_RECTS: usize = 32;
    const MAX_MERGE_WASTE_PX: i64 = 8_192;

    let target = PxRect::new(Px::ZERO, Px::ZERO, target_size.width, target_size.height);
    let mut bbox: Option<PxRect> = None;
    let mut clusters: SmallVec<[PxRect; 32]> = SmallVec::new();
    for command in commands {
        let DrawOrClip::Draw(command) = command else {
            continue;
        };
        let Some(region) = command.command.sample_region() else {
            continue;
        };
        let rect = match region {
            SampleRegion::Global => {
                let mut single = SmallVec::new();
                single.push(target);
                return (target, single);
            }
            SampleRegion::Absolute(rect) => rect,
            SampleRegion::PaddedLocal(padding) => {
                command.geometry.padded_window_bounds(padding).outward()
            }
        };
        let Some(rect) = rect.intersection(&target) else {
            continue;
        };
        if rect.width <= Px::ZERO || rect.height <= Px::ZERO {
            continue;
        }
        bbox = Some(merge_batch_rect(bbox, rect));
        let area = rect_area(rect);
        let best_merge = clusters
            .iter()
            .enumerate()
            .filter_map(|(index, &existing)| {
                let union = existing.union(&rect);
                let waste = (rect_area(union) - rect_area(existing) - area).max(0);
                (waste <= MAX_MERGE_WASTE_PX).then_some((waste, index, union))
            })
            .min_by_key(|&(waste, _, _)| waste);
        if let Some((_, index, union)) = best_merge {
            clusters[index] = union;
        } else if clusters.len() < MAX_COPY_RECTS {
            clusters.push(rect);
        } else if let Some((index, union)) = clusters
            .iter()
            .enumerate()
            .map(|(index, &existing)| {
                let union = existing.union(&rect);
                let growth = rect_area(union) - rect_area(existing);
                (growth, index, union)
            })
            .min_by_key(|&(growth, _, _)| growth)
            .map(|(_, index, union)| (index, union))
        {
            clusters[index] = union;
        }
    }
    let Some(bbox) = bbox else {
        return (PxRect::ZERO, SmallVec::new());
    };
    let sum_area: i64 = clusters.iter().map(|&r| rect_area(r)).sum();
    if clusters.len() > 1 && sum_area * 4 < rect_area(bbox) * 3 {
        (bbox, clusters)
    } else {
        let mut single = SmallVec::new();
        single.push(bbox);
        (bbox, single)
    }
}

#[cfg(test)]
fn scene_sampling_rect(commands: &[DrawOrClip<'_>], target_size: PxSize) -> Option<PxRect> {
    Some(collect_scene_copy_rects(commands, target_size).0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(feature = "headless", not(target_family = "wasm")))]
    #[test]
    #[ignore = "requires a GPU adapter"]
    fn nearby_resizes_reuse_attachments_without_scaling_output_or_skipping_recovery() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        for sample_count in [1, 4] {
            let mut core = pollster::block_on(RenderCore::new_offscreen(
                winit::dpi::PhysicalSize::new(256, 256),
                wgpu::TextureFormat::Rgba8UnormSrgb,
                sample_count,
                crate::renderer::DEFAULT_MAX_NON_SAMPLER_BINDINGS,
            ));
            core.resize_surface();
            let scene = core.targets.offscreen.texture().clone();
            let stencil = core.targets.stencil.texture().clone();
            let msaa = core.targets.msaa_texture.clone();
            for (width, height) in [(133, 139), (251, 253), (129, 135)] {
                core.resize(winit::dpi::PhysicalSize::new(width, height));
                core.resize_if_needed();
                assert_eq!(core.targets.offscreen.texture(), &scene);
                assert_eq!(core.targets.stencil.texture(), &stencil);
                assert_eq!(core.targets.msaa_texture, msaa);
                assert_eq!(
                    (core.draw_config.width, core.draw_config.height),
                    (width, height)
                );
                assert_eq!(
                    core.offscreen_copy().texture().size(),
                    wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    }
                );

                let extent = scene.size();
                let mut pixels = vec![0; (extent.width * extent.height * 4) as usize];
                for y in 0..extent.height {
                    for x in 0..extent.width {
                        let start = ((y * extent.width + x) * 4) as usize;
                        pixels[start..start + 4].copy_from_slice(&[x as u8, y as u8, 0, 255]);
                    }
                }
                core.queue.write_texture(
                    scene.as_image_copy(),
                    &pixels,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(extent.width * 4),
                        rows_per_image: Some(extent.height),
                    },
                    extent,
                );
                let mut encoder = core.device.create_command_encoder(&Default::default());
                RenderCore::blit_to_view(BlitParams {
                    encoder: &mut encoder,
                    graphics: &core.graphics,
                    source: &core.targets.offscreen,
                    target: core.offscreen_copy(),
                    bind_group_layout: &core.blit.bind_group_layout,
                    sampler: &core.blit.sampler,
                    pipeline: &core.blit.present_pipeline,
                    source_origin: PxPosition::ZERO,
                });
                core.queue.submit(Some(encoder.finish()));
                let output = core
                    .read_offscreen_rgba()
                    .expect("read_offscreen_rgba succeeds in the test fixture");
                assert_eq!(output.len(), (width * height * 4) as usize);
                for (index, pixel) in output.as_chunks::<4>().0.iter().enumerate() {
                    let x = index as u32 % width;
                    let y = index as u32 / width;
                    assert_eq!(pixel, &[x as u8, y as u8, 0, 255]);
                }
            }
            core.render(
                RenderGraph::default(),
                #[cfg(feature = "debug-dirty-overlay")]
                &[],
            );
            assert!(core.previous_graph.is_some());
            core.resize_surface();
            assert_ne!(core.targets.offscreen.texture(), &scene);
            assert_ne!(core.targets.stencil.texture(), &stencil);
            assert!(core.previous_graph.is_none());
            core.resize(winit::dpi::PhysicalSize::new(17, 19));
            core.resize_if_needed();
            assert_eq!(core.targets.offscreen.texture().width(), 128);
            assert_eq!(core.targets.offscreen.texture().height(), 128);
        }
    }

    #[cfg(all(feature = "headless", not(target_family = "wasm")))]
    #[test]
    #[ignore = "requires a GPU adapter"]
    fn unorm_output_encodes_srgb_and_internal_linear_copies_remain_linear() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let core = pollster::block_on(RenderCore::new_offscreen(
            winit::dpi::PhysicalSize::new(1, 1),
            wgpu::TextureFormat::Rgba8Unorm,
            1,
            crate::renderer::DEFAULT_MAX_NON_SAMPLER_BINDINGS,
        ));
        let filtered = core.graphics.scratch_texture(ScratchTextureDescriptor {
            width: 1,
            height: 1,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            sample_count: 1,
            mip_level_count: 1,
            fit: ScratchFit::Exact,
        });
        for (target, pipeline, expected) in [
            (&*filtered, &core.blit.pipeline_rgba, 55_u8),
            (core.offscreen_copy(), &core.blit.present_pipeline, 128),
        ] {
            let mut encoder = core.device.create_command_encoder(&Default::default());
            {
                let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &core.targets.offscreen,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.21404114,
                                g: 0.21404114,
                                b: 0.21404114,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
            }
            RenderCore::blit_to_view(BlitParams {
                encoder: &mut encoder,
                graphics: &core.graphics,
                source: &core.targets.offscreen,
                target,
                bind_group_layout: &core.blit.bind_group_layout,
                sampler: &core.blit.sampler,
                pipeline,
                source_origin: PxPosition::ZERO,
            });
            core.queue.submit(Some(encoder.finish()));
            let pixels = core
                .read_texture_rgba(target.texture())
                .expect("GPU pixels");
            for channel in &pixels[..3] {
                assert!(
                    channel.abs_diff(expected) <= 1,
                    "{pixels:?}, expected {expected}"
                );
            }
            assert_eq!(pixels[3], 255);
        }
    }

    #[derive(Clone)]
    struct SampleCommand(Option<SampleRegion>);

    #[cfg(all(feature = "headless", not(target_family = "wasm")))]
    #[test]
    #[ignore = "requires a GPU adapter"]
    fn first_compute_samples_an_empty_scene_instead_of_retained_pixels() {
        use std::sync::{Arc, Mutex};

        use crate::render::ComputeContext;

        #[derive(Clone)]
        struct ObserveScene;

        impl ComputeCommand for ObserveScene {
            fn barrier(&self) -> SampleRegion {
                SampleRegion::Global
            }
        }

        struct Probe(Arc<Mutex<Option<wgpu::Texture>>>);

        impl ComputablePipeline<ObserveScene> for Probe {
            fn dispatch(&mut self, context: &mut ComputeContext<'_, '_, '_, ObserveScene>) {
                *self.0.lock().expect("test lock") = Some(context.input_view.texture().clone());
            }
        }

        let session = crate::RuntimeSession::new();
        let _scope = session.enter();
        for samples in [1, 4] {
            let mut core = pollster::block_on(RenderCore::new_offscreen(
                winit::dpi::PhysicalSize::new(16, 16),
                wgpu::TextureFormat::Rgba8UnormSrgb,
                samples,
                crate::renderer::DEFAULT_MAX_NON_SAMPLER_BINDINGS,
            ));
            let input = Arc::new(Mutex::new(None));
            core.register_compute_pipeline_factory({
                let input = input.clone();
                move |_| Probe(input)
            });
            for _ in 0..2 {
                let scene = core.targets.offscreen.texture();
                let extent = scene.size();
                core.queue.write_texture(
                    scene.as_image_copy(),
                    &[180, 60, 20, 255].repeat((extent.width * extent.height) as usize),
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(extent.width * 4),
                        rows_per_image: Some(extent.height),
                    },
                    extent,
                );
                let mut fragment = crate::render_graph::RenderFragment::default();
                fragment.push_compute_command(ObserveScene);
                let mut graph = crate::render_graph::RenderGraphBuilder::new();
                graph.append_fragment(
                    &fragment,
                    DrawGeometry::from_position_size(PxPosition::ZERO, PxSize::new(Px(16), Px(16))),
                    1.0,
                );
                core.render(
                    graph.finish(),
                    #[cfg(feature = "debug-dirty-overlay")]
                    &[],
                );
                let texture = input
                    .lock()
                    .expect("test lock")
                    .take()
                    .expect("compute input");
                let pixels = core.read_texture_rgba(&texture).expect("GPU pixels");
                assert!(
                    pixels.iter().all(|byte| *byte == 0),
                    "first compute read retained pixels at MSAA{samples}"
                );
            }
        }
    }

    impl DrawCommand for SampleCommand {
        fn sample_region(&self) -> Option<SampleRegion> {
            self.0
        }

        fn apply_opacity(&mut self, _opacity: f32) {}
    }

    #[cfg(all(feature = "headless", not(target_family = "wasm")))]
    #[test]
    #[ignore = "requires a GPU adapter"]
    fn deferred_pipelines_start_on_first_use_and_draw_receives_the_whole_frame() {
        use std::sync::{Arc, Mutex};

        use crate::render::{
            ComputeContext, DrawContext, DrawPreparationContext, DrawablePipeline, FrameContext,
        };

        struct Probe(Arc<Mutex<Vec<&'static str>>>);

        #[derive(Clone)]
        struct ComputeProbe;

        impl ComputeCommand for ComputeProbe {
            fn barrier(&self) -> SampleRegion {
                SampleRegion::Global
            }
        }

        impl ComputablePipeline<ComputeProbe> for Probe {
            fn dispatch(&mut self, _: &mut ComputeContext<'_, '_, '_, ComputeProbe>) {
                self.0
                    .lock()
                    .expect("test lock is not poisoned")
                    .push("compute");
            }
        }

        impl DrawablePipeline<SampleCommand> for Probe {
            fn begin_frame(&mut self, _: &FrameContext<'_>) {
                self.0
                    .lock()
                    .expect("test lock is not poisoned")
                    .push("begin");
            }

            fn draw(&mut self, _: &mut DrawContext<'_, '_, '_, SampleCommand>) {
                self.0
                    .lock()
                    .expect("test lock is not poisoned")
                    .push("draw");
            }

            fn prepare(&mut self, _: &mut DrawPreparationContext<'_, SampleCommand>) {
                self.0
                    .lock()
                    .expect("test lock is not poisoned")
                    .push("prepare");
            }

            fn end_frame(&mut self, _: &FrameContext<'_>) {
                self.0
                    .lock()
                    .expect("test lock is not poisoned")
                    .push("end");
            }
        }

        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut core = pollster::block_on(RenderCore::new_offscreen(
            winit::dpi::PhysicalSize::new(16, 16),
            wgpu::TextureFormat::Rgba8UnormSrgb,
            1,
            crate::renderer::DEFAULT_MAX_NON_SAMPLER_BINDINGS,
        ));
        let events = Arc::new(Mutex::new(Vec::new()));
        core.register_draw_pipeline_factory({
            let events = events.clone();
            move |_| {
                events
                    .lock()
                    .expect("test lock is not poisoned")
                    .push("create");
                Probe(events)
            }
        });
        core.register_compute_pipeline_factory({
            let events = events.clone();
            move |_| {
                events
                    .lock()
                    .expect("test lock is not poisoned")
                    .push("create compute");
                Probe(events)
            }
        });
        let render = |core: &mut RenderCore, graph| {
            core.render(
                graph,
                #[cfg(feature = "debug-dirty-overlay")]
                &[],
            );
        };
        render(&mut core, RenderGraph::default());
        assert!(events.lock().expect("test lock is not poisoned").is_empty());
        let mut fragment = crate::render_graph::RenderFragment::default();
        fragment.push_draw_command(SampleCommand(None));
        let mut graph = crate::render_graph::RenderGraphBuilder::new();
        graph.append_fragment(
            &fragment,
            DrawGeometry::from_position_size(PxPosition::ZERO, PxSize::new(Px(16), Px(16))),
            1.0,
        );
        let graph = graph.finish();
        render(&mut core, graph.clone());
        render(&mut core, graph);
        assert_eq!(
            *events.lock().expect("test lock is not poisoned"),
            [
                "create", "begin", "prepare", "draw", "end", "begin", "prepare", "draw", "end"
            ]
        );
        events.lock().expect("test lock is not poisoned").clear();
        let mut fragment = crate::render_graph::RenderFragment::default();
        fragment.push_compute_command(ComputeProbe);
        let mut graph = crate::render_graph::RenderGraphBuilder::new();
        graph.append_fragment(
            &fragment,
            DrawGeometry::from_position_size(PxPosition::ZERO, PxSize::new(Px(16), Px(16))),
            1.0,
        );
        render(&mut core, graph.finish());
        assert_eq!(
            *events.lock().expect("test lock is not poisoned"),
            ["create compute", "begin", "compute", "end"]
        );
    }

    fn sampled_draw(command: &SampleCommand, position: PxPosition) -> DrawOrClip<'_> {
        let size = PxSize::new(Px(50), Px(50));
        DrawOrClip::Draw(crate::render_pass::DrawCommandWithMetadata {
            command,
            type_id: std::any::TypeId::of::<SampleCommand>(),
            geometry: DrawGeometry::from_position_size(position, size),
            draw_rect: PxRect::from_position_size(position, size),
        })
    }

    #[test]
    fn scene_capture_unions_sampling_regions_without_applying_draw_clips() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let local = SampleCommand(Some(SampleRegion::uniform_padding_local(Px(10))));
        let absolute = SampleCommand(Some(SampleRegion::Absolute(PxRect::new(
            Px(300),
            Px(100),
            Px(20),
            Px(20),
        ))));
        let commands = [
            DrawOrClip::Clip(ClipOps::Push(PxRect::new(Px(100), Px(100), Px(1), Px(1)))),
            sampled_draw(&local, PxPosition::new(Px(100), Px(100))),
            sampled_draw(&absolute, PxPosition::ZERO),
        ];
        assert_eq!(
            scene_sampling_rect(&commands, PxSize::new(Px(400), Px(400))),
            Some(PxRect::new(Px(90), Px(90), Px(230), Px(70)))
        );
    }

    #[test]
    fn scene_capture_rounds_fractional_sampling_edges_outward() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let local = SampleCommand(Some(SampleRegion::uniform_padding_local(Px(10))));
        let commands = [sampled_draw(
            &local,
            PxPosition::from_f32_xy(100.25, 200.75),
        )];
        assert_eq!(
            scene_sampling_rect(&commands, PxSize::new(Px(400), Px(400))),
            Some(PxRect::new(Px(90), Px(190), Px(71), Px(71)))
        );
    }

    #[test]
    fn scene_capture_clamps_regions_at_screen_edges() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let local = SampleCommand(Some(SampleRegion::uniform_padding_local(Px(10))));
        let commands = [sampled_draw(&local, PxPosition::from_f32_xy(-5.25, -6.75))];
        assert_eq!(
            scene_sampling_rect(&commands, PxSize::new(Px(400), Px(400))),
            Some(PxRect::new(Px::ZERO, Px::ZERO, Px(55), Px(54)))
        );
    }

    #[test]
    fn scene_capture_preserves_global_and_skips_non_reading_draws() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target_size = PxSize::new(Px(400), Px(400));
        assert_eq!(
            scene_sampling_rect(
                &[sampled_draw(
                    &SampleCommand(Some(SampleRegion::Global)),
                    PxPosition::ZERO
                )],
                target_size
            ),
            Some(PxRect::new(Px::ZERO, Px::ZERO, Px(400), Px(400)))
        );
        let non_reading = SampleCommand(None);
        let local = SampleCommand(Some(SampleRegion::uniform_padding_local(Px(10))));
        assert_eq!(
            scene_sampling_rect(&[sampled_draw(&non_reading, PxPosition::ZERO)], target_size),
            Some(PxRect::ZERO)
        );
        assert_eq!(
            scene_sampling_rect(
                &[
                    sampled_draw(&non_reading, PxPosition::ZERO),
                    sampled_draw(&local, PxPosition::from_f32_xy(100.0, 200.0)),
                ],
                target_size
            ),
            Some(PxRect::new(Px(90), Px(190), Px(70), Px(70)))
        );
    }

    #[test]
    fn sparse_scene_copy_splits_disjoint_bands_and_merges_nearby_rects() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target_size = PxSize::new(Px(1440), Px(2700));
        let top = SampleCommand(Some(SampleRegion::Absolute(PxRect::new(
            Px(800),
            Px(0),
            Px(640),
            Px(233),
        ))));
        let bottom = SampleCommand(Some(SampleRegion::Absolute(PxRect::new(
            Px(0),
            Px(2376),
            Px(1440),
            Px(324),
        ))));
        let (bbox, rects) = collect_scene_copy_rects(
            &[
                sampled_draw(&top, PxPosition::ZERO),
                sampled_draw(&bottom, PxPosition::ZERO),
            ],
            target_size,
        );
        assert_eq!(bbox, PxRect::new(Px(0), Px(0), Px(1440), Px(2700)));
        assert_eq!(
            rects.as_slice(),
            &[
                PxRect::new(Px(800), Px(0), Px(640), Px(233)),
                PxRect::new(Px(0), Px(2376), Px(1440), Px(324)),
            ]
        );

        let near_a = SampleCommand(Some(SampleRegion::Absolute(PxRect::new(
            Px(0),
            Px(0),
            Px(200),
            Px(200),
        ))));
        let near_b = SampleCommand(Some(SampleRegion::Absolute(PxRect::new(
            Px(180),
            Px(0),
            Px(200),
            Px(200),
        ))));
        let (bbox, rects) = collect_scene_copy_rects(
            &[
                sampled_draw(&near_a, PxPosition::ZERO),
                sampled_draw(&near_b, PxPosition::ZERO),
            ],
            target_size,
        );
        assert_eq!(bbox, PxRect::new(Px(0), Px(0), Px(380), Px(200)));
        assert_eq!(rects.as_slice(), &[bbox]);
    }

    #[test]
    fn apply_clip_to_batch_rect_intersects_full_clip_stack() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target_size = PxSize::new(Px(400), Px(400));
        let clip_stack = [
            PxRect::new(Px(0), Px(0), Px(200), Px(200)),
            PxRect::new(Px(50), Px(50), Px(200), Px(200)),
        ];
        let mut batch_rect = Some(PxRect::new(Px(25), Px(25), Px(200), Px(200)));

        let (clip_rect, should_submit) =
            apply_clip_to_batch_rect(&clip_stack, &mut batch_rect, target_size);

        assert!(should_submit);
        assert_eq!(
            clip_rect,
            Some(PxRect::new(Px(50), Px(50), Px(150), Px(150)))
        );
        assert_eq!(
            batch_rect,
            Some(PxRect::new(Px(50), Px(50), Px(150), Px(150)))
        );
    }

    #[test]
    fn apply_clip_to_batch_rect_drops_batch_when_nested_clips_do_not_overlap() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target_size = PxSize::new(Px(400), Px(400));
        let clip_stack = [
            PxRect::new(Px(0), Px(0), Px(100), Px(100)),
            PxRect::new(Px(200), Px(200), Px(100), Px(100)),
        ];
        let mut batch_rect = Some(PxRect::new(Px(0), Px(0), Px(300), Px(300)));

        let (clip_rect, should_submit) =
            apply_clip_to_batch_rect(&clip_stack, &mut batch_rect, target_size);

        assert!(!should_submit);
        assert_eq!(clip_rect, None);
        assert_eq!(batch_rect, None);
    }

    #[test]
    fn collect_scene_copy_rects_keeps_many_scattered_regions_disjoint() {
        let target_size = PxSize::new(Px(1284), Px(2778));
        let commands: Vec<SampleCommand> = (0..16)
            .map(|i| {
                let x = (i % 2) * 700 + 24;
                let y = (i / 2) * 320 + 24;
                SampleCommand(Some(SampleRegion::Absolute(PxRect::new(
                    Px(x),
                    Px(y),
                    Px(180),
                    Px(48),
                ))))
            })
            .collect();
        let ops: Vec<DrawOrClip<'_>> = commands
            .iter()
            .map(|cmd| sampled_draw(cmd, PxPosition::ZERO))
            .collect();

        let (bbox, rects) = collect_scene_copy_rects(&ops, target_size);
        let copied_area: i64 = rects.iter().map(|&r| rect_area(r)).sum();
        assert!(
            rects.len() == 16,
            "expected scattered sample regions to remain disjoint, got {}",
            rects.len()
        );
        assert!(
            copied_area * 4 < rect_area(bbox),
            "copied area {copied_area} should stay far below bbox area {}",
            rect_area(bbox)
        );
    }
}
