//! An editable dropdown: run-time `(label, value)` items in a field whose
//! list opens as a layer of the modal stack, with add, rename and remove
//! each turned on by a callback
//! (docs/design/20261213_01_EDITABLE_DROPDOWN_PLAN.md).
//!
//! The control never changes its own items. It calls back with what the
//! user asked for, and the app replaces the items with
//! [`EditableDropdownState::set_items`] when it agrees. An add or rename
//! callback may refuse a name with a note, which the control shows under
//! the field while the edit stays open.

use std::cell::Cell;
use std::fmt;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use libmsdf::drawlist::{DrawList, LINE_BOX_RATIO, SdfInstance, SdfKind};

use crate::control::HostedControl;
use crate::edit::{Edit, EditState};
use crate::editable_label::{EditableLabelTheme, draw_check, draw_pencil, draw_x};
use crate::event::{
    ControlAction, ControlPart, EventContext, FocusEvent, Key, KeyboardEvent, MouseButton,
    MouseEvent,
};
use crate::flags::{NodeFlags, NodeState};
use crate::handle::ReadValue;
use crate::modal::{
    LayerContext, LayerFilter, LayerShape, Modal, ModalError, ModalLayerFilter, ModalOptions,
    ModalState, ModalTransition,
};
use crate::popup_menu::{PopupMenuTheme, draw_radio};
use crate::rect::{Rect, TextAlign};
use crate::ring::{GlowRingStyle, draw_glowing_ring};
use crate::router::Router;
use crate::scrollbar::cut_to_fit;
use crate::symbol::Symbol;
use crate::traits::{DrawContext, DrawControl};

/// Horizontal text padding in the edit, as `Edit` uses.
const PAD_H: f32 = 4.0;

/// What an editable dropdown's field is editing.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum DropdownEdit<V> {
    /// A new item's name, from +.
    Add,
    /// This item's name, from its pencil; the draft starts as its label.
    Rename(V),
}

/// Called with a selected item's value.
pub(crate) type SelectFn<V> = Arc<dyn Fn(&V) + Send + Sync>;
/// Called with a new item's trimmed name.
pub(crate) type AddFn = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;
/// Called with an item's value and its new trimmed name.
pub(crate) type RenameFn<V> = Arc<dyn Fn(&V, &str) -> Result<(), String> + Send + Sync>;

/// The callbacks that turn the options on.
pub(crate) struct Callbacks<V> {
    pub(crate) select: Option<SelectFn<V>>,
    pub(crate) add: Option<AddFn>,
    pub(crate) rename: Option<RenameFn<V>>,
    pub(crate) remove: Option<SelectFn<V>>,
}

impl<V> Default for Callbacks<V> {
    fn default() -> Self {
        Self {
            select: None,
            add: None,
            rename: None,
            remove: None,
        }
    }
}

/// The edit: what it is for and a refusal's note.
struct EditInner<V> {
    kind: Option<DropdownEdit<V>>,
    note: Option<String>,
}

/// A press on the list: where it went down, or that it moved away.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) enum ListPress {
    /// No press seen (a host that sends Click alone acts on it).
    #[default]
    None,
    /// Down on this row's part.
    At(usize, RowPart),
    /// The press scrolled the list or left its part: its Click does nothing.
    Cancelled,
}

/// The parts of a list row.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum RowPart {
    /// The mark or the label: select.
    Select,
    /// The pencil: rename.
    Rename,
    /// The X: remove.
    Remove,
}

/// Where the open list and its rows are, as last drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ListLayout {
    /// The list's frame.
    pub(crate) frame: Rect,
    /// The rows' clip: the frame less its padding.
    pub(crate) inner: Rect,
    /// Every row's rect, scrolled.
    pub(crate) rows: Vec<Rect>,
    /// How far the rows can scroll.
    pub(crate) max_scroll: f32,
    pub(crate) above: bool,
}

/// The list: whether it is open, where, and its modal stack binding.
#[derive(Default)]
pub(crate) struct ListInner {
    pub(crate) open: bool,
    pub(crate) anchor: Rect,
    pub(crate) binding: Option<(Arc<ModalState>, Symbol)>,
    pub(crate) press: ListPress,
    pub(crate) hover: Option<usize>,
    pub(crate) scroll: f32,
    pub(crate) layout: Option<ListLayout>,
}

/// The shared state of an [`EditableDropdown`](crate::EditableDropdown):
/// its items and selection, the edit, the callbacks and the list.
pub struct EditableDropdownState<V> {
    items: RwLock<Vec<(String, V)>>,
    selected: AtomicUsize,
    /// Moves on every change.
    version: AtomicU64,
    edit: Mutex<EditInner<V>>,
    draft: Arc<EditState>,
    callbacks: RwLock<Callbacks<V>>,
    list: Mutex<ListInner>,
}

