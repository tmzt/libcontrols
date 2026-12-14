//! A selectable label whose items an app sets at run time
//! (docs/design/20261207_01_CHOICE_LABEL_PLAN.md).
//!
//! [`SelectableLabel`](crate::SelectableLabel) takes its options as
//! `&'static [T]`. A [`ChoiceLabel`] reads its items from a shared
//! [`ChoiceState`], a list of `(label, value)` pairs the app replaces
//! whenever it likes, and draws and routes as `SelectableLabel` does:
//! chevrons, the centred label, a tooltip on hover, and the glow ring when
//! focused. By default its chevrons wrap around the ends. With no items it
//! draws its empty text, muted, and ignores input.
//!
//! A step answers `ControlAction::StepLeft` or `StepRight`; the app reads
//! [`ChoiceState::selected`] or [`ReadValue::read_value`].

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use libmsdf::drawlist::{DrawList, LINE_BOX_RATIO, SdfInstance, SdfKind};

use crate::arrow_label::ArrowLabelActive;
use crate::control::HostedControl;
use crate::event::{
    ControlAction, ControlPart, EventContext, Key, KeyboardEvent, MouseButton, MouseEvent,
};
use crate::flags::NodeState;
use crate::handle::ReadValue;
use crate::rect::Rect;
use crate::ring::{GlowRingStyle, draw_glowing_ring};
use crate::tooltip::{TooltipStyle, draw_tooltip};
use crate::traits::{DrawContext, DrawControl};

/// The alpha a chevron that cannot step is drawn at, as `SelectableLabel`.
const DIMMED: f32 = 0.35;

/// An icon chevron's size against the arrow rectangle's shorter side.
const ICON_EM: f32 = 0.6;

/// The shared state behind a [`ChoiceLabel`]: its items and selection.
#[derive(Debug)]
pub struct ChoiceState<V> {
    items: RwLock<Vec<(String, V)>>,
    selected: AtomicUsize,
    /// Moves on every change to the items or the selection.
    version: AtomicU64,
    hovered: AtomicBool,
    active_part: Mutex<ArrowLabelActive>,
}

impl<V: Clone + PartialEq> ChoiceState<V> {
    /// The state with `items`, `selected` clamped to them (0 with none).
    pub fn new(items: Vec<(String, V)>, selected: usize) -> Arc<Self> {
        let selected = selected.min(items.len().saturating_sub(1));
        Arc::new(Self {
            items: RwLock::new(items),
            selected: AtomicUsize::new(selected),
            version: AtomicU64::new(0),
            hovered: AtomicBool::new(false),
            active_part: Mutex::new(ArrowLabelActive::None),
        })
    }

    /// Replaces the items. The selection stays on the same value if it is
    /// still there, else it moves to the first item.
    pub fn set_items(&self, items: Vec<(String, V)>) {
        let old = self.selected().map(|(_, v)| v);
        let index = old
            .and_then(|v| items.iter().position(|(_, w)| *w == v))
            .unwrap_or(0);
        *self.items.write().unwrap() = items;
        self.selected.store(index, Ordering::Relaxed);
        self.version.fetch_add(1, Ordering::Relaxed);
    }

    /// Selects the item with `value`; false if there is none.
    pub fn select_value(&self, value: &V) -> bool {
        let found = self
            .items
            .read()
            .unwrap()
            .iter()
            .position(|(_, v)| v == value);
        match found {
            Some(index) => {
                self.set_index(index);
                true
            }
            None => false,
        }
    }

    /// The selected `(label, value)`, if there are any items.
    pub fn selected(&self) -> Option<(String, V)> {
        let items = self.items.read().unwrap();
        items.get(self.selected.load(Ordering::Relaxed)).cloned()
    }

    /// The selected item's index; 0 with no items.
    pub fn selected_index(&self) -> usize {
        self.selected.load(Ordering::Relaxed)
    }

    /// How many items there are.
    pub fn len(&self) -> usize {
        self.items.read().unwrap().len()
    }

