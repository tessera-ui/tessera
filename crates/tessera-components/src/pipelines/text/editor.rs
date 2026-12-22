use std::{ops::Range, sync::Arc};

use icu_segmenter::GraphemeClusterSegmenter;
#[cfg(test)]
use parley::PositionedLayoutItem;
use parley::{Affinity, Alignment, Cursor, Layout, Selection};
use tessera_ui::Color;

use super::{
    atlas::TextBrush,
    command::TextConstraint,
    pipeline::{TextData, TextFormat, color_to_srgb_rgba, shape_parley_layout, shaping_engine},
};

/// Horizontal alignment for text layout and editing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum TextAlign {
    #[default]
    Start,
    Center,
    #[allow(dead_code)]
    End,
}

impl TextAlign {
    pub(crate) const fn to_parley(self) -> Alignment {
        match self {
            Self::Start => Alignment::Start,
            Self::Center => Alignment::Center,
            Self::End => Alignment::End,
        }
    }
}

/// Wrapping mode for editable text buffers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum TextWrapMode {
    None,
    #[default]
    WordOrGlyph,
}

/// Scroll offset for editable text buffers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct TextScroll {
    pub(crate) horizontal: f32,
    pub(crate) vertical: f32,
}

/// Navigation motions supported by [`TextEditBuffer`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TextEditMotion {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    #[allow(dead_code)]
    SoftHome,
    #[allow(dead_code)]
    SoftEnd,
    LeftWord,
    RightWord,
    PageUp,
    PageDown,
    BufferStart,
    BufferEnd,
    #[allow(dead_code)]
    Vertical(i32),
}

/// Editing and pointer actions applied to [`TextEditBuffer`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code)]
pub(crate) enum TextEditAction {
    Insert(char),
    Enter,
    Backspace,
    Delete,
    Escape,
    Motion(TextEditMotion),
    Click { x: f32, y: f32 },
    DoubleClick { x: f32, y: f32 },
    TripleClick { x: f32, y: f32 },
    Drag { x: f32, y: f32 },
}

/// Parley-backed editable text buffer with selection, motion, and hit testing.
#[derive(Clone)]
pub(crate) struct TextEditBuffer {
    text: String,
    format: TextFormat,
    text_color: Color,
    wrap: TextWrapMode,
    alignment: TextAlign,
    scroll: TextScroll,
    max_width: Option<f32>,
    max_height: Option<f32>,
    anchor_offset: usize,
    cursor_offset: usize,
    affinity: Affinity,
    layout: Option<Arc<Layout<TextBrush>>>,
    layout_revision: u32,
}