impl<V> fmt::Debug for EditableDropdownState<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditableDropdownState")
            .field("len", &self.items.read().map(|i| i.len()).unwrap_or(0))
            .field("selected", &self.selected.load(Ordering::Relaxed))
            .field("version", &self.version.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl<V: Clone + PartialEq + Send + Sync + 'static> EditableDropdownState<V> {
    /// The state with `items`; `selected` is clamped, 0 with no items.
    pub fn new(items: Vec<(String, V)>, selected: usize) -> Arc<Self> {
        let selected = selected.min(items.len().saturating_sub(1));
        Arc::new(Self {
            items: RwLock::new(items),
            selected: AtomicUsize::new(selected),
            version: AtomicU64::new(0),
            edit: Mutex::new(EditInner {
                kind: None,
                note: None,
            }),
            draft: Arc::new(EditState::new("")),
            callbacks: RwLock::new(Callbacks::default()),
            list: Mutex::new(ListInner::default()),
        })
    }

    pub(crate) fn bump(&self) {
        self.version.fetch_add(1, Ordering::Relaxed);
    }

    /// Replaces the items, as `ChoiceState::set_items`: the selection stays
    /// on the same value if it is still there, else it moves to the first
    /// item. An open list is redrawn with the new items.
    pub fn set_items(&self, items: Vec<(String, V)>) {
        let old = self.selected().map(|(_, v)| v);
        let index = old
            .and_then(|v| items.iter().position(|(_, w)| *w == v))
            .unwrap_or(0);
        *self.items.write().unwrap() = items;
        self.selected.store(index, Ordering::Relaxed);
        self.bump();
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

    /// Sets the selected index; true when it changed.
    pub(crate) fn set_index(&self, index: usize) -> bool {
        let changed = self.selected.swap(index, Ordering::Relaxed) != index;
        if changed {
            self.bump();
        }
        changed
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

    /// Every item, in order.
    pub fn items(&self) -> Vec<(String, V)> {
        self.items.read().unwrap().clone()
    }

    /// How many items there are.
    pub fn len(&self) -> usize {
        self.items.read().unwrap().len()
    }

    /// Whether there are no items.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The item at `index`.
    pub(crate) fn item(&self, index: usize) -> Option<(String, V)> {
        self.items.read().unwrap().get(index).cloned()
    }

    /// The label of the item with `value`.
    fn label_of(&self, value: &V) -> Option<String> {
        self.items
            .read()
            .unwrap()
            .iter()
            .find(|(_, v)| v == value)
            .map(|(l, _)| l.clone())
    }

    /// Moves on every change: the items, the selection, the list opening
    /// or closing, the edit, its draft and its note.
    pub fn version(&self) -> u64 {
        self.reconcile();
        self.version.load(Ordering::Relaxed)
    }

    /// Whether the list is open.
    pub fn is_open(&self) -> bool {
        self.reconcile();
        self.list().open
    }

    /// Closes the list; no callback.
    pub fn close(&self) {
        let binding = {
            let mut list = self.list();
            if !list.open {
                return;
            }
            list.open = false;
            list.press = ListPress::None;
            list.hover = None;
            list.binding.clone()
        };
        self.bump();
        if let Some((modal, id)) = binding {
            modal.close(id);
        }
    }

    /// Opens the list below (or above) `anchor`, pushing its entry on the
    /// bound modal stack. False with no items or when already open.
    pub(crate) fn open(&self, anchor: Rect) -> bool {
        if self.is_empty() {
            return false;
        }
        self.reconcile();
        let binding = {
            let mut list = self.list();
            if list.open {
                return false;
            }
            list.open = true;
            list.anchor = anchor;
            list.press = ListPress::None;
            list.hover = None;
            list.scroll = 0.0;
            list.layout = None;
            list.binding.clone()
        };
        self.bump();
        if let Some((modal, id)) = binding
            && !modal.contains(id)
        {
            modal.push_with(id, ModalTransition::Instant);
        }
        true
    }

    /// A list that is open but whose entry is gone was dismissed by the
    /// stack (an outside tap, Escape, Back, or the app's stack calls).
    fn reconcile(&self) {
        let gone = {
            let mut list = self.list();
            let gone = list.open
                && list
                    .binding
                    .as_ref()
                    .is_some_and(|(modal, id)| !modal.contains(*id));
            if gone {
                list.open = false;
                list.press = ListPress::None;
                list.hover = None;
            }
            gone
        };
        if gone {
            self.bump();
        }
    }

    /// Bind to a modal stack's state under the entry `id`.
    pub(crate) fn bind(&self, modal: Arc<ModalState>, id: Symbol) {
        self.list().binding = Some((modal, id));
    }

    pub(crate) fn list(&self) -> MutexGuard<'_, ListInner> {
        self.list.lock().unwrap()
    }

    /// What the field is editing, if anything.
    pub fn editing(&self) -> Option<DropdownEdit<V>> {
        self.edit.lock().unwrap().kind.clone()
    }

    /// Whether the field is editing.
    pub(crate) fn is_editing(&self) -> bool {
        self.edit.lock().unwrap().kind.is_some()
    }

    /// The draft while editing.
    pub fn draft(&self) -> Option<String> {
        self.is_editing().then(|| self.draft.text())
    }

    /// The field's `EditState`.
    pub(crate) fn draft_state(&self) -> &Arc<EditState> {
        &self.draft
    }

    /// A refusal's note, while editing.
    pub(crate) fn note(&self) -> Option<String> {
        self.edit.lock().unwrap().note.clone()
    }

    /// A soft keyboard's whole text; the cursor goes to the end, and any
    /// note clears. Ignored unless editing.
    pub fn set_draft(&self, text: impl Into<String>) {
        if !self.is_editing() {
            return;
        }
        self.draft.set_text(text);
        self.draft.move_cursor_end();
        self.draft_changed();
    }

    /// The draft changed (typed keys, a soft keyboard): any note clears.
    pub(crate) fn draft_changed(&self) {
        self.edit.lock().unwrap().note = None;
        self.bump();
    }

    /// Starts an edit of `kind` over `text`, cursor at the end.
    fn begin(&self, kind: DropdownEdit<V>, text: String) {
        self.draft.set_text(text);
        self.draft.move_cursor_end();
        self.draft.set_active(true);
        *self.edit.lock().unwrap() = EditInner {
            kind: Some(kind),
            note: None,
        };
        self.bump();
    }

    /// Starts an add edit over an empty draft.
    pub(crate) fn begin_add(&self) {
        self.begin(DropdownEdit::Add, String::new());
    }

    /// Starts a rename of the item with `value`, the draft its label.
    pub(crate) fn begin_rename(&self, value: V) {
        let label = self.label_of(&value).unwrap_or_default();
        self.begin(DropdownEdit::Rename(value), label);
    }

    /// Trims the draft and, if it is not empty, gives it to the add or
    /// rename callback. `Ok` ends the edit. `Err(note)` keeps it open and
    /// shows the note under the field. Returns whether the edit ended.
    pub fn confirm(&self) -> bool {
        let Some(kind) = self.editing() else {
            return false;
        };
        let name = self.draft.text().trim().to_owned();
        if name.is_empty() {
            return false;
        }
        // The callbacks are cloned out, so none of the state's locks is held
        // while one runs: it may call set_items or select_value.
        let result = match kind {
            DropdownEdit::Add => {
                let add = self.callbacks.read().unwrap().add.clone();
                add.map_or(Ok(()), |f| f(&name))
            }
            DropdownEdit::Rename(value) => {
                if self.label_of(&value).as_deref() == Some(name.as_str()) {
                    Ok(())
                } else {
                    let rename = self.callbacks.read().unwrap().rename.clone();
                    rename.map_or(Ok(()), |f| f(&value, &name))
                }
            }
        };
        match result {
            Ok(()) => {
                self.stop();
                true
            }
            Err(note) => {
                self.edit.lock().unwrap().note = Some(note);
                self.bump();
                false
            }
        }
    }

    /// Ends the edit with no callback; false if not editing.
    pub fn cancel(&self) -> bool {
        if !self.is_editing() {
            return false;
        }
        self.stop();
        true
    }

    fn stop(&self) {
        *self.edit.lock().unwrap() = EditInner {
            kind: None,
            note: None,
        };
        self.draft.set_active(false);
        self.bump();
    }

    pub(crate) fn callbacks(&self) -> std::sync::RwLockReadGuard<'_, Callbacks<V>> {
        self.callbacks.read().unwrap()
    }

    pub(crate) fn set_callbacks(&self, f: impl FnOnce(&mut Callbacks<V>)) {
        f(&mut self.callbacks.write().unwrap());
        self.bump();
    }
}

