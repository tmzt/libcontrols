---
title: An editable dropdown with add, rename and remove as callbacks, and a basic confirm modal
date: 2026-12-13
status: Implemented
covers: "EditableDropdownState<V> (run-time (label, value) items, the selection, a version, the edit draft) and EditableDropdown<V> (the selected label in a field with a down chevron, opening a list layer on the modal stack). Each option is turned on by giving its callback: select; add (a + button turning the field into a one-line edit); rename (a pencil on each list row, editing that row's name in the field); remove (an X on each list row). Add and rename callbacks may refuse a name with a message the control shows. ConfirmModal: a title, a message and two buttons, the confirming one optionally destructive, answering through a callback. Released as 0.14.4 (additive)."
sources:
  - "The owner, 2026-12-13, for Felt's named profiles: \"add named profiles in settings with selectable label or dropdown ... add + button should be editable dropdown control in libcontrols\"; then \"write it as an EditableDropdown with the X and rename options enabled as callbacks, plan in libcontrols ... basic ConfirmModal\"."
  - "flankr docs/design/20261028_01_MULTIPLE_REMOTES_PLAN.md (In implementation), decisions 21 and 26, and flankr apps/companion/src/settings/remote_details.rs: an X per row that asks first in a confirm modal (Cancel, a red Remove; an outside tap or Back is Cancel), and a name edited in place with libcontrols' EditableLabel and the soft keyboard. The model for the behaviour; no code is copied."
  - "libcontrols at 2cafde4 (0.14.3): src/choice_label.rs (ChoiceState<V>: set_items keeping the selection by value, select_value, a version), src/popup_menu.rs (a layer of the modal stack attached with Router::attach_popup_menu; PopupMenuTheme; PopupMarkStyle::Radio; its cells are drawn, not tapped, so a row cannot hold its own buttons), src/editable_label.rs (the draft EditState, set_draft for a soft keyboard's whole text, the check and X drawn from line segments, Enter confirms, Escape, Back and a lost focus cancel), src/modal.rs (Modal, ModalDialog::centered, content_mut, with_close_control, Router::push_modal). ControlTheme is an exhaustive struct, so this plan adds no field to it."
related:
  - "docs/design/20261028_02_LIBCONTROLS_SPEC.md (the living spec; sections 6.22 and 6.23 are appended as an amendment when this is implemented)"
  - "docs/design/20261207_01_CHOICE_LABEL_PLAN.md, 20261028_05_EDITABLE_LABEL_PLAN.md, 20261028_06_POPUP_MENU_PLAN.md and 20261028_07_POPUP_MENU_RADIO_PLAN.md: the items, the edit mode and the list's look this reuses"
  - "Felt docs/design/20261213_07_PROFILES_PLAN.md, step 3: the settings drawer's Profile row and its remove question, the first users"
depends_on: []
living_sections: []
---

# An editable dropdown and a confirm modal

## 1. What it is

`ChoiceLabel` steps through run-time items one at a time. Some lists also
need the user to add, rename and remove items: profiles, playlists,
saved servers. Apps have each built that from rows, buttons and modals.
This plan adds one control for it.

`EditableDropdown<V>` shows the selected item's label in a field. A tap
on the field opens every item as a list just below it, and a tap on an
item selects it. The other options are each turned on by giving the
control a callback:

- **Add** gives a **+** button at the right of the field. It turns the
  field into a one-line edit for a new name.
- **Rename** gives a pencil on each list row. It closes the list and
  edits that item's name in the field.
- **Remove** gives an **X** on each list row.

The control never changes its own items. It calls back with what the
user asked for, and the app replaces the items when it agrees. An add or
rename callback may refuse a name with a message, which the control
shows under the field while the edit stays open.

`ConfirmModal` is the question an app asks before a removal: a title, a
message and two buttons, answered through a callback. Apps have each
built one from `ModalDialog`, which is what this one is too.

### Not in this plan

- Typing to filter the list.
- Reordering items.
- A confirm modal with more than two buttons, or with content other than
  text.

## 2. Decisions

### 2.1 The state

