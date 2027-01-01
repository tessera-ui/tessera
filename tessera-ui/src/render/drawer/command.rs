//! Draw command traits and barrier requirements.

use std::any::Any;

use dyn_clone::DynClone;

use crate::{
    px::PxRect,
    render_graph::DrawGeometry,
    render_scene::{DrawRegion, PaddingRect, SampleRegion},
};

/// Hardware blending color space preferred by a draw command.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum DrawBlendSpace {
    /// Blend in linear color space against the default scene attachment.
    #[default]
    Linear,
    /// Blend in encoded sRGB color space using a non-sRGB view aliasing the
    /// scene target when view-format aliasing is supported, avoiding a scene
    /// snapshot copy. Falls back to [`DrawCommand::sample_region`] otherwise.
    Srgb,
}

/// Trait for graphics rendering commands that can be processed by draw
/// pipelines.
///
/// Implement this trait for structs that represent graphics operations such as
/// shape drawing, text rendering, image display, or custom visual effects.
///
/// # Example
///
/// ```
/// use tessera_ui::render::DrawCommand;
///
/// #[derive(Clone, PartialEq)]
/// struct RectangleCommand {
///     color: [f32; 4],
///     corner_radius: f32,
/// }
///
/// impl DrawCommand for RectangleCommand {
///     fn apply_opacity(&mut self, opacity: f32) {
///         self.color[3] *= opacity.clamp(0.0, 1.0);
///     }
/// }
/// ```
pub trait DrawCommand: DynClone + Any + Send + Sync {
    /// Whether unchanged commands can keep their pixels between frames.
    ///
    /// Opt in only when every visual change invalidates the command's paint
    /// fragment or geometry. Leave this disabled for commands whose textures or
    /// other resources can change independently, including deferred uploads.
    /// Applying opacity must preserve the declared draw and sampling regions.
    fn supports_partial_redraw(&self) -> bool {
        false
    }

    /// Preferred hardware blending space for this command when supported by
    /// the render target. Commands returning [`DrawBlendSpace::Srgb`] run in a
    /// non-sRGB view aliasing the scene target without sampling the scene when
    /// view-format aliasing is available, falling back to [`Self::sample_region`]
    /// otherwise.
    fn blend_space(&self) -> DrawBlendSpace {
        DrawBlendSpace::Linear
    }

    /// Returns whether this command can also execute inside a
    /// [`DrawBlendSpace::Srgb`] render pass to avoid splitting passes around
    /// sRGB-blending neighbors. Purely linear scenes keep it in
    /// [`DrawBlendSpace::Linear`].
    fn supports_srgb_blend(&self) -> bool {
        false
    }

    /// Returns whether this command still samples the scene texture when
    /// scheduled in [`DrawBlendSpace::Srgb`].
    fn samples_scene_in_srgb_blend(&self) -> bool {
        false
    }

    /// Specifies sample requirements for this draw operation.
    ///
    /// Defaults to `None` (no scene sampling).
    fn sample_region(&self) -> Option<SampleRegion> {
        None
    }

    /// Specifies the drawing region for this command.
    ///
    /// Defaults to the command's own bounds.
    fn draw_region(&self) -> DrawRegion {
        DrawRegion::PaddedLocal(PaddingRect::ZERO)
    }

    /// Applies an opacity multiplier to this command.
    ///
    /// In most cases you must implement this on your command to support
    /// opacity changes in the UI.
    fn apply_opacity(&mut self, opacity: f32);

    /// Returns an absolute rectangle used for ordering decisions.
    ///
    /// The default implementation returns `None`, which falls back to the draw
    /// region derived from the command size and position.
    fn ordering_rect(&self, _geometry: DrawGeometry) -> Option<PxRect> {
        None
    }

    /// Returns an inscribed window-space rectangle that this command fills with
    /// fully opaque pixels (`alpha == 1.0`), when known conservatively.
    fn opaque_rect(&self, _geometry: DrawGeometry) -> Option<PxRect> {
        None
    }
}

impl dyn DrawCommand {
    /// Returns this command as `&dyn Any`.
    #[inline]
    pub fn as_any(&self) -> &dyn Any {
        self
    }

    /// Returns this command as `&mut dyn Any`.
    #[inline]
    pub fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    /// Returns `true` if the boxed command has concrete type `T`.
    #[inline]
    pub fn is<T: DrawCommand>(&self) -> bool {
        self.as_any().is::<T>()
    }

    /// Returns a reference to the concrete command if it has type `T`.
    #[inline]
    pub fn downcast_ref<T: DrawCommand>(&self) -> Option<&T> {
        self.as_any().downcast_ref::<T>()
    }

    /// Returns a mutable reference to the concrete command if it has type `T`.
    #[inline]
    pub fn downcast_mut<T: DrawCommand>(&mut self) -> Option<&mut T> {
        self.as_any_mut().downcast_mut::<T>()
    }
}

dyn_clone::clone_trait_object!(DrawCommand);
