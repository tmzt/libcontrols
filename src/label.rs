//! Basic drawable text label with alignment, background, and active glow rings.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use libmsdf::drawlist::{DrawList, LINE_BOX_RATIO, SdfInstance, SdfKind};

use crate::control::HostedControl;
use crate::event::{
    ControlAction, ControlPart, EventContext, Key, KeyboardEvent, MouseButton, MouseEvent,
};
use crate::flags::{NodeFlags, NodeState};
use crate::handle::{ControlHandle, ReadValue};
use crate::rect::{Rect, TextAlign};
use crate::ring::{GlowRingStyle, draw_glowing_ring};
use crate::text_area::wrap_text;
use crate::traits::{DrawContext, DrawControl};

/// Horizontal padding on each side of a label's text, drawn and measured.
const PAD_H: f32 = 4.0;

/// The ellipsis that ends a line cut to fit.
const ELLIPSIS: char = '\u{2026}';

/// How a `Label` breaks its text into lines.
///
/// `None` is one line that runs past the width, as a label always did.
/// `Word` wraps at spaces within the width (`text_area::wrap_text`) and
/// splits a word too long for a line at character boundaries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum LabelWrap {
    /// One line, not wrapped (default).
    #[default]
    None,
    /// Wrapped at spaces within the label's width.
    Word,
}

/// Cut `line` so that it, trailing spaces trimmed, plus "…" fits in `max`.
fn ellipsize(line: &str, max: f32, measure: impl Fn(&str) -> f32) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut n = chars.len();
    loop {
        let mut cut: String = chars[..n].iter().collect();
        let kept = cut.trim_end().len();
        cut.truncate(kept);
        cut.push(ELLIPSIS);
        if n == 0 || measure(&cut) <= max {
            return cut;
        }
        n -= 1;
    }
}

/// Mutable runtime state for a basic text label.
#[derive(Debug)]
pub struct LabelState {
    /// Text to display.
    pub text: Mutex<String>,
    /// Whether this label is in an active/selected state.
    pub is_active: AtomicBool,
}

impl LabelState {
    /// Create a new label state.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: Mutex::new(text.into()),
            is_active: AtomicBool::new(false),
        }
    }

    /// Read the text content.
    #[inline]
    pub fn text(&self) -> String {
        self.text.lock().unwrap().clone()
    }

    /// Update the text content.
    #[inline]
    pub fn set_text(&self, text: impl Into<String>) {
        *self.text.lock().unwrap() = text.into();
    }

    /// Check if the label is active.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.is_active.load(Ordering::Relaxed)
    }

    /// Set the active state.
    #[inline]
    pub fn set_active(&self, active: bool) {
        self.is_active.store(active, Ordering::Relaxed);
    }
}

/// Basic drawable text label.
#[derive(Clone, Debug)]
pub struct Label {
    /// Shared mutable label state.
    pub state: Arc<LabelState>,
    /// Bounding box for label placement.
    pub rect: Rect,
    /// Text horizontal alignment.
    pub align: TextAlign,
    /// Optional font size override (falls back to theme if `None`).
    pub font_size: Option<f32>,
    /// Optional text color override (falls back to theme if `None`).
    pub color: Option<[f32; 4]>,
    /// Optional background fill color.
    pub bg_color: Option<[f32; 4]>,
    /// Optional corner radius for background box.
    pub corner_radius: Option<f32>,
    /// Optional custom glow ring style.
    pub glow_style: Option<GlowRingStyle>,
    /// How the text breaks into lines (default `LabelWrap::None`).
    pub wrap: LabelWrap,
    /// Most lines shown, `None` for no limit. A label with a limit or a
    /// wrap is laid out in lines (see `shown_lines`); `Some(0)` shows one.
    pub max_lines: Option<usize>,
}

impl Label {
    /// Create a simple left-aligned label.
    pub fn new(text: impl Into<String>, rect: Rect) -> Self {
        Self {
            state: Arc::new(LabelState::new(text)),
            rect,
            align: TextAlign::Left,
            font_size: None,
            color: None,
            bg_color: None,
            corner_radius: None,
            glow_style: None,
            wrap: LabelWrap::None,
            max_lines: None,
        }
    }