/// Padding before the closed field's label and after its chevron.
const FIELD_PAD: f32 = 8.0;

/// The note's size against the font size.
const NOTE_SCALE: f32 = 0.85;

/// Where an editable dropdown's parts are, for its current mode.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct DropdownParts {
    /// The field: the selected label (closed) or the edit.
    pub(crate) field: Rect,
    /// The + (closed, with an add callback) or the check (editing).
    pub(crate) button: Option<Rect>,
    /// The X, while editing.
    pub(crate) cancel: Option<Rect>,
}

/// The selected label in a field with a down chevron; a tap opens every
/// item as a list. Add, rename and remove are turned on by giving their
/// callbacks (`on_add`, `on_rename`, `on_remove`).
#[derive(Clone)]
#[non_exhaustive]
pub struct EditableDropdown<V: 'static> {
    /// The items, selection, edit and callbacks, shared with the app and
    /// the list.
    pub state: Arc<EditableDropdownState<V>>,
    /// Bounding rectangle: the field and, with an add callback, the +.
    pub rect: Rect,
    /// Drawn, in the placeholder colour, over an empty draft.
    pub placeholder: String,
    /// Drawn, muted, with no items.
    pub empty_text: String,
    /// `None`: the theme's `default_font_size`.
    pub font_size: Option<f32>,
    /// `None`: the theme's `text_color`.
    pub text_color: Option<[f32; 4]>,
    /// The theme of the last draw, for hit testing.
    last: Cell<EditableLabelTheme>,
}

impl<V> fmt::Debug for EditableDropdown<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditableDropdown")
            .field("state", &self.state)
            .field("rect", &self.rect)
            .field("placeholder", &self.placeholder)
            .field("empty_text", &self.empty_text)
            .field("font_size", &self.font_size)
            .field("text_color", &self.text_color)
            .finish_non_exhaustive()
    }
}

impl<V: Clone + PartialEq + Send + Sync + 'static> EditableDropdown<V> {
    /// The closed field (a tap on it while editing is the edit's).
    pub const FIELD: ControlPart = ControlPart::Value;
    /// The field while editing (`Edit`'s part).
    pub const EDIT: ControlPart = ControlPart::NumericBox;
    /// The +, with an add callback.
    pub const ADD: ControlPart = ControlPart::Custom(0x4544_0001);
    /// The check, while editing.
    pub const CONFIRM: ControlPart = ControlPart::Custom(0x4544_0002);
    /// The X, while editing.
    pub const CANCEL: ControlPart = ControlPart::Custom(0x4544_0003);

    /// A dropdown over `state` in `rect`: no callbacks, "New name" as the
    /// placeholder and "None" with no items.
    pub fn new(state: Arc<EditableDropdownState<V>>, rect: Rect) -> Self {
        Self {
            state,
            rect,
            placeholder: "New name".into(),
            empty_text: "None".into(),
            font_size: None,
            text_color: None,
            last: Cell::new(EditableLabelTheme::default()),
        }
    }

    /// Called with an item's value when its row is tapped; the selection
    /// has already moved to it.
    pub fn on_select(self, f: impl Fn(&V) + Send + Sync + 'static) -> Self {
        self.state.set_callbacks(|c| c.select = Some(Arc::new(f)));
        self
    }

    /// Turns on add: a + right of the field starts a one-line edit, and a
    /// confirmed non-empty trimmed name is given to `f`. `Err(note)`
    /// refuses it and keeps the edit open with the note shown.
    pub fn on_add(self, f: impl Fn(&str) -> Result<(), String> + Send + Sync + 'static) -> Self {
        self.state.set_callbacks(|c| c.add = Some(Arc::new(f)));
        self
    }

    /// Turns on rename: a pencil on each list row edits that item's name
    /// in the field, and a confirmed new name is given to `f` with the
    /// item's value. `Err(note)` refuses it, as for add.
    pub fn on_rename(
        self,
        f: impl Fn(&V, &str) -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        self.state.set_callbacks(|c| c.rename = Some(Arc::new(f)));
        self
    }

    /// Turns on remove: an X on each list row (but the only one) calls `f`
    /// with that item's value; the list has already closed.
    pub fn on_remove(self, f: impl Fn(&V) + Send + Sync + 'static) -> Self {
        self.state.set_callbacks(|c| c.remove = Some(Arc::new(f)));
        self
    }

    /// The text drawn over an empty draft.
    pub fn with_placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// The text drawn, muted, with no items.
    pub fn with_empty_text(mut self, text: impl Into<String>) -> Self {
        self.empty_text = text.into();
        self
    }

    /// Override the theme's font size.
    pub fn with_font_size(mut self, size: f32) -> Self {
        self.font_size = Some(size);
        self
    }

    /// Override the theme's text colour.
    pub fn with_text_color(mut self, color: [f32; 4]) -> Self {
        self.text_color = Some(color);
        self
    }

    /// The parts' rects for the current mode and `theme`.
    pub(crate) fn parts(&self, theme: &EditableLabelTheme) -> DropdownParts {
        let r = self.rect;
        let bw = theme.button_width.clamp(0.0, r.w.max(0.0));
        if self.state.is_editing() {
            let check = Rect::new(r.right() - bw, r.y, bw, r.h);
            let x_start = (check.x - bw).max(r.x);
            let cancel = Rect::new(x_start, r.y, check.x - x_start, r.h);
            let field_w = (cancel.x - theme.gap - r.x).max(0.0);
            return DropdownParts {
                field: Rect::new(r.x, r.y, field_w, r.h),
                button: Some(check),
                cancel: Some(cancel),
            };
        }
        if self.state.callbacks().add.is_some() {
            let plus = Rect::new(r.right() - bw, r.y, bw, r.h);
            let field_w = (plus.x - theme.gap - r.x).max(0.0);
            DropdownParts {
                field: Rect::new(r.x, r.y, field_w, r.h),
                button: Some(plus),
                cancel: None,
            }
        } else {
            DropdownParts {
                field: r,
                button: None,
                cancel: None,
            }
        }
    }

    /// The edit over the draft, in `rect`.
    fn edit_field(&self, theme: &EditableLabelTheme, rect: Rect) -> Edit {
        Edit {
            state: self.state.draft_state().clone(),
            rect,
            align: TextAlign::Left,
            font_size: self.font_size,
            text_color: self.text_color,
            bg_color: Some(theme.field_bg),
            border_color: Some(theme.field_border),
            border_thickness: theme.field_border_thickness,
            corner_radius: None,
            glow_style: None,
        }
    }

    /// The edit at its place for the last drawn theme.
    fn last_edit_field(&self) -> Edit {
        let theme = self.last.get();
        self.edit_field(&theme, self.parts(&theme).field)
    }

    /// Whether the trimmed draft is empty (the check takes no taps).
    fn draft_is_blank(&self) -> bool {
        self.state.draft().is_none_or(|d| d.trim().is_empty())
    }

    /// The note's text, pen, size and colour, cut to the control's width.
    pub(crate) fn note_run(&self, ctx: &DrawContext) -> Option<(String, [f32; 2], f32, [f32; 4])> {
        let note = self.state.note()?;
        let theme = &ctx.theme.editable_label;
        let size = ctx.font_size(self.font_size) * NOTE_SCALE;
        let text = cut_to_fit(&note, (self.rect.w - 2.0 * PAD_H).max(0.0), |t| {
            ctx.text_advance(t, size)
        });
        let pen = [self.rect.x + PAD_H, self.rect.bottom() + 2.0];
        let color = theme.clear_color.unwrap_or(ctx.theme.muted_text_color);
        Some((text, pen, size, color))
    }

    /// Opens the list under the control.
    fn open_list(&self) -> bool {
        self.state.open(self.rect)
    }
}

