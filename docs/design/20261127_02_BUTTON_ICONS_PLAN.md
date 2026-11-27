---
title: Icons before and after a button's text, and what a button displays
date: 2026-11-27
status: Implemented
covers: "Button gains before_icon and after_icon (glyphs in the button's face), display (ButtonDisplay: Text, Icon, IconAndText), and parts(), the measured layout of what it draws; the text stays the button's name when only icons are drawn. Button becomes #[non_exhaustive]. Released as 0.14.0 (a minor bump: fields added to an exhaustive public struct)."
sources:
  - "The owner's discussion of 2026-11-27 in highbay-nx: icons before and after a label (not left and right, for right-to-left languages later); a display mode such as Icon or IconAndText; the label kept for accessibility; the icon support in libcontrols, with highbay-nx's libbglui supplying the meaning (names resolved to glyphs, the display rule)."
  - "libcontrols at 63e434a (0.13.1): src/button.rs (Button's fields, new, the builders, shown_text, draw: one text run placed by align with pad_h 6 and centred on LINE_BOX_RATIO)."
related:
  - "docs/design/20261028_02_LIBCONTROLS_SPEC.md (the living spec; the Button section and section 10 gain the new options; amended when this is implemented)"
  - "highbay-nx docs/design/20261127_03_BAYCHAT_ICONS_PLAN.md (the user: Baychat's menu and send icons)"
depends_on: []
living_sections: []
---

# Button icons

## 1. What it is

A `Button` draws one text run. A caller that wants an icon on a button has to
put the icon's character into the text itself and guess the spacing. This
plan gives the button icons before and after its text, measured and spaced by
the button, and a display mode that draws the icons alone while the text
stays the button's name.

## 2. Decisions

1. **The fields**, on `Button` (`src/button.rs`):

   ```rust
   /// A glyph drawn before the text, in reading order: a character of the
   /// button's face (an icon font's codepoint, say).
   pub before_icon: Option<char>,
   /// A glyph drawn after the text, in reading order.
   pub after_icon: Option<char>,
   /// What the button draws. The default is `Text`.
   pub display: ButtonDisplay,
   ```

   - **Builders and setters:** `with_before_icon(char)`,
     `with_after_icon(char)` and `with_display(ButtonDisplay)` build, and
     `set_before_icon(Option<char>)`, `set_after_icon(Option<char>)` and
     `set_display(ButtonDisplay)` change a built button.
   - **`Button::new`** leaves both icons `None` and the display `Text`, so
     every existing button draws as before.

2. **`ButtonDisplay`**, `#[non_exhaustive]`, re-exported at the crate root:

   ```rust
   #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
   #[non_exhaustive]
   pub enum ButtonDisplay {
       /// The text alone; any icons are not drawn.
       #[default]
       Text,
       /// The icons alone; the text is not drawn and stays the button's
       /// name (`text`, `shown_text`, the tooltip).
       Icon,
       /// The before icon, the text, then the after icon.
       IconAndText,
   }
   ```

3. **Layout.** `Button::parts(&self, ctx: &DrawContext) -> Vec<ButtonPart>`
   gives what the button draws, in reading order:

   ```rust
   #[derive(Clone, Copy, Debug, PartialEq)]
   #[non_exhaustive]
   pub struct ButtonPart {
       pub kind: ButtonPartKind, // BeforeIcon, Text, AfterIcon (#[non_exhaustive])
       /// The pen's x, in screen pixels.
       pub x: f32,
       /// Its advance.
       pub width: f32,
   }
   ```

   - **Which parts:** those the display draws, in order. A missing icon and
     an empty `shown_text()` are left out.
   - **Measuring:** each part is measured with `ctx.text_advance` at the
     button's font size. An icon is the one-character string of its glyph.
   - **Spacing:** the parts are `ICON_GAP` apart, a public constant of 8.0
     pixels, so the run's width is their advances plus the gaps.
   - **Placing:** the run is placed by `align`, as the text alone is now:
     `pad_h` (6) in from the left or the right, or centred.
   - **Direction:** the run is laid out left to right. Right-to-left, which
     would reverse the order, is later work.

4. **Drawing.** `draw` draws each part of `parts(ctx)` with `ctx.draw_text`
   at its `x`, at the pen's y and colour the text uses now. The background,
   border, glow ring and tooltip are unchanged.

5. **`Button` becomes `#[non_exhaustive]`.** Its fields stay public, but a
   struct literal outside the crate no longer compiles; `Button::new` and the
   builders are the way to make one. Later fields are then additive.

6. **Version.** libcontrols 0.14.0. Fields are added to an exhaustive public
   struct, and the struct becomes `#[non_exhaustive]`; both are breaking
   under Rule 5.4.

## 3. Steps

**Step 0. Adopt.** Status `In implementation`; a `CHANGES.md` addendum.
**Done when:** the plan is frozen.

**Step 1. The fields, the parts and the drawing** (`src/button.rs`,
`src/lib.rs`). Decisions 1 to 5.
**Done when:** headless tests (the estimated advance, `chars × size × 0.55`,
with no shaper) show the following:
- a new button's parts are its text alone, placed as before;
- `IconAndText` with both icons gives three parts 8 apart, centred as one run
  in the rect;
- `Icon` gives the icons alone, and `text` is unchanged;
- `Text` with icons set gives the text alone;
- an empty text with `IconAndText` gives the icons and no gap for the text;
- `align` `Left` and `Right` place the run `pad_h` in;
- the draw list's text runs start at the parts' `x`;
- the gates pass.

**Step 2. Spec and release.** The spec's Button section and section 10
amended; libcontrols 0.14.0, with its `VERSIONS.md` entry and tag `v0.14.0`.
**Done when:** the tag names the release commit.

## Amendment — 2026-11-27 14:25 EST: implementation started

Approved by the owner on 2026-11-27. Implementation has started (step 0).
The document is now immutable; it changes only on the owner's explicit
instruction.

## Amendment — 2026-11-27 14:27 EST: implemented

Every step is done and its **Done when:** holds. Status: `Implemented`.

One departure: the tests use libmsdf's bundled Roboto and Material Symbols
face, through a dev-dependency feature, so that the drawn runs can be
compared with `draw_text` at each part's `x`. Without an atlas, nothing is
drawn to compare.

| Step | Commits |
| --- | --- |
| 0 | the adoption and its `CHANGES.md` addendum |
| 1 | 53e4a53 (`tests/button_icons.rs`, eight tests) |
| 2 | the spec amendment and 654546a (tag `v0.14.0`) |
