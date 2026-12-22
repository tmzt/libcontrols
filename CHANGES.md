# CHANGES

Planned new work, feature plans and architectural changes, appended in order
(AGENTS.md, Rule 0). Entries are never edited.

## 2026-10-15 23:25 EDT — Modal layer

Plan: [Modal layer](docs/design/20261015_01_MODAL_PLAN.md) (`Draft`).

- Adds a modal layer to libcontrols for Noble's Keep, whose UI is limited to
  modals opened from on-screen icons: a persistent `ModalState` (phases,
  transition progress, `ModalEvent`s), a per-build `Modal` with an
  app-drawn `ModalFrame`, backdrop and dismiss rules, and a modal layer in
  `ControlHost` that captures all input and draws above every overlay.
- Additive only: no existing public type changes; tinytrowel keeps compiling.

## 2026-10-15 23:31 EDT — Key::Back and a modal stack (breaking: 0.3.0)

Plan: [Modal layer](docs/design/20261015_01_MODAL_PLAN.md), amendment
"2026-10-15 23:31 EDT: Key::Back and a modal stack".

- **Breaking change:** `Key` gains a `Back` variant for the platform back
  action (Android Back, browser back) and becomes `#[non_exhaustive]`.
  `Key` was exhaustive, so a downstream exhaustive `match` on it no longer
  compiles; the version goes to 0.3.0 instead of 0.2.1. Shells send back as
  `Key::Back`, no longer as `Escape`. Both dismiss the top modal, reported
  as `DismissReason::Back` and `DismissReason::Escape`.
- `ModalState` holds a stack of up to four modals instead of one: push,
  pop, replace-top, dismiss-all, per-entry transitions; only the top takes
  input and is dismissed, and lower modals stay drawn under its backdrop.

## 2026-10-16 00:23 EDT — Modals and input filters (supersedes Modal layer)

Plan: [Modals and input filters](docs/design/20261016_01_MODALS_AND_INPUT_FILTERS_PLAN.md)
(`Draft`), superseding [Modal layer](docs/design/20261015_01_MODAL_PLAN.md).

- Adds an input filter stack: `HostedControl::intercept`, a defaulted method
  asked last-added control first before normal routing; a control that
  answers `Capture` receives the event alone. With every control passing,
  routing is 0.2.0's.
- Modals are rebuilt on it: a `ModalStack` hosted control, added last,
  captures every event while its `ModalState` holds any modal, so the base
  UI is level 0 and gets nothing, modifiers included. The host-level modal
  API of the old plan is dropped.
- Answers the old plan's open questions: `Modal::with_hold_open` and
  `ModalEvent::DismissRefused` veto user dismissals; Escape and Back
  dismiss even with an `Edit` focused; scrolling is a later plan; the
  per-instance fade stays in libcontrols.
- `Panel` uses the filter: hover inside panels follows plain moves (a fix),
  and opt-in `with_focus_traversal` lets Tab and Escape traverse children.
- Still breaking (0.3.0) only through `Key::Back` and `#[non_exhaustive]`
  `Key`.

## 2026-10-16 00:58 EDT — Input routing and filters; Modal stack (supersede Modals and input filters)

Plans: [Input routing and filters](docs/design/20261016_02_INPUT_ROUTING_AND_FILTERS_PLAN.md)
(`Draft`) and [Modal stack](docs/design/20261016_03_MODAL_STACK_PLAN.md)
(`Draft`, depends on the first), together superseding
[Modals and input filters](docs/design/20261016_01_MODALS_AND_INPUT_FILTERS_PLAN.md).

- The owner rejected `HostedControl::intercept` (every control asked on
  every event, inside a GPU render loop) and asked for a clean split into a
  filters plan and a modal plan. Nothing of the old plan was implemented.
- Routing contract (plan 02): an app-owned `InputFilter` stack sees every
  event first and answers `Pass`, `Consumed(action)` or `Redirect(key)`;
  controls are never asked and are never filters themselves. Pointer events
  and gestures route by area with a press grab; keys route by focus; Tab,
  BackTab and Escape belong to the focus manager; `Key::Back` is an
  ordinary key.
- Focus changes are events: `FocusEvent::{Gained, Lost}` through
  `HostedControl::handle_focus`; `accepts_focus` lets a control refuse Tab.
  Hover is enter and leave: at most two `set_hover` calls per pointer
  event, with `hovered_key` carried across rebuilds like focus and drag.
- Modifiers are no longer broadcast: `HostedControl::set_modifiers` is
  removed and every handler takes an `EventContext { part, modifiers,
  press_modifiers }`, so modified drags work without a modifier event.
  Only filters see `InputEvent::Modifiers`.
- `Symbol` (one process-wide interner, `sym!` interning once per call
  site) replaces `String` in `ControlKey::Named`, control names,
  `find_by_id` and `EventResponse::target_id`; tinytrowel's `"speed"` lines
  compile unchanged.
- Modals (plan 03): `ModalState` (stack of four, per-entry transition,
  focus, drag, hover, events via `take_events`), a `ModalFilter` created
  once from the state that answers `Redirect` to a hosted `ModalStack` by
  name while any modal exists, per-build `Modal`s with app-drawn frames,
  backdrops, dismiss rules and a hold-open veto; Escape and Back dismiss
  the top even with an `Edit` focused. `ControlHost::draw_controls` and
  `draw_control_overlays` are added there for clipping.
- **Breaking, 0.3.0**, cut once in plan 03's last step with the
  `VERSIONS.md` entry and the `v0.3.0` tag; plan 02 bumps nothing.
- Deferred to a future "focus manager: nested containers" plan: symbol
  paths through nested hosts, Tab order across nesting, `Panel`'s hover
  defects and child tooltips in the first pass.

## 2026-10-16 01:37 EDT — 0.3.0: implementation on a branch, one squash commit, the tag