    /// Whether there are no items.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Moves on every change to the items or the selection, so a caller can
    /// tell it must redraw.
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }

    /// One step left (`by < 0`) or right (`by > 0`). With `wrap` a step past
    /// either end goes round to the other; without it, it stops at the end.
    /// False when nothing changed: fewer than two items, a closed end, or
    /// `by == 0`.
    pub fn step(&self, by: isize, wrap: bool) -> bool {
        let len = self.len();
        if len < 2 || by == 0 {
            return false;
        }
        let at = self.selected_index() as isize;
        let to = if wrap {
            (at + by).rem_euclid(len as isize)
        } else {
            (at + by).clamp(0, len as isize - 1)
        };
        self.set_index(to as usize)
    }

    /// Sets the index; true when it changed.
    fn set_index(&self, index: usize) -> bool {
        let changed = self.selected.swap(index, Ordering::Relaxed) != index;
        if changed {
            self.version.fetch_add(1, Ordering::Relaxed);
        }
        changed
    }

    fn label(&self) -> Option<String> {
        self.selected().map(|(label, _)| label)
    }

    fn value(&self) -> Option<V> {
        self.selected().map(|(_, value)| value)
    }

    /// Whether the pointer is over the control.
    pub fn is_hovered(&self) -> bool {
        self.hovered.load(Ordering::Relaxed)
    }

    /// The part drawn with the glow ring.
    pub fn active_part(&self) -> ArrowLabelActive {
        *self.active_part.lock().unwrap()
    }

    /// Set the part drawn with the glow ring.
    pub fn set_active_part(&self, part: ArrowLabelActive) {
        *self.active_part.lock().unwrap() = part;
    }
}

/// A selectable label over a [`ChoiceState`].
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ChoiceLabel<V: 'static> {
    /// The items and selection, shared with the app.
    pub state: Arc<ChoiceState<V>>,
    /// Bounding rectangle.
    pub rect: Rect,
    /// Width of the left and right chevron touch zones.
    pub arrow_width: f32,
    /// Line thickness of drawn chevrons.
    pub chevron_thickness: f32,
    /// Optional font size override.
    pub font_size: Option<f32>,
    /// Optional label colour override.
    pub text_color: Option<[f32; 4]>,
    /// Optional chevron colour override.
    pub arrow_color: Option<[f32; 4]>,
    /// Optional background fill.
    pub bg_color: Option<[f32; 4]>,
    /// Optional glow ring style.
    pub glow_style: Option<GlowRingStyle>,
    /// Optional tooltip style.
    pub tooltip_style: Option<TooltipStyle>,
    /// The tooltip for the selected value, shown on hover.
    pub tooltip_fn: Option<fn(&V) -> Option<String>>,
    /// Drawn, muted, when there are no items.
    pub empty_text: String,
    /// Whether the chevrons wrap around the ends.
    pub wrap: bool,
    /// Icon-font glyphs for the left and right chevrons; `None` draws
    /// lines.
    pub chevron_icons: Option<(char, char)>,
}

impl<V: Clone + PartialEq + 'static> ChoiceLabel<V> {
    /// A label over `state` in `rect`: wrapping, line chevrons, and
    /// "Nothing to choose" with no items.
    pub fn new(state: Arc<ChoiceState<V>>, rect: Rect) -> Self {
        Self {
            state,
            rect,
            arrow_width: 24.0,
            chevron_thickness: 1.8,
            font_size: None,
            text_color: None,
            arrow_color: None,
            bg_color: None,
            glow_style: None,
            tooltip_style: None,
            tooltip_fn: None,
            empty_text: "Nothing to choose".into(),
            wrap: true,
            chevron_icons: None,
        }
    }

    /// The tooltip, from the selected value.
    pub fn with_tooltip_fn(mut self, f: fn(&V) -> Option<String>) -> Self {
        self.tooltip_fn = Some(f);
        self
    }

    /// The text drawn, muted, with no items.
    pub fn with_empty_text(mut self, text: impl Into<String>) -> Self {
        self.empty_text = text.into();
        self
    }

    /// Set the font size.
    pub fn with_font_size(mut self, size: f32) -> Self {
        self.font_size = Some(size);
        self
    }

    /// Set the label colour.
    pub fn with_text_color(mut self, color: [f32; 4]) -> Self {
        self.text_color = Some(color);
        self
    }

    /// Set the chevron colour.
    pub fn with_arrow_color(mut self, color: [f32; 4]) -> Self {
        self.arrow_color = Some(color);
        self
    }

    /// Set the background fill.
    pub fn with_bg(mut self, color: [f32; 4]) -> Self {
        self.bg_color = Some(color);
        self
    }

    /// Set the chevron touch zones' width.
    pub fn with_arrow_width(mut self, width: f32) -> Self {
        self.arrow_width = width;
        self
    }

    /// Set the glow ring style.
    pub fn with_glow_style(mut self, style: GlowRingStyle) -> Self {
        self.glow_style = Some(style);
        self
    }

    /// Set the tooltip style.
    pub fn with_tooltip_style(mut self, style: TooltipStyle) -> Self {
        self.tooltip_style = Some(style);
        self
    }

    /// Whether the chevrons wrap around the ends (`true`, the default), or
    /// stop there and dim, as `SelectableLabel`'s do (`false`).
    pub fn with_wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }

    /// Draw the chevrons as these icon-font glyphs, centred on their ink;
    /// a glyph the shaper lacks is drawn as a line chevron.
    pub fn with_chevron_icons(mut self, left: char, right: char) -> Self {
        self.chevron_icons = Some((left, right));
        self
    }

    /// Whether a step left would move the selection.
    pub fn left_enabled(&self) -> bool {
        let len = self.state.len();
        len > 1 && (self.wrap || self.state.selected_index() > 0)
    }

    /// Whether a step right would move the selection.
    pub fn right_enabled(&self) -> bool {
        let len = self.state.len();
        len > 1 && (self.wrap || self.state.selected_index() + 1 < len)
    }

    /// What the centre draws: the selected label, or the empty text.
    pub fn shown_text(&self) -> String {
        self.state
            .label()
            .unwrap_or_else(|| self.empty_text.clone())
    }

    /// The tooltip for the selected value.
    pub fn tooltip(&self) -> Option<String> {
        let f = self.tooltip_fn?;
        f(&self.state.value()?)
    }

    /// Left arrow, centre, right arrow.
    pub fn sub_rects(&self) -> (Rect, Rect, Rect) {
        let arrow_w = self.arrow_width.min(self.rect.w * 0.3);
        let r = self.rect;
        (
            Rect::new(r.x, r.y, arrow_w, r.h),
            Rect::new(r.x + arrow_w, r.y, (r.w - arrow_w * 2.0).max(0.0), r.h),
            Rect::new(r.x + r.w - arrow_w, r.y, arrow_w, r.h),
        )
    }

    fn step(&self, by: isize) -> Option<ControlAction> {
        self.state.step(by, self.wrap).then_some(if by < 0 {
            ControlAction::StepLeft
        } else {
            ControlAction::StepRight
        })
    }

    /// One chevron: `icon` centred on its ink when the shaper has it, else
    /// two lines pointing left (`left`) or right.
    fn draw_chevron(
        &self,
        list: &mut DrawList,
        ctx: &DrawContext,
        rect: Rect,
        left: bool,
        icon: Option<char>,
        color: [f32; 4],
    ) {
        if let Some(c) = icon
            && draw_icon(list, ctx, c, rect, color)
        {
            return;
        }
        let size = (rect.h * 0.3).clamp(4.0, 10.0);
        let [cx, cy] = rect.center();
        let (tip, tail) = if left {
            (cx - size * 0.45, cx + size * 0.45)
        } else {
            (cx + size * 0.45, cx - size * 0.45)
        };
        let t = self.chevron_thickness;
        list.push_line([tail, cy - size], [tip, cy], t, color);
        list.push_line([tip, cy], [tail, cy + size], t, color);
    }
}