1. `src/editable_dropdown.rs`, exported from the crate root:

   ```rust
   pub struct EditableDropdownState<V> { /* RwLock<Vec<(String, V)>>,
       AtomicUsize selected, AtomicU64 version, the edit (its kind, its
       draft as an Arc<EditState>, its note), the callbacks, whether the
       list is open, and the modal stack binding */ }

   impl<V: Clone + PartialEq + Send + Sync + 'static> EditableDropdownState<V> {
       /// `selected` is clamped; 0 with no items.
       pub fn new(items: Vec<(String, V)>, selected: usize) -> Arc<Self>;
       /// As `ChoiceState::set_items`: the selection stays on the same
       /// value if it is still there, else it moves to the first item.
       /// An open list is redrawn with the new items.
       pub fn set_items(&self, items: Vec<(String, V)>);
       pub fn select_value(&self, value: &V) -> bool;
       pub fn selected(&self) -> Option<(String, V)>;
       pub fn selected_index(&self) -> usize;
       pub fn items(&self) -> Vec<(String, V)>;
       pub fn len(&self) -> usize;
       pub fn is_empty(&self) -> bool;
       /// Moves on every change: the items, the selection, the list
       /// opening or closing, the edit, its draft and its note.
       pub fn version(&self) -> u64;
       pub fn is_open(&self) -> bool;
       /// Closes the list; no callback.
       pub fn close(&self);

       /// What the field is editing, if anything.
       pub fn editing(&self) -> Option<DropdownEdit<V>>;
       pub fn draft(&self) -> Option<String>;
       /// A soft keyboard's whole text; the cursor goes to the end, and
       /// any note clears.
       pub fn set_draft(&self, text: impl Into<String>);
       /// Trims the draft and, if it is not empty, gives it to the add or
       /// rename callback. `Ok` ends the edit. `Err(note)` keeps it open
       /// and shows the note under the field. Returns whether the edit
       /// ended.
       pub fn confirm(&self) -> bool;
       /// Ends the edit with no callback; false if not editing.
       pub fn cancel(&self) -> bool;
   }

   #[derive(Clone, Debug, PartialEq)]
   #[non_exhaustive]
   pub enum DropdownEdit<V> {
       /// A new item's name, from +.
       Add,
       /// This item's name, from its pencil; the draft starts as its label.
       Rename(V),
   }
   ```

2. **The callbacks** are kept in the state, so the control and its list
   layer both reach them. Each is `Arc<dyn Fn(..) + Send + Sync>`, set
   through the control's builder (2.3), and called on the thread that
   routes input, inside `route` or `confirm`. A callback must not call
   back into the same state's `confirm` or `cancel`. It may call
   `set_items` and `select_value`.

   | Option | Callback | Called when |
   | --- | --- | --- |
   | select | `Fn(&V)` | a list row is tapped; the selection has already moved to it |
   | add | `Fn(&str) -> Result<(), String>` | an add edit is confirmed with a non-empty trimmed name |
   | rename | `Fn(&V, &str) -> Result<(), String>` | a rename edit is confirmed with a non-empty trimmed name that differs from the old label |
   | remove | `Fn(&V)` | a row's X is tapped; the list has already closed |

   A rename confirmed with the old label unchanged ends the edit with no
   callback.

### 2.2 The field and its edit

3. **Closed.** The field's background, border and border thickness are
   `EditableLabelTheme`'s `field_bg`, `field_border` and
   `field_border_thickness`.
   - The selected label is drawn from the left with 8 px padding and cut
     to fit with an ellipsis.
   - A down chevron (two `push_line` segments, `icon_size` wide,
     `pencil_color`) sits at the field's right end.
   - With an add callback, a **+** button (two segments, `confirm_color`)
     `button_width` wide sits at the far right, outside the field.
     Without one, the field takes the whole rect.
   - With no items, the field draws the empty text (default `"None"`),
     muted, and a tap does not open the list.
