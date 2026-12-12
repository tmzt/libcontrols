---
title: A tree view, nested rows an app supplies, expanded and collapsed, with selection, keys and lazily loaded children
date: 2026-12-10
status: Draft
covers: "TreeState (the nodes an app gives, per parent and replaceable at any time; which branches are expanded; the selection; the visible rows flattened in order; events the app drains) and TreeView (a control inside a ScrollPane that draws only the rows in view: chevrons, indentation, an optional icon-font icon, the label, a dim style and a trailing mark; taps, a right click, arrow keys, Enter and Space). Themed under the spec's section 8.5 as `ControlTheme.tree`. Released as 0.14.3 (additive)."
sources:
  - "The owner, 2026-12-10, asking for a tree component for libcontrols for an app's file browser, and then, verbatim: \"yes, draft the three plans, libcontrols in that repo\""
  - "libcontrols at 8f5e42a (0.14.2), read 2026-12-10: `src/control.rs` (`HostedControl`, every method `&self`, state in a shared `Arc`), `src/traits.rs` (`DrawControl`, `DrawContext`), `src/event.rs` (`Key` with the arrows, Home, End, Enter, Space; `MouseButton::Right`; `ControlPart::Custom(u32)`; `ControlAction`), `src/scroll.rs` (`ScrollPane` culls children out of view but does not virtualize them; `ScrollState::offset`; keys a child leaves go to the pane), `src/sections.rs` (`SectionedContent` virtualizes drawing but routes no input per section), `src/options.rs` (arrow keys moving a cursor over `Arc<OptionsState>`), `src/popup_menu.rs` (opened only by the app's call; no hold gesture anywhere), `src/choice_label.rs` (the private `draw_icon`, an icon-font glyph centred on its ink at 0.6 of the rect), `src/theme.rs` (no row height, indent or selection token)"
related:
  - "docs/design/20261028_02_LIBCONTROLS_SPEC.md (the living spec; section 8.5, the standard for a themed control; amended with a new section when this is implemented)"
  - "docs/design/20261023_02_SCROLL_PANE_PLAN.md (the pane the view sits in)"
  - "docs/design/20261207_01_CHOICE_LABEL_PLAN.md (icon-font glyphs centred on their ink, which the tree's icons and chevrons reuse)"
  - "flankr docs/design/20261210_01_CONTRIBUTION_POINTS_PLAN.md: the first user, a file browser in a contributed container"
depends_on: []
living_sections: []
---

# A tree view

## 1. Why

An app that browses a hierarchy (a project's files, a document's
outline, a symbol list) needs rows nested under parents that open and
close, with a selection the keyboard can move. libcontrols has the parts
such a control is built from, a scroll pane, themed rows in the popup
menu, keyboard focus and icon-font glyphs, but no tree. Nothing about a
tree is specific to one app, so it belongs here, with the data supplied
by the app and kept apart from the drawing.

## 2. Findings (read 2026-12-10)

1. **Controls take `&self`.** State an app changes lives in a shared
   `Arc` with interior mutability (`OptionsState`, `PopupMenuState`), and
   events go back through a queue the app drains (`take_events`).
2. **No virtualized input.** A `ScrollPane` skips drawing children out of
   view, but each is a live node; `SectionedContent` draws lazily but
   routes no input per section. A list of thousands of rows as nodes, or
   as sections, would not give per-row taps.
3. **A pane leaves unused keys to scrolling.** Keys the focused child
   returns `None` for go to `Router::pane_key` (Up and Down by
   `wheel_line`, Page Up and Page Down, Home, End).
4. **No hold gesture** exists in the library, and `MouseButton::Right`
   is unused. Popup menus are opened by the app.
5. **Icons are `char`s** of an icon font, centred on their ink.
   `choice_label.rs`'s `draw_icon` does this but is private.
6. **The theme** has no row height, indent or selection colour; the
   popup menu's `item_height` (40), `item_padding` (14) and `highlight`
   ([0.18, 0.65, 0.92, 0.20]) are the nearest.

## 3. Decisions

### 3.1 The model: `TreeState`

`src/tree/state.rs`, shared as `Arc<TreeState>`:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TreeKey(pub u64);

#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub struct TreeNode {
    pub key: TreeKey,
    pub label: String,
    pub kind: NodeKind,
    pub icon: Option<char>,
    pub dim: bool,
    pub trailing: Option<Trailing>,
}

#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Leaf,
    /// Its children are given with `set_children`; until then it shows
    /// one dim "Loading…" row when expanded.
    Branch { loaded: bool },
}

