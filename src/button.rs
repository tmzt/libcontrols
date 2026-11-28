//! Interactive push button and toggle button control.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use libmsdf::drawlist::{DrawList, LINE_BOX_RATIO, SdfInstance, SdfKind};

use crate::control::HostedControl;
use crate::event::{
    ControlAction, ControlPart, EventContext, Key, KeyboardEvent, MouseButton, MouseEvent,
};
use crate::flags::NodeState;
use crate::handle::{ControlHandle, ReadValue};
use crate::rect::{Rect, TextAlign};
use crate::ring::{GlowRingStyle, draw_glowing_ring};
use crate::tooltip::{TooltipStyle, draw_tooltip, split_label};
use crate::traits::{DrawContext, DrawControl};

/// Mutable runtime state for a push or toggle button.
#[derive(Debug)]
pub struct ButtonState {
    /// Whether this button is currently in a pressed or toggled-on state.
    pub is_pressed: AtomicBool,
    /// Whether this button is currently focused/active.
    pub is_active: AtomicBool,
    /// Whether the button has been pressed since anyone last looked.
    pub was_clicked: AtomicBool,
    /// Whether a press should leave the button down.
    pub is_momentary: AtomicBool,
    /// Whether the pointer is over the button.
    pub is_hovered: AtomicBool,
}

impl ButtonState {
    /// Create a latching button: a press leaves it down, and its pressed state is what it
    /// means.
    pub fn new(is_pressed: bool) -> Self {
        Self {
            is_pressed: AtomicBool::new(is_pressed),
            is_active: AtomicBool::new(false),
            was_clicked: AtomicBool::new(false),
            is_momentary: AtomicBool::new(false),
            is_hovered: AtomicBool::new(false),
        }
    }

    /// Create a momentary button: a press is an event to be taken with `take_click`, and the
    /// pressed state is left to whoever owns it to set, so a tab or a radio button can still be
    /// shown as the one that is on.
    pub fn momentary(is_pressed: bool) -> Self {
        let state = Self::new(is_pressed);
        state.is_momentary.store(true, Ordering::Relaxed);
        state
    }

    /// Whether this button lets go of a press.
    #[inline]
    pub fn is_momentary(&self) -> bool {
        self.is_momentary.load(Ordering::Relaxed)
    }

    /// Record a press, and leave the button down if it latches.
    #[inline]
    pub fn click(&self) {
        self.was_clicked.store(true, Ordering::Relaxed);
        if !self.is_momentary() {
            self.toggle();
        }
    }

    /// Take the press, if there has been one since this was last called.
    #[inline]
    pub fn take_click(&self) -> bool {
        self.was_clicked.swap(false, Ordering::Relaxed)
    }

    /// Read pressed/toggled state.
    #[inline]
    pub fn is_pressed(&self) -> bool {
        self.is_pressed.load(Ordering::Relaxed)
    }

    /// Set pressed/toggled state.
    #[inline]
    pub fn set_pressed(&self, pressed: bool) {
        self.is_pressed.store(pressed, Ordering::Relaxed);
    }

    /// Toggle pressed state.
    #[inline]
    pub fn toggle(&self) -> bool {
        let prev = self.is_pressed.fetch_xor(true, Ordering::Relaxed);
        !prev
    }

    /// Check if active/focused.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.is_active.load(Ordering::Relaxed)
    }

    /// Set active/focused state.
    #[inline]
    pub fn set_active(&self, active: bool) {
        self.is_active.store(active, Ordering::Relaxed);
    }

    /// Whether the pointer is over the button.
    #[inline]
    pub fn is_hovered(&self) -> bool {
        self.is_hovered.load(Ordering::Relaxed)
    }

    /// Set whether the pointer is over the button.
    #[inline]
    pub fn set_hovered(&self, hovered: bool) {
        self.is_hovered.store(hovered, Ordering::Relaxed);
    }
}

/// Interactive push or toggle button control.
///
/// Made with [`Button::new`] and its builders: a struct literal outside the
/// crate does not compile, so fields can be added without a breaking release.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Button {
    /// Shared mutable button state.
    pub state: Arc<ButtonState>,
    /// Button label text.
    pub text: String,
    /// Bounding box for button placement.
    pub rect: Rect,
    /// Text horizontal alignment.
    pub align: TextAlign,
    /// Optional font size override.
    pub font_size: Option<f32>,
    /// Optional text color override.
    pub text_color: Option<[f32; 4]>,
    /// Optional background fill color.
    pub bg_color: Option<[f32; 4]>,
    /// Optional border outline color.
    pub border_color: Option<[f32; 4]>,
    /// Border thickness in pixels.
    pub border_thickness: f32,
    /// Optional corner radius.
    pub corner_radius: Option<f32>,
    /// Optional custom glow ring style.
    pub glow_style: Option<GlowRingStyle>,
    /// Optional custom tooltip style.
    pub tooltip_style: Option<TooltipStyle>,
    /// Whether a `"XX - Name"` label draws its abbreviation with the name as a
    /// tooltip. Off by default: the label is drawn as written.
    pub abbreviate: bool,
    /// A glyph drawn before the text, in reading order: a character of the
    /// button's face (an icon font's codepoint, say).
    pub before_icon: Option<char>,
    /// A glyph drawn after the text, in reading order.
    pub after_icon: Option<char>,
    /// What the button draws. The default is [`ButtonDisplay::Text`].
    pub display: ButtonDisplay,
    /// The background and border, or none of them. The default is
    /// [`ButtonContainer::Filled`].
    pub container: ButtonContainer,
}

