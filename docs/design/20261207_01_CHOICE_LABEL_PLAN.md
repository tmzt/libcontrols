---
title: A choice label, a selectable label whose items an app sets at run time
date: 2026-12-07
status: In implementation
covers: "ChoiceState<V> (the items as (label, value) pairs an app replaces at any time, the selection, a version that moves on every change) and ChoiceLabel<V> (drawn and routed as SelectableLabel is: chevrons, the centred label, a tooltip on hover, the glow ring when focused; wrapping at the ends by default; an empty text, muted, with no items; optional icon-font chevrons). Released as 0.14.2 (additive)."
sources:
  - "The owner, 2026-12-07: \"dynamic ChoiceLabel should move into libcontrols as a plan\", while adding a voice selection to libvoicexn's voicexn example that lists every voice Phonon loads."
  - "An app's own `ChoiceLabel` and `ChoiceState`, written against libcontrols 0.10.9's `src/selectable_label.rs` (405 lines and five tests): items set at run time, wrapping chevrons drawn from an icon font through the app's own helper, an empty text, and a tooltip from the value."
  - "libcontrols at e6a0f4c (0.14.1): `src/selectable_label.rs` (`SelectableLabel<T>` over `options: &'static [T]`, line chevrons that dim at the ends, `HostedControl` answering StepLeft, StepRight and Activated), `src/button.rs` (icons as `char` codepoints, centred on their ink with `DrawContext::ink_bounds`), `src/control.rs` (`Control` for any `DrawControl + HostedControl`)."
related:
  - "docs/design/20261028_02_LIBCONTROLS_SPEC.md (the living spec; section 6.6 SelectableLabel; amended when this is implemented)"
  - "docs/design/20261128_01_ICON_BUTTON_PLAN.md (Implemented): icons centred on their own ink, which the chevron icons reuse"
  - "libvoicexn docs/design/20261207_01_SHARED_MODELS_FOLDER_PLAN.md, step 5: the voicexn example's voice selection, the first user"
depends_on: []
living_sections: []
---

# A choice label

## 1. What it is

`SelectableLabel` takes its options as `&'static [T]`, so it can only offer
choices known when the program is built. Many choices are known only at
run time: the voices a speech model loaded, the files in a folder, the
items a server sent. Apps have each written their own control for this.

This plan adds that control to libcontrols. `ChoiceState<V>` holds
`(label, value)` pairs that the app may replace at any time. `ChoiceLabel<V>`
draws them and handles input as `SelectableLabel` does.

### Not in this plan

- `SelectableLabel` itself is unchanged. It keeps its static options and
  its chevrons that stop at the ends (open question 2).
- A list or menu of all the items at once. `PopupMenu` already does that.

## 2. Decisions

1. **The state**, `src/choice_label.rs`, exported from the crate root:

   ```rust
   pub struct ChoiceState<V> { /* RwLock<Vec<(String, V)>>, AtomicUsize selected,
                                  AtomicU64 version, AtomicBool hovered,
                                  Mutex<ArrowLabelActive> active_part */ }

   impl<V: Clone + PartialEq> ChoiceState<V> {
       /// `selected` is clamped; 0 with no items.
       pub fn new(items: Vec<(String, V)>, selected: usize) -> Arc<Self>;
       /// Replaces the items. The selection stays on the same value if it
       /// is still there, else it moves to the first item.
       pub fn set_items(&self, items: Vec<(String, V)>);
       /// Selects the item with `value`; false if there is none.
       pub fn select_value(&self, value: &V) -> bool;
       /// The selected `(label, value)`, if there are any items.
       pub fn selected(&self) -> Option<(String, V)>;
       pub fn selected_index(&self) -> usize;
       pub fn len(&self) -> usize;
       pub fn is_empty(&self) -> bool;
       /// Moves on every change to the items or the selection, so a
       /// caller can tell it must redraw.
       pub fn version(&self) -> u64;
       /// One step left (`-1`) or right (`1`); see item 3 for the ends.
       /// False when nothing changed.
       pub fn step(&self, by: isize, wrap: bool) -> bool;
       pub fn is_hovered(&self) -> bool;
       pub fn active_part(&self) -> ArrowLabelActive;
       pub fn set_active_part(&self, part: ArrowLabelActive);
   }
   ```

   The app keeps the `Arc` and replaces the items from wherever it learns
   them. The control holds a clone of the `Arc` and reads them each
   frame.

2. **The control:**

   ```rust
   pub struct ChoiceLabel<V: 'static> {
       pub state: Arc<ChoiceState<V>>,
       pub rect: Rect,
       pub arrow_width: f32,              // 24.0
       pub chevron_thickness: f32,        // 1.8
       pub font_size: Option<f32>,
       pub text_color: Option<[f32; 4]>,
       pub arrow_color: Option<[f32; 4]>,
       pub bg_color: Option<[f32; 4]>,
       pub glow_style: Option<GlowRingStyle>,
       pub tooltip_style: Option<TooltipStyle>,
       /// The tooltip for the selected value, shown on hover.
       pub tooltip_fn: Option<fn(&V) -> Option<String>>,
       /// Drawn, muted, when there are no items: "Nothing to choose".
       pub empty_text: String,
       /// Whether the chevrons wrap at the ends: true.
       pub wrap: bool,
       /// Icon-font glyphs for the left and right chevrons; None draws lines.
       pub chevron_icons: Option<(char, char)>,
   }
   ```

   It has `new(state, rect)` and the builders `with_tooltip_fn`,
   `with_empty_text`, `with_font_size`, `with_text_color`,
   `with_arrow_color`, `with_bg`, `with_arrow_width`, `with_glow_style`,
   `with_tooltip_style`, `with_wrap` and `with_chevron_icons`. Its reads
   are `shown_text()` (the selected label, else the empty text),
   `tooltip()`, `left_enabled()`, `right_enabled()` and `sub_rects()`
   (left arrow, centre, right arrow, as in `SelectableLabel`). It
   implements `DrawControl`, `HostedControl` and `ReadValue<Option<V>>`.
   It is `#[non_exhaustive]`, so fields added later are additive.