fn rounded(radius: f32) -> SdfKind {
    if radius > 0.0 {
        SdfKind::RoundedBox { radius }
    } else {
        SdfKind::Box
    }
}

/// A down chevron: two segments, `s` wide.
fn draw_chevron(list: &mut DrawList, c: [f32; 2], s: f32, t: f32, col: [f32; 4]) {
    let h = s * 0.5;
    let q = s * 0.25;
    list.push_line([c[0] - h, c[1] - q], [c[0], c[1] + q], t, col);
    list.push_line([c[0], c[1] + q], [c[0] + h, c[1] - q], t, col);
}

/// A plus: two segments.
fn draw_plus(list: &mut DrawList, c: [f32; 2], s: f32, t: f32, col: [f32; 4]) {
    let h = s * 0.4;
    list.push_line([c[0] - h, c[1]], [c[0] + h, c[1]], t, col);
    list.push_line([c[0], c[1] - h], [c[0], c[1] + h], t, col);
}

impl<V: Clone + PartialEq + Send + Sync + 'static> DrawControl for EditableDropdown<V> {
    fn draw(&self, list: &mut DrawList, ctx: &DrawContext) {
        let theme = ctx.theme.editable_label;
        self.last.set(theme);
        let parts = self.parts(&theme);
        let font_size = ctx.font_size(self.font_size);
        let line_box_h = font_size * LINE_BOX_RATIO;
        let muted = ctx.theme.muted_text_color;
        let placeholder_col = theme.placeholder_color.unwrap_or(muted);
        let s = theme.icon_size;
        let t = theme.icon_thickness;
        let field = parts.field;
        let pen_y = field.y + (field.h - line_box_h) * 0.5;

        if self.state.is_editing() {
            self.edit_field(&theme, field).draw(list, ctx);
            if self.state.draft().is_some_and(|d| d.is_empty()) {
                ctx.draw_text(
                    list,
                    &self.placeholder,
                    [field.x + PAD_H, pen_y],
                    font_size,
                    placeholder_col,
                );
            }
            if let Some(cancel) = parts.cancel {
                let col = theme.clear_color.unwrap_or(muted);
                draw_x(list, cancel.center(), s, t, col);
            }
            if let Some(check) = parts.button {
                let col = if self.draft_is_blank() {
                    placeholder_col
                } else {
                    theme.confirm_color.unwrap_or(ctx.theme.accent_color)
                };
                draw_check(list, check.center(), s, t, col);
            }
            if let Some((text, pen, size, color)) = self.note_run(ctx) {
                ctx.draw_text(list, &text, pen, size, color);
            }
            return;
        }

        let radius = ctx.theme.corner_radius;
        list.push(SdfInstance {
            kind: rounded(radius),
            position: field.pos(),
            size: field.size(),
            color: theme.field_bg,
            anim: 0,
        });
        if theme.field_border_thickness > 0.0 {
            list.push(SdfInstance {
                kind: SdfKind::Outline {
                    radius,
                    thickness: theme.field_border_thickness,
                },
                position: field.pos(),
                size: field.size(),
                color: theme.field_border,
                anim: 0,
            });
        }
        let chevron = [field.right() - FIELD_PAD - s * 0.5, field.center()[1]];
        let (text, col) = match self.state.selected() {
            Some((label, _)) => (label, ctx.text_color(self.text_color)),
            None => (self.empty_text.clone(), muted),
        };
        let room = (chevron[0] - s * 0.5 - PAD_H - (field.x + FIELD_PAD)).max(0.0);
        let shown = cut_to_fit(&text, room, |t| ctx.text_advance(t, font_size));
        if ctx.text_advance(&shown, font_size) <= room {
            ctx.draw_text(list, &shown, [field.x + FIELD_PAD, pen_y], font_size, col);
        }
        draw_chevron(list, chevron, s, t, theme.pencil_color.unwrap_or(muted));
        if let Some(plus) = parts.button {
            let col = theme.confirm_color.unwrap_or(ctx.theme.accent_color);
            draw_plus(list, plus.center(), s, t, col);
        }
        if ctx.state.contains(NodeState::FOCUSED) {
            draw_glowing_ring(list, self.rect, &GlowRingStyle::default(), &ctx.theme);
        }
    }
}