/// Draw `c` centred on its ink in `rect`, at [`ICON_EM`] of its shorter
/// side. False when there is no shaper or atlas, or the face has no such
/// glyph; a missing glyph is logged once.
fn draw_icon(list: &mut DrawList, ctx: &DrawContext, c: char, rect: Rect, color: [f32; 4]) -> bool {
    let mut buf = [0; 4];
    let s = c.encode_utf8(&mut buf);
    let Some(run) = ctx.shape_text(s) else {
        return false;
    };
    if run.glyphs.is_empty() || run.glyphs.iter().any(|g| g.glyph_id == 0) {
        warn_missing(c);
        return false;
    }
    let em = rect.w.min(rect.h) * ICON_EM;
    let Some(ink) = ctx.ink_bounds(s, em) else {
        return false;
    };
    let [cx, cy] = rect.center();
    let pen = [cx - (ink.x + ink.w * 0.5), cy - (ink.y + ink.h * 0.5)];
    ctx.draw_text(list, s, pen, em, color);
    true
}

/// Log a chevron glyph the face lacks, once per glyph.
fn warn_missing(c: char) {
    static SEEN: OnceLock<Mutex<HashSet<char>>> = OnceLock::new();
    if SEEN.get_or_init(Default::default).lock().unwrap().insert(c) {
        log::warn!(
            "libcontrols: ChoiceLabel: no glyph U+{:04X} for a chevron; drawing lines",
            c as u32
        );
    }
}