/// Whether a [`Button`] draws a container.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ButtonContainer {
    /// The background and border, as now.
    #[default]
    Filled,
    /// No background and no border. Pressed, a state layer: a circle of the
    /// text colour at 12 % alpha, the size of the smaller side of the rect,
    /// at its centre.
    None,
}

/// What a [`Button`] draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ButtonDisplay {
    /// The text alone; any icons are not drawn.
    #[default]
    Text,
    /// The icons alone; the text is not drawn and stays the button's name
    /// (`text`, [`Button::shown_text`], the tooltip).
    Icon,
    /// The before icon, the text, then the after icon.
    IconAndText,
}

/// Which part of a button's run a [`ButtonPart`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ButtonPartKind {
    /// [`Button::before_icon`].
    BeforeIcon,
    /// [`Button::shown_text`].
    Text,
    /// [`Button::after_icon`].
    AfterIcon,
}

/// One part of what a button draws, measured and placed
/// ([`Button::parts`]).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ButtonPart {
    /// Which part it is.
    pub kind: ButtonPartKind,
    /// The pen's x, in screen pixels.
    pub x: f32,
    /// Its advance.
    pub width: f32,
    /// The pen's y, in screen pixels: the line box centred in the button for
    /// the text, and for an icon the pen that centres its ink box on the
    /// button's centre (the text's pen without ink bounds).
    pub y: f32,
}

/// The space between the parts of a button's run, in pixels.
pub const ICON_GAP: f32 = 8.0;

/// How far the run is kept from the button's edge when it is aligned left
/// or right, in pixels.
const PAD_H: f32 = 6.0;

impl Button {
    /// Create a new button with label and rectangle.
    pub fn new(text: impl Into<String>, rect: Rect) -> Self {
        Self {
            state: Arc::new(ButtonState::new(false)),
            text: text.into(),
            rect,
            align: TextAlign::Center,
            font_size: None,
            text_color: None,
            bg_color: None,
            border_color: None,
            border_thickness: 1.0,
            corner_radius: None,
            glow_style: None,
            tooltip_style: None,
            abbreviate: false,
            before_icon: None,
            after_icon: None,
            display: ButtonDisplay::Text,
            container: ButtonContainer::Filled,
        }
    }

    /// Draw `icon` before the text, in reading order.
    pub fn with_before_icon(mut self, icon: char) -> Self {
        self.before_icon = Some(icon);
        self
    }

    /// Draw `icon` after the text, in reading order.
    pub fn with_after_icon(mut self, icon: char) -> Self {
        self.after_icon = Some(icon);
        self
    }

    /// Choose what the button draws.
    pub fn with_display(mut self, display: ButtonDisplay) -> Self {
        self.display = display;
        self
    }

    /// Choose whether the button draws a container.
    pub fn with_container(mut self, container: ButtonContainer) -> Self {
        self.container = container;
        self
    }

    /// Change whether the button draws a container.
    pub fn set_container(&mut self, container: ButtonContainer) {
        self.container = container;
    }

    /// Set or clear the icon before the text.
    pub fn set_before_icon(&mut self, icon: Option<char>) {
        self.before_icon = icon;
    }

    /// Set or clear the icon after the text.
    pub fn set_after_icon(&mut self, icon: Option<char>) {
        self.after_icon = icon;
    }

    /// Change what the button draws.
    pub fn set_display(&mut self, display: ButtonDisplay) {
        self.display = display;
    }

