//! A basic confirm modal: a title, a message and two buttons, answered
//! through a callback (docs/design/20261213_01_EDITABLE_DROPDOWN_PLAN.md,
//! section 2.5).
//!
//! It is a [`ModalDialog`] whose content is the title, the message wrapped
//! at words, and Cancel and the confirming button. The app pushes it with
//! `router.push_modal(id, modal)`.

use std::cell::{Cell, Ref, RefCell};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use libmsdf::drawlist::{DrawList, LINE_BOX_RATIO};

use crate::button::Button;
use crate::control::HostedControl;
use crate::event::{
    ControlAction, ControlPart, EventContext, GestureEvent, InputEvent, Key, KeyboardEvent,
    MouseEvent,
};
use crate::filter::{FilterContext, Filtered, InputFilter};
use crate::label::{Label, LabelWrap};
use crate::modal::{
    LayerContext, LayerFilter, LayerShape, Modal, ModalDialog, ModalLayerFilter, ModalOptions,
    ModalPhase, PanelFrame,
};
use crate::rect::{Rect, TextAlign};
use crate::router::NodeId;
use crate::traits::{DrawContext, DrawControl};

/// Inside the card, on every side.
const PADDING: f32 = 16.0;
/// Between the title and the message.
const TITLE_GAP: f32 = 8.0;
/// Between the message and the buttons.
const BUTTONS_GAP: f32 = 16.0;
const BUTTON_HEIGHT: f32 = 42.0;
/// Each button is half the row less this.
const BUTTON_INSET: f32 = 4.0;
/// The title's size against the font size.
const TITLE_SCALE: f32 = 1.15;
/// The second pass that draws the title bold.
const BOLD_OFFSET: f32 = 0.6;
/// The card stays this far inside the viewport, in all.
const VIEWPORT_INSET: f32 = 32.0;

/// A confirm modal's look (`#[non_exhaustive]`; there is no theme field,
/// because `ControlTheme` is exhaustive).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ConfirmModalOptions {
    /// The card's fill.
    pub card_bg: [f32; 4],
    /// The cancelling button's fill.
    pub button_bg: [f32; 4],
    /// The confirming button's fill when destructive.
    pub destructive_color: [f32; 4],
    pub corner_radius: f32,
    /// `None`: the theme's `default_font_size`.
    pub font_size: Option<f32>,
}

impl Default for ConfirmModalOptions {
    fn default() -> Self {
        Self {
            card_bg: [0.10, 0.13, 0.18, 0.98],
            button_bg: [0.18, 0.22, 0.30, 1.0],
            destructive_color: [0.62, 0.16, 0.14, 1.0],
            corner_radius: 12.0,
            font_size: None,
        }
    }
}

impl ConfirmModalOptions {
    /// The defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// The card's fill.
    pub fn card_bg(mut self, color: [f32; 4]) -> Self {
        self.card_bg = color;
        self
    }

    /// The cancelling button's fill.
    pub fn button_bg(mut self, color: [f32; 4]) -> Self {
        self.button_bg = color;
        self
    }

    /// The confirming button's fill when destructive.
    pub fn destructive_color(mut self, color: [f32; 4]) -> Self {
        self.destructive_color = color;
        self
    }

    /// The card's corner radius.
    pub fn corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = radius;
        self
    }

    /// Override the theme's font size.
    pub fn font_size(mut self, size: f32) -> Self {
        self.font_size = Some(size);
        self
    }
}

type AnswerFn = Arc<dyn Fn(bool) + Send + Sync>;

/// The answer, given once.
#[derive(Default)]
struct Answer {
    given: AtomicBool,
    f: Mutex<Option<AnswerFn>>,
}

impl Answer {
    fn give(&self, yes: bool) {
        if self.given.swap(true, Ordering::Relaxed) {
            return;
        }
        let f = self.f.lock().unwrap().clone();
        if let Some(f) = f {
            f(yes);
        }
    }
}

/// The dialog as built for one font size, accent and height.
struct Built {
    dialog: ModalDialog,
    confirm: NodeId,
    cancel: NodeId,
    font_size: f32,
    accent: [f32; 4],
}

/// A title, a message and two buttons, answered through
/// [`on_answer`](Self::on_answer): true for the confirming button or
/// Enter, false for Cancel, an outside tap, Back or Escape.
pub struct ConfirmModal {
    viewport: Rect,
    width: f32,
    title: String,
    message: String,
    confirm_text: String,
    cancel_text: String,
    destructive: bool,
    options: ConfirmModalOptions,
    answer: Arc<Answer>,
    /// The card, shared with the layer filter.
    frame: Arc<Mutex<Rect>>,
    /// Always `Some` once `new` returns.
    built: RefCell<Option<Built>>,
    /// Made into a layer: dropped, it has closed.
    layered: Cell<bool>,
}

impl fmt::Debug for ConfirmModal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfirmModal")
            .field("title", &self.title)
            .field("message", &self.message)
            .field("confirm_text", &self.confirm_text)
            .field("cancel_text", &self.cancel_text)
            .field("destructive", &self.destructive)
            .field("frame", &self.frame_rect())
            .finish_non_exhaustive()
    }
}

