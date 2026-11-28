//! Icon button (docs/design/20261128_01_ICON_BUTTON_PLAN.md, step 1).

use libcontrols::{
    Button, ButtonContainer, ButtonDisplay, ButtonPartKind, DrawContext, DrawControl, Rect,
};
use libmsdf::drawlist::{DrawList, LINE_BOX_RATIO, SdfKind};
use libmsdf::{FontAtlas, ROBOTO_ASCII_MSYMBOLS, ROBOTO_MSYMBOLS_ATLAS, TextShaper};

const MENU: char = '\u{E5D2}';

fn face() -> (FontAtlas, TextShaper) {
    (
        FontAtlas::from_bytes(ROBOTO_MSYMBOLS_ATLAS).expect("the bundled atlas parses"),
        TextShaper::new(ROBOTO_ASCII_MSYMBOLS.to_vec()).expect("the bundled face parses"),
    )
}

fn count(list: &DrawList, f: impl Fn(&SdfKind) -> bool) -> usize {
    list.instances.iter().filter(|i| f(&i.kind)).count()
}

fn is_text(k: &SdfKind) -> bool {
    matches!(k, SdfKind::MsdfText { .. })
}

fn draw(b: &Button, ctx: &DrawContext) -> DrawList {
    let mut list = DrawList::default();
    b.draw(&mut list, ctx);
    list
}

const RECT: Rect = Rect::new(10.0, 20.0, 48.0, 48.0);

fn icon_button() -> Button {
    Button::new("Menu", RECT)
        .with_font_size(24.0)
        .with_before_icon(MENU)
        .with_display(ButtonDisplay::Icon)
}

#[test]
fn container_defaults_to_filled_and_can_be_set() {
    let mut b = Button::new("x", RECT);
    assert_eq!(b.container, ButtonContainer::Filled);
    b.set_container(ButtonContainer::None);
    assert_eq!(b.container, ButtonContainer::None);
    let b = Button::new("x", RECT).with_container(ButtonContainer::None);
    assert_eq!(b.container, ButtonContainer::None);
}

#[test]
fn a_none_button_draws_no_background_or_border() {
    let (atlas, shaper) = face();
    let ctx = DrawContext::new(Some(&atlas), Some(&shaper));
    let b = icon_button().with_container(ButtonContainer::None);
    let list = draw(&b, &ctx);
    assert_eq!(list.instances.len(), 1, "only the icon");
    assert_eq!(count(&list, is_text), 1);
}

#[test]
fn a_pressed_none_button_draws_one_circle_at_twelve_percent() {
    let (atlas, shaper) = face();
    let ctx = DrawContext::new(Some(&atlas), Some(&shaper));
    let color = [0.2, 0.4, 0.6, 1.0];
    let b = icon_button()
        .with_container(ButtonContainer::None)
        .with_text_color(color)
        .with_pressed(true);
    let list = draw(&b, &ctx);
    assert_eq!(list.instances.len(), 2, "the circle and the icon");
    let circles: Vec<_> = list
        .instances
        .iter()
        .filter(|i| matches!(i.kind, SdfKind::Circle))
        .collect();
    assert_eq!(circles.len(), 1);
    let c = circles[0];
    assert_eq!(c.size, [48.0, 48.0]);
    assert_eq!(c.position, [10.0, 20.0]);
    assert_eq!(&c.color[..3], &color[..3]);
    assert!((c.color[3] - 0.12).abs() < 1e-6);
    // The text keeps its colour: the state layer shows the press.
    let text = list.instances.iter().find(|i| is_text(&i.kind)).unwrap();
    assert_eq!(text.color, color);
}

#[test]
fn the_circle_is_the_smaller_side_and_centred() {
    let (atlas, shaper) = face();
    let ctx = DrawContext::new(Some(&atlas), Some(&shaper));
    let b = Button::new("Menu", Rect::new(0.0, 0.0, 100.0, 40.0))
        .with_container(ButtonContainer::None)
        .with_pressed(true);
    let list = draw(&b, &ctx);
    let c = list
        .instances
        .iter()
        .find(|i| matches!(i.kind, SdfKind::Circle))
        .unwrap();
    assert_eq!(c.size, [40.0, 40.0]);
    assert_eq!(c.position, [30.0, 0.0]);
}

