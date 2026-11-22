---
title: Label wrapping, clipping and measuring
date: 2026-11-21
status: Implemented
covers: "Multi-line Label: word wrapping within the label's width, clipping to the rect with an optional max_lines and an ellipsis on the last visible line, a measure function that returns the laid-out size, and line spacing and per-line alignment on the single-line metrics. New options default to today's single-line drawing. Released as 0.13.0 (a minor bump: Label gains public fields and is not #[non_exhaustive])."
sources:
  - "The owner's brief for this plan and its build (2026-11-21): Label wraps and clips, with a measure function, for the libbglui crate in highbay-nx; wrapping reuses TextArea's wrap_text; defaults unchanged; headless tests of the line count and the measure."
  - "libcontrols at 721cfa3 (0.12.1): src/label.rs (the single-line draw, pad_h 4, LINE_BOX_RATIO centring), src/text_area.rs (wrap_text, LineLayout, the 1.3 line step), src/scrollbar/bookmarks.rs (cut_to_fit, the ellipsis cut), libmsdf's LINE_BOX_RATIO (1.3)."
related:
  - "docs/design/20261028_02_LIBCONTROLS_SPEC.md (the living spec; section 6.1 gains the new options; amended when this is implemented)"
  - "docs/design/20261120_01_COPY_LABEL_PLAN.md (the single-line ellipsis cut this plan's ellipsis matches)"
  - "docs/design/20261025_02_TEXT_AREA_CONTROL_PLAN.md (the wrap_text this plan reuses)"
depends_on: []
living_sections: []
---

# Label wrapping, clipping and measuring

## 1. What it is

`Label` draws one line. Text longer than the label's width runs past its
rect, and a caller that needs two lines has to make them itself. This plan
gives `Label` three things: wrapping inside its width, clipping to its rect
with an optional line limit and an ellipsis, and a `measure` that returns
the size the laid-out text takes, so a caller can size a row before it
draws it. The control stays one node, and nothing changes for a label that
does not ask for the new options.

## 2. Decisions

1. **Options on `Label`, not a new control.** `Label` gains two public
   fields, `wrap: LabelWrap` and `max_lines: Option<usize>`, with builder
   setters `with_wrap` and `with_max_lines`. `Label` is not
   `#[non_exhaustive]`, so a field added to it is a minor bump under
   Rule 5.4 (0.13.0). Code that builds a `Label` with a struct literal
   must add the two fields; `Label::new` callers are unaffected.
2. **`LabelWrap` is an enum, not a `bool`.** `LabelWrap { None, Word }`,
   `#[non_exhaustive]`, default `None`. `Word` is the only wrapping mode
   this plan adds; a later mode (for example breaking inside words for CJK
   text) is then a variant, not a second flag.
3. **The default is today's label.** With `wrap == None` and
   `max_lines == None` (the default), `draw`, `measure` and `shown_lines`
   take the single-line path that exists now: one `draw_text` of the whole
   text, no split at `\n`, no clipping. The new code runs only when `wrap`
   is `Word` or `max_lines` is set.
4. **Lines come from `text_area::wrap_text`.** `Word` calls the existing
   `wrap_text(text, inner_width, measure)` with `DrawContext::text_advance`
   as the measure; that function is already public in `text_area` and is
   not moved. `None` (with `max_lines` set) splits the text at `\n` only
   and does not wrap. Each line has its trailing whitespace trimmed before
   it is measured or drawn, so a wrapped line's space does not shift a
   centred or right-aligned line.
5. **Widths.** `inner_width = max_width - 2 * 4` (the `Label`'s horizontal
   padding of 4 px on each side, as now). An inner width of zero or less
   does not wrap, as `wrap_text` already says. `measure` takes the outer
   width; `draw` uses `rect.w`.