Plans: [Input routing and filters](docs/design/20261016_02_INPUT_ROUTING_AND_FILTERS_PLAN.md)
and [Modal stack](docs/design/20261016_03_MODAL_STACK_PLAN.md), both frozen.
Small departures in how the steps landed, made on the owner's instruction
("if we need commits per step use a branch and squash merge when finished
(merge the commit messages in that step)"; "we don't want a broken public
API"):

- Every step of both plans was one commit on the branch `impl/0.3.0`
  (`1714da2` to `400328f`), each passing fmt, clippy and tests. `main`
  received them as one squash commit, `8c34296`, whose message merges the
  fourteen step messages. On `main` the plans therefore land in a single
  commit rather than one per step.
- Modal stack plan, step 6 and section 14: the version bump and the
  `VERSIONS.md` entry were committed in step 6 on the branch and reached
  `main` in `8c34296`; the tag `v0.3.0` is on `8c34296`, not on the
  branch commit, so it marks a commit on `main` (AGENTS.md Rule 5.1).
- The `VERSIONS.md` heading for 0.3.0 names the tag but no short commit
  (Rule 5.2): the entry is written in the version commit (Rule 5.3), and a
  commit cannot contain its own hash. The entry says so.

## 2026-10-16 02:04 EDT — Rule 5.5: recursive version bumps

- Owner's instruction (2026-10-16): "the public API rule needs to be
  recursive, if back incompat change in dep must bump to 0.x in parent for
  repos with public surface". AGENTS.md gains Rule 5.5: moving a dependency
  to a semver-incompatible version bumps this crate's minor version (major
  from 1.0), and the bump propagates up through every crate with a public
  API.
- Consequence: the release that moves libcontrols from libmsdf 0.2 to
  libmsdf 0.3.0 (filled Bézier paths) is libcontrols 0.4.0.

## 2026-10-16 02:14 EDT — Focus manager: nested containers

Plan: [Focus manager: nested containers](docs/design/20261016_04_NESTED_CONTAINERS_PLAN.md)
(`Draft`), the plan named in section 12 of
[Input routing and filters](docs/design/20261016_02_INPUT_ROUTING_AND_FILTERS_PLAN.md).

- The top host becomes the only router: a container exposes its child host
  through `HostedControl::with_children`, and focus, hover and the press
  grab are addressed as a `ControlPath` (up to four levels, `Copy`), so an
  event goes straight to the innermost control and no level runs a routing
  pass of its own.
- Fixes the `Panel` defects left by plan 02: hover on plain moves inside a
  panel, hover cleared when the pointer leaves it, Tab into and out of its
  children, and child tooltips drawn in the overlay pass.
- Breaking (Rule 5.4): `EventResponse` gains `target_path` and becomes
  `#[non_exhaustive]`; `Panel`'s handlers stop forwarding. The release is
  0.4.0, shared with the libmsdf 0.3.0 move if neither has been released.

## 2026-10-16 02:29 EDT — Persistent control tree and router layers (supersedes Focus manager: nested containers)

Plan: [Persistent control tree and router layers](docs/design/20261016_05_PERSISTENT_ROUTER_PLAN.md)
(`Draft`), superseding [Focus manager: nested containers](docs/design/20261016_04_NESTED_CONTAINERS_PLAN.md).

- Controls become persistent: a `Router` owns them as a tree of
  `NodeId`s and keeps focus, hover and the grab itself; the app edits the
  tree when its UI changes and draws every frame. No state is carried
  between builds and no `Gained` is repeated.
- `Panel` children are router nodes, so routing, hover and Tab order run
  across containers with no per-level routing. A `Router` implements the
  routed-control traits, so a nested router is a layer with its own focus
  scope.
- Modals: `Modal` becomes a trait (`ModalDialog` is the built-in dialog), so
  self-drawn and shaped controls can be pushed; the modal stack has no depth
  limit, and each layer owns the filter it is asked through, dropped with the
  layer. Input runs through chains: the global `FilterStack` (app-wide rules
  such as accelerators), then the modal stack's top layer, then routing.
- Each node has declared flags (`NodeFlags`: focusable, disabled, hidden,
  tab-through), changed only through the router so derived state such as
  the Tab order is invalidated exactly when needed, and router-owned state
  flags (`NodeState`: focused, focus-within, hovered, hover-within,
  grabbed) passed to controls in the draw and event contexts.
- `ControlHost` and `ControlKey` are removed. The release is 0.4.0,
  shared with the libmsdf 0.3.0 move.

## 2026-10-16 04:10 EDT — Persistent router: how it landed, and departures

Plan: [Persistent control tree and router layers](docs/design/20261016_05_PERSISTENT_ROUTER_PLAN.md),
frozen. Implemented on the branch `impl/0.4.0-router` and squash-merged
into `main` as `5567fa7`. Small departures needed to make the plan work,
or found by the two adversarial reviews the owner asked for:

- **Commits:** steps 2 and 3, and steps 6 and 7, each landed as one branch
  commit (one routing core; the removal made while the step 6 tests were
  ported). Two review commits sit between the steps. `main` has one
  commit.
- **3.1:** `children` returns an iterator rather than `&[NodeId]`.
  `Router::render` draws both passes for a root router, and `len` and
  `is_empty` are added. `Symbol::lookup` finds a name without interning
  it, so `find` never grows the interner. An id has one spelling
  (`@01` does not parse).
- **3.3:** the disabled look (half alpha) is applied by the router to
  whatever a disabled subtree draws, the same for every control, rather
  than by each control. `Radio` draws no focus ring (it never had one).
- **4.1:** `set_focus` refuses a node that cannot take the focus: not
  focusable, unless it is a nested router that is `TAB_THROUGH` or holds
  an inner focus. A press or redirect that focuses a node inside a nested
  router moves the parent's focus to the router node. A `TAB_THROUGH`
  node is in the Tab order even when not `FOCUSABLE`, and a nested router
  is a stop only if it has one of its own.
- **4.1, new:** per-button press ownership. The rest of a press (drags,
  its release, the Click after it) is consumed if what receives input
  changed since its press: a layer closed or was pushed mid-press, or the
  layer beneath a closed one became top. Without it a tap clicked through.