#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub enum Trailing {
    /// A filled dot, 6 pt, in the given colour (or the accent colour).
    Dot(Option<[f32; 4]>),
    /// Short text, right-aligned, muted.
    Text(String),
}
```

`TreeNode::leaf(key, label)` and `TreeNode::branch(key, label)` build
one, with `with_icon`, `with_dim`, `with_trailing` and `with_loaded`.

`TreeState`'s methods:

- `set_children(&self, parent: Option<TreeKey>, nodes: Vec<TreeNode>)`:
  the roots (`None`) or a branch's children, replacing any given before;
  marks the branch loaded. Keys are unique in the whole tree; a node
  whose key is already elsewhere is dropped and counted in
  `dropped()`.
- `expand(key)`, `collapse(key)`, `toggle(key)`, `is_expanded(key)`.
  Expanding a branch that is not loaded queues
  `TreeEvent::NeedChildren(key)` once.
- Expanded keys survive `set_children`: a branch that comes back with
  the same key is still expanded. A selected key that is gone clears the
  selection.
- `select(Option<TreeKey>)`, `selected()`, and `reveal(key)`, which
  expands every ancestor of a key already given.
- `rows(&self) -> Vec<TreeRow>`, the visible rows in order:
  `TreeRow { key, depth: u16, index: usize, loading: bool }`. It is
  cached and rebuilt only after a change.
- `version() -> u64`, moved on every change, so an app can tell when to
  redraw.
- `take_events() -> Vec<TreeEvent>`:

```rust
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub enum TreeEvent {
    Expanded(TreeKey),
    Collapsed(TreeKey),
    NeedChildren(TreeKey),
    Selected(Option<TreeKey>),
    /// A leaf tapped, or Enter or Space on it.
    Activated(TreeKey),
    /// A right click on a row, with the row's rectangle in the view's
    /// coordinates, for the app's popup menu.
    Context { key: TreeKey, anchor: Rect },
}
```

An app that has the whole hierarchy at once gives every branch's
children up front (`with_loaded(true)`) and never sees `NeedChildren`.

### 3.2 The control: `TreeView`

`src/tree/view.rs`:

```rust
pub struct TreeView { /* rect, state, scroll, options, hover, press */ }

