//! Core traits and execution context for stateless UI rendering.

use std::fmt;

use libmsdf::drawlist::{DrawList, LINE_BOX_RATIO};
use libmsdf::font::{FontAtlas, ShapedRun, TextShaper};

use crate::flags::{NodeFlags, NodeState};
use crate::modal::LayerView;
use crate::rect::Rect;
use crate::theme::ControlTheme;

/// Stateless drawing contract for all UI controls.
pub trait DrawControl {
    /// Render this control into the target MSDF `DrawList`.
    fn draw(&self, list: &mut DrawList, ctx: &DrawContext);

    /// Render whatever this control puts *over* its neighbours, after every control in the host
    /// has had its turn at [`DrawControl::draw`].
    fn draw_overlay(&self, _list: &mut DrawList, _ctx: &DrawContext) {}
}

/// Rendering context providing font shaping, atlas metrics, and active theme.
#[derive(Clone)]
pub struct DrawContext<'a> {
    /// Optional MSDF font atlas containing baked glyph raster distance fields.
    pub atlas: Option<&'a FontAtlas>,
    /// Optional text shaper for converting Unicode text to positioned glyphs.
    pub shaper: Option<&'a TextShaper>,
    /// Active visual theme.
    pub theme: ControlTheme,
    /// Distance field antialiasing pixel range for text.
    pub px_range: f32,
    /// The declared flags of the node being drawn (set by the router).
    pub flags: NodeFlags,
    /// What the router knows about the node being drawn: focus, hover, grab.
    pub state: NodeState,
    /// Where the modal being drawn is on its stack (set by the stack).
    pub layer: Option<LayerView>,
}

impl<'a> fmt::Debug for DrawContext<'a> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DrawContext")
            .field("has_atlas", &self.atlas.is_some())
            .field("has_shaper", &self.shaper.is_some())
            .field("theme", &self.theme)
            .field("px_range", &self.px_range)
            .field("flags", &self.flags)
            .field("state", &self.state)
            .field("layer", &self.layer)
            .finish()
    }
}

impl<'a> Default for DrawContext<'a> {
    fn default() -> Self {
        Self {
            atlas: None,
            shaper: None,
            theme: ControlTheme::default(),
            px_range: 6.0,
            flags: NodeFlags::NONE,
            state: NodeState::NONE,
            layer: None,
        }
    }
}

impl<'a> DrawContext<'a> {
    /// Create a new drawing context with optional atlas and shaper.
    pub fn new(atlas: Option<&'a FontAtlas>, shaper: Option<&'a TextShaper>) -> Self {
        Self {
            atlas,
            shaper,
            ..Self::default()
        }
    }

    /// Set a custom theme.
    pub fn with_theme(mut self, theme: ControlTheme) -> Self {
        self.theme = theme;
        self
    }

    /// Set a custom distance field pixel range.
    pub fn with_px_range(mut self, px_range: f32) -> Self {
        self.px_range = px_range;
        self
    }

    /// Resolve effective font size.
    pub fn font_size(&self, override_sz: Option<f32>) -> f32 {
        override_sz.unwrap_or(self.theme.default_font_size)
    }

    /// Resolve effective text color.
    pub fn text_color(&self, override_col: Option<[f32; 4]>) -> [f32; 4] {
        override_col.unwrap_or(self.theme.text_color)
    }

    /// Shape a string using the context's shaper.
    pub fn shape_text(&self, text: &str) -> Option<ShapedRun> {
        self.shaper.map(|s| s.shape(text))
    }

    /// Compute horizontal advance width in pixels for a text string.
    pub fn text_advance(&self, text: &str, font_size: f32) -> f32 {
        if let Some(run) = self.shape_text(text) {
            run.advance_px(font_size)
        } else {
            text.chars().count() as f32 * font_size * 0.55
        }
    }

    /// The ink box of `text` at `font_size`: the smallest rectangle holding
    /// every glyph's drawn pixels, relative to a pen at (0, 0) at the line
    /// box's top (`y` grows down, so a glyph above the baseline has a
    /// smaller `y`). `None` without a shaper and an atlas, or when nothing
    /// in `text` has ink (a space).
    ///
    /// The box is read from the baked cells themselves, the pixels
    /// [`draw_text`](Self::draw_text) draws: each glyph's cell is scanned
    /// for texels inside the outline (the median of the distance field
    /// above one half), and mapped to the screen the way the drawlist maps
    /// the cell box (`font_size * cell_em` tall, the pen at the glyph's
    /// `x_margin` column). That is the glyph's true ink at the atlas's
    /// resolution, with no second source of outlines to drift from the
    /// bake; the shaper does not expose glyph bounding boxes.
    pub fn ink_bounds(&self, text: &str, font_size: f32) -> Option<Rect> {
        let (atlas, shaper) = (self.atlas?, self.shaper?);
        let run = shaper.shape(text);
        let scale = font_size / run.units_per_em as f32;
        let cell = atlas.cell_box();
        let cell_em = if cell.is_line_box() {
            LINE_BOX_RATIO
        } else {
            cell.cell_em() as f32
        };
        let box_h = font_size * cell_em;
        let box_top = -(cell.above_em as f32) * font_size;
        let channels = atlas.channels as usize;
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let mut pen = 0.0f32;
        for g in &run.glyphs {
            let gx = pen + g.x_offset as f32 * scale;
            let gy = -(g.y_offset as f32) * scale;
            pen += g.x_advance as f32 * scale;
            let Some(idx) = atlas
                .glyph_table_index(g.glyph_id)
                .or_else(|| atlas.glyph_table_index(0))
            else {
                continue;
            };
            let entry = &atlas.glyphs[idx];
            let Some(texels) = atlas.cell_texels(entry.glyph_id) else {
                continue;
            };
            let (w, h) = (entry.atlas_w as usize, entry.atlas_h as usize);
            if w == 0 || h == 0 || channels == 0 {
                continue;
            }
            // Screen pixels per atlas texel: the cell box maps onto the cell.
            let k = box_h / h as f32;
            let inside = |col: usize, row: usize| {
                let t = &texels[(row * w + col) * channels..][..channels];
                let v = if channels >= 3 {
                    t[0].max(t[1].min(t[2])).min(t[1].max(t[2]))
                } else {
                    t[0]
                };
                v >= 128
            };
            let (mut c0, mut r0, mut c1, mut r1) = (usize::MAX, usize::MAX, 0, 0);
            for row in 0..h {
                for col in 0..w {
                    if inside(col, row) {
                        c0 = c0.min(col);
                        c1 = c1.max(col + 1);
                        r0 = r0.min(row);
                        r1 = r1.max(row + 1);
                    }
                }
            }
            if c0 == usize::MAX {
                continue;
            }
            x0 = x0.min(gx + (c0 as f32 - entry.x_margin) * k);
            x1 = x1.max(gx + (c1 as f32 - entry.x_margin) * k);
            y0 = y0.min(gy + box_top + r0 as f32 * k);
            y1 = y1.max(gy + box_top + r1 as f32 * k);
        }
        (x0 <= x1).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
    }

    /// Draw a text string at `pos` (pen origin) and return its advance width in pixels.
    pub fn draw_text(
        &self,
        list: &mut DrawList,
        text: &str,
        pos: [f32; 2],
        font_size: f32,
        color: [f32; 4],
    ) -> f32 {
        if let (Some(atlas), Some(shaper)) = (self.atlas, self.shaper) {
            let run = shaper.shape(text);
            list.push_shaped_text(&run, atlas, pos, font_size, self.px_range, color)
        } else {
            self.text_advance(text, font_size)
        }
    }
}