- **6:** `FilterStack::push` takes `&Rc<dyn InputFilter>` (the chain is
  single-threaded). A layer filter's `Redirect` is treated as `Pass`.
- **8:** `LayerMask` is a struct with `drawn` and `texture`
  constructors rather than a public enum (the drawn mask keeps a cache).
  `ModalStack::modal` returns a `Ref`. `ModalState::default_transition`
  is added. `Modal::covered` and `LayerFilter::reset` are added: a layer
  pushed over another ends its hover, content grab and filter press. The
  top modal is told `set_hover(None)` when the pointer leaves its shape.
  A hidden `ModalStack` node traps nothing; a disabled one is inert but
  still keeps input from the app while a layer is up.
- **Version:** unchanged at 0.3.0. Under section 11, the libmsdf 0.3.0
  move, which has not landed in libcontrols, cuts the shared 0.4.0.

Left for the owner:
- `ModalFrame::contains` is no longer consulted: a `ModalDialog`'s
  outside taps use the AABB of its frame (section 8.6). Remove the method,
  or let the dialog's filter use it?
- A grab cancelled by the router (a layer opening, `set_flags`,
  `remove`) is not told to the grabbed control, so a control's own
  pressed or dragging state can stay set.
- One `ModalState` installed in two routers, or a stack removed and
  reinstalled over live entries, leaves entries without layers that
  consume input.

## 2026-10-23 16:25 EDT — Planned: press feedback, after Material 3

Plan: `docs/design/20261023_01_PRESS_FEEDBACK_PLAN.md` (Draft).

The owner asked for a pressed ("depress") look for buttons, planned here
rather than in an app, following Material 3 where possible, with plain-text
tap targets shifting colour slightly within the same hue. The plan has the
router track a transient press per node, separate from a button's latched
state: set on touch-down, cancelled past a touch slop or by the host,
held briefly after a quick tap and faded by a host clock. Buttons draw M3's
pressed state layer and move down slightly; labels used as tap targets shift
their text colour in OKLab with hue and chroma kept. Breaking, so 0.8.0 when
implemented. Nothing is implemented until the owner approves it.

## 2026-10-23 19:27 EDT — Plan: stateful scroll pane

Planned work: docs/design/20261023_02_SCROLL_PANE_PLAN.md (Draft), at the
owner's request ("libcontrols should have a stateful scroll pane, send the
plan"). A `ScrollPane` router node with a shareable `ScrollState`;
clipping, translation, culling and hit mapping in the router; tap or scroll
decided by the touch slop, cancelling the child's press; fling, wheel,
keys, focus into view, anchoring and an indicator; `Button` and `Label`
activate on release. Builds on the press feedback plan (20261023_01).
Nothing is implemented until the owner approves it.

## 2026-10-23 21:26 EDT — Scroll pane plan (20261023_02): departures in implementation

Small departures from docs/design/20261023_02_SCROLL_PANE_PLAN.md, made in
a9eecc6 (steps 1 to 9, in one commit):

- **Step 10, the GPU check.** libcontrols has no GPU test feature and no
  examples, so the check is CPU-side instead: `tests/scroll.rs` compares the
  router's lowered frame (`DrawList::lower`) for a scrolled pane with one
  built by hand from `push_clip`, `push_translate` and the rows in view, and
  checks the resolved clips of nested panes.
- **Section 3.7, anchoring at the start.** Anchoring is skipped while the
  offset is 0, so content added at the top of a pane resting at its start is
  shown rather than pushed out of view. Scrolled into the content, it anchors
  as planned.
- **Section 3.9, where input reads the theme.** The router has no theme of
  its own; input uses the `ScrollTheme` of the `DrawContext` it was last
  drawn with (the default before the first frame).
- **Section 3.3, before the first frame.** `scroll_to`, `scroll_by` and
  `scroll_into_view` bring the pane's range up to date first, so an app can
  restore a place before drawing.
- **Additions:** `ScrollPane::viewport` and `axis`, `ScrollState::is_moving`,
  and a nested `Router`'s `claims_drag` answering for its grabbed node.

## 2026-10-25 18:58 EDT — Plan: edit cursor and insertion point

Planned work: docs/design/20261025_01_EDIT_CURSOR_AND_INSERTION_POINT_PLAN.md
(In implementation), adding cursor / insertion point support to
libcontrols' text edit / text input control (`Edit` and `EditState`).
Tracks insertion cursor position in `EditState` clamped to valid UTF-8
character boundaries with navigation (Left, Right, Home, End), text
insertion (`insert_char`, `insert_text`), and deletion (Backspace, Delete);
draws a vertical SDF cursor bar when active or focused; hit-tests mouse
clicks and drags to the character boundary nearest to the pointer; and
handles keyboard navigation and text entry.

## 2026-10-25 22:52 EDT — Plan: TextArea multi-line text edit control

Planned work: docs/design/20261025_02_TEXT_AREA_CONTROL_PLAN.md
(In implementation), adding a `TextArea` multi-line text edit control to
libcontrols. Wraps text across multiple lines fitting within available width,
shares `EditState` for text storage and UTF-8 cursor positioning, draws
background, border, text lines, vertical SDF cursor bar and glowing active
ring, and handles mouse click/drag positioning and multi-line keyboard navigation
(arrows Up/Down/Left/Right, Home, End, Backspace, Delete, Enter, char insertion).


## 2026-10-28 12:50 EDT — Plans: Drawer and DrawerLayout, and their departures

