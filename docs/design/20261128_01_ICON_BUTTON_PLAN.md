---
title: A container-less button and icons centred on their own ink
date: 2026-11-28
status: Implemented
covers: "Button gains container (ButtonContainer: Filled, the default and today's look, or None: no background or border, with a pressed state layer, as Compose's IconButton). A button's icon parts are centred vertically on their glyph's ink, not on the text's line box. DrawContext gains ink_bounds. Released as 0.14.1 (additive: Button is #[non_exhaustive] since 0.14.0)."
sources:
  - "The owner's request of 2026-11-27 in highbay-nx: the menu icon at the top left without the button, as in Jetpack Compose's TopAppBar."
  - "highbay-nx's 0.12.0 renders: the menu and send icons sit above their circles' centres, because button parts are centred on the line box (LINE_BOX_RATIO) and Material Symbols glyphs sit high in it."
  - "libcontrols at 0a0f032 (0.14.0): src/button.rs (draw: the background, the border, the parts at pen_y from LINE_BOX_RATIO), src/traits.rs (DrawContext: shape_text, text_advance, draw_text)."
related:
  - "docs/design/20261127_02_BUTTON_ICONS_PLAN.md (Implemented): the icons and parts this plan places"
  - "docs/design/20261028_02_LIBCONTROLS_SPEC.md (the living spec; amended when this is implemented)"
  - "highbay-nx docs/design/20261128_01_SCAFFOLD_AND_SCREEN_SUBJECTS_PLAN.md (the user: the TopAppBar's navigation icon)"
depends_on: []
living_sections: []
---

# Icon button

## 1. What it is

A `Button` always paints a container. With no colour set it falls back to a
dark fill, so a bare icon in a top app bar is impossible. Its icons are
also centred on the text's line box, where icon glyphs sit high. This plan
adds a container-less button with a pressed state layer, as Compose's
`IconButton` has, and centres icons on their own ink.

## 2. Decisions

1. **`Button.container: ButtonContainer`**, with
   `with_container(ButtonContainer)` and `set_container`:

   ```rust
   #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
   #[non_exhaustive]
   pub enum ButtonContainer {
       /// The background and border, as now.
       #[default]
       Filled,
       /// No background and no border. Pressed, a state layer: a circle
       /// of the text colour at 12 % alpha, the size of the smaller side
       /// of the rect, at its centre.
       None,
   }
   ```

   With `None`, the focus glow ring and the tooltip are drawn as now.

2. **Icons centred on their ink.**
   - **`DrawContext::ink_bounds(text, font_size) -> Option<Rect>`** gives the
     shaped text's ink box, relative to a pen at (0, 0) where the line box's
     top is. It is `None` without a shaper or an atlas.
   - **Placing an icon part.** The pen's y puts the ink box's vertical
     centre at the rect's centre. The text part keeps the line box, so text
     is placed as before.
   - **`ButtonPart` gains `y`,** the pen's y in screen pixels (additive: the
     struct is `#[non_exhaustive]`).
   - **Fallback.** Without ink bounds, an icon is placed as the text is.

3. **Version.** libcontrols 0.14.1. A field on the non-exhaustive `Button`,
   a new non-exhaustive enum, a method on `DrawContext` and a field on the
   non-exhaustive `ButtonPart` are all additive.
   - A filled button's drawing is unchanged.
   - Its icons move to their ink centre. That is the fix, and it is visible
     only for buttons with icons, which arrived in 0.14.0.

## 3. Steps

**Step 0. Adopt.** Status `In implementation`; a `CHANGES.md` addendum.
**Done when:** the plan is frozen.

**Step 1. Container and ink** (`src/button.rs`, `src/traits.rs`,
`src/lib.rs`). Decisions 1 and 2.
**Done when:** tests, with the bundled Roboto and Material Symbols face
(the dev-dependency feature), show the following:
- a `None` button draws no background or border, and pressed, one circle
  at 12 % alpha;
- a `Filled` button draws as in 0.14.0;
- `ink_bounds` of `U+E5D2` is narrower than its line box and inside it;
- the `menu` icon's ink centre, drawn in a 48 × 48 button, is within 0.5
  pixels of the rect's centre;
- a text part's `y` is as in 0.14.0;
- the gates pass.

**Step 2. Spec and release.** The spec's Button section amended; 0.14.1,
tagged and pushed.
**Done when:** the tag names the release commit.

## Amendment — 2026-11-28 16:39 EST: implementation started

Approved by the owner on 2026-11-28. Implementation has started (step 0).
The document is now immutable; it changes only on the owner's explicit
instruction.

## Amendment — 2026-11-28 16:42 EST: implemented

Every step is done and its **Done when:** holds, with the departures in
`CHANGES.md`. Status: `Implemented`.

| Step | Commits |
| --- | --- |
| 0 | 83d15dd, 3048bd8 |
| 1 | 09441e3 (`tests/icon_button.rs`, ten tests) |
| 2 | the spec amendment and 606e4a6 (tag `v0.14.1`) |
