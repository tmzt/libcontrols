//! Button icons (docs/design/20261127_02_BUTTON_ICONS_PLAN.md, step 1).

use libcontrols::{
    Button, ButtonDisplay, ButtonPart, ButtonPartKind, DrawContext, DrawControl, ICON_GAP, Rect,
    TextAlign,
};
use libmsdf::drawlist::{DrawList, LINE_BOX_RATIO, SdfKind};
use libmsdf::{FontAtlas, ROBOTO_ASCII_MSYMBOLS, ROBOTO_MSYMBOLS_ATLAS, TextShaper};

/// Material Symbols `menu` and `send`.
const MENU: char = '\u{E5D2}';
const SEND: char = '\u{E163}';

const RECT: Rect = Rect::new(10.0, 20.0, 300.0, 60.0);
const SIZE: f32 = 20.0;
/// The estimated advance with no shaper: `chars * size * 0.55`.
const CHAR: f32 = SIZE * 0.55;

fn button(text: &str) -> Button {
    Button::new(text, RECT).with_font_size(SIZE)
}

fn kinds(parts: &[ButtonPart]) -> Vec<ButtonPartKind> {
    parts.iter().map(|p| p.kind).collect()
}

#[test]
fn a_new_button_draws_its_text_alone_placed_as_before() {
    let b = button("Send");
    assert_eq!(b.display, ButtonDisplay::Text);
    assert_eq!((b.before_icon, b.after_icon), (None, None));
    let parts = b.parts(&DrawContext::default());
    assert_eq!(kinds(&parts), [ButtonPartKind::Text]);
    let w = 4.0 * CHAR;
    assert_eq!(parts[0].width, w);
    assert_eq!(parts[0].x, RECT.x + (RECT.w - w) * 0.5);
}

#[test]
fn icon_and_text_with_both_icons_is_one_centred_run_with_gaps() {
    let b = button("Send")
        .with_before_icon(MENU)
        .with_after_icon(SEND)
        .with_display(ButtonDisplay::IconAndText);
    let parts = b.parts(&DrawContext::default());
    assert_eq!(
        kinds(&parts),
        [
            ButtonPartKind::BeforeIcon,
            ButtonPartKind::Text,
            ButtonPartKind::AfterIcon
        ]
    );
    let run = CHAR + 4.0 * CHAR + CHAR + 2.0 * ICON_GAP;
    let start = RECT.x + (RECT.w - run) * 0.5;
    assert_eq!(parts[0].x, start);
    assert_eq!(parts[1].x, start + CHAR + ICON_GAP);
    assert_eq!(parts[2].x, start + 5.0 * CHAR + 2.0 * ICON_GAP);
    assert_eq!(ICON_GAP, 8.0);
}

#[test]
fn icon_draws_the_icons_alone_and_keeps_the_text() {
    let b = button("Send")
        .with_before_icon(SEND)
        .with_display(ButtonDisplay::Icon);
    let parts = b.parts(&DrawContext::default());
    assert_eq!(kinds(&parts), [ButtonPartKind::BeforeIcon]);
    assert_eq!(parts[0].x, RECT.x + (RECT.w - CHAR) * 0.5);
    assert_eq!(b.text, "Send");
    assert_eq!(b.shown_text(), "Send");
    let both = b.clone().with_after_icon(MENU);
    assert_eq!(
        kinds(&both.parts(&DrawContext::default())),
        [ButtonPartKind::BeforeIcon, ButtonPartKind::AfterIcon]
    );
}

#[test]
fn text_with_icons_set_draws_the_text_alone() {
    let b = button("Send")
        .with_before_icon(SEND)
        .with_after_icon(MENU)
        .with_display(ButtonDisplay::Text);
    assert_eq!(
        kinds(&b.parts(&DrawContext::default())),
        [ButtonPartKind::Text]
    );
}

#[test]
fn an_empty_text_leaves_no_gap_for_it() {
    let b = button("")
        .with_before_icon(MENU)
        .with_after_icon(SEND)
        .with_display(ButtonDisplay::IconAndText);
    let parts = b.parts(&DrawContext::default());
    assert_eq!(
        kinds(&parts),
        [ButtonPartKind::BeforeIcon, ButtonPartKind::AfterIcon]
    );
    assert_eq!(parts[1].x - parts[0].x, CHAR + ICON_GAP);
}

#[test]
fn left_and_right_place_the_run_pad_h_in() {
    let mut b = button("Send")
        .with_before_icon(SEND)
        .with_display(ButtonDisplay::IconAndText)
        .with_align(TextAlign::Left);
    let parts = b.parts(&DrawContext::default());
    assert_eq!(parts[0].x, RECT.x + 6.0);
    b.align = TextAlign::Right;
    let parts = b.parts(&DrawContext::default());
    let last = parts.last().unwrap();
    assert_eq!(last.x + last.width, RECT.right() - 6.0);
}

#[test]
fn the_setters_change_a_built_button() {
    let mut b = button("Send");
    b.set_before_icon(Some(SEND));
    b.set_after_icon(Some(MENU));
    b.set_display(ButtonDisplay::Icon);
    assert_eq!(
        (b.before_icon, b.after_icon, b.display),
        (Some(SEND), Some(MENU), ButtonDisplay::Icon)
    );
    b.set_before_icon(None);
    assert_eq!(b.before_icon, None);
}

#[test]
fn the_drawn_runs_start_at_the_parts_x() {
    let atlas = FontAtlas::from_bytes(ROBOTO_MSYMBOLS_ATLAS).expect("the bundled atlas parses");
    let shaper = TextShaper::new(ROBOTO_ASCII_MSYMBOLS.to_vec()).expect("the bundled face parses");
    let ctx = DrawContext::new(Some(&atlas), Some(&shaper));
    let b = button("Send")
        .with_before_icon(SEND)
        .with_after_icon(MENU)
        .with_display(ButtonDisplay::IconAndText)
        .with_border([0.0; 4], 0.0);
    let parts = b.parts(&ctx);
    assert_eq!(parts.len(), 3);
    // Shaped, an icon is wider than the estimate for one character.
    assert!(parts[0].width > 0.0 && parts[2].width > 0.0);
    let mut list = DrawList::default();
    b.draw(&mut list, &ctx);
    let texts = |l: &DrawList| -> Vec<[f32; 2]> {
        l.instances
            .iter()
            .filter(|i| matches!(i.kind, SdfKind::MsdfText { .. }))
            .map(|i| i.position)
            .collect()
    };
    // By hand: each part drawn at its x and y.
    let mut want = DrawList::default();
    let text_y = RECT.y + (RECT.h - SIZE * LINE_BOX_RATIO) * 0.5;
    assert_eq!(parts[1].y, text_y, "the text keeps the line box");
    let color = ctx.text_color(None);
    for (part, s) in parts
        .iter()
        .zip([SEND.to_string(), "Send".to_string(), MENU.to_string()])
    {
        ctx.draw_text(&mut want, &s, [part.x, part.y], SIZE, color);
    }
    let (got, want) = (texts(&list), texts(&want));
    assert!(!want.is_empty());
    assert_eq!(got, want);
}