Planned work: docs/design/20261028_01_DRAWER_PLAN.md and
docs/design/20261028_04_DRAWER_LAYOUT_PLAN.md (both In implementation),
built in `cf12470` and released as 0.10.1. A `DrawerLayout` with two
`Router` children (main, and the drawer's content in sheet coordinates)
holds a call-driven `Drawer`; while the drawer is visible each side is
drawn into a wgpu texture and one composite pass slides the sheet and
darkens the main view by an eased uniform; at `t = 0` there is no texture,
pass or copy. Departures:

1. **Plan 01, size defaults:** `DrawerTheme` has `size` (Left/Right, 0.85
   share, at most 360) and `size_vertical` (Top/Bottom, 0.6 share);
   `DrawerOptions::size` overrides either.
2. **Plan 01, `main_mark`** moved from `DrawerLayers` to `Drawer`, so the
   layout bumps it on main input; the app calls `layout.mark_main()`.
3. **Plan 01, the uniform** is 80 bytes (frame, viewport, sheet_open,
   scrim, shadow): no shift, scale or clear terms (scrim only), a viewport
   rect added; the WGSL field is `frame` since `target` is reserved.
4. **Plan 01, rounded corners** come from the sheet texture's alpha
   (`RoundedBoxPerCorner`), not a test in the shader.
5. **libmsdf writes straight, not premultiplied, alpha** (`blend_over`), so
   the composite blends the sheet with `mix(c, s.rgb, s.a)`; libmsdf's
   `BlurPass` overlay assumes premultiplied alpha, which may be a latent
   bug there (not changed here).
6. **Plan 01, `draw_direct`** drops `main_start`; content is drawn with a
   crate-internal `Router::render_at(origin)` so scroll-pane clips land
   under the translate (plan 04 step 1).
7. **Plan 01, `DrawerLayers::render_sheet`** takes `Option<&AtlasSet>`.
8. **Plan 01, the direct path** is decided by `t == 0`, not the Closed
   phase, so Opening or Dragging at `t = 0` costs nothing; textures are
   freed (or kept warm) only once Closed; the main layer is redrawn on the
   first visible frame after a direct one.
9. **Plan 01, events:** `DrawerReason` has only `App`; `close()` or
   `settle(false)` at `t = 0` emits Closing then Hidden at once; `settle`
   with no velocity, or velocity away from the target, uses the Bézier
   curve, else the Hermite; `open()`/`close()` do nothing while Dragging.
10. **Plans 01/04, `DrawerRoute::Main`** carries `Option<EventResponse>`;
    while the drawer is visible a press on the scrim reaches nothing.
11. **Plan 01, the GPU check** is the integration test `tests/drawer_gpu.rs`
    (images under `out/drawer/` behind `LIBCONTROLS_EVIDENCE`), not an
    example; it skips without an adapter and ran on headless Metal.
12. **Plan 01, extra public queries:** `Drawer::{sheet_at, extent,
    resolved, set_theme, is_visible}` and the forwarded calls,
    `DrawerLayers::{has_textures, texture_bytes}`.
13. **The default sheet colour** is the theme's `bg_color`, 85% alpha, so
    the sheet is slightly translucent by default (the spec's open question
    3); the tests set an opaque `sheet_color`.

## 2026-10-28 18:55 EDT — EditableLabel (plan 20261028_05_EDITABLE_LABEL_PLAN)

New work: an `EditableLabel` control for the flankr companion's remote
nickname, at the owner's request ("nickname should use an EditableLabel …
label with pencil icon which switches to check and optional X (clear)").
Plan docs/design/20261028_05_EDITABLE_LABEL_PLAN.md, approved by that
request and in implementation; additive, 0.10.2 (tag `v0.10.2`).

Small departures from the plan's section 3 (interfaces), needed to test and
use it, all additive: `EditableLabel::TEXT` and `FIELD` part constants
(`ControlPart::Label` / `NumericBox`, named in the plan's prose but not
listed as constants); `shown_text()`, `shows_placeholder()` and
`clear_shown()`, so the placeholder and the X rule can be tested without a
font atlas.

## 2026-10-28 20:00 EDT — PopupMenu (plan 20261028_06_POPUP_MENU_PLAN)

New work: a `PopupMenu` control asked of libcontrols by flankr's plugin plan
(~/src/flankr/docs/design/20261028_04_PLUGINS_PLAN.md, 3.6 item 3, step 4)
for its ⋮ title-bar menu, owner's words "we'll need a popup menu with
actions, maybe in the title bar?". Plan
docs/design/20261028_06_POPUP_MENU_PLAN.md, approved with that plan and in
implementation; additive, 0.10.3 (tag `v0.10.3`).

Small departures, none changing the plan's interfaces:
1. `PopupMenuOptions` derives `Default` (clippy), with the same values as
   the plan's: nothing overridden, `dismiss` all on.
2. Opening through the state does not run the router's `layer_opened`
   (it needs the router); the app's hover and grab are cleared on the next
   routed event instead (`run_layers`), as for any layer.

## 2026-10-28 23:27 EDT — Scrollbar and bookmarks, steps 1-5 and 8 (plan 20261028_08_SCROLLBAR_PLAN)

New work: flankr's agent-view scrollbar backported as a `Scrollbar`
control, with bookmarks added on a section's id, asked by the owner ("we
should backport the advanced scrollbar to libcontrols and use it for the
file viewer, with the optional features like labels") for flankr's file
preview (~/src/flankr/docs/design/20261028_05_BINARY_FILES_PLAN.md, its
23:00 EDT amendment). Plan docs/design/20261028_08_SCROLLBAR_PLAN.md,
approved (its 23:13 EDT amendment): steps 1-5 and 8 only, additive, 0.10.4
(tag `v0.10.4`). Steps 6-7 (sections drawn by a pane) wait for libmsdf's
scoped append; until then `SectionedContent` is only an index of sections
and bookmarks (decision 9's fallback).

Departures (Rule 1.7, small):
1. Decisions 2, 3 and 5: the thumb's length and travel, the drag and the
   bookmarks' places use the track's height where the formulas say the
   window; on a pane they are the same. Standalone, this keeps the thumb
   inside the track when the fed window and the track differ.
2. Decision 5: a standalone `Scrollbar` node draws its pills without a
   clip, since a node does not know its screen position and libmsdf clips
   are in screen pixels; on a pane the router clips them to the viewport.
3. Step 2's "moving 75 (a quarter of the 750 travel) scrubs to 750": a
   quarter of 750 is 187.5; the tests move 187.5 to scrub to 750.
4. Step 4: the text alphas (0.60, 0.90) are tested on the colour helper,
   as the router fixture has no shaper and draws no glyphs.
5. `ScrollbarState` keeps the track and resolved theme values it reads,
   since `press`, `drag_to` and `release` take no track; the theme's
   `bookmark_code_pad` and `bookmark_code_radius` are unused until
   Markdown bookmarks are drawn; a pane's scrollbar state is not kept
   across rebuilds (no `with_scrollbar_state`).

## 2026-10-28 23:44 EDT — Markdown behind features (plan 20261028_09_MARKDOWN_VIEW_PLAN)

New work: flankr's Markdown layout (flankr-markdown) and its `MarkdownView`
moved into libcontrols, basic formatting only, behind a `markdown` feature
with a minimal parser and a `cmark` feature adding pulldown-cmark, at the
owner's word ("we could move the markdown render as well, if it doesn't
have heavy callbacks"; "feature based with cmark as a further feature").
Plan docs/design/20261028_09_MARKDOWN_VIEW_PLAN.md; additive, 0.10.5
(tag `v0.10.5`, 8b1d82e), built after the Scrollbar, so `BookmarkText::Markdown`
pills draw through `parse_inline` with `ScrollbarState::set_faces`.

Departures needed to make the plan work (plan steps 2-4):
1. `MdBlock` gains `outer_markers: Vec<String>` beside `list_depth`: the
   enclosing items' markers, whose widths are the list indent, so a list
   nested under "1." hangs as flankr-markdown's does (decision 3).
2. A hard break is a `'\n'` in a block's run (flankr's `Piece::Break`),
   since the model has no pieces (decision 3).
3. `parse` uses the default theme's gaps; the view parses with its
   resolved `block_gap`/`item_gap` (decisions 7-8).
4. The view lays out with `ControlTheme::default()` until drawn, then with
   the last drawn theme's `markdown` and default font size (section 3).
5. With faces, code is measured by the terminal face's own cell, as the app
   measured; `code_cell_em` applies without faces (decision 7).
6. In the minimal parser a fence's joined lines pair as an inline code span
   (CommonMark's inline rule), so it shows as code, not with its backticks
   (decision 2).
7. A Markdown pill parses its first line only ("…" when it has more), and
   its code chip's padding counts in the pill's width (Scrollbar plan,
   decision 6).
8. Added beyond the plan's list: `MarkdownResolved::default()` and its
   `*_in(&ControlTheme)` colour and size helpers, `MarkdownMeasure::px`.

## 2026-10-28 23:52 EDT — PopupMenu toggle items and columns (plan 20261028_10_POPUP_MENU_TOGGLES_AND_COLUMNS_PLAN)

New work: toggle items that keep the menu open, asked by flankr's bottom
bar plan (~/src/flankr/docs/design/20261028_06_BOTTOM_BAR_UPDATE_PLAN.md,
decision 3) for its volume menu, and cells in shared columns, asked by
flankr's plugin plan (~/src/flankr/docs/design/20261028_04_PLUGINS_PLAN.md,
its 23:14-23:16 EDT amendments) for its plan table. Plan
docs/design/20261028_10_POPUP_MENU_TOGGLES_AND_COLUMNS_PLAN.md;
additive, 0.10.6 (tag `v0.10.6`, 97c2804).

Departures from the plan (Rule 1.7):

1. Step 3: the cells' drawing is tested by unit tests in
   `src/popup_menu.rs`, not router tests: without a shaper or atlas,
   `DrawContext::draw_text` pushes nothing into the `DrawList`, so a router
   test cannot see a cell's text, pen, size or colour. `draw` takes each
   cell from a private `cell_runs` helper, which the unit tests check.
2. Decisions 1 and 3: any toggle, including one whose `checked` is `None`,
   reserves the check column, so a `None` toggle's first flip does not
   widen the menu. Menus with no toggles lay out as before.

## 2026-10-28 23:56 EDT — PopupMenu radio marks (plan 20261028_07_POPUP_MENU_RADIO_PLAN)

New work: a radio style for the `PopupMenu`'s mark column, asked of
libcontrols by flankr's subagents plan
(~/src/flankr/docs/design/20261023_07_SUBAGENTS_PLAN.md, its 20:51 EDT
amendment, items 2 and 4) for its subagents dropdown, owner's words "the
empty dot is the menu icon then the dot is used as a radio selector in
the menu", no colour. Plan docs/design/20261028_07_POPUP_MENU_RADIO_PLAN.md;
additive, 0.10.7 (tag `v0.10.7`, d35e2fa), after 0.10.6's toggles and columns;
toggle items keep the check mark in either style (the plan's 23:49 EDT
amendment).

Departures from the plan (Rule 1.7):

1. Decision 4 and the 23:49 EDT amendment: radio marks are drawn for
   `Action` items only, as that amendment says. A heading with a check
   state draws the check as before in either style (decision 4 had named
   the heading colour for one); toggles always draw the check.
2. Step 2: two tests beyond the list: a dot radius larger than the ring
   is clamped to `R - t`, and rows with cells put their radio marks in
   the same mark column, left of the first column of cells.

## 2026-10-29 00:10 EDT — Sections drawn by a scroll pane, steps 6-7 (plan 20261028_08_SCROLLBAR_PLAN)

Planned work resumed: the Scrollbar plan's steps 6 and 7, deferred by its
23:13 EDT amendment until libmsdf's `DrawList::append_scoped`, now
released as libmsdf 0.6.1 (tag `v0.6.1`, 76448a7; libmsdf plan
20261028_02_SCOPED_APPEND_PLAN). Sections drawn by a pane through
`render_section(id) -> DrawList`, cached per `SectionId`, with heights,
section anchoring and `Router::scroll_to_section`; additive, 0.10.8 (tag
`v0.10.8`, 1d813a1); the libmsdf pin moves 0.6.0 → 0.6.1 (compatible). flankr
moves its libmsdf pin to the same rev when it takes this release.

Departures (Rule 1.7):
1. Decision 9 and step 6: libmsdf's call takes an `offset: [f32; 2]` the
   plan does not spell. Sections are placed with
   `append_scoped(&kept, [vp.x, vp.y + top])` inside the pane's translate,
   instead of `push_translate(vp.x, vp.y + top)`, an append and the end
   (libmsdf plan 3.8-3.9): the same pixels, one transform fewer per
   section.
2. Section 3: `with_source`/`set_source` take
   `Arc<dyn SectionSource + Send + Sync>`, so `SectionedContent` stays
   `Send + Sync` as released in 0.10.4; the trait has no bound (open
   question 4). Agreed by the owner (2026-10-29, "Accept and release").
3. Step 6: "a second frame renders nothing" contradicts decision 7's two
   prefetches a frame; the second frame renders no visible section and at
   most two prefetches, and once the margin is full a frame renders
   nothing.
4. Decision 10: a reported height that changes the list re-anchors in the
   same frame, and one more round draws the sections then in view (the
   prefetch limit shared), so the content does not jump for a frame.
5. Decision 7: freshness is one width-and-theme generation, so returning
   to an earlier width or theme redraws.
6. Section anchoring takes the place of node anchoring for the update it
   applies to; the shift held back under a held thumb is applied on the
   first update after release; `scroll_to_section` re-records the anchors;
   `set_source` drops every drawing.

## 2026-11-19 18:22 EST — A ribbon of sections, two-finger flings and a label on the scroll thumb (plan 20261119_01_RIBBON_TWO_FINGER_AND_THUMB_LABEL_PLAN)

Planned new work, Draft, asked for by ShotToss (`dev.tmzt.shottoss`) on
the owner's instruction, with flankr's agent-view ribbon (flankr
`349ed92`) as the source: placeholder sections and batched edits on
`SectionedContent`, a window by index for the app's fetching, a pending
length, a two-finger drag and fling with `TouchTracker` and
`Router::set_fingers`, flings that land on a section top, and a label on
the scrollbar thumb while scrolling with optional snapping. Additive, for
0.11.1. No code until the owner approves the plan.

## 2026-11-19 19:36 EST — Small departures in implementing plan 20261119_01_RIBBON_TWO_FINGER_AND_THUMB_LABEL_PLAN

Departures needed to make the plan work (Rule 1.7); none changes an
interface the plan names.

1. Step 1 (section 3.2 and the 18:31 EST amendment, item 8):
   `SectionEdit` also has `add_bookmark`, `remove_bookmark` and
   `is_empty`. The amendment has the app add the new ids' bookmarks in the
   same `edit`, but the batch holds the content's lock, so the content's
   own `add_bookmark` cannot be called inside it; `is_empty` comes with
   `len` (clippy's `len_without_is_empty`). `SectionedContent::set_estimate`
   is added beside `set_height`, as section 3.1 refers to it, and the
   constants `DEFAULT_PLACEHOLDER_HEIGHT` (96.0) and `MAX_LEVEL` (7) are
   public.
2. Step 5 (the 18:31 EST amendment, items 3 and 4): `FlingStop::Boundary`
   and `FlingStop::Count` are `#[non_exhaustive]` variants, which code
   outside the crate cannot build, so `FlingStop::boundary(Boundaries)` and
   `FlingStop::count(Boundaries, SkipMapping)` construct them, and
   `SkipMapping` has `Default` (the amendment's defaults) and one clamping
   setter per field.
3. Step 4 (the 18:31 EST amendment, item 1): a fling advances one plain
   step a frame, as flankr and 0.11.0 do (the offset moves by the speed
   times `min(dt, dt_max)`, then the speed decays). The distance therefore
   depends slightly on the frame length: the default profile's fling at
   1/60 s frames and at 1/10 s frames (stepped at `dt_max` 1/30 s) differ
   by about 1.7%, and step 4's "the same distance" is tested within 2%.
4. Step 5 (the 18:31 EST amendment, item 3, `Boundary`): the starting
   speed is `(target - offset) · decay + min_speed`, not
   `(target - offset) · decay`. A fling stops below `min_speed`, which
   leaves `min_speed / decay` (15 px by default) short of the target; the
   added `min_speed` brings it onto the target at speed, where it is set
   exactly, instead of snapping that distance at the end.

## 2026-11-19 19:42 EST — TouchTracker passes one finger through to the host's mapping (plan 20261119_01_RIBBON_TWO_FINGER_AND_THUMB_LABEL_PLAN, step 3)

A departure from section 4.2, on the owner's answer (2026-11-19, relayed by
the ShotToss coordinator): "shouldn't it fall through to the underlying
tap/click detection? it already works". Section 4.2 has the tracker give
`Down` for the first finger and replace the host's mouse mapping. The
`Click` a tap gives comes from the host's own touch mapping (flankr's
drawer sends `Up` and then, within its slop, `Click`); the router does not
make one. So the tracker is narrower:

1. While a gesture has had only one finger, `TouchOutput::pass_through` is
   true and `events` is empty: the host's existing mapping delivers
   `Down`, `Drag`, `Up` and its `Click` exactly as before.
2. From the second finger's touch-down to the gesture's last lift,
   `pass_through` is false: the tracker gives the `Drag`s at the summed
   mean position and the final `Up` (also on `Cancelled`), and the host
   delivers those instead of its own and drops its own press, so no
   `Click`.
3. `fingers` is reported on every change, as planned, and the host calls
   `Router::set_fingers` with it.

`TouchOutput` gains the field `pass_through: bool` (it is
`#[non_exhaustive]`), and `TouchTracker::fingers()` reads the count.
Step 3's **Done when:** item "one finger down, moving and up giving
`Down`, `Drag`, `Up`" becomes "one finger passing through with no events,
its count reported", and a router test checks that a one-finger tap
through a host using the tracker gives the same `Click` as without it.
`Router::fingers()` reads the count the host last set, and
`set_fingers` tells routers nested in the router too.

## 2026-11-19 19:47 EST — Setting the classic fling on a non-exhaustive ScrollTheme (plan 20261119_01_RIBBON_TWO_FINGER_AND_THUMB_LABEL_PLAN, steps 4 and 8)

A small departure from the 18:31 EST amendment, item 9: `ScrollTheme` is
`#[non_exhaustive]`, so the struct expression it gives,
`ScrollTheme { fling: FlingProfile::classic(), ..ScrollTheme::default() }`,
does not compile outside libcontrols. An app sets the field on a default
instead (`let mut t = ScrollTheme::default(); t.fling =
FlingProfile::classic();`), or gives one pane
`ScrollPane::with_fling(FlingOptions::from(FlingProfile::classic()))`;
`VERSIONS.md` says so. Also added for the per-pane override:
`ScrollPane::fling_options` and `ScrollPane::fling_profile(&ScrollTheme)`
(the profile resolved against a theme).

## 2026-11-19 19:53 EST — Counted flights as built (plan 20261119_01_RIBBON_TWO_FINGER_AND_THUMB_LABEL_PLAN, step 5)

Small departures and readings of the 18:31 EST amendment, items 3 to 5:

1. "After the section at the window's top" is read as the boundaries
   strictly past the offset in the flick's direction (more than 0.5 px):
   going on from inside section k the first is k + 1's top, going back the
   first is k's own top. A target whose top is past the range's end lands
   at the end.
2. Flicks adding up (item 4): the boundaries still to pass are counted
   again from the offset at the new release up to the stopped flight's
   target, since the second flick's own drag may already have passed some,
   and the new flick's count is added to them, capped at
   `two_finger_max`. Counting the stopped flight's remainder alone would
   overshoot by the boundaries the drag crossed.
3. Events (item 5): an added flick sends `Retargeted` in place of
   `Counted`. `Passed` is sent for every boundary of the flight, the
   target included (`remaining: 0`), and then `Landed`. A `Boundary`
   landing sends `Landed` too. A target at an end of the range names the
   last (or first) section.
4. `ScrollState::flight()` (the target and the boundaries still to pass)
   is added, for the thumb label and for apps.
5. Step 5's **Done when:** items on the thumb label during a flight and on
   `skip_count` are tested with step 6, where the label is built.

## 2026-11-19 20:00 EST — The thumb label and bookmark sizes as built (plan 20261119_01_RIBBON_TWO_FINGER_AND_THUMB_LABEL_PLAN, step 6)

Small additions and readings of section 5 and the 18:34 EST amendment:

1. `ScrollbarState::thumb_label` returns the label only while it is drawn
   (its alpha above 0); `ScrollbarState::thumb_label_alpha` gives that
   alpha. With a formatter set the label is the formatter's text for the
   section at the window's top (or the flight's target) and always shows
   while visible; without one it is the last bookmark at or above.
