use std::time::Duration;

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Color, Dp, DrawModifierContent, DrawModifierContext, DrawModifierNode, Modifier, State,
    accesskit::Role,
    launch,
    layout::{Stack, layout},
    modifier::ModifierCapabilityExt as _,
    remember, tessera, use_context, with_frame_time,
};

use crate::pipelines::perceptual_fill::PerceptualSpokesCommand;

use super::theme::{Appearance, ControlSize, CupertinoIdiom, CupertinoTheme};

/// Size of an indeterminate [`progress_spinner`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum SpinnerSize {
    /// 32 dp diameter on desktop, 20 dp on touch.
    #[default]
    Regular,
    /// 16 dp diameter.
    Small,
    /// 10 dp diameter.
    Mini,
    /// 37 dp diameter (iOS large activity indicator).
    Large,
}

impl From<ControlSize> for SpinnerSize {
    fn from(size: ControlSize) -> Self {
        match size {
            ControlSize::Mini => Self::Mini,
            ControlSize::Small => Self::Small,
            ControlSize::Regular => Self::Regular,
            ControlSize::Large | ControlSize::ExtraLarge => Self::Regular,
        }
    }
}

impl SpinnerSize {
    fn from_control_size(size: ControlSize, is_touch: bool) -> Self {
        if is_touch {
            match size {
                ControlSize::Mini => Self::Mini,
                ControlSize::Small => Self::Small,
                ControlSize::Regular => Self::Regular,
                ControlSize::Large | ControlSize::ExtraLarge => Self::Large,
            }
        } else {
            Self::from(size)
        }
    }

    fn diameter(self, is_touch: bool) -> Dp {
        match self {
            Self::Large => Dp(37.0),
            Self::Regular => {
                if is_touch {
                    Dp(20.0)
                } else {
                    Dp(32.0)
                }
            }
            Self::Small => Dp(16.0),
            Self::Mini => Dp(10.0),
        }
    }

    fn spoke_profile(self, is_touch: bool) -> ([f64; 3], f32, f32) {
        if is_touch {
            return match self {
                Self::Large => ([9.25, 16.5, 2.1], 0.80, 1.0),
                Self::Regular => ([5.0, 9.0, 1.15], 0.70, 1.0),
                Self::Small => ([4.0, 6.75, 1.0], 0.60, 1.0),
                Self::Mini => ([2.464, 4.285, 0.576], 0.67, 1.0),
            };
        }
        match self {
            Self::Large => ([9.25, 16.5, 2.1], 0.80, 0.597),
            Self::Regular => ([8.0, 13.99, 1.814], 0.80, 0.597),
            Self::Small => ([4.0, 6.75, 1.0], 0.6, 0.54),
            Self::Mini => ([2.464, 4.285, 0.576], 0.67, 0.575),
        }
    }
}

const STEPS: u128 = 24;
const PERIOD: Duration = Duration::from_millis(800);

fn phase_at(elapsed: Duration) -> u8 {
    let period = PERIOD.as_nanos();
    (elapsed.as_nanos() % period * STEPS / period) as u8
}

fn spoke_weights(phase: u8, opacity: f32) -> [f32; 8] {
    // All sizes share the same light-up and fade envelope. The offsets keep
    // the peak aligned to each spoke within a discrete animation step.
    const PEAK_OFFSETS: [f32; 8] = [-0.09, 0.11, 0.03, -0.24, -0.40, -0.58, -0.40, -0.24];
    const RISE: f32 = 3.13;
    std::array::from_fn(|i| {
        let age = (f32::from(phase) - 3.0 * i as f32 - PEAK_OFFSETS[i]).rem_euclid(STEPS as f32);
        let fade = (age / (STEPS as f32 - RISE)).min((STEPS as f32 - age) / RISE);
        (1.0 - 0.888 * fade) * opacity
    })
}

#[derive(Clone, PartialEq)]
struct SpinnerPaint {
    size: SpinnerSize,
    is_touch: bool,
    tint: Color,
    phase: Option<State<u8>>,
}

impl DrawModifierNode for SpinnerPaint {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let mut metadata = context.render_input.metadata_mut();
        if let Some(size) = metadata.computed_data() {
            let extent = size.width.min(size.height).to_f32();
            if extent > 0.0 {
                let (profile, edge_width_px, opacity) = self.size.spoke_profile(self.is_touch);
                let fit = (extent / self.size.diameter(self.is_touch).to_pixels_f32()).min(1.0);
                let [inner, outer, radius] = profile.map(|value| Dp(value * f64::from(fit)));
                metadata
                    .fragment_mut()
                    .push_draw_command(PerceptualSpokesCommand {
                        tint: self.tint,
                        inner,
                        outer,
                        radius,
                        edge_width_px,
                        weights: spoke_weights(self.phase.map_or(0, |phase| phase.get()), opacity),
                    });
            }
        }
        content.draw(context.render_input);
    }
}

/// The indeterminate circular style of [`progress_view`](super::progress::progress_view).
#[tessera]
pub(super) fn progress_spinner(
    running: bool,
    displayed_when_stopped: Option<bool>,
    size: Option<SpinnerSize>,
    control_size: Option<ControlSize>,
    tint: Option<Color>,
    include_semantics: Option<bool>,
    modifier: Option<Modifier>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let is_touch = use_context::<CupertinoIdiom>().is_some_and(|idiom| idiom.get().is_touch());
    let size = size
        .or_else(|| control_size.map(|cs| SpinnerSize::from_control_size(cs, is_touch)))
        .unwrap_or_default();
    let diameter = size.diameter(is_touch);
    let mut modifier = modifier.unwrap_or_default().size(diameter, diameter);
    if running || displayed_when_stopped.unwrap_or(true) {
        let theme = use_context::<CupertinoTheme>()
            .map(|theme| theme.get())
            .unwrap_or_default();
        let dark = theme.appearance == Appearance::Dark;
        let tint = tint.unwrap_or(if is_touch {
            theme.secondary_label_color()
        } else if dark {
            Color::WHITE
        } else {
            Color::BLACK
        });
        let phase = if running {
            let phase = remember(|| 0);
            launch((), async move {
                let mut origin = None;
                loop {
                    with_frame_time(|now| {
                        let start = *origin.get_or_insert(now);
                        phase.set_if_changed(phase_at(now.saturating_duration_since(start)));
                    })
                    .await;
                }
            });
            Some(phase)
        } else {
            None
        };
        if include_semantics.unwrap_or(true) {
            modifier = modifier.clear_and_set_semantics(SemanticsArgs {
                role: Some(Role::ProgressIndicator),
                label: accessibility_label,
                description: accessibility_description,
                ..Default::default()
            });
        }
        modifier = modifier.push_draw(SpinnerPaint {
            size,
            is_touch,
            tint,
            phase,
        });
    }
    layout(Stack).modifier(modifier);
}