#[test]
fn a_filled_button_draws_its_background_and_border_as_before() {
    let (atlas, shaper) = face();
    let ctx = DrawContext::new(Some(&atlas), Some(&shaper));
    let b = icon_button();
    let list = draw(&b, &ctx);
    assert_eq!(list.instances.len(), 3, "background, border, icon");
    assert_eq!(count(&list, |k| matches!(k, SdfKind::RoundedBox { .. })), 1);
    assert_eq!(count(&list, |k| matches!(k, SdfKind::Outline { .. })), 1);
    assert_eq!(count(&list, |k| matches!(k, SdfKind::Circle)), 0);
    // Pressed, it still draws white text over the blue fill and no circle.
    let list = draw(&b.clone().with_pressed(true), &ctx);
    assert_eq!(count(&list, |k| matches!(k, SdfKind::Circle)), 0);
    let text = list.instances.iter().find(|i| is_text(&i.kind)).unwrap();
    assert_eq!(text.color, [1.0, 1.0, 1.0, 1.0]);
}

#[test]
fn ink_bounds_of_menu_is_inside_and_narrower_than_its_line_box() {
    let (atlas, shaper) = face();
    let ctx = DrawContext::new(Some(&atlas), Some(&shaper));
    let size = 24.0;
    let ink = ctx.ink_bounds("\u{E5D2}", size).expect("the icon has ink");
    let advance = ctx.text_advance("\u{E5D2}", size);
    let line_h = size * LINE_BOX_RATIO;
    assert!(ink.w > 0.0 && ink.h > 0.0);
    assert!(ink.h < line_h, "ink {} < line box {}", ink.h, line_h);
    assert!(
        ink.w < advance + 1e-3,
        "ink {} <= advance {}",
        ink.w,
        advance
    );
    assert!(
        ink.y >= 0.0 && ink.y + ink.h <= line_h,
        "inside the line box"
    );
    assert!(ink.x >= -1.0 && ink.x + ink.w <= advance + 1.0);
}

#[test]
fn ink_bounds_is_none_without_a_shaper_or_an_atlas() {
    let (atlas, shaper) = face();
    assert!(DrawContext::default().ink_bounds("a", 20.0).is_none());
    assert!(
        DrawContext::new(Some(&atlas), None)
            .ink_bounds("a", 20.0)
            .is_none()
    );
    assert!(
        DrawContext::new(None, Some(&shaper))
            .ink_bounds("a", 20.0)
            .is_none()
    );
}

#[test]
fn the_menu_icons_ink_centre_is_the_rects_centre() {
    let (atlas, shaper) = face();
    let ctx = DrawContext::new(Some(&atlas), Some(&shaper));
    let b = icon_button();
    let parts = b.parts(&ctx);
    assert_eq!(parts.len(), 1);
    let part = parts[0];
    let ink = ctx.ink_bounds("\u{E5D2}", 24.0).unwrap();
    let cy = part.y + ink.y + ink.h * 0.5;
    let [_, rect_cy] = RECT.center();
    assert!((cy - rect_cy).abs() <= 0.5, "ink centre {cy} vs {rect_cy}");
    // And it is what is drawn.
    let list = draw(&b, &ctx);
    let text = list.instances.iter().find(|i| is_text(&i.kind)).unwrap();
    let mut want = DrawList::default();
    ctx.draw_text(&mut want, "\u{E5D2}", [part.x, part.y], 24.0, [0.0; 4]);
    assert_eq!(text.position, want.instances[0].position);
}

#[test]
fn the_text_part_y_is_the_line_box_centred_as_before() {
    let (atlas, shaper) = face();
    for ctx in [
        DrawContext::default(),
        DrawContext::new(Some(&atlas), Some(&shaper)),
    ] {
        let b = Button::new("Send", RECT)
            .with_font_size(20.0)
            .with_before_icon(MENU)
            .with_display(ButtonDisplay::IconAndText);
        let want = RECT.y + (RECT.h - 20.0 * LINE_BOX_RATIO) * 0.5;
        let parts = b.parts(&ctx);
        let text = parts
            .iter()
            .find(|p| p.kind == ButtonPartKind::Text)
            .unwrap();
        assert_eq!(text.y, want);
    }
}

#[test]
fn without_ink_bounds_an_icon_is_placed_as_the_text_is() {
    let b = icon_button();
    let parts = b.parts(&DrawContext::default());
    assert_eq!(parts[0].y, RECT.y + (RECT.h - 24.0 * LINE_BOX_RATIO) * 0.5);
}