2. Added beside the named API: `SectionEdit::add_bookmark_with`, the type
   alias `LabelFormat` for the formatter's `Arc`,
   `ScrollbarResolved::bookmark_size(BookmarkSize) -> f32`, and the field
   `BookmarkPill::font_size` (appended to the `#[non_exhaustive]`
   struct). `placed_bookmarks` (crate-internal) carries the `Bookmark`.
3. The step's "GPU-free draw test that the label's `DrawList` holds one
   rounded box and its text": a `DrawContext` with no atlas measures text
   but draws no glyphs, so the test checks one rounded box in the list and
   the laid-out text beside it.
4. The label pill's height uses `bookmark_line_height` (1.35) with the
   label's own font size and padding, as the bookmark pills do; the pill
   nearest the thumb is the nearest among the pills shown after crowding,
   which for equal sizes is 0.11.0's rule.

## 2026-11-20 12:09 EST — CopyLabel, a label with a copy glyph (plan 20261120_01_COPY_LABEL_PLAN)

New planned work, asked for by the owner for ShotToss's image details
dialog ("the filename ... as copyable label (label with copy glyph)") and
approved by that request: a `CopyLabel` control in `src/copy_label.rs`
with a shared `CopyLabelState` whose `take_copy` reports a click on the
glyph or Enter/Space while focused; the app does the copying. Built on
`EditableLabel`'s display mode and theme values, with no new theme type.
Additive, released as 0.12.1.