impl TextEditBuffer {
    pub(crate) fn new(format: TextFormat, text_color: Color) -> Self {
        Self {
            text: String::new(),
            format,
            text_color,
            wrap: TextWrapMode::WordOrGlyph,
            alignment: TextAlign::Start,
            scroll: TextScroll::default(),
            max_width: None,
            max_height: None,
            anchor_offset: 0,
            cursor_offset: 0,
            affinity: Affinity::Downstream,
            layout: None,
            layout_revision: 0,
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn format(&self) -> TextFormat {
        self.format
    }

    pub(crate) fn line_height(&self) -> f32 {
        self.format.line_height()
    }

    pub(crate) fn scroll(&self) -> TextScroll {
        self.scroll
    }

    pub(crate) fn alignment(&self) -> TextAlign {
        self.alignment
    }

    pub(crate) fn cursor_offset(&self) -> usize {
        clamp_char_boundary(&self.text, self.cursor_offset)
    }

    pub(crate) fn selection_bounds(&self) -> Option<(usize, usize)> {
        let a = clamp_char_boundary(&self.text, self.anchor_offset);
        let b = clamp_char_boundary(&self.text, self.cursor_offset);
        (a != b).then_some((a.min(b), a.max(b)))
    }

    pub(crate) fn set_cursor_offset(&mut self, offset: usize) {
        let clamped = clamp_char_boundary(&self.text, offset);
        self.anchor_offset = clamped;
        self.cursor_offset = clamped;
    }

    pub(crate) fn set_selection_offsets(&mut self, anchor: usize, cursor: usize) {
        self.anchor_offset = clamp_char_boundary(&self.text, anchor);
        self.cursor_offset = clamp_char_boundary(&self.text, cursor);
    }

    pub(crate) fn clear_selection(&mut self) {
        self.anchor_offset = self.cursor_offset();
    }

    pub(crate) fn select_all(&mut self) {
        self.anchor_offset = 0;
        self.cursor_offset = self.text.len();
    }

    pub(crate) fn set_text(&mut self, text: impl Into<String>) {
        let next = text.into();
        if self.text != next {
            self.text = next;
            self.layout = None;
        }
        self.anchor_offset = clamp_char_boundary(&self.text, self.anchor_offset);
        self.cursor_offset = clamp_char_boundary(&self.text, self.cursor_offset);
    }

    pub(crate) fn set_format(&mut self, format: TextFormat) {
        if self.format != format {
            self.format = format;
            self.layout = None;
        }
    }

    pub(crate) fn set_text_color(&mut self, color: Color) {
        self.text_color = color;
    }

    pub(crate) fn set_wrap(&mut self, wrap: TextWrapMode) {
        if self.wrap != wrap {
            self.wrap = wrap;
            self.layout = None;
        }
    }

    pub(crate) fn set_alignment(&mut self, alignment: TextAlign) {
        if self.alignment != alignment {
            self.alignment = alignment;
            self.layout = None;
        }
    }

    pub(crate) fn set_scroll(&mut self, scroll: TextScroll) {
        self.scroll = scroll;
    }

    pub(crate) fn invalidate_layout(&mut self) {
        self.layout = None;
    }

    pub(crate) fn max_width(&self) -> Option<f32> {
        self.max_width
    }

    pub(crate) fn max_height(&self) -> Option<f32> {
        self.max_height
    }

    pub(crate) fn resize(&mut self, constraint: &TextConstraint) {
        if self.max_width != constraint.max_width || self.max_height != constraint.max_height {
            self.max_width = constraint.max_width;
            self.max_height = constraint.max_height;
            self.layout = None;
        }
    }

    pub(crate) fn ensure_layout(&mut self) -> Arc<Layout<TextBrush>> {
        let current_revision = super::pipeline::current_font_revision();
        if let Some(layout) = &self.layout
            && self.layout_revision == current_revision
        {
            return Arc::clone(layout);
        }
        let mut engine = shaping_engine();
        let break_width = match self.wrap {
            TextWrapMode::None => None,
            TextWrapMode::WordOrGlyph => self.max_width,
        };
        let layout = Arc::new(shape_parley_layout(
            &mut engine,
            &self.text,
            self.format,
            break_width,
            self.alignment.to_parley(),
            TextBrush::new(color_to_srgb_rgba(self.text_color), 0),
            false,
        ));
        self.layout = Some(Arc::clone(&layout));
        self.layout_revision = current_revision;
        layout
    }

    fn current_selection(&self, layout: &Layout<TextBrush>) -> Selection {
        let anchor = Cursor::from_byte_index(
            layout,
            clamp_char_boundary(&self.text, self.anchor_offset),
            self.affinity,
        );
        let focus = Cursor::from_byte_index(
            layout,
            clamp_char_boundary(&self.text, self.cursor_offset),
            self.affinity,
        );
        Selection::new(anchor, focus)
    }

    fn apply_selection(&mut self, selection: Selection) {
        self.anchor_offset = clamp_char_boundary(&self.text, selection.anchor().index());
        self.cursor_offset = clamp_char_boundary(&self.text, selection.focus().index());
        self.affinity = selection.focus().affinity();
    }

    fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection_bounds() else {
            return false;
        };
        self.text.replace_range(start..end, "");
        self.anchor_offset = start;
        self.cursor_offset = start;
        self.layout = None;
        true
    }

    pub(crate) fn apply_action(&mut self, action: TextEditAction) {
        match action {
            TextEditAction::Insert(ch) => {
                self.delete_selection();
                let pos = self.cursor_offset();
                self.text.insert(pos, ch);
                let next = pos + ch.len_utf8();
                self.anchor_offset = next;
                self.cursor_offset = next;
                self.affinity = Affinity::Downstream;
                self.layout = None;
            }
            TextEditAction::Enter => {
                self.apply_action(TextEditAction::Insert('\n'));
            }
            TextEditAction::Backspace => {
                if !self.delete_selection() {
                    let pos = self.cursor_offset();
                    if pos > 0 {
                        let prev = prev_grapheme_boundary(&self.text, pos);
                        self.text.replace_range(prev..pos, "");
                        self.anchor_offset = prev;
                        self.cursor_offset = prev;
                        self.layout = None;
                    }
                }
            }
            TextEditAction::Delete => {
                if !self.delete_selection() {
                    let pos = self.cursor_offset();
                    if pos < self.text.len() {
                        let next = next_grapheme_boundary(&self.text, pos);
                        self.text.replace_range(pos..next, "");
                        self.anchor_offset = pos;
                        self.cursor_offset = pos;
                        self.layout = None;
                    }
                }
            }
            TextEditAction::Escape => {
                self.clear_selection();
            }
            TextEditAction::Motion(motion) => {
                let mut preferred_x = None;
                if let Some(target) = self.motion_target_offset(motion, &mut preferred_x) {
                    self.set_cursor_offset(target);
                }
            }
            TextEditAction::Click { x, y } => {
                let layout = self.ensure_layout();
                let sel = Selection::from_point(
                    &layout,
                    x + self.scroll.horizontal,
                    y + self.scroll.vertical,
                );
                self.apply_selection(sel);
            }
            TextEditAction::DoubleClick { x, y } => {
                let layout = self.ensure_layout();
                let sel = Selection::word_from_point(
                    &layout,
                    x + self.scroll.horizontal,
                    y + self.scroll.vertical,
                );
                self.apply_selection(sel);
            }
            TextEditAction::TripleClick { x, y } => {
                let layout = self.ensure_layout();
                let sel = Selection::hard_line_from_point(
                    &layout,
                    x + self.scroll.horizontal,
                    y + self.scroll.vertical,
                );
                self.apply_selection(sel);
            }
            TextEditAction::Drag { x, y } => {
                let layout = self.ensure_layout();
                let current = self.current_selection(&layout);
                let next = current.extend_to_point(
                    &layout,
                    x + self.scroll.horizontal,
                    y + self.scroll.vertical,
                );
                self.apply_selection(next);
            }
        }
    }

    pub(crate) fn motion_target_offset(
        &mut self,
        motion: TextEditMotion,
        preferred_x: &mut Option<f32>,
    ) -> Option<usize> {
        let layout = self.ensure_layout();
        let current = self.current_selection(&layout);
        let next = match motion {
            TextEditMotion::Left => {
                *preferred_x = None;
                current.previous_visual(&layout, false)
            }
            TextEditMotion::Right => {
                *preferred_x = None;
                current.next_visual(&layout, false)
            }
            TextEditMotion::LeftWord => {
                *preferred_x = None;
                current.previous_visual_word(&layout, false)
            }
            TextEditMotion::RightWord => {
                *preferred_x = None;
                current.next_visual_word(&layout, false)
            }
            TextEditMotion::Home | TextEditMotion::SoftHome => {
                *preferred_x = None;
                current.line_start(&layout, false)
            }
            TextEditMotion::End | TextEditMotion::SoftEnd => {
                *preferred_x = None;
                current.line_end(&layout, false)
            }
            TextEditMotion::BufferStart => {
                *preferred_x = None;
                return Some(0);
            }
            TextEditMotion::BufferEnd => {
                *preferred_x = None;
                return Some(self.text.len());
            }
            TextEditMotion::Up => {
                let bbox = current.focus().geometry(&layout, 1.0);
                let target_x = *preferred_x.get_or_insert(bbox.x0 as f32);
                let prev = current.previous_line(&layout, false);
                let prev_bbox = prev.focus().geometry(&layout, 1.0);
                if (prev_bbox.y0 - bbox.y0).abs() < 0.01 {
                    return Some(0);
                }
                Selection::from_point(
                    &layout,
                    target_x,
                    ((prev_bbox.y0 + prev_bbox.y1) * 0.5) as f32,
                )
            }
            TextEditMotion::Down => {
                let bbox = current.focus().geometry(&layout, 1.0);
                let target_x = *preferred_x.get_or_insert(bbox.x0 as f32);
                let down = current.next_line(&layout, false);
                let down_bbox = down.focus().geometry(&layout, 1.0);
                if (down_bbox.y0 - bbox.y0).abs() < 0.01 {
                    return Some(self.text.len());
                }
                Selection::from_point(
                    &layout,
                    target_x,
                    ((down_bbox.y0 + down_bbox.y1) * 0.5) as f32,
                )
            }
            TextEditMotion::PageUp => {
                let lines = ((self.max_height.unwrap_or(self.line_height())
                    / self.line_height().max(1.0))
                .floor() as isize)
                    .max(1);
                current.move_lines(&layout, -lines, false)
            }
            TextEditMotion::PageDown => {
                let lines = ((self.max_height.unwrap_or(self.line_height())
                    / self.line_height().max(1.0))
                .floor() as isize)
                    .max(1);
                current.move_lines(&layout, lines, false)
            }
            TextEditMotion::Vertical(delta_px) => {
                let bbox = current.focus().geometry(&layout, 1.0);
                let target_x = *preferred_x.get_or_insert(bbox.x0 as f32);
                let target_y = ((bbox.y0 + bbox.y1) * 0.5) as f32 + delta_px as f32;
                Selection::from_point(&layout, target_x, target_y)
            }
        };
        Some(clamp_char_boundary(&self.text, next.focus().index()))
    }

    pub(crate) fn hit_offset(&mut self, x: f32, y: f32) -> Option<usize> {
        let layout = self.ensure_layout();
        let target_x = x + self.scroll.horizontal;
        let raw_y = y + self.scroll.vertical;
        let mut closest_mid_y = None::<(f32, f32)>;
        for line in layout.lines() {
            let m = line.metrics();
            let line_top = m.block_min_coord;
            let line_bottom = m.block_max_coord;
            let line_mid_y = (line_top + line_bottom) * 0.5;
            if raw_y >= line_top && raw_y < line_bottom {
                let cursor = Cursor::from_point(&layout, target_x, line_mid_y);
                return Some(clamp_char_boundary(&self.text, cursor.index()));
            }
            let distance = if raw_y < line_top {
                line_top - raw_y
            } else {
                raw_y - line_bottom
            };
            match closest_mid_y {
                Some((best, _)) if best <= distance => {}
                _ => closest_mid_y = Some((distance, line_mid_y)),
            }
        }
        let target_y = closest_mid_y.map_or(raw_y, |(_, mid_y)| mid_y);
        let cursor = Cursor::from_point(&layout, target_x, target_y);
        Some(clamp_char_boundary(&self.text, cursor.index()))
    }

    pub(crate) fn cursor_position(&mut self) -> Option<(i32, i32)> {
        let layout = self.ensure_layout();
        let cursor = Cursor::from_byte_index(&layout, self.cursor_offset(), self.affinity);
        let bbox = cursor.geometry(&layout, 1.0);
        Some((
            (bbox.x0 as f32 - self.scroll.horizontal).round() as i32,
            (bbox.y0 as f32 - self.scroll.vertical).round() as i32,
        ))
    }

    #[cfg(test)]
    pub(crate) fn anchor_offset(&self) -> usize {
        clamp_char_boundary(&self.text, self.anchor_offset)
    }

    #[cfg(test)]
    pub(crate) fn cursor_position_at(&mut self, offset: usize) -> Option<(i32, i32)> {
        let layout = self.ensure_layout();
        let clamped = clamp_char_boundary(&self.text, offset);
        let cursor = Cursor::from_byte_index(&layout, clamped, Affinity::Downstream);
        let bbox = cursor.geometry(&layout, 1.0);
        Some((
            (bbox.x0 as f32 - self.scroll.horizontal).round() as i32,
            (bbox.y0 as f32 - self.scroll.vertical).round() as i32,
        ))
    }

    #[cfg(test)]
    pub(crate) fn second_line_start_offset(&mut self) -> Option<usize> {
        let layout = self.ensure_layout();
        layout.lines().nth(1).map(|line| line.text_range().start)
    }

    #[cfg(test)]
    pub(crate) fn first_glyph_weight(&mut self) -> Option<f32> {
        let layout = self.ensure_layout();
        layout.lines().next().and_then(|line| {
            line.items().find_map(|item| match item {
                PositionedLayoutItem::GlyphRun(gr) => Some(gr.run().font_attrs().weight.value()),
                _ => None,
            })
        })
    }

    pub(crate) fn cursor_rect_with_affinity(
        &mut self,
        offset: usize,
        affinity: Affinity,
    ) -> Option<(f32, f32, f32)> {
        let layout = self.ensure_layout();
        let clamped = clamp_char_boundary(&self.text, offset);
        let cursor = Cursor::from_byte_index(&layout, clamped, affinity);
        let bbox = cursor.geometry(&layout, 1.0);
        let height = ((bbox.y1 - bbox.y0) as f32).max(self.format.line_height());
        Some((bbox.x0 as f32, bbox.y0 as f32, height))
    }

    pub(crate) fn scroll_horizontal_by(&mut self, delta: f32) -> bool {
        let Some(viewport_width) = self.max_width else {
            return false;
        };
        let content_width = self.content_width();
        let max_horizontal = (content_width - viewport_width).max(0.0);
        let next_horizontal = (self.scroll.horizontal + delta).clamp(0.0, max_horizontal);
        if (next_horizontal - self.scroll.horizontal).abs() <= f32::EPSILON {
            return false;
        }
        self.scroll.horizontal = next_horizontal;
        true
    }

    pub(crate) fn has_horizontal_overflow(&mut self) -> bool {
        let Some(viewport_width) = self.max_width else {
            return false;
        };
        if viewport_width <= f32::EPSILON {
            return false;
        }
        self.content_width() - viewport_width > f32::EPSILON
    }

    pub(crate) fn ensure_cursor_visible(
        &mut self,
        single_line: bool,
        peek_margin_px: f32,
        cursor_width_px: f32,
    ) -> TextScroll {
        let offset = self.cursor_offset();
        let affinity = self.affinity;
        let content_width = self.content_width();
        let content_height = self.content_height();
        let Some((cursor_x, cursor_y, cursor_h)) = self.cursor_rect_with_affinity(offset, affinity)
        else {
            return self.scroll;
        };
        if single_line {
            if let Some(viewport_width) = self.max_width
                && viewport_width > f32::EPSILON
            {
                let max_horizontal = (content_width - viewport_width)
                    .max(self.scroll.horizontal)
                    .max(0.0);
                if max_horizontal > f32::EPSILON {
                    let margin = peek_margin_px.min(viewport_width * 0.25);
                    if cursor_x < self.scroll.horizontal + margin {
                        self.scroll.horizontal = (cursor_x - margin).clamp(0.0, max_horizontal);
                    } else if cursor_x + cursor_width_px
                        > self.scroll.horizontal + viewport_width - margin
                    {
                        self.scroll.horizontal = (cursor_x + cursor_width_px + margin
                            - viewport_width)
                            .clamp(0.0, max_horizontal);
                    }
                }
            }
        } else if let Some(viewport_height) = self.max_height
            && viewport_height > f32::EPSILON
        {
            let max_vertical = (content_height - viewport_height).max(0.0);
            if cursor_y < self.scroll.vertical {
                self.scroll.vertical = cursor_y.clamp(0.0, max_vertical);
            } else if cursor_y + cursor_h > self.scroll.vertical + viewport_height {
                self.scroll.vertical =
                    (cursor_y + cursor_h - viewport_height).clamp(0.0, max_vertical);
            }
        }
        self.scroll
    }

    pub(crate) fn selection_rects(&mut self) -> Vec<(f32, f32, f32, f32)> {
        let Some((start, end)) = self.selection_bounds() else {
            return Vec::new();
        };
        self.range_rects(start..end, true)
    }

    pub(crate) fn range_rects(
        &mut self,
        range: Range<usize>,
        include_newline_indicator: bool,
    ) -> Vec<(f32, f32, f32, f32)> {
        let start = clamp_char_boundary(&self.text, range.start);
        let end = clamp_char_boundary(&self.text, range.end);
        if start >= end {
            return Vec::new();
        }
        let layout = self.ensure_layout();
        let selection = Selection::new(
            Cursor::from_byte_index(&layout, start, Affinity::Downstream),
            Cursor::from_byte_index(&layout, end, Affinity::Upstream),
        );
        let mut rects: Vec<(f32, f32, f32, f32)> = selection
            .geometry(&layout)
            .into_iter()
            .filter_map(|(bbox, _)| {
                let w = (bbox.x1 - bbox.x0) as f32;
                let h = (bbox.y1 - bbox.y0) as f32;
                (w > 0.0 && h > 0.0).then_some((
                    bbox.x0 as f32 - self.scroll.horizontal,
                    bbox.y0 as f32 - self.scroll.vertical,
                    w,
                    h,
                ))
            })
            .collect();

        if include_newline_indicator {
            for line in layout.lines() {
                let line_range = line.text_range();
                if line_range.end > start
                    && line_range.end < end
                    && self
                        .text
                        .as_bytes()
                        .get(line_range.end.saturating_sub(1))
                        .is_some_and(|&b| b == b'\n')
                {
                    let m = line.metrics();
                    let line_top = m.block_min_coord - self.scroll.vertical;
                    let line_h =
                        (m.block_max_coord - m.block_min_coord).max(self.format.line_height());
                    let newline_w = (line_h * 0.35).round().max(4.0);
                    let mut extended = false;
                    for rect in rects.iter_mut().rev() {
                        if (rect.1 - line_top).abs() <= 1.0 {
                            rect.2 += newline_w;
                            extended = true;
                            break;
                        }
                    }
                    if !extended {
                        rects.push((-self.scroll.horizontal, line_top, newline_w, line_h));
                    }
                }
            }
        }
        rects
    }

    pub(crate) fn cached_content_width(&self) -> f32 {
        self.layout.as_ref().map_or(0.0, |l| l.full_width())
    }

    pub(crate) fn content_width(&mut self) -> f32 {
        self.ensure_layout().full_width()
    }

    pub(crate) fn content_height(&mut self) -> f32 {
        self.ensure_layout().height()
    }

    pub(crate) fn visual_line_tops(&mut self) -> Vec<f32> {
        let layout = self.ensure_layout();
        let mut tops: Vec<f32> = layout
            .lines()
            .map(|line| {
                let m = line.metrics();
                m.block_min_coord
            })
            .collect();
        tops.push(layout.height());
        tops
    }

    #[cfg(test)]
    pub(crate) fn visual_line_texts(&mut self) -> Vec<String> {
        let layout = self.ensure_layout();
        layout
            .lines()
            .map(|line| {
                let range = line.text_range();
                let start = clamp_char_boundary(&self.text, range.start);
                let end = clamp_char_boundary(&self.text, range.end);
                self.text[start..end].to_owned()
            })
            .collect()
    }

    pub(crate) fn to_text_data(&mut self) -> TextData {
        let layout = self.ensure_layout();
        TextData::from_parley_layout(
            layout,
            self.text_color,
            self.text.as_str(),
            self.format,
            self.scroll,
            self.alignment,
            self.max_width,
            self.layout_revision,
        )
    }
}

pub(crate) fn clamp_char_boundary(text: &str, offset: usize) -> usize {
    let mut pos = offset.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

pub(crate) fn prev_grapheme_boundary(text: &str, offset: usize) -> usize {
    let target = clamp_char_boundary(text, offset);
    if target == 0 {
        return 0;
    }
    let segmenter = GraphemeClusterSegmenter::new();
    let mut prev = 0;
    for boundary in segmenter.segment_str(text) {
        if boundary >= target {
            break;
        }
        prev = boundary;
    }
    prev
}

pub(crate) fn next_grapheme_boundary(text: &str, offset: usize) -> usize {
    let target = clamp_char_boundary(text, offset);
    if target >= text.len() {
        return text.len();
    }
    let segmenter = GraphemeClusterSegmenter::new();
    for boundary in segmenter.segment_str(text) {
        if boundary > target {
            return boundary;
        }
    }
    text.len()
}