4. **Editing.** The field becomes an `Edit` over the draft, aligned
   left, with the placeholder over an empty draft: `"New name"` for an
   add, configurable. The + button's place holds a check, with an X left
   of it.
   - The check is drawn in `placeholder_color` and takes no taps while
     the trimmed draft is empty.
   - Input follows `EditableLabel`. Buttons act on `Click`. Enter
     confirms. `Key::Escape`, `Key::Back`, the X and `FocusEvent::Lost`
     cancel. The field takes `Down`, `Click`, `Drag` and keys as `Edit`
     does.
   - The control takes the focus when an edit starts, so a hardware
     keyboard types into it at once.
   - A soft keyboard is the app's to show, as for `EditableLabel`. It
     watches `editing()` and feeds the keyboard's text back through
     `set_draft`, `confirm` and `cancel`.
5. **The note.** A refusal's note is drawn on one line under the field,
   at 0.85 of the font size, in `EditableLabelTheme::clear_color`, cut
   with an ellipsis. It is drawn outside the control's rect, so the app
   leaves `font_size × 1.3` px free below it. It clears when the draft
   changes and when the edit ends.

### 2.3 The builder

6. `EditableDropdown::new(state, rect)` and:
   - `on_select(f)`, `on_add(f)`, `on_rename(f)`, `on_remove(f)`, which
     store their callbacks in the state;
   - `with_placeholder(text)`, `with_empty_text(text)`;
   - `with_font_size(f32)`, `with_text_color([f32; 4])`.

   It is `FOCUSABLE`. `ReadValue<V>` is the selected value.

### 2.4 The list layer

7. The list is its own layer of the router's modal stack,
   `EditableDropdownList<V>`, not a `PopupMenu`: a menu's cells are only
   drawn, and each row here holds its own buttons. The app attaches it
   once to the router holding the modal stack, as it would a popup menu:

   ```rust
   impl Router {
       pub fn attach_editable_dropdown<V: ..>(
           &mut self, id: impl Into<Symbol>, state: Arc<EditableDropdownState<V>>,
           viewport: Rect,
       ) -> Result<(), ModalError>;
   }
   ```

   A tap on the field then pushes that entry. Because the list is a layer
   of the stack, it opens above a `ModalDialog` that holds the control,
   such as Felt's settings drawer.
8. **Its look** is `PopupMenuTheme`'s: `bg`, `border`, `corner_radius`,
   `item_height`, `padding`, `item_padding`, `highlight`, `text_color`
   and `check_color`.
   - It opens below the field, as wide as the field and the + together.
     It opens above the field when there is more room there, and scrolls
     when its rows do not fit.
   - No backdrop. An outside tap, Escape or Back closes it with no
     callback, as a menu's `Dismissed` does.