## 2026-11-21 21:11 EST — Label wrapping, clipping and measuring (plan 20261121_01_LABEL_WRAP_PLAN)

New planned work, asked for by the owner's brief for libbglui (highbay-nx):
`Label` gains `wrap: LabelWrap` (`None` default, `Word` wrapped by
`text_area::wrap_text`), `max_lines` with an ellipsis on the last visible
line, clipping to the rect, and `measure` on the single-line metrics. The
default label draws as before. Released as 0.13.0 (a minor bump: `Label`
gains public fields and is not `#[non_exhaustive]`, Rule 5.4).

## 2026-11-27 12:33 EST — A clip flag (plan 20261127_01_CLIP_FLAG_PLAN)

New planned work, asked for by the owner for highbay-nx's device frame:
`NodeFlags::CLIP` draws a node and its subtree, in both passes, under a
`push_clip` of the node's bounds. Hit testing is unchanged. Additive,
released as 0.13.1.

## 2026-11-27 14:25 EST — Button icons (plan 20261127_02_BUTTON_ICONS_PLAN)

New planned work, asked for by the owner for highbay-nx's Baychat icons:
`Button` gains `before_icon`, `after_icon`, `display` (`ButtonDisplay`) and
`parts()`, and becomes `#[non_exhaustive]`. Released as 0.14.0.