impl ConfirmModal {
    /// Centred in `viewport`, `width` wide (clamped to the viewport less
    /// 32 px), as tall as its text needs.
    pub fn new(
        viewport: Rect,
        width: f32,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        let mut modal = Self {
            viewport,
            width,
            title: title.into(),
            message: message.into(),
            confirm_text: "OK".into(),
            cancel_text: "Cancel".into(),
            destructive: false,
            options: ConfirmModalOptions::default(),
            answer: Arc::default(),
            frame: Arc::new(Mutex::new(Rect::default())),
            built: RefCell::new(None),
            layered: Cell::new(false),
        };
        modal.rebuild_default();
        modal
    }

    /// The confirming button's text (default "OK").
    pub fn with_confirm_text(mut self, text: impl Into<String>) -> Self {
        self.confirm_text = text.into();
        self.rebuild_default();
        self
    }

    /// The cancelling button's text (default "Cancel").
    pub fn with_cancel_text(mut self, text: impl Into<String>) -> Self {
        self.cancel_text = text.into();
        self.rebuild_default();
        self
    }

    /// Draws the confirming button in `destructive_color` (default false:
    /// `accent_color`).
    pub fn destructive(mut self, on: bool) -> Self {
        self.destructive = on;
        self.rebuild_default();
        self
    }

    /// Called once with true for the confirming button, false for any
    /// other way it closes.
    pub fn on_answer(self, f: impl Fn(bool) + Send + Sync + 'static) -> Self {
        *self.answer.f.lock().unwrap() = Some(Arc::new(f));
        self
    }

    /// Its look.
    pub fn with_options(mut self, options: ConfirmModalOptions) -> Self {
        self.options = options;
        self.rebuild_default();
        self
    }

    /// The dialog as last built.
    fn built(&self) -> Ref<'_, Built> {
        Ref::map(self.built.borrow(), |b| b.as_ref().expect("built in new"))
    }

    /// The card's rect, as last laid out.
    fn frame_rect(&self) -> Rect {
        *self.frame.lock().unwrap()
    }

    /// Lay out for the default theme, until a draw says otherwise.
    fn rebuild_default(&mut self) {
        let ctx = DrawContext::default();
        let built = self.build(&ctx);
        *self.built.get_mut() = Some(built);
    }

    /// The message's height for the card's inner width.
    fn message_label(&self, rect: Rect, font_size: f32) -> Label {
        Label::new(self.message.clone(), rect)
            .with_font_size(font_size)
            .with_wrap(LabelWrap::Word)
            .with_align(TextAlign::Left)
    }

    /// The card's width and height for `ctx`.
    fn size(&self, ctx: &DrawContext) -> [f32; 2] {
        let font_size = ctx.font_size(self.options.font_size);
        let w = self
            .width
            .min(self.viewport.w - VIEWPORT_INSET)
            .max(2.0 * PADDING);
        let inner_w = w - 2.0 * PADDING;
        let title_h = TITLE_SCALE * font_size * LINE_BOX_RATIO;
        let (_, message_h) = self
            .message_label(Rect::new(0.0, 0.0, inner_w, 0.0), font_size)
            .measure(inner_w, ctx);
        let h = 2.0 * PADDING + title_h + TITLE_GAP + message_h + BUTTONS_GAP + BUTTON_HEIGHT;
        [w, h]
    }

    /// The dialog laid out for `ctx`.
    fn build(&self, ctx: &DrawContext) -> Built {
        let font_size = ctx.font_size(self.options.font_size);
        let accent = ctx.theme.accent_color;
        let size = self.size(ctx);
        let mut dialog =
            ModalDialog::centered(self.viewport, size, PADDING).with_frame(PanelFrame {
                bg_color: Some(self.options.card_bg),
                border_color: None,
                border_thickness: 0.0,
                corner_radius: Some(self.options.corner_radius),
            });
        let c = dialog.content_rect();
        *self.frame.lock().unwrap() = dialog.frame_rect();

        let title_size = TITLE_SCALE * font_size;
        let title_h = title_size * LINE_BOX_RATIO;
        let message_h = size[1] - 2.0 * PADDING - title_h - TITLE_GAP - BUTTONS_GAP - BUTTON_HEIGHT;
        let message_y = c.y + title_h + TITLE_GAP;
        let buttons_y = message_y + message_h + BUTTONS_GAP;
        let button_w = (c.w * 0.5 - BUTTON_INSET).max(0.0);
        let confirm_bg = if self.destructive {
            self.options.destructive_color
        } else {
            accent
        };

        let content = dialog.content_mut();
        // The title twice, the second a little right: bold without a bold
        // face.
        for dx in [0.0, BOLD_OFFSET] {
            content.add(
                None,
                Label::new(
                    self.title.clone(),
                    Rect::new(c.x + dx, c.y, c.w - dx, title_h),
                )
                .with_font_size(title_size)
                .with_align(TextAlign::Left),
            );
        }
        content.add(
            None,
            self.message_label(Rect::new(c.x, message_y, c.w, message_h), font_size),
        );
        let cancel = content.add(
            None,
            Button::new(
                self.cancel_text.clone(),
                Rect::new(c.x, buttons_y, button_w, BUTTON_HEIGHT),
            )
            .with_font_size(font_size)
            .with_bg(self.options.button_bg),
        );
        let confirm = content.add(
            None,
            Button::new(
                self.confirm_text.clone(),
                Rect::new(c.right() - button_w, buttons_y, button_w, BUTTON_HEIGHT),
            )
            .with_font_size(font_size)
            .with_bg(confirm_bg),
        );
        let dialog = dialog
            .with_close_control(cancel)
            .with_close_control(confirm);
        Built {
            dialog,
            confirm,
            cancel,
            font_size,
            accent,
        }
    }

    /// Lay out again if `ctx` (its font size, accent or measures) changed
    /// the card.
    fn fit(&self, ctx: &DrawContext) {
        let font_size = ctx.font_size(self.options.font_size);
        let size = self.size(ctx);
        let stale = {
            let built = self.built();
            let frame = built.dialog.frame_rect();
            built.font_size != font_size
                || built.accent != ctx.theme.accent_color
                || (frame.w - size[0]).abs() > 0.5
                || (frame.h - size[1]).abs() > 0.5
        };
        if stale {
            let built = self.build(ctx);
            *self.built.borrow_mut() = Some(built);
        }
    }

    /// An inner action: a button's close answers by which it was.
    fn answer_for(&self, action: Option<ControlAction>) -> Option<ControlAction> {
        if let Some(ControlAction::Dismiss {
            control: Some(id), ..
        }) = action
        {
            let built = self.built();
            if id == built.confirm {
                self.answer.give(true);
            } else if id == built.cancel {
                self.answer.give(false);
            }
        }
        action
    }
}