    /// Attach an existing shared `LabelState`.
    pub fn with_state(mut self, state: Arc<LabelState>) -> Self {
        self.state = state;
        self
    }

    /// Read label text.
    #[inline]
    pub fn text(&self) -> String {
        self.state.text()
    }

    /// Set label text.
    #[inline]
    pub fn set_text(&self, text: impl Into<String>) {
        self.state.set_text(text);
    }

    /// Check if active.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.state.is_active()
    }

    /// Set text alignment.
    pub fn with_align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }

    /// Set font size.
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = Some(font_size);
        self
    }

    /// Set text color.
    pub fn with_color(mut self, color: [f32; 4]) -> Self {
        self.color = Some(color);
        self
    }

    /// Set background fill color.
    pub fn with_bg(mut self, bg_color: [f32; 4]) -> Self {
        self.bg_color = Some(bg_color);
        self
    }

    /// Set active state (draws a glowing squared-off ring when true).
    pub fn with_active(self, is_active: bool) -> Self {
        self.state.set_active(is_active);
        self
    }

    /// Set custom glowing ring style.
    pub fn with_glow_style(mut self, style: GlowRingStyle) -> Self {
        self.glow_style = Some(style);
        self
    }

    /// Set how the text wraps (`LabelWrap::Word` wraps at spaces).
    pub fn with_wrap(mut self, wrap: LabelWrap) -> Self {
        self.wrap = wrap;
        self
    }

    /// Show at most `max_lines` lines, the last ending in "…" when text is
    /// left out. `0` shows one line.
    pub fn with_max_lines(mut self, max_lines: usize) -> Self {
        self.max_lines = Some(max_lines);
        self
    }

    /// The lines `draw` shows for an outer width `max_width`, before the
    /// rect's height clips them. Each line is trimmed and, if cut, ends in
    /// "…". Empty text is one empty line.
    pub fn shown_lines(&self, max_width: f32, ctx: &DrawContext) -> Vec<String> {
        let font_size = ctx.font_size(self.font_size);
        self.layout(&self.text(), max_width, ctx, font_size, None)
    }

    /// `(width, height)` of the text laid out for an outer width
    /// `max_width`: the widest line plus its padding, and one line step
    /// (`font_size * LINE_BOX_RATIO`) per line. The lines are those
    /// `shown_lines` gives for the same width.
    pub fn measure(&self, max_width: f32, ctx: &DrawContext) -> (f32, f32) {
        let font_size = ctx.font_size(self.font_size);
        let lines = self.layout(&self.text(), max_width, ctx, font_size, None);
        let widest = lines
            .iter()
            .map(|line| ctx.text_advance(line, font_size))
            .fold(0.0f32, f32::max);
        let step = font_size * LINE_BOX_RATIO;
        (widest + 2.0 * PAD_H, lines.len() as f32 * step)
    }

    /// Whether the text takes the line layout rather than the one-line draw.
    fn is_multiline(&self) -> bool {
        self.wrap == LabelWrap::Word || self.max_lines.is_some()
    }

    /// The lines of `text` for an outer width `max_width`: at most `rows`
    /// lines (if given) and `max_lines`, the last of a cut text and any
    /// line wider than the inner width ending in "…".
    fn layout(
        &self,
        text: &str,
        max_width: f32,
        ctx: &DrawContext,
        font_size: f32,
        rows: Option<usize>,
    ) -> Vec<String> {
        if !self.is_multiline() {
            return vec![text.to_owned()];
        }
        let inner = max_width - 2.0 * PAD_H;
        let measure = |s: &str| ctx.text_advance(s, font_size);

        let mut lines: Vec<String> = match self.wrap {
            LabelWrap::Word => wrap_text(text, inner, measure)
                .iter()
                .map(|line| text[line.start..line.end].to_owned())
                .collect(),
            LabelWrap::None => text.split('\n').map(str::to_owned).collect(),
        };
        for line in &mut lines {
            let kept = line.trim_end().len();
            line.truncate(kept);
        }

        let limit = rows
            .unwrap_or(usize::MAX)
            .min(self.max_lines.map_or(usize::MAX, |n| n.max(1)))
            .max(1);
        let cut = lines.len() > limit;
        lines.truncate(limit);
        let last = lines.len() - 1;
        for (i, line) in lines.iter_mut().enumerate() {
            let too_wide = inner > 0.0 && measure(line) > inner;
            if (cut && i == last) || too_wide {
                *line = ellipsize(line, inner, measure);
            }
        }
        lines
    }

    /// Obtain a borrowed handle to inspect the label's value.
    pub fn handle(&self) -> ControlHandle<'_, Self> {
        ControlHandle::new(self)
    }
}