    /// What the button draws, in reading order, measured with `ctx` at the
    /// button's font size and placed by `align`: the parts the display
    /// draws (a missing icon and an empty text left out), [`ICON_GAP`]
    /// apart, laid out left to right.
    pub fn parts(&self, ctx: &DrawContext) -> Vec<ButtonPart> {
        let font_size = ctx.font_size(self.font_size);
        let icons = !matches!(self.display, ButtonDisplay::Text);
        let text = !matches!(self.display, ButtonDisplay::Icon);
        let shown = self.shown_text();
        let mut parts: Vec<(ButtonPartKind, f32)> = Vec::new();
        let icon = |c: char| ctx.text_advance(c.encode_utf8(&mut [0; 4]), font_size);
        if icons && let Some(c) = self.before_icon {
            parts.push((ButtonPartKind::BeforeIcon, icon(c)));
        }
        if text && !shown.is_empty() {
            parts.push((ButtonPartKind::Text, ctx.text_advance(shown, font_size)));
        }
        if icons && let Some(c) = self.after_icon {
            parts.push((ButtonPartKind::AfterIcon, icon(c)));
        }
        let gaps = parts.len().saturating_sub(1) as f32 * ICON_GAP;
        let run: f32 = parts.iter().map(|(_, w)| w).sum::<f32>() + gaps;
        let mut x = match self.align {
            TextAlign::Left => self.rect.x + PAD_H,
            TextAlign::Center => self.rect.x + (self.rect.w - run) * 0.5,
            TextAlign::Right => self.rect.x + self.rect.w - PAD_H - run,
        };
        let line_box_h = font_size * LINE_BOX_RATIO;
        let text_y = self.rect.y + (self.rect.h - line_box_h) * 0.5;
        let centre_y = self.rect.y + self.rect.h * 0.5;
        parts
            .into_iter()
            .map(|(kind, width)| {
                let y = match kind {
                    ButtonPartKind::Text => text_y,
                    ButtonPartKind::BeforeIcon | ButtonPartKind::AfterIcon => {
                        let c = match kind {
                            ButtonPartKind::BeforeIcon => self.before_icon,
                            _ => self.after_icon,
                        };
                        c.and_then(|c| ctx.ink_bounds(c.encode_utf8(&mut [0; 4]), font_size))
                            .map_or(text_y, |ink| centre_y - (ink.y + ink.h * 0.5))
                    }
                };
                let part = ButtonPart { kind, x, width, y };
                x += width + ICON_GAP;
                part
            })
            .collect()
    }

    /// Attach a shared `ButtonState`.
    pub fn with_state(mut self, state: Arc<ButtonState>) -> Self {
        self.state = state;
        self
    }

    /// Read pressed/toggled state.
    #[inline]
    pub fn is_pressed(&self) -> bool {
        self.state.is_pressed()
    }

    /// Read active focus state.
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
    pub fn with_text_color(mut self, color: [f32; 4]) -> Self {
        self.text_color = Some(color);
        self
    }

    /// Set background fill color.
    pub fn with_bg(mut self, bg_color: [f32; 4]) -> Self {
        self.bg_color = Some(bg_color);
        self
    }

    /// Set border color and thickness.
    pub fn with_border(mut self, border_color: [f32; 4], thickness: f32) -> Self {
        self.border_color = Some(border_color);
        self.border_thickness = thickness;
        self
    }

    /// Set corner radius.
    pub fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = Some(radius);
        self
    }

    /// Set active focus state.
    pub fn with_active(self, is_active: bool) -> Self {
        self.state.set_active(is_active);
        self
    }

    /// Set pressed / toggled state.
    pub fn with_pressed(self, is_pressed: bool) -> Self {
        self.state.set_pressed(is_pressed);
        self
    }

    /// Set custom glow ring style.
    pub fn with_glow_style(mut self, style: GlowRingStyle) -> Self {
        self.glow_style = Some(style);
        self
    }

    /// Set custom tooltip style.
    pub fn with_tooltip_style(mut self, style: TooltipStyle) -> Self {
        self.tooltip_style = Some(style);
        self
    }

    /// Draw a `"XX - Name"` label as its abbreviation with the name as a tooltip
    /// (`true`), or as written (`false`, the default).
    pub fn with_abbreviate(mut self, abbreviate: bool) -> Self {
        self.abbreviate = abbreviate;
        self
    }

    /// Obtain a borrowed handle to inspect the button's value.
    pub fn handle(&self) -> ControlHandle<'_, Self> {
        ControlHandle::new(self)
    }

    /// The text the button draws: its label as written, or, with
    /// [`with_abbreviate`](Self::with_abbreviate), up to the tooltip's separator.
    #[inline]
    pub fn shown_text(&self) -> &str {
        if self.abbreviate {
            split_label(&self.text).0
        } else {
            &self.text
        }
    }

    /// The button's tooltip, if it abbreviates and its label carries one.
    #[inline]
    pub fn tooltip(&self) -> Option<&str> {
        if self.abbreviate {
            split_label(&self.text).1
        } else {
            None
        }
    }

    /// Whether the pointer is over the button.
    #[inline]
    pub fn is_hovered(&self) -> bool {
        self.state.is_hovered()
    }
}