## 2026-11-28 16:39 EST — Icon button (plan 20261128_01_ICON_BUTTON_PLAN)

New planned work, asked for by the owner for highbay-nx's top app bar:
`Button.container` (`Filled` or `None`, with a pressed state layer), icons
centred on their ink (`DrawContext::ink_bounds`, `ButtonPart.y`). Additive,
released as 0.14.1.

## 2026-11-28 16:42 EST — Icon button, step 1: departures

`docs/design/20261128_01_ICON_BUTTON_PLAN.md`.
- **A pressed `None` button keeps its text colour.** A `Filled` button's
  text turns white when pressed. Kept for `None`, the 12 % state layer would
  be white on a light bar and the icon would vanish.
- **`ink_bounds` reads the baked atlas cells** (the texels inside the
  outline), because the shaper exposes no glyph bounding boxes. It is
  accurate to the atlas's texel resolution.
- **`tests/button_icons.rs`'s drawn-run test** compares each part's own
  `y`, now that icon parts have one.

## 2026-12-07 21:58 EST — Choice label (plan 20261207_01_CHOICE_LABEL_PLAN)

New planned work, asked for by the owner for libvoicexn's voicexn example:
`ChoiceState<V>` and `ChoiceLabel<V>`, a selectable label whose items an
app sets at run time, wrapping by default, with an empty text and optional
icon-font chevrons. Additive, released as 0.14.2.