impl Drop for ConfirmModal {
    /// A layer that goes without an answer (the app closed it) answers
    /// false.
    fn drop(&mut self) {
        if self.layered.get() {
            self.answer.give(false);
        }
    }
}

impl DrawControl for ConfirmModal {
    fn draw(&self, list: &mut DrawList, ctx: &DrawContext) {
        self.fit(ctx);
        self.built().dialog.draw(list, ctx);
    }
}

impl HostedControl for ConfirmModal {
    fn bounds(&self) -> Rect {
        self.frame_rect()
    }

    fn hit_test(&self, pos: [f32; 2]) -> Option<(ControlPart, f32)> {
        self.built().dialog.hit_test(pos)
    }

    fn handle_mouse(&self, event: &MouseEvent, ctx: &EventContext) -> Option<ControlAction> {
        let action = self.built().dialog.handle_mouse(event, ctx);
        self.answer_for(action)
    }

    /// Enter confirms; other keys go to the buttons (Tab between them).
    fn handle_keyboard(&self, event: &KeyboardEvent, ctx: &EventContext) -> Option<ControlAction> {
        if event.is_down() && event.key() == Some(Key::Enter) {
            self.answer.give(true);
            return Some(ControlAction::Dismiss { control: None });
        }
        let action = self.built().dialog.handle_keyboard(event, ctx);
        self.answer_for(action)
    }

    fn handle_gesture(&self, event: &GestureEvent, ctx: &EventContext) -> Option<ControlAction> {
        self.built().dialog.handle_gesture(event, ctx)
    }

    fn set_hover(&self, hover: Option<ControlPart>) {
        self.built().dialog.set_hover(hover);
    }
}

/// The card as last laid out.
struct CardShape(Arc<Mutex<Rect>>);

impl LayerShape for CardShape {
    fn contains(&self, pos: [f32; 2]) -> bool {
        self.0.lock().unwrap().contains(pos)
    }
}

/// The standard filter, and a false answer once it has closed the layer
/// (an outside tap, Escape, Back).
struct ConfirmFilter {
    inner: ModalLayerFilter<CardShape>,
    layer: LayerContext,
    answer: Arc<Answer>,
}

impl InputFilter for ConfirmFilter {
    fn filter(&self, event: &InputEvent, ctx: &FilterContext) -> Filtered {
        let out = self.inner.filter(event, ctx);
        let state = &self.layer.state;
        if matches!(
            state.phase(self.layer.id),
            ModalPhase::Closing | ModalPhase::Closed
        ) {
            self.answer.give(false);
        }
        out
    }
}

impl LayerFilter for ConfirmFilter {
    fn drawn(&self, list: &DrawList, range: std::ops::Range<usize>) {
        self.inner.drawn(list, range);
    }

    fn reset(&self) {
        self.inner.reset();
    }
}

impl Modal for ConfirmModal {
    /// A backdrop; an outside tap, Escape and Back close it.
    fn options(&self) -> ModalOptions {
        ModalOptions::default()
    }

    fn filter_layer(&self, layer: &LayerContext) -> Box<dyn LayerFilter> {
        self.layered.set(true);
        Box::new(ConfirmFilter {
            inner: ModalLayerFilter::new(CardShape(Arc::clone(&self.frame)), layer.clone()),
            layer: layer.clone(),
            answer: Arc::clone(&self.answer),
        })
    }

    fn covered(&self) {
        self.built().dialog.covered();
    }
}