impl DrawControl for Label {
    fn draw(&self, list: &mut DrawList, ctx: &DrawContext) {
        let font_size = ctx.font_size(self.font_size);
        let text_color = ctx.text_color(self.color);
        let rad = self.corner_radius.unwrap_or(ctx.theme.corner_radius);
        let text = self.text();

        if let Some(bg_col) = self.bg_color {
            let kind = if rad > 0.0 {
                SdfKind::RoundedBox { radius: rad }
            } else {
                SdfKind::Box
            };
            list.push(SdfInstance {
                kind,
                position: self.rect.pos(),
                size: self.rect.size(),
                color: bg_col,
                anim: 0,
            });
        }

        if self.is_multiline() {
            // One line step per line, the block centred in the rect; lines
            // the rect's height has no room for are left out.
            let step = font_size * LINE_BOX_RATIO;
            let rows = ((self.rect.h / step).floor() as usize).max(1);
            let lines = self.layout(&text, self.rect.w, ctx, font_size, Some(rows));
            let top = self.rect.y + (self.rect.h - lines.len() as f32 * step) * 0.5;
            for (i, line) in lines.iter().enumerate() {
                if line.is_empty() {
                    continue;
                }
                let width = ctx.text_advance(line, font_size);
                let pen_x = match self.align {
                    TextAlign::Left => self.rect.x + PAD_H,
                    TextAlign::Center => self.rect.x + (self.rect.w - width) * 0.5,
                    TextAlign::Right => self.rect.x + self.rect.w - PAD_H - width,
                };
                let pen_y = top + i as f32 * step;
                ctx.draw_text(list, line, [pen_x, pen_y], font_size, text_color);
            }
        } else {
            let text_advance = ctx.text_advance(&text, font_size);
            let line_box_h = font_size * LINE_BOX_RATIO;

            let pen_x = match self.align {
                TextAlign::Left => self.rect.x + PAD_H,
                TextAlign::Center => self.rect.x + (self.rect.w - text_advance) * 0.5,
                TextAlign::Right => self.rect.x + self.rect.w - PAD_H - text_advance,
            };
            let pen_y = self.rect.y + (self.rect.h - line_box_h) * 0.5;

            ctx.draw_text(list, &text, [pen_x, pen_y], font_size, text_color);
        }

        if self.is_active() || ctx.state.contains(NodeState::FOCUSED) {
            let style = self.glow_style.unwrap_or_default();
            draw_glowing_ring(list, self.rect, &style, &ctx.theme);
        }
    }
}

impl HostedControl for Label {
    /// A label is for reading, not a Tab stop.
    fn default_flags(&self) -> NodeFlags {
        NodeFlags::NONE
    }

    fn bounds(&self) -> Rect {
        self.rect
    }

    fn hit_test(&self, pos: [f32; 2]) -> Option<(ControlPart, f32)> {
        if self.rect.contains(pos) {
            Some((ControlPart::Body, self.rect.normalized_x(pos[0])))
        } else {
            None
        }
    }

    fn handle_mouse(&self, event: &MouseEvent, ctx: &EventContext) -> Option<ControlAction> {
        let hit_part = ctx.part;
        match event {
            // On release, so a press that becomes a scroll does not activate.
            MouseEvent::Click {
                button: MouseButton::Left,
                ..
            } => Some(ControlAction::Activated { part: hit_part }),
            _ => None,
        }
    }

    fn handle_keyboard(&self, event: &KeyboardEvent, _ctx: &EventContext) -> Option<ControlAction> {
        if event.is_down()
            && let Some(Key::Enter | Key::Space) = event.key()
        {
            return Some(ControlAction::Activated {
                part: ControlPart::Body,
            });
        }
        None
    }
}

impl ReadValue<String> for Label {
    fn read_value(&self) -> String {
        self.text()
    }
}
