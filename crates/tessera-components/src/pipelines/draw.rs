use tessera_ui::render::PipelineContext;

use crate::pipelines::{
    checkmark::pipeline::CheckmarkPipeline,
    divider::DividerPipeline,
    image::pipeline::ImagePipeline,
    image_vector::pipeline::ImageVectorPipeline,
    linear_wave::pipeline::LinearWavePipeline,
    liquid_glass::{lens::LiquidLensPipeline, pipeline::LiquidGlassPipeline},
    loading_shape::pipeline::LoadingShapePipeline,
    overscroll_stretch::pipeline::OverscrollStretchPipeline,
    path_stroke::pipeline::PathStrokePipeline,
    perceptual_fill::{
        PerceptualDialPipeline, PerceptualFillPipeline, PerceptualSpokesPipeline,
        PerceptualSweepPipeline,
    },
    progress_arc::pipeline::ProgressArcPipeline,
    shape::pipeline::ShapePipeline,
    simple_rect::pipeline::SimpleRectPipeline,
    text::pipeline::{TextPipeline, perceptual::PerceptualTextPipeline},
};

pub(super) fn register(context: &mut PipelineContext<'_>) {
    context.register_draw_pipeline_factory(|resources| {
        PerceptualSweepPipeline::new(
            resources.device,
            resources.surface_config.format,
            resources.srgb_blend_format,
            resources.sample_count,
        )
    });
    context.register_draw_pipeline_factory(|resources| {
        PerceptualFillPipeline::new(
            resources.device,
            resources.surface_config.format,
            resources.srgb_blend_format,
            resources.sample_count,
        )
    });
    context.register_draw_pipeline_factory(|resources| {
        PerceptualDialPipeline::new(
            resources.device,
            resources.surface_config.format,
            resources.srgb_blend_format,
            resources.sample_count,
        )
    });
    context.register_draw_pipeline_factory(|resources| {
        PerceptualSpokesPipeline::new(
            resources.device,
            resources.surface_config.format,
            resources.srgb_blend_format,
            resources.sample_count,
        )
    });
    context.register_draw_pipeline_factory(|resources| {
        SimpleRectPipeline::new(
            resources.device,
            resources.surface_config,
            resources.pipeline_cache,
            resources.sample_count,
        )
    });

    context.register_draw_pipeline_factory(|resources| {
        DividerPipeline::new(
            resources.graphics,
            resources.pipeline_cache,
            resources.surface_config,
            resources.sample_count,
        )
    });

    context.register_draw_pipeline_factory(|resources| {
        ShapePipeline::new(
            resources.graphics,
            resources.surface_config,
            resources.pipeline_cache,
            resources.sample_count,
        )
        .with_srgb_blend(
            resources.graphics,
            resources.srgb_blend_format,
            resources.pipeline_cache,
            resources.sample_count,
        )
    });

    context.register_draw_pipeline_factory(|resources| {
        ProgressArcPipeline::new(
            resources.device,
            resources.surface_config,
            resources.pipeline_cache,
            resources.sample_count,
        )
        .with_srgb_blend(
            resources.device,
            resources.srgb_blend_format,
            resources.pipeline_cache,
            resources.sample_count,
        )
    });

    context.register_draw_pipeline_factory(|resources| {
        CheckmarkPipeline::new(
            resources.graphics,
            resources.pipeline_cache,
            resources.surface_config,
            resources.sample_count,
        )
    });

    context.register_draw_pipeline_factory(|resources| {
        TextPipeline::new(
            resources.device,
            resources.queue,
            resources.surface_config,
            resources.sample_count,
        )
    });

    context.register_draw_pipeline_factory(|resources| {
        PerceptualTextPipeline::new(
            resources.device,
            resources.surface_config.format,
            resources.srgb_blend_format,
            resources.sample_count,
        )
    });

    context.register_draw_pipeline_factory(|resources| {
        LiquidGlassPipeline::new(
            resources.device,
            resources.pipeline_cache,
            resources.surface_config,
            resources.srgb_blend_format,
            resources.sample_count,
        )
    });

    context.register_draw_pipeline_factory(|resources| {
        LiquidLensPipeline::new(
            resources.device,
            resources.pipeline_cache,
            resources.surface_config,
            resources.srgb_blend_format,
            resources.sample_count,
        )
    });

    context.register_draw_pipeline_factory(|resources| {
        ImagePipeline::new(
            resources.graphics,
            resources.surface_config,
            resources.pipeline_cache,
            resources.sample_count,
        )
        .with_srgb_blend(
            resources.graphics,
            resources.srgb_blend_format,
            resources.pipeline_cache,
            resources.sample_count,
        )
    });

    context.register_draw_pipeline_factory(|resources| {
        ImageVectorPipeline::new(
            resources.graphics,
            resources.surface_config,
            resources.pipeline_cache,
            resources.sample_count,
        )
        .with_srgb_blend(
            resources.graphics,
            resources.srgb_blend_format,
            resources.pipeline_cache,
            resources.sample_count,
        )
    });

    context.register_draw_pipeline_factory(|resources| {
        LoadingShapePipeline::new(
            resources.graphics,
            resources.surface_config,
            resources.pipeline_cache,
            resources.sample_count,
        )
    });

    context.register_draw_pipeline_factory(|resources| {
        LinearWavePipeline::new(
            resources.graphics,
            resources.surface_config,
            resources.pipeline_cache,
            resources.sample_count,
        )
    });

    context.register_draw_pipeline_factory(|resources| {
        PathStrokePipeline::new(
            resources.graphics,
            resources.surface_config,
            resources.pipeline_cache,
            resources.sample_count,
        )
    });

    context.register_draw_pipeline_factory(|resources| {
        OverscrollStretchPipeline::new(
            resources.device,
            resources.pipeline_cache,
            resources.surface_config,
            resources.sample_count,
        )
    });
}