impl<V: Clone + PartialEq + 'static> DrawControl for ChoiceLabel<V> {
    fn draw(&self, list: &mut DrawList, ctx: &DrawContext) {
        let (left, center, right) = self.sub_rects();
        let font_size = ctx.font_size(self.font_size);
        let empty = self.state.is_empty();
        let text_col = if empty {
            ctx.theme.muted_text_color
        } else {
            ctx.text_color(self.text_color)
        };
        let arrow = self.arrow_color.unwrap_or(ctx.theme.arrow_color);
        let dim = |on: bool| {
            if on {
                arrow
            } else {
                [arrow[0], arrow[1], arrow[2], arrow[3] * DIMMED]
            }
        };

        if let Some(bg) = self.bg_color {
            let radius = ctx.theme.corner_radius;
            let kind = if radius > 0.0 {
                SdfKind::RoundedBox { radius }
            } else {
                SdfKind::Box
            };
            list.push(SdfInstance {
                kind,
                position: self.rect.pos(),
                size: self.rect.size(),
                color: bg,
                anim: 0,
            });
        }

        let icons = self.chevron_icons;
        self.draw_chevron(
            list,
            ctx,
            left,
            true,
            icons.map(|i| i.0),
            dim(self.left_enabled()),
        );
        self.draw_chevron(
            list,
            ctx,
            right,
            false,
            icons.map(|i| i.1),
            dim(self.right_enabled()),
        );

        let text = self.shown_text();
        let advance = ctx.text_advance(&text, font_size);
        let pen = [
            center.x + (center.w - advance) * 0.5,
            center.y + (center.h - font_size * LINE_BOX_RATIO) * 0.5,
        ];
        ctx.draw_text(list, &text, pen, font_size, text_col);

        if empty {
            return;
        }
        let glow = self.glow_style.unwrap_or_default();
        let active = match self.state.active_part() {
            ArrowLabelActive::None if ctx.state.contains(NodeState::FOCUSED) => {
                ArrowLabelActive::EntireControl
            }
            part => part,
        };
        match active {
            ArrowLabelActive::None => {}
            ArrowLabelActive::Value => {
                draw_glowing_ring(list, center.pad_xy(-2.0, 1.0), &glow, &ctx.theme)
            }
            ArrowLabelActive::LeftArrow => {
                draw_glowing_ring(list, left.pad(1.0), &glow, &ctx.theme)
            }
            ArrowLabelActive::RightArrow => {
                draw_glowing_ring(list, right.pad(1.0), &glow, &ctx.theme)
            }
            ArrowLabelActive::EntireControl => {
                draw_glowing_ring(list, self.rect, &glow, &ctx.theme)
            }
        }
    }

    fn draw_overlay(&self, list: &mut DrawList, ctx: &DrawContext) {
        if !self.state.is_hovered() {
            return;
        }
        if let Some(tip) = self.tooltip() {
            let style = self.tooltip_style.unwrap_or_default();
            draw_tooltip(list, ctx, self.sub_rects().1, &tip, &style);
        }
    }
}

impl<V: Clone + PartialEq + 'static> HostedControl for ChoiceLabel<V> {
    fn bounds(&self) -> Rect {
        self.rect
    }

    fn hit_test(&self, pos: [f32; 2]) -> Option<(ControlPart, f32)> {
        if !self.rect.contains(pos) {
            return None;
        }
        let (left, center, right) = self.sub_rects();
        Some(if left.contains(pos) {
            (ControlPart::LeftArrow, left.normalized_x(pos[0]))
        } else if right.contains(pos) {
            (ControlPart::RightArrow, right.normalized_x(pos[0]))
        } else if center.contains(pos) {
            (ControlPart::Value, center.normalized_x(pos[0]))
        } else {
            (ControlPart::Body, self.rect.normalized_x(pos[0]))
        })
    }

    fn handle_mouse(&self, event: &MouseEvent, ctx: &EventContext) -> Option<ControlAction> {
        if self.state.is_empty() {
            return None;
        }
        match event {
            // A tap delivers Down, Up and Click: a step on the Click only, so
            // one tap is one step.
            MouseEvent::Click {
                button: MouseButton::Left,
                ..
            } => match ctx.part {
                ControlPart::LeftArrow => self.step(-1),
                ControlPart::RightArrow => self.step(1),
                ControlPart::Value | ControlPart::Body => {
                    Some(ControlAction::Activated { part: ctx.part })
                }
                _ => None,
            },
            MouseEvent::Scroll { delta, .. } => {
                if delta[0] < -0.1 || delta[1] > 0.1 {
                    self.step(-1)
                } else if delta[0] > 0.1 || delta[1] < -0.1 {
                    self.step(1)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn handle_keyboard(&self, event: &KeyboardEvent, _ctx: &EventContext) -> Option<ControlAction> {
        if !event.is_down() || self.state.is_empty() {
            return None;
        }
        match event.key() {
            Some(Key::Left | Key::Up) => self.step(-1),
            Some(Key::Right | Key::Down) => self.step(1),
            Some(Key::Enter | Key::Space) => Some(ControlAction::Activated {
                part: ControlPart::Value,
            }),
            _ => None,
        }
    }

    fn set_hover(&self, hover: Option<ControlPart>) {
        self.state.hovered.store(hover.is_some(), Ordering::Relaxed);
    }
}

impl<V: Clone + PartialEq + 'static> ReadValue<Option<V>> for ChoiceLabel<V> {
    fn read_value(&self) -> Option<V> {
        self.state.value()
    }
}