impl DrawControl for Button {
    fn draw(&self, list: &mut DrawList, ctx: &DrawContext) {
        let font_size = ctx.font_size(self.font_size);
        let rad = self.corner_radius.unwrap_or(ctx.theme.corner_radius);

        let default_bg = [0.08, 0.12, 0.18, 0.90];
        let bg_col = if self.is_pressed() {
            self.bg_color
                .map(|c| [c[0] * 1.5, c[1] * 1.5, c[2] * 1.5, c[3]])
                .unwrap_or([0.16, 0.32, 0.52, 0.95])
        } else {
            self.bg_color.unwrap_or(default_bg)
        };

        let filled = self.container == ButtonContainer::Filled;
        if filled {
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

            let border_col = if self.is_pressed() {
                [0.35, 0.88, 1.0, 0.95]
            } else {
                self.border_color.unwrap_or([0.18, 0.65, 0.92, 0.60])
            };
            if self.border_thickness > 0.0 {
                list.push(SdfInstance {
                    kind: SdfKind::Outline {
                        radius: rad,
                        thickness: self.border_thickness,
                    },
                    position: self.rect.pos(),
                    size: self.rect.size(),
                    color: border_col,
                    anim: 0,
                });
            }
        }

        let text_col = if self.is_pressed() && filled {
            [1.0, 1.0, 1.0, 1.0]
        } else {
            ctx.text_color(self.text_color)
        };
        if !filled && self.is_pressed() {
            let d = self.rect.w.min(self.rect.h);
            let [cx, cy] = self.rect.center();
            let mut layer = text_col;
            layer[3] *= 0.12;
            list.push(SdfInstance {
                kind: SdfKind::Circle,
                position: [cx - d * 0.5, cy - d * 0.5],
                size: [d, d],
                color: layer,
                anim: 0,
            });
        }
        for part in self.parts(ctx) {
            let mut buf = [0; 4];
            let s: &str = match part.kind {
                ButtonPartKind::BeforeIcon => {
                    self.before_icon.map_or("", |c| &*c.encode_utf8(&mut buf))
                }
                ButtonPartKind::AfterIcon => {
                    self.after_icon.map_or("", |c| &*c.encode_utf8(&mut buf))
                }
                ButtonPartKind::Text => self.shown_text(),
            };
            ctx.draw_text(list, s, [part.x, part.y], font_size, text_col);
        }

        if self.is_active() || ctx.state.contains(NodeState::FOCUSED) {
            let style = self.glow_style.unwrap_or_default();
            draw_glowing_ring(list, self.rect, &style, &ctx.theme);
        }
    }

    fn draw_overlay(&self, list: &mut DrawList, ctx: &DrawContext) {
        if !self.is_hovered() {
            return;
        }
        if let Some(tip) = self.tooltip() {
            let style = self.tooltip_style.unwrap_or_default();
            draw_tooltip(list, ctx, self.rect, tip, &style);
        }
    }
}

impl HostedControl for Button {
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
            } => {
                self.state.click();
                Some(ControlAction::Activated { part: hit_part })
            }
            _ => None,
        }
    }

    fn handle_keyboard(&self, event: &KeyboardEvent, _ctx: &EventContext) -> Option<ControlAction> {
        if event.is_down()
            && let Some(Key::Enter | Key::Space) = event.key()
        {
            self.state.click();
            return Some(ControlAction::Activated {
                part: ControlPart::Body,
            });
        }
        None
    }

    fn set_hover(&self, hover: Option<ControlPart>) {
        self.state.set_hovered(hover.is_some());
    }
}

impl ReadValue<String> for Button {
    fn read_value(&self) -> String {
        self.text.clone()
    }
}

impl ReadValue<bool> for Button {
    fn read_value(&self) -> bool {
        self.is_pressed()
    }
}

#[cfg(test)]
mod momentary_tests {
    use super::ButtonState;

    #[test]
    fn a_latching_button_stays_down_and_a_momentary_one_does_not() {
        let latch = ButtonState::new(false);
        latch.click();
        assert!(latch.is_pressed(), "a latching button holds its press");

        let tap = ButtonState::momentary(false);
        tap.click();
        assert!(!tap.is_pressed(), "a momentary button lets go of its press");
    }

    #[test]
    fn a_press_is_taken_once_however_many_events_reported_it() {
        let tap = ButtonState::momentary(false);
        tap.click();
        tap.click();
        assert!(tap.take_click(), "the press must be there to take");
        assert!(!tap.take_click(), "and must only be taken once");
    }

    #[test]
    fn a_momentary_button_can_still_be_shown_as_the_one_that_is_on() {
        let tab = ButtonState::momentary(false);
        tab.set_pressed(true);
        assert!(tab.is_pressed(), "being on is the owner's to say");
        assert!(!tab.take_click(), "and is not a press");
    }
}