3. **The ends.**
   - With `wrap` (the default): a step past either end goes round to the
     other, and both chevrons are drawn at full strength with two items
     or more.
   - Without `wrap`: a step stops at the end, and that end's chevron is
     drawn at 35 % alpha, as `SelectableLabel` draws it.
   - With fewer than two items: no step moves, and both chevrons are
     dimmed.

4. **Drawing**, as `SelectableLabel` draws:
   - the background (a rounded box when the theme's corner radius is
     above 0);
   - the chevrons;
   - the label centred in the middle rectangle;
   - the glow ring for the active part, or around the whole control when
     it is focused and no part is active.

   With no items, the empty text is drawn in the theme's
   `muted_text_color`, with no ring. With `chevron_icons`, each chevron
   is drawn as that glyph:
   - its size is 0.6 of the arrow rectangle's shorter side;
   - it is centred on its own ink, with `DrawContext::ink_bounds`, as
     `Button`'s icons are.
   When the shaper has no such glyph, or there's no shaper, the line
   chevron is drawn instead, and the fallback is logged once per glyph
   at `warn`.

5. **Input**, as `SelectableLabel`, through `HostedControl`:
   - **Pointer:** a left press or click on a chevron steps and answers
     `StepLeft` or `StepRight`. On the value or the body it answers
     `Activated { part }`. A scroll steps.
   - **Keys:** Left or Up steps left, Right or Down steps right, and
     Enter or Space answers `Activated { part: Value }`.
   - **No items:** it answers nothing.
   - **A step that moves nothing** (at a closed end, or with one item)
     answers `None`.
   - **The selection:** the app reads it with
     `state.selected()`, or `read_value()`.

## 3. Versions

libcontrols 0.14.1 → **0.14.2**: a new module and new exports, nothing
changed. It keeps libmsdf at `97b0f07`. One `VERSIONS.md` entry, tagged
`v0.14.2`. The spec gets an amendment adding a section 6.7, "ChoiceLabel
(`src/choice_label.rs`)", in the same commit.

## 4. Steps

1. **The control.**
   - `src/choice_label.rs` (section 2), its exports, and these tests:
     - `set_items` keeps the selection on its value, or falls back to the
       first item;
     - the chevrons step and wrap;
     - without `wrap` they stop and dim;
     - one item doesn't step;
     - an empty label draws its text muted and ignores taps and keys;
     - the tooltip comes from the value;
     - `version` moves on every change and not on a step that moves
       nothing;
     - chevron icons fall back to lines without a shaper;
     - inside a `Router`, a click on the right chevron reaches the control
       and changes `selected()`.
   - The spec amendment, the `VERSIONS.md` entry and the `v0.14.2` tag.

   **Done when:** `cargo fmt --check`, `cargo clippy --all-targets` and
   `cargo test` pass, and `v0.14.2` is tagged.

2. **The first user.** libvoicexn's voicexn example (that plan's step 5)
   shows a `ChoiceLabel<String>` of every voice Phonon loaded, its items
   set from `TtsEvent::Loaded`, and speaks in the voice selected.

   **Done when:** on the Tab S9+, stepping through the voices with the
   chevrons changes the voice of the next utterance, and the label shows
   each of the 37 voices in turn.

## 5. Open questions

1. **Wrap by default?** Recommended: yes, as the app's control did.
   `with_wrap(false)` gives `SelectableLabel`'s stops.
2. **Rebuild `SelectableLabel` on `ChoiceState`?** Recommended: no.
   Its `&'static` options and public fields are an API apps use, and a
   `ChoiceLabel` covers the run-time case.
3. **The name?** Recommended: `ChoiceLabel` and `ChoiceState`, the names
   the app's control already has, so moving to this is a change of import.

## Amendment — 2026-12-07 21:55 EST: approved with the recommended answers

The owner approved this plan on 2026-12-07 ("yes"). Section 5's open
questions are settled as recommended, which the body already says, so
nothing in it changes: `ChoiceLabel` wraps at the ends by default, with
`with_wrap(false)` for `SelectableLabel`'s stops; `SelectableLabel` stays as
it is; the names are `ChoiceLabel` and `ChoiceState`. The status stays
`Draft` until the commit that implements step 1 sets `In implementation`.

## Amendment — 2026-12-07 21:58 EST: implementation started

Implementation has started with step 1, in the commit that sets `status:
In implementation`. This document is now immutable: it changes only on the
owner's explicit instruction. Departures are recorded in `CHANGES.md`
(21:58 EST).