impl<V: Clone + PartialEq + Send + Sync + 'static> HostedControl for EditableDropdown<V> {
    fn default_flags(&self) -> NodeFlags {
        NodeFlags::FOCUSABLE
    }

    /// A drag in the edit moves its cursor, not a scroll pane.
    fn claims_drag(&self, part: ControlPart) -> bool {
        part == Self::EDIT && self.state.is_editing()
    }

    fn bounds(&self) -> Rect {
        self.rect
    }

    fn hit_test(&self, pos: [f32; 2]) -> Option<(ControlPart, f32)> {
        if !self.rect.contains(pos) {
            return None;
        }
        let parts = self.parts(&self.last.get());
        let editing = self.state.is_editing();
        let part = if parts.button.is_some_and(|b| b.contains(pos)) {
            if editing { Self::CONFIRM } else { Self::ADD }
        } else if parts.cancel.is_some_and(|c| c.contains(pos)) {
            Self::CANCEL
        } else if parts.field.contains(pos) {
            if editing { Self::EDIT } else { Self::FIELD }
        } else {
            ControlPart::Body
        };
        Some((part, self.rect.normalized_x(pos[0])))
    }

    fn handle_mouse(&self, event: &MouseEvent, ctx: &EventContext) -> Option<ControlAction> {
        let part = ctx.part;
        let editing = self.state.is_editing();
        let activated = Some(ControlAction::Activated { part });
        let click = matches!(
            *event,
            MouseEvent::Click {
                button: MouseButton::Left,
                ..
            }
        );
        match *event {
            _ if click && !editing && part == Self::ADD => {
                let has_add = self.state.callbacks().add.is_some();
                if !has_add {
                    return None;
                }
                self.state.begin_add();
                activated
            }
            _ if click && !editing && part == Self::FIELD => self
                .open_list()
                .then_some(ControlAction::Activated { part }),
            _ if click && part == Self::CONFIRM => {
                if self.draft_is_blank() {
                    return None;
                }
                self.state.confirm();
                activated
            }
            _ if click && part == Self::CANCEL => {
                self.state.cancel();
                activated
            }
            MouseEvent::Down { .. } | MouseEvent::Click { .. } | MouseEvent::Drag { .. }
                if editing && part == Self::EDIT =>
            {
                let action = self.last_edit_field().handle_mouse(event, ctx);
                if action.is_some() {
                    // The cursor moved: drawn anew, the note kept.
                    self.state.bump();
                }
                action
            }
            _ => None,
        }
    }

    fn handle_keyboard(&self, event: &KeyboardEvent, ctx: &EventContext) -> Option<ControlAction> {
        if !event.is_down() {
            return None;
        }
        let key = event.key();
        if !self.state.is_editing() {
            if let Some(Key::Enter | Key::Space) = key
                && self.open_list()
            {
                return Some(ControlAction::Activated { part: Self::FIELD });
            }
            return None;
        }
        match key {
            Some(Key::Enter) => {
                self.state.confirm();
                Some(ControlAction::Activated {
                    part: Self::CONFIRM,
                })
            }
            Some(Key::Escape | Key::Back) => {
                self.state.cancel();
                Some(ControlAction::Activated { part: Self::CANCEL })
            }
            _ => {
                let draft = self.state.draft_state();
                let (text, cursor) = (draft.text(), draft.cursor());
                let action = self.last_edit_field().handle_keyboard(event, ctx);
                if draft.text() != text {
                    self.state.draft_changed();
                } else if draft.cursor() != cursor {
                    self.state.bump();
                }
                action
            }
        }
    }

    /// Losing the focus while editing (the router's Escape, a press
    /// elsewhere, Tab) cancels.
    fn handle_focus(&self, event: FocusEvent) {
        if event == FocusEvent::Lost {
            self.state.cancel();
        }
    }
}

/// The selected value; `V::default()` with no items.
impl<V: Clone + PartialEq + Default + Send + Sync + 'static> ReadValue<V> for EditableDropdown<V> {
    fn read_value(&self) -> V {
        self.state.selected().map(|(_, v)| v).unwrap_or_default()
    }
}

/// How far a press may move before it scrolls the list instead.
const PRESS_SLOP: f32 = 8.0;

/// The parts of one list row.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct RowRects {
    pub(crate) mark: Rect,
    pub(crate) label: Rect,
    pub(crate) rename: Option<Rect>,
    pub(crate) remove: Option<Rect>,
}

/// An editable dropdown's list: every item as a row, each with its own
/// buttons, drawn as a layer of the router's modal stack. The app does not
/// make one: [`Router::attach_editable_dropdown`] does.
pub struct EditableDropdownList<V: 'static> {
    state: Arc<EditableDropdownState<V>>,
    /// The viewport the list stays inside.
    viewport: Rect,
}

impl<V> Clone for EditableDropdownList<V> {
    fn clone(&self) -> Self {
        Self {
            state: Arc::clone(&self.state),
            viewport: self.viewport,
        }
    }
}

impl<V> fmt::Debug for EditableDropdownList<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditableDropdownList")
            .field("state", &self.state)
            .field("viewport", &self.viewport)
            .finish()
    }
}