6. **Line spacing is the single-line metric.** The line step is
   `font_size * LINE_BOX_RATIO` (1.3, libmsdf's line box, the same ratio a
   single line is centred on and `TextArea`'s default `line_height`). A
   block of `n` lines is `n * step` high. Each line is placed by its own
   width: Left at `rect.x + 4`, Center centred, Right at
   `rect.x + rect.w - 4 - width`, as the single line is now.
7. **Vertical placement and clipping.** The block is centred vertically in
   the rect, as a single line is. Drawing shows at most
   `max_lines.unwrap_or(all)` lines and at most `floor(rect.h / step)` lines
   (at least one); `measure` has no rect and applies only `max_lines`.
   `max_lines == Some(0)` is treated as `Some(1)`.
8. **Ellipsis.** When lines are dropped, the last visible line is cut so
   that its text, trailing spaces trimmed, plus "…" (U+2026) fits the inner
   width. A visible line wider than the inner width (possible only in
   `None` mode, which does not wrap) is cut the same way. A line that fits
   and is not last is never changed. The cut routine is a new private
   helper in `label.rs` that always appends "…" (`cut_to_fit` appends it
   only when the text does not fit, which is not enough here).
9. **Measure.** `measure(max_width, ctx) -> (width, height)`: `width` is the
   widest drawn line plus 8 px of padding, `height` is `n * step` for the
   `n` lines `shown_lines(max_width, ctx)` returns. Both use the same
   layout as `draw`, so a caller that sizes a rect from `measure` gets the
   lines `draw` shows when the rect is at least that high.
10. **Edge cases.** Empty text is one empty line (`measure` gives
    `(8, step)`). Each `\n` starts a new line, and a trailing `\n` gives an
    empty last line, as `wrap_text` does. A word longer than the inner
    width is split at character boundaries, as `wrap_text` splits any word
    too long for a line. Text with no spaces wraps the same way.
11. **Not in this plan.** Vertical alignment other than centring, a
    line-height setting on `Label`, rich text, a `shown_lines` that is
    clipped to the rect, and a `TextArea`-side change. Each can come in a
    later plan if an app asks.

## 3. Interfaces

```rust
// src/label.rs; lib.rs: pub use label::{Label, LabelState, LabelWrap};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum LabelWrap {
    /// One line, not wrapped (default).
    #[default]
    None,
    /// Wrapped at spaces within the width; a word too long for a line is split.
    Word,
}

pub struct Label {
    // existing fields unchanged, then:
    pub wrap: LabelWrap,            // LabelWrap::None
    pub max_lines: Option<usize>,   // None: no line limit
}
impl Label {
    pub fn with_wrap(self, wrap: LabelWrap) -> Self;
    pub fn with_max_lines(self, max_lines: usize) -> Self;
    /// The lines `draw` would show with an outer width `max_width`,
    /// before clipping to the rect, each trimmed and ellipsized as in 2.8.
    pub fn shown_lines(&self, max_width: f32, ctx: &DrawContext) -> Vec<String>;
    /// `(width, height)` of the laid-out text for an outer width `max_width`.
    pub fn measure(&self, max_width: f32, ctx: &DrawContext) -> (f32, f32);
}
```

## 4. Steps

1. **The layout.** `src/label.rs`: `LabelWrap`, the two fields (default
   in `Label::new`), the setters, one private `layout` used by `draw`,
   `shown_lines` and `measure`, the ellipsis helper, and the multi-line
   draw. The single-line path is left as it is. Exported from `lib.rs`.
   **Done when:** `cargo fmt -p libcontrols -- --check`, `cargo clippy -p
   libcontrols --all-targets` (no new warnings) and `cargo test -p
   libcontrols` pass, and the existing tests are unchanged and pass.
2. **Headless tests,** `tests/label_wrap.rs`, with `DrawContext::default()`
   (no shaper: a glyph is 0.55 em wide, so the widths are exact):
   (a) at inner width 40 px, font 16 (`"aa bb cc"` is 8.8 px a char),
   `shown_lines` wraps at the spaces and each line is no wider than the
   width; (b) `"a\nb"` gives two lines and `"a\n"` gives two lines; (c) a
   word longer than the width is split into lines each within the width;
   (d) `with_max_lines(2)` on a text of five lines gives two lines, the
   second ending in "…", and the same text in two lines gives no "…"; (e)
   `measure` height equals `lines * 1.3 * 16` and its width equals the
   widest line plus 8, for the same width as `shown_lines`; (f) `draw` into
   a rect shorter than the lines does not panic, and its `DrawList` holds
   only the background box, since no glyphs are drawn without an atlas; (g) the default label
   (`Label::new`) gives `shown_lines == [text]`, `measure == (advance + 8,
   1.3 * 16)`, and a `DrawList` equal to the one from an explicit
   `with_wrap(LabelWrap::None)` label; (h) empty text gives one empty line
   and height `step`.
   **Done when:** those tests pass.
3. **Spec, version.** An amendment to the spec (section 6.1 gains the
   options, sections 10 and 11 the new tests); `version` 0.13.0 in
   `Cargo.toml`, the `VERSIONS.md` entry, and tag `v0.13.0` on the release
   commit (Rule 5). The entry marks the struct-literal break as **Breaking**
   and lists the added items.
   **Done when:** `git tag -l v0.13.0` names that commit and the gates of
   step 1 pass on it.
4. **Plan status.** The `Implemented` amendment listing the commits, and
   this plan's README row updated to match.
   **Done when:** the README row's status equals the front-matter status.

## 5. Open questions

None. The owner's brief asked for the API to be chosen here; decisions 1 and
2 choose it, and decision 1's minor bump follows Rule 5.4.

## Amendment — 2026-11-21 21:11 EST: approved; implementation started, the document is now immutable

The owner's brief for this plan and its build is the approval (Rule 2).
Implementation starts with this amendment, on `main` from `6f48f5e`:
`status` is `In implementation`, and the body above is frozen (Rule 1.5).
Scope is every step, 1-4, released as **0.13.0**. Departures, if any, are
recorded in `CHANGES.md`.

## Amendment — 2026-11-21 21:19 EST: implemented (0.13.0)

Every step is done and its **Done when:** holds. The commits, on `main`:

1. The layout (`src/label.rs`, `src/lib.rs`): `7afaed7`. Gates: `cargo fmt -p libcontrols -- --check`, `cargo clippy -p libcontrols --all-targets` with no warnings, `cargo test -p libcontrols` (all suites pass), and the same tests with `--features markdown` (641 passed).
2. Headless tests (`tests/label_wrap.rs`, 9 tests): `3e8f922`.
3. Spec and version: the spec amendment `e7025f1` (sections 6.1, 10, 11); `f8ebf99` sets `version` to 0.13.0 and adds its `VERSIONS.md` entry, tagged `v0.13.0`. The tag is local; nothing is pushed.
4. This amendment and the README row: this commit.

The struct-literal break of `Label` (two new fields) is recorded as **Breaking** in `VERSIONS.md` 0.13.0.
