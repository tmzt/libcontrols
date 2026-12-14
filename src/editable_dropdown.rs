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

// Step 1 (the state) lands before the control and its list, which use the
// crate-private parts; this goes when they do.
#![allow(dead_code)]

use std::fmt;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use crate::edit::EditState;
use crate::modal::{ModalState, ModalTransition};
use crate::rect::Rect;
use crate::symbol::Symbol;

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

    fn bump(&self) {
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

    /// The draft or its cursor changed (typed keys, a soft keyboard): any
    /// note clears.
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
