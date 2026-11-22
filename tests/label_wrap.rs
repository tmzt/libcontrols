//! Label wrapping, line limits and measuring, headless: with no shaper a
//! glyph is 0.55 em wide, so at font size 16 a character is 8.8 px and a
//! line step is 20.8 px (docs/design/20261121_01_LABEL_WRAP_PLAN.md).

use libcontrols::{DrawContext, DrawControl, Label, LabelWrap, Rect};
use libmsdf::drawlist::DrawList;

const FONT: f32 = 16.0;
const STEP: f32 = 16.0 * 1.3;
// An outer width of 48 is an inner width of 40 (4 px padding each side):
// four characters fit, five do not.
const OUTER: f32 = 48.0;
const INNER: f32 = 40.0;

fn ctx() -> DrawContext<'static> {
    DrawContext::default()
}

fn label(text: &str) -> Label {
    Label::new(text, Rect::new(0.0, 0.0, OUTER, 100.0)).with_font_size(FONT)
}

fn advance(text: &str) -> f32 {
    ctx().text_advance(text, FONT)
}

#[test]
fn word_wrap_breaks_at_spaces_within_the_width() {
    let lines = label("aa bb cc")
        .with_wrap(LabelWrap::Word)
        .shown_lines(OUTER, &ctx());
    assert_eq!(lines, ["aa", "bb", "cc"]);
    for line in &lines {
        assert!(advance(line) <= INNER, "{line:?} is wider than the width");
    }
}

#[test]
fn explicit_newlines_start_lines() {
    let c = ctx();
    let word = label("a\nb").with_wrap(LabelWrap::Word);
    assert_eq!(word.shown_lines(200.0, &c), ["a", "b"]);
    // A trailing newline gives an empty last line, as wrap_text does.
    let trailing = label("a\n").with_wrap(LabelWrap::Word);
    assert_eq!(trailing.shown_lines(200.0, &c), ["a", ""]);
    // With no wrap, a limit still splits at newlines only.
    let unwrapped = label("a\nb\nc").with_max_lines(5);
    assert_eq!(unwrapped.shown_lines(200.0, &c), ["a", "b", "c"]);
}

#[test]
fn a_word_longer_than_the_width_is_split_within_it() {
    let text = "abcdefghijklmnop";
    let lines = label(text)
        .with_wrap(LabelWrap::Word)
        .shown_lines(OUTER, &ctx());
    assert_eq!(lines.concat(), text, "no character is lost");
    assert!(lines.len() > 1);
    for line in &lines {
        assert!(advance(line) <= INNER, "{line:?} is wider than the width");
    }
}

#[test]
fn max_lines_cuts_with_an_ellipsis_on_the_last_line() {
    let c = ctx();
    let cut = label("aa bb cc dd ee")
        .with_wrap(LabelWrap::Word)
        .with_max_lines(2);
    assert_eq!(cut.shown_lines(OUTER, &c), ["aa", "bb…"]);

    // Text that fits in the limit gets no ellipsis.
    let fits = label("aa bb").with_wrap(LabelWrap::Word).with_max_lines(2);
    assert_eq!(fits.shown_lines(OUTER, &c), ["aa", "bb"]);

    // Zero shows one line.
    let zero = label("aa bb").with_wrap(LabelWrap::Word).with_max_lines(0);
    assert_eq!(zero.shown_lines(OUTER, &c), ["aa…"]);
}

#[test]
fn an_unwrapped_line_too_wide_is_cut_with_an_ellipsis() {
    // Six characters are 52.8 px; "aaa…" is 35.2 px, the longest that fits.
    let c = ctx();
    let cut = label("aaaaaa").with_max_lines(1);
    assert_eq!(cut.shown_lines(OUTER, &c), ["aaa…"]);
}

#[test]
fn measure_matches_the_lines_it_lays_out() {
    let c = ctx();
    let l = label("aa bb cc").with_wrap(LabelWrap::Word);
    let lines = l.shown_lines(OUTER, &c);
    let (w, h) = l.measure(OUTER, &c);

    assert!(
        (h - lines.len() as f32 * STEP).abs() < 1e-3,
        "height is one step per line"
    );
    assert_eq!((h / STEP).round() as usize, 3);
    let widest = lines.iter().map(|s| advance(s)).fold(0.0f32, f32::max);
    assert!(
        (w - (widest + 8.0)).abs() < 1e-3,
        "width is the widest line plus padding"
    );
    assert!(w <= OUTER, "the measured width fits the width it was given");

    // The same with a line limit: the measure counts the lines drawn.
    let cut = label("aa bb cc dd ee")
        .with_wrap(LabelWrap::Word)
        .with_max_lines(2);
    let (_, h) = cut.measure(OUTER, &c);
    assert!((h - 2.0 * STEP).abs() < 1e-3);
    assert_eq!(cut.shown_lines(OUTER, &c).len(), 2);
}

#[test]
fn a_short_rect_draws_no_more_lines_than_it_has_room_for() {
    // 30 px high holds one 20.8 px line step: the one line is cut.
    let mut list = DrawList::new();
    let short = Label::new("aa bb cc", Rect::new(0.0, 0.0, OUTER, 30.0))
        .with_font_size(FONT)
        .with_wrap(LabelWrap::Word)
        .with_bg([0.0, 0.0, 0.0, 1.0]);
    short.draw(&mut list, &ctx());
    // Only the background box is drawn: no atlas, so no glyphs.
    assert_eq!(list.instances.len(), 1);

    let mut bare = DrawList::new();
    Label::new("aa bb cc", Rect::new(0.0, 0.0, OUTER, 30.0))
        .with_font_size(FONT)
        .with_wrap(LabelWrap::Word)
        .draw(&mut bare, &ctx());
    assert!(bare.instances.is_empty());
}

#[test]
fn the_default_label_is_one_unwrapped_line() {
    let c = ctx();
    let plain = label("aa bb cc");
    assert_eq!(plain.wrap, LabelWrap::None);
    assert_eq!(plain.max_lines, None);
    assert_eq!(plain.shown_lines(OUTER, &c), ["aa bb cc"]);
    let (w, h) = plain.measure(OUTER, &c);
    assert!((w - (advance("aa bb cc") + 8.0)).abs() < 1e-3);
    assert!((h - STEP).abs() < 1e-3);

    // Drawing matches an explicit LabelWrap::None, with or without a background.
    let mut a = DrawList::new();
    let mut b = DrawList::new();
    label("aa bb cc")
        .with_bg([1.0, 1.0, 1.0, 1.0])
        .draw(&mut a, &c);
    label("aa bb cc")
        .with_wrap(LabelWrap::None)
        .with_bg([1.0, 1.0, 1.0, 1.0])
        .draw(&mut b, &c);
    assert_eq!(a.instances.len(), b.instances.len());
}

#[test]
fn empty_text_is_one_empty_line() {
    let c = ctx();
    let l = label("").with_wrap(LabelWrap::Word);
    assert_eq!(l.shown_lines(OUTER, &c), [""]);
    let (w, h) = l.measure(OUTER, &c);
    assert!((w - 8.0).abs() < 1e-3);
    assert!((h - STEP).abs() < 1e-3);
}