impl<V: Clone + PartialEq + Send + Sync + 'static> EditableDropdownList<V> {
    /// The list over `state`, inside `viewport`.
    fn new(state: Arc<EditableDropdownState<V>>, viewport: Rect) -> Self {
        Self { state, viewport }
    }

    /// Where the list and its rows go for `theme`: below the anchor, or
    /// above it when there is more room there, scrolling when the rows do
    /// not fit.
    fn layout(&self, theme: &PopupMenuTheme) -> ListLayout {
        let n = self.state.len();
        let (anchor, scroll) = {
            let list = self.state.list();
            (list.anchor, list.scroll)
        };
        let vp = self.viewport;
        let (ih, pad, m, off) = (theme.item_height, theme.padding, theme.margin, theme.offset);
        let content_h = 2.0 * pad + n as f32 * ih;
        let below_y = anchor.bottom() + off;
        let room_below = (vp.bottom() - m - below_y).max(0.0);
        let room_above = (anchor.y - off - (vp.y + m)).max(0.0);
        let (y, h, above) = if content_h <= room_below {
            (below_y, content_h, false)
        } else if room_above > room_below {
            let h = content_h.min(room_above);
            (anchor.y - off - h, h, true)
        } else {
            (below_y, room_below, false)
        };
        let w = anchor.w.min((vp.w - 2.0 * m).max(0.0));
        let x = anchor.x.min(vp.right() - m - w).max(vp.x + m);
        let frame = Rect::new(x, y, w, h);
        let inner = frame.pad(-pad);
        let max_scroll = (content_h - h).max(0.0);
        let scroll = scroll.clamp(0.0, max_scroll);
        let rows = (0..n)
            .map(|i| Rect::new(inner.x, inner.y + i as f32 * ih - scroll, inner.w, ih))
            .collect();
        ListLayout {
            frame,
            inner,
            rows,
            max_scroll,
            above,
        }
    }

    /// The last drawn layout, or one from the default theme before a draw.
    fn current_layout(&self) -> ListLayout {
        let last = self.state.list().layout.clone();
        last.unwrap_or_else(|| self.layout(&PopupMenuTheme::default()))
    }

    /// A row's mark, label and buttons.
    fn row_rects(&self, row: Rect, n: usize) -> RowRects {
        let (has_rename, has_remove) = {
            let c = self.state.callbacks();
            (c.rename.is_some(), c.remove.is_some())
        };
        let side = row.h;
        let mut right = row.right();
        let remove = (has_remove && n > 1).then(|| {
            right -= side;
            Rect::new(right, row.y, side, row.h)
        });
        let rename = has_rename.then(|| {
            right -= side;
            Rect::new(right, row.y, side, row.h)
        });
        let mark = Rect::new(row.x, row.y, side.min(row.w), row.h);
        let label = Rect::new(mark.right(), row.y, (right - mark.right()).max(0.0), row.h);
        RowRects {
            mark,
            label,
            rename,
            remove,
        }
    }

    /// The row and its part under `pos`, by the last drawn layout.
    fn part_at(&self, pos: [f32; 2]) -> Option<(usize, RowPart)> {
        let layout = self.current_layout();
        if !layout.inner.contains(pos) {
            return None;
        }
        let n = layout.rows.len();
        let i = layout.rows.iter().position(|r| r.contains(pos))?;
        let rects = self.row_rects(layout.rows[i], n);
        let part = if rects.remove.is_some_and(|r| r.contains(pos)) {
            RowPart::Remove
        } else if rects.rename.is_some_and(|r| r.contains(pos)) {
            RowPart::Rename
        } else {
            RowPart::Select
        };
        Some((i, part))
    }

    /// Acts on a row's part: select, rename or remove. The list closes
    /// first; a callback runs with none of the state's locks held.
    fn act(&self, index: usize, part: RowPart) -> Option<ControlAction> {
        let (_, value) = self.state.item(index)?;
        self.state.close();
        match part {
            RowPart::Select => {
                self.state.set_index(index);
                let select = self.state.callbacks().select.clone();
                if let Some(f) = select {
                    f(&value);
                }
            }
            RowPart::Rename => self.state.begin_rename(value),
            RowPart::Remove => {
                let remove = self.state.callbacks().remove.clone();
                if let Some(f) = remove {
                    f(&value);
                }
            }
        }
        Some(ControlAction::Activated {
            part: row_part(index, part),
        })
    }

    fn scroll_by(&self, dy: f32) {
        let max = self.current_layout().max_scroll;
        let mut list = self.state.list();
        let to = (list.scroll + dy).clamp(0.0, max);
        if to != list.scroll {
            list.scroll = to;
            drop(list);
            self.state.bump();
        }
    }
}

/// A row's part as a `ControlPart`: `Custom(index * 4 + k)`, `k` 0 for
/// select, 1 rename, 2 remove.
fn row_part(index: usize, part: RowPart) -> ControlPart {
    let k = match part {
        RowPart::Select => 0,
        RowPart::Rename => 1,
        RowPart::Remove => 2,
    };
    ControlPart::Custom((index as u32) * 4 + k)
}

impl<V: Clone + PartialEq + Send + Sync + 'static> DrawControl for EditableDropdownList<V> {
    fn draw(&self, list: &mut DrawList, ctx: &DrawContext) {
        let r = ctx.theme.popup_menu;
        let et = ctx.theme.editable_label;
        let layout = self.layout(&r);
        let (hover, press) = {
            let mut inner = self.state.list();
            inner.scroll = inner.scroll.clamp(0.0, layout.max_scroll);
            inner.layout = Some(layout.clone());
            (inner.hover, inner.press)
        };
        let frame = layout.frame;
        let font_size = ctx.font_size(r.font_size);
        let line_box_h = font_size * LINE_BOX_RATIO;
        let text_col = ctx.text_color(r.text_color);
        let check_col = r.check_color.unwrap_or(ctx.theme.accent_color);
        let muted = ctx.theme.muted_text_color;
        let pressed = match press {
            ListPress::At(i, _) => Some(i),
            _ => None,
        };

        if r.shadow[3] > 0.0 {
            list.push(SdfInstance {
                kind: rounded(r.corner_radius),
                position: [frame.x, frame.y + r.shadow_offset],
                size: frame.size(),
                color: r.shadow,
                anim: 0,
            });
        }
        list.push(SdfInstance {
            kind: rounded(r.corner_radius),
            position: frame.pos(),
            size: frame.size(),
            color: r.bg,
            anim: 0,
        });
        if r.border_thickness > 0.0 {
            list.push(SdfInstance {
                kind: SdfKind::Outline {
                    radius: r.corner_radius,
                    thickness: r.border_thickness,
                },
                position: frame.pos(),
                size: frame.size(),
                color: r.border,
                anim: 0,
            });
        }

        let items = self.state.items();
        let selected = self.state.selected_index();
        let n = items.len();
        list.push_clip(layout.inner.pos(), layout.inner.size());
        for (i, ((label, _), row)) in items.iter().zip(&layout.rows).enumerate() {
            if row.bottom() < layout.inner.y || row.y > layout.inner.bottom() {
                continue;
            }
            if hover == Some(i) || pressed == Some(i) {
                list.push(SdfInstance {
                    kind: rounded((r.corner_radius - r.padding * 0.5).max(0.0)),
                    position: row.pos(),
                    size: row.size(),
                    color: r.highlight,
                    anim: 0,
                });
            }
            let rects = self.row_rects(*row, n);
            let (dot, mark_col) = if i == selected {
                (r.radio_dot_radius, check_col)
            } else {
                (r.radio_empty_dot_radius, text_col)
            };
            draw_radio(
                list,
                rects.mark.center(),
                r.radio_radius,
                r.radio_thickness,
                dot,
                mark_col,
                mark_col,
            );
            let room = (rects.label.w - r.item_padding * 0.5).max(0.0);
            let shown = cut_to_fit(label, room, |t| ctx.text_advance(t, font_size));
            if ctx.text_advance(&shown, font_size) <= room {
                let pen = [rects.label.x, row.y + (row.h - line_box_h) * 0.5];
                ctx.draw_text(list, &shown, pen, font_size, text_col);
            }
            if let Some(rename) = rects.rename {
                let col = et.pencil_color.unwrap_or(muted);
                draw_pencil(list, rename.center(), et.icon_size, et.icon_thickness, col);
            }
            if let Some(remove) = rects.remove {
                draw_x(
                    list,
                    remove.center(),
                    et.icon_size,
                    et.icon_thickness,
                    muted,
                );
            }
        }
        list.push_clip_end();
    }
}