impl TreeView {
    pub fn new(rect: Rect) -> Self;
    pub fn with_state(self, state: Arc<TreeState>) -> Self;
    /// The enclosing pane's state, so only the rows in view are drawn.
    pub fn with_scroll(self, scroll: Arc<ScrollState>) -> Self;
    pub fn with_options(self, options: TreeOptions) -> Self;
    pub fn state(&self) -> &Arc<TreeState>;
    /// The content height for the pane: rows × row height.
    pub fn content_height(&self, ctx: &DrawContext) -> f32;
    /// The row under a point in the view's coordinates.
    pub fn row_at(&self, pos: [f32; 2], ctx: &DrawContext) -> Option<(TreeKey, Rect)>;
}
```

- **One node, not one per row.** The view is a single control placed in
  a `ScrollPane` (finding 2). Its rect's height is the content height,
  which the app sets on the pane with `set_content_size` after a change
  (`version()` tells it when).
- **Drawing only what is in view.** With `with_scroll`, `draw` reads the
  pane's offset and viewport height and draws rows from
  `floor(offset / row_height)` to the last one in view, plus one each
  side. Without it, every row is drawn.
- **A row**, left to right: `depth × indent`, a chevron for a branch
  (pointing right when collapsed, down when expanded; an icon-font glyph
  when `TreeOptions::chevron_icons` gives one, otherwise two lines as
  `choice_label` draws them), the icon if any, the label (ellipsized at
  the trailing mark), the trailing mark. A leaf leaves the chevron's
  space empty, so labels line up.
- **Styles.** The selected row is filled with the theme's `selection`;
  the hovered row with `hover`; a dim node's label and icon at
  `dim_alpha`. With the focus, the selected row also gets the
  `active_ring_color` outline, 1.5 pt, inset 1 pt.
- **The icon helper.** `choice_label.rs`'s `draw_icon` moves to
  `src/icon.rs` as `pub(crate) fn draw_icon`, used by both.

### 3.3 Input

- **Hit testing.** `hit_test` answers `ControlPart::Custom(i * 2)` for
  row `i`'s body and `Custom(i * 2 + 1)` for its chevron (a square the
  row's height wide).
- **Taps** (`Click` with the left button):
  - on a chevron, or anywhere on a branch's row: toggle it, select it;
  - on a leaf's row: select it and queue `Activated`.
- **A right click** (`Down` with `MouseButton::Right`) selects the row
  and queues `Context` with its rectangle. A touch hold is the app's:
  it finds the row with `row_at` and opens its menu, as libcontrols has
  no hold gesture (finding 4).
- **Drags** are not claimed (`claims_drag` stays false), so a drag
  scrolls the pane; a two-finger drag never selects.
- **Keys**, while focused:

  | Key | Action |
  | --- | --- |
  | Up, Down | the previous or next visible row |
  | Right | expand a collapsed branch; on an expanded one, its first child |
  | Left | collapse an expanded branch; otherwise its parent |
  | Home, End | the first or last visible row |
  | Enter, Space | toggle a branch; `Activated` on a leaf |

  A key that moves the selection also scrolls it into view: the view
  queues the row's rectangle, and the app passes it to
  `Router::scroll_into_view` (or the view calls `ScrollState` directly
  when given one). Page Up and Page Down return `None` and scroll the
  pane (finding 3).
- `default_flags` is `FOCUSABLE`. The action returned for a handled
  event is `ControlAction::Activated { part }`; the details are in the
  events.

### 3.4 The theme

Under the spec's section 8.5:

```rust
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreeTheme {
    pub row_height: f32,          // 36.0
    pub indent: f32,              // 16.0
    pub padding: f32,             // 8.0, left of depth 0 and right of the trailing mark
    pub icon_gap: f32,            // 8.0, after the chevron and after the icon
    pub font_size: Option<f32>,   // None: default_font_size
    pub selection: [f32; 4],      // [0.18, 0.65, 0.92, 0.20], as the popup menu's highlight
    pub hover: [f32; 4],          // [1.0, 1.0, 1.0, 0.06]
    pub dim_alpha: f32,           // 0.45
    pub chevron_color: Option<[f32; 4]>, // None: muted_text_color
}
```

- `ControlTheme` gains `tree: TreeTheme`, appended (an additive change,
  spec 8.5 item 4).
- `TreeOptions` holds each field as an `Option` with a `with_…` setter,
  plus `chevron_icons: Option<(char, char)>` (collapsed, expanded), and
  `with_theme(&TreeTheme) -> TreeResolved`.

### 3.5 Release

0.14.3: `TreeKey`, `TreeNode`, `NodeKind`, `Trailing`, `TreeRow`,
`TreeEvent`, `TreeState`, `TreeView`, `TreeTheme`, `TreeOptions`,
`TreeResolved`, and `ControlTheme.tree`, all additive. The spec gains a
section for the tree (6.13, or the next free number), and the README a
usage paragraph.

## 4. Steps

Each step passes `cargo fmt -p libcontrols -- --check`,
`cargo clippy -p libcontrols --all-targets` with no new warnings and
`cargo test -p libcontrols`.

1. **The model** (3.1). **Done when:** unit tests flatten a three-level
   tree with depths and indices; expand and collapse; keep expanded keys
   across `set_children`; clear a selection whose key is gone; drop a
   duplicate key; queue `NeedChildren` once for an unloaded branch and
   show its loading row; `reveal` a deep key; and move `version()` on
   every change and only then.
2. **Drawing and the theme** (3.2, 3.4). **Done when:** headless tests
   (`DrawContext::default()`) show rows indented by depth, a chevron
   only on branches, the selection and hover fills, the dim alpha, both
   trailing marks, and that with a `ScrollState` offset of 1000 pt only
   the rows in view (plus one each side) are drawn out of 10,000. A test
   with the bundled Material Symbols atlas draws icon chevrons centred on
   their ink.
3. **Input** (3.3). **Done when:** integration tests with a `Router` and
   a `ScrollPane` show a chevron tap toggling, a leaf tap queuing
   `Activated`, a right click queuing `Context` with the row's
   rectangle, a drag scrolling the pane without selecting, every key of
   the table, Page Down falling through to the pane, and a key moving
   the selection past the viewport scrolling it into view.
4. **Release 0.14.3** (3.5). **Done when:** the spec's new section, the
   README's usage, `VERSIONS.md`'s entry and the version are committed,
   tagged `v0.14.3` and pushed.

## 5. Open questions

1. **Many selected rows.** This plan has one selection. A file browser
   may later want Shift and Cmd selection; that would be a later
   additive change (`select_many`, `selected_all`).
2. **Drag and drop** of rows (moving files) is left out.
3. **Type to find.** Typing a letter could move to the next row whose
   label starts with it, as Finder and VSCode do. Is it wanted in the
   first release?

## Amendment — 2026-12-11 22:34 EST: approved by the owner

The owner approved this plan on 2026-12-11 ("yes, approve all three"), together with
flankr's contribution points and app layout plans. The status stays
`Draft` until the first commit that implements it (Critical Rule 1.5).

The owner gave no answer to section 5, so the first release is built
as this plan drafts it, and a later amendment adds any of these the
owner asks for:

1. One selection; no `select_many`.
2. No drag and drop.
3. No type to find.