## 2026-12-07 21:58 EST — Choice label, step 1: departures

`docs/design/20261207_01_CHOICE_LABEL_PLAN.md`.
- **The spec's new section is 6.6a, not 6.7.** Section 6.7 is already
  Radio, and renumbering the spec's later sections would edit its body.
- **`log = "0.4"` is a new dependency**, for decision 4's one-time warning
  about a missing chevron glyph. It is already in the tree through wgpu.
- **A glyph counts as missing when the shaper maps it to glyph 0**
  (`.notdef`). The chevron then falls back to lines, one chevron at a time.

## 2026-12-10 16:17 EST — Tree view (plan 20261210_01_TREE_VIEW_PLAN)

New planned work, asked for by the owner for an app's file browser:
`TreeState` and `TreeView`, nested rows an app supplies, with
expand and collapse, one selection, arrow keys, lazily loaded children
and only the rows in view drawn. Additive, released as 0.14.3.

## 2026-12-13 22:17 EST — Editable dropdown and confirm modal (plan 20261213_01_EDITABLE_DROPDOWN_PLAN)

New planned work, asked for by the owner for Felt's named profiles:
`EditableDropdownState<V>` and `EditableDropdown<V>`, run-time items in a
field whose list opens as a layer of the modal stack, with add, rename and
remove each turned on by a callback that may refuse a name with a note;
and `ConfirmModal`, a title, a message and two buttons answered through a
callback. Additive, released as 0.14.4.

## 2026-12-13 22:28 EST — Editable dropdown, steps 1 to 4: departures

`docs/design/20261213_01_EDITABLE_DROPDOWN_PLAN.md`.
- **Decision 12's `ModalTransition::None` does not exist**; `Instant` is
  the transition that opens and closes at once. `push_modal` uses the
  stack's default transition, so an app that wants the confirm modal at
  once pushes it with `push_modal_with(id, modal, ModalTransition::Instant)`.
  The dropdown's list always opens with `Instant`, as a popup menu does.
- **`ReadValue<V>` for `EditableDropdown<V>` needs `V: Default`** (decision
  6): with no items there is no selected value, so it reads `V::default()`.
  `EditableDropdownState::selected` stays the `Option`.
- **The confirm modal's title is drawn twice, the second 0.6 px right**
  (decision 11): `DrawContext` has no bold face.
- **The confirm modal is laid out at construction with the default
  measures, and again at draw** when the font size, the accent or the
  measured height changes, so the card holds the text as the real face
  wraps it. Its layer filter reads the card's current rect. The card has
  no border.
- **Part constants**: `EditableDropdown::FIELD`, `EDIT`, `ADD`, `CONFIRM`
  and `CANCEL`, as `EditableLabel`'s; a list row's parts are
  `ControlPart::Custom(index * 4 + k)`, `k` 0 select, 1 rename, 2 remove.
- **Keys**: Enter or Space on the focused, closed control opens the list;
  in the list Up and Down move the highlight and Enter or Space select it.
- **The focus at an edit's start** (decision 4) comes from the router: the
  press on + focuses the control, and a rename starts from the list the
  field's tap opened, which focused it. The control has no call of its own
  to take the focus.
- **The list**: the selected row's radio mark is drawn in `check_color`, the
  others' empty dot in the text colour; the highlight is under the hovered
  or pressed row; a press that moves more than 8 px scrolls the list and
  does nothing on its Click.
- **The note** is drawn 2 px under the control, 4 px in, cut to the
  control's width less 8 px. A click that only moves the edit's cursor
  moves the version and keeps the note.

## 2026-12-22 15:40 EST — libmsdf 0.8.0 (screen tiles): libcontrols moves, as 0.15.0

Plan: libmsdf's `docs/design/20261212_01_FRAME_COST_PLAN.md` (In
implementation), step 8: "0.8.0 ..., then libcontrols' release on it, then
Felt". libmsdf 0.8.0 was released on 2026-12-13, and this move had not been
made; the owner asked on 2026-12-22 for Felt to be migrated, which needs
libcontrols on 0.8.0 first, since Felt links the one libmsdf revision
libcontrols pins.

- libmsdf moves from rev 97b0f07 (0.7.0) to e75b676 (tag v0.8.0), in both
  `[dependencies]` and `[dev-dependencies]`. libcontrols' own code does
  not change: every `SdfFrame` field and renderer call it uses is the same.
- A new libmsdf minor version, so 0.15.0 and **Breaking** under Rule 5.5.
- `tests/scrollbar.rs`'s recorded hashes of a pane's draw list are
  re-recorded: 0.8.0's `DrawList` adds `instance_text` and
  `pending_text` to its Debug text after the commands. With those two
  fields removed, both recordings match the old ones byte for byte (7807
  and 8669 bytes, the old hashes), so no drawing changed.