impl<V: Clone + PartialEq + Send + Sync + 'static> HostedControl for EditableDropdownList<V> {
    fn bounds(&self) -> Rect {
        self.current_layout().frame
    }

    /// The list's frame: a row's part as `Custom(index * 4 + k)` (`k` 0
    /// select, 1 rename, 2 remove), the rest as `Body`.
    fn hit_test(&self, pos: [f32; 2]) -> Option<(ControlPart, f32)> {
        if !self.current_layout().frame.contains(pos) {
            return None;
        }
        let part = self
            .part_at(pos)
            .map_or(ControlPart::Body, |(i, p)| row_part(i, p));
        Some((part, 0.0))
    }

    fn handle_mouse(&self, event: &MouseEvent, _ctx: &EventContext) -> Option<ControlAction> {
        match *event {
            MouseEvent::Move { pos } => {
                let hover = self.part_at(pos).map(|(i, _)| i);
                let mut list = self.state.list();
                if list.hover != hover {
                    list.hover = hover;
                    drop(list);
                    self.state.bump();
                }
                None
            }
            MouseEvent::Down { pos, .. } => {
                let at = self.part_at(pos);
                {
                    let mut list = self.state.list();
                    list.press = at.map_or(ListPress::Cancelled, |(i, p)| ListPress::At(i, p));
                    list.hover = at.map(|(i, _)| i);
                }
                self.state.bump();
                None
            }
            MouseEvent::Drag {
                start_pos,
                current_pos,
                delta,
                ..
            } => {
                let moved = (current_pos[0] - start_pos[0]).hypot(current_pos[1] - start_pos[1]);
                if moved > PRESS_SLOP {
                    let mut list = self.state.list();
                    list.press = ListPress::Cancelled;
                    list.hover = None;
                }
                self.scroll_by(-delta[1]);
                None
            }
            MouseEvent::Scroll { delta, .. } => {
                self.scroll_by(-delta[1] * PopupMenuTheme::default().item_height);
                None
            }
            MouseEvent::ScrollPixels { delta, .. } => {
                self.scroll_by(-delta[1]);
                None
            }
            MouseEvent::Click {
                pos,
                button: MouseButton::Left,
            } => {
                let at = self.part_at(pos);
                let press = std::mem::take(&mut self.state.list().press);
                match (at, press) {
                    (Some((i, p)), ListPress::None) => self.act(i, p),
                    (Some((i, p)), ListPress::At(j, q)) if (i, p) == (j, q) => self.act(i, p),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Up and Down move the highlight; Enter or Space selects it. Escape
    /// and Back are the layer's: they close the list.
    fn handle_keyboard(&self, event: &KeyboardEvent, _ctx: &EventContext) -> Option<ControlAction> {
        if !event.is_down() {
            return None;
        }
        let n = self.state.len();
        if n == 0 {
            return None;
        }
        let hover = self.state.list().hover;
        let to = match event.key()? {
            Key::Down => hover.map_or(0, |h| (h + 1).min(n - 1)),
            Key::Up => hover.map_or(n - 1, |h| h.saturating_sub(1)),
            Key::Enter | Key::Space => {
                let at = hover.unwrap_or_else(|| self.state.selected_index());
                return self.act(at, RowPart::Select);
            }
            _ => return None,
        };
        self.state.list().hover = Some(to);
        self.state.bump();
        None
    }

    /// The pointer left the list: no highlight.
    fn set_hover(&self, hover: Option<ControlPart>) {
        if hover.is_none() {
            self.state.list().hover = None;
        }
    }

    fn default_flags(&self) -> NodeFlags {
        NodeFlags::NONE
    }
}

/// The list's frame as last laid out: the layer filter's inside.
struct ListShape<V: 'static>(EditableDropdownList<V>);

impl<V: Clone + PartialEq + Send + Sync + 'static> LayerShape for ListShape<V> {
    fn contains(&self, pos: [f32; 2]) -> bool {
        self.0.current_layout().frame.contains(pos)
    }
}

impl<V: Clone + PartialEq + Send + Sync + 'static> Modal for EditableDropdownList<V> {
    /// No backdrop; an outside tap, Escape or Back closes it.
    fn options(&self) -> ModalOptions {
        ModalOptions::default().with_backdrop(None)
    }

    fn filter_layer(&self, layer: &LayerContext) -> Box<dyn LayerFilter> {
        Box::new(ModalLayerFilter::new(
            ListShape(self.clone()),
            layer.clone(),
        ))
    }
}

impl Router {
    /// Attach the list of the dropdown over `state` to the installed modal
    /// stack as entry `id`, inside `viewport`: from now on a tap on the
    /// dropdown's field pushes that entry and the stack draws the list as
    /// its layer, above a `ModalDialog` that holds the control. Attaching
    /// an id again replaces it.
    pub fn attach_editable_dropdown<V: Clone + PartialEq + Send + Sync + 'static>(
        &mut self,
        id: impl Into<Symbol>,
        state: Arc<EditableDropdownState<V>>,
        viewport: Rect,
    ) -> Result<(), ModalError> {
        let id = id.into();
        let (_, stack) = self.modal_stack().ok_or(ModalError::NoStack)?;
        state.bind(Arc::clone(stack.state()), id);
        let list = EditableDropdownList::new(state, viewport);
        stack.attach(id, Box::new(move || Box::new(list.clone())));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    fn items() -> Vec<(String, u32)> {
        vec![("Alice".into(), 1), ("Bob".into(), 2), ("Carol".into(), 3)]
    }

    /// A state whose add and rename callbacks record their calls and
    /// answer from `answer`.
    fn recording(
        answer: Result<(), String>,
    ) -> (Arc<EditableDropdownState<u32>>, Arc<StdMutex<Vec<String>>>) {
        let state = EditableDropdownState::new(items(), 0);
        let calls = Arc::new(StdMutex::new(Vec::new()));
        let (add_calls, rename_calls) = (calls.clone(), calls.clone());
        let (a, r) = (answer.clone(), answer);
        state.set_callbacks(move |c| {
            c.add = Some(Arc::new(move |name: &str| {
                add_calls.lock().unwrap().push(format!("add {name}"));
                a.clone()
            }));
            c.rename = Some(Arc::new(move |v: &u32, name: &str| {
                rename_calls
                    .lock()
                    .unwrap()
                    .push(format!("rename {v} {name}"));
                r.clone()
            }));
        });
        (state, calls)
    }

    #[test]
    fn new_clamps_the_selection() {
        let state = EditableDropdownState::new(items(), 9);
        assert_eq!(state.selected_index(), 2);
        let empty = EditableDropdownState::<u32>::new(Vec::new(), 3);
        assert_eq!(empty.selected_index(), 0);
        assert!(empty.is_empty());
        assert_eq!(empty.selected(), None);
    }

    #[test]
    fn set_items_keeps_the_selection_by_value() {
        let state = EditableDropdownState::new(items(), 1);
        state.set_items(vec![
            ("Zed".into(), 9),
            ("Carol".into(), 3),
            ("Bobby".into(), 2),
        ]);
        assert_eq!(state.selected(), Some(("Bobby".into(), 2)));
        assert_eq!(state.selected_index(), 2);
        state.set_items(vec![("Zed".into(), 9), ("Carol".into(), 3)]);
        assert_eq!(state.selected_index(), 0, "gone: the first item");
        assert!(state.select_value(&3));
        assert!(!state.select_value(&7));
        assert_eq!(state.selected(), Some(("Carol".into(), 3)));
        assert_eq!(state.len(), 2);
        assert_eq!(state.items()[1], ("Carol".into(), 3));
    }

    #[test]
    fn confirm_trims_and_refuses_an_empty_draft_without_a_callback() {
        let (state, calls) = recording(Ok(()));
        assert!(!state.confirm(), "not editing");
        state.begin_add();
        assert_eq!(state.editing(), Some(DropdownEdit::Add));
        assert_eq!(state.draft().as_deref(), Some(""));
        state.set_draft("   ");
        assert!(!state.confirm());
        assert!(calls.lock().unwrap().is_empty(), "no callback");
        assert_eq!(state.editing(), Some(DropdownEdit::Add), "still open");
        state.set_draft("  Dave ");
        assert!(state.confirm());
        assert_eq!(*calls.lock().unwrap(), vec!["add Dave".to_owned()]);
        assert_eq!(state.editing(), None);
        assert_eq!(state.draft(), None);
    }

    #[test]
    fn an_err_keeps_the_edit_open_with_its_note_and_set_draft_clears_it() {
        let (state, calls) = recording(Err("That name is taken".into()));
        state.begin_add();
        state.set_draft("Bob");
        assert!(!state.confirm());
        assert_eq!(calls.lock().unwrap().len(), 1);
        assert_eq!(state.editing(), Some(DropdownEdit::Add));
        assert_eq!(state.note().as_deref(), Some("That name is taken"));
        state.set_draft("Bobby");
        assert_eq!(state.note(), None);
        state.set_draft("Bob");
        assert!(!state.confirm());
        assert!(state.note().is_some());
        assert!(state.cancel());
        assert_eq!(state.note(), None, "the note goes with the edit");
        assert!(!state.cancel(), "not editing");
    }

    #[test]
    fn a_rename_with_the_label_unchanged_ends_with_no_callback() {
        let (state, calls) = recording(Ok(()));
        state.begin_rename(2);
        assert_eq!(state.editing(), Some(DropdownEdit::Rename(2)));
        assert_eq!(state.draft().as_deref(), Some("Bob"));
        assert_eq!(state.draft_state().cursor(), 3, "cursor at the end");
        state.set_draft(" Bob ");
        assert!(state.confirm());
        assert!(calls.lock().unwrap().is_empty());
        state.begin_rename(2);
        state.set_draft("Robert");
        assert!(state.confirm());
        assert_eq!(*calls.lock().unwrap(), vec!["rename 2 Robert".to_owned()]);
    }

    #[test]
    fn a_callback_may_replace_the_items() {
        let state = EditableDropdownState::new(items(), 0);
        let weak = Arc::downgrade(&state);
        state.set_callbacks(move |c| {
            c.add = Some(Arc::new(move |name: &str| {
                let s = weak.upgrade().unwrap();
                let mut items = s.items();
                items.push((name.to_owned(), 4));
                s.set_items(items);
                s.select_value(&4);
                Ok(())
            }));
        });
        state.begin_add();
        state.set_draft("Dave");
        assert!(state.confirm());
        assert_eq!(state.selected(), Some(("Dave".into(), 4)));
    }

    #[test]
    fn version_moves_on_every_change() {
        let (state, _) = recording(Err("no".into()));
        let mut last = state.version();
        let mut moved = |what: &str| {
            let v = state.version();
            assert!(v > last, "{what} moves the version");
            last = v;
        };
        state.set_items(items());
        moved("set_items");
        state.select_value(&3);
        moved("select_value");
        state.open(Rect::new(0.0, 0.0, 100.0, 32.0));
        moved("opening the list");
        assert!(state.is_open());
        state.close();
        moved("closing the list");
        assert!(!state.is_open());
        state.begin_add();
        moved("starting an edit");
        state.set_draft("x");
        moved("the draft");
        state.confirm();
        moved("the note");
        state.cancel();
        moved("ending the edit");
    }

    #[test]
    fn with_no_items_the_list_does_not_open() {
        let state = EditableDropdownState::<u32>::new(Vec::new(), 0);
        assert!(!state.open(Rect::new(0.0, 0.0, 100.0, 32.0)));
        assert!(!state.is_open());
    }
}