9. **A row**, left to right:
   - the radio mark of the selected item (`PopupMarkStyle::Radio`'s
     dot), in a column `item_height` wide;
   - the label, cut with an ellipsis;
   - with a rename callback, a pencil button `item_height` wide, drawn as
     `EditableLabel`'s pencil;
   - with a remove callback, an X button `item_height` wide, in
     `muted_text_color` (not red: the red is the confirm modal's).

   The X is not drawn on the only item, so the list cannot be emptied
   from it. A tap on the label or the mark is select, the pencil is
   rename, and the X is remove. Each acts on `Click` within its own rect,
   and a press that moves off its rect does nothing.

### 2.5 The confirm modal

10. `src/confirm_modal.rs`, exported from the crate root:

    ```rust
    pub struct ConfirmModal { /* a ModalDialog and the callback */ }

    impl ConfirmModal {
        /// Centred in `viewport`, `width` wide (clamped to the viewport
        /// less 32 px), as tall as its text needs.
        pub fn new(viewport: Rect, width: f32, title: impl Into<String>,
                   message: impl Into<String>) -> Self;
        /// The confirming button's text (default "OK").
        pub fn with_confirm_text(self, text: impl Into<String>) -> Self;
        /// The cancelling button's text (default "Cancel").
        pub fn with_cancel_text(self, text: impl Into<String>) -> Self;
        /// Draws the confirming button in `destructive_color` (default
        /// false: `accent_color`).
        pub fn destructive(self, on: bool) -> Self;
        /// Called once with true for the confirming button, false for
        /// any other way it closes.
        pub fn on_answer(self, f: impl Fn(bool) + Send + Sync + 'static) -> Self;
        pub fn with_options(self, options: ConfirmModalOptions) -> Self;
    }
    impl Modal for ConfirmModal { .. }
    ```

    The app shows it with `router.push_modal(id, modal)`.
11. **Its layout**, from the top, inside 16 px padding:
    - the title in bold at 1.15 × the font size;
    - 8 px;
    - the message, `LabelWrap::Word`;
    - 16 px;
    - one row of two buttons 42 px tall: Cancel on the left, the
      confirming button on the right, each half the width less 4 px.
12. **Its behaviour.** It has a backdrop. An outside tap, Back, Escape
    and Cancel all close it and answer false. The confirming button and
    Enter close it and answer true. It opens and closes with
    `ModalTransition::None`, at once.
13. **`ConfirmModalOptions`** (`#[non_exhaustive]`, one setter each, as
    `EditableLabelOptions`):
    - `card_bg` (default `[0.10, 0.13, 0.18, 0.98]`);
    - `button_bg` (default `[0.18, 0.22, 0.30, 1.0]`);
    - `destructive_color` (default `[0.62, 0.16, 0.14, 1.0]`);
    - `corner_radius` (default 12);
    - `font_size` (default the theme's).

    There is no theme field, because `ControlTheme` is exhaustive.

### 2.6 Version

14. Everything here is new public API. Nothing is removed or changed, so
    the release is 0.14.4 (Rule 5.4, strictly additive).

## 3. Steps

1. **The state.** `EditableDropdownState`, its callbacks and its edit,
   with unit tests:
   - `set_items` keeps the selection by value;
   - `confirm` trims, refuses an empty draft and calls no callback for
     it;
   - an `Err` keeps the edit open with its note, and `set_draft` clears
     the note;
   - a rename with the label unchanged ends the edit with no callback;
   - `version` moves on every change.

   **Done when:** `cargo test -p libcontrols` passes with those tests.
2. **The field.** `EditableDropdown` drawing both modes and routing as
   2.2 says, with router tests in `tests/editable_dropdown.rs`:
   - without an add callback there is no + part;
   - + starts an add edit;
   - typed keys then Enter call add with the trimmed name;
   - a refusal keeps the edit and draws its note;
   - Escape cancels with no callback;
   - the empty draft's check takes no tap;
   - with no items, a tap does not open the list.

   **Done when:** those tests pass.
3. **The list.** `EditableDropdownList` and
   `Router::attach_editable_dropdown`, with router tests:
   - a tap on the field opens the list above a `ModalDialog` holding the
     control;
   - a tap on the second row selects it and calls select;
   - a pencil starts a rename edit with that row's label;
   - an X closes the list and calls remove with that row's value;
   - the only item has no X;
   - there is no pencil or X without their callbacks;
   - an outside tap closes the list with no callback.

   **Done when:** those tests pass.
4. **The confirm modal.** `ConfirmModal`, with router tests:
   - the confirming button answers true;
   - Cancel, an outside tap and Back answer false;
   - the answer comes once;
   - a long message wraps and the card grows to hold it.

   **Done when:** those tests pass, and `cargo clippy -p libcontrols
   --all-targets` shows no new warnings.
5. **Release.** The spec takes its amendment adding sections 6.22
   (`EditableDropdown`) and 6.23 (`ConfirmModal`). The version becomes
   0.14.4, with its `VERSIONS.md` entry, tagged `v0.14.4`. **Done when:**
   the tag is pushed and Felt can pin it.

## Amendment — 2026-12-13 22:20 EST: implementation has started; the document is now immutable

Implementation has started with step 1, in the commit that sets `status:
In implementation`. This document is now immutable: it changes only on the
owner's explicit instruction. Departures are recorded in `CHANGES.md`.

## Amendment — 2026-12-13 23:11 EST: implemented

Every step is done and its Done when holds. Tag `v0.14.4` is pushed,
and Felt pins it next (Felt's profiles plan, step 2).

- Step 1, the state: 4c9ab4e.
- Step 2, the field: 4ec1489.
- Step 3, the list: d609bdc.
- Step 4, the confirm modal: 49198c1.
- Step 5, the release: 9c43a98 (the spec amendment) and 438cc27 (0.14.4, tagged `v0.14.4`).

The departures from the plan are in `CHANGES.md` (bb195e7 and 7a1e973).
