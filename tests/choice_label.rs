//! The choice label (docs/design/20261207_01_CHOICE_LABEL_PLAN.md, step 1).

use libcontrols::{
    ChoiceLabel, ChoiceState, ControlAction, ControlPart, DrawContext, DrawControl, EventContext,
    HostedControl, Key, KeyboardEvent, MouseButton, MouseEvent, ReadValue, Rect, Router,
};
use libmsdf::drawlist::{DrawList, SdfKind};
use libmsdf::{FontAtlas, ROBOTO_ASCII_MSYMBOLS, ROBOTO_MSYMBOLS_ATLAS, TextShaper};

const RECT: Rect = Rect::new(0.0, 0.0, 200.0, 40.0);
const LEFT: [f32; 2] = [5.0, 20.0];
const RIGHT: [f32; 2] = [195.0, 20.0];
const CHEVRON_LEFT: char = '\u{E5CB}';
const CHEVRON_RIGHT: char = '\u{E5CC}';

fn items(tags: &[&str]) -> Vec<(String, String)> {
    tags.iter()
        .map(|t| (t.to_uppercase(), (*t).to_string()))
        .collect()
}

fn click(pos: [f32; 2]) -> MouseEvent {
    MouseEvent::Click {
        pos,
        button: MouseButton::Left,
    }
}

/// Deliver `event` to `label` directly, as the router would, for the part
/// at its position.
fn press(label: &ChoiceLabel<String>, event: MouseEvent) -> Option<ControlAction> {
    let (part, _) = label.hit_test(event.pos()).expect("inside the label");
    label.handle_mouse(&event, &EventContext::new(part))
}

fn selected(state: &ChoiceState<String>) -> Option<String> {
    state.selected().map(|(_, v)| v)
}

fn count(list: &DrawList, f: impl Fn(&SdfKind) -> bool) -> usize {
    list.instances.iter().filter(|i| f(&i.kind)).count()
}

fn is_line(k: &SdfKind) -> bool {
    matches!(k, SdfKind::Line { .. })
}

fn is_text(k: &SdfKind) -> bool {
    matches!(k, SdfKind::MsdfText { .. })
}

#[test]
fn set_items_keeps_the_selection_on_its_value_or_falls_back_to_the_first() {
    let state = ChoiceState::new(items(&["a", "b", "c"]), 1);
    assert_eq!(selected(&state).as_deref(), Some("b"));
    state.set_items(items(&["c", "b"]));
    assert_eq!(selected(&state).as_deref(), Some("b"));
    assert_eq!(state.selected_index(), 1);
    state.set_items(items(&["x", "y"]));
    assert_eq!(selected(&state).as_deref(), Some("x"));
    assert!(state.select_value(&"y".to_string()));
    assert!(!state.select_value(&"z".to_string()));
    assert_eq!(selected(&state).as_deref(), Some("y"));
    let clamped = ChoiceState::new(items(&["a"]), 9);
    assert_eq!(clamped.selected_index(), 0);
}

#[test]
fn the_chevrons_step_and_wrap() {
    let state = ChoiceState::new(items(&["a", "b", "c"]), 0);
    let label = ChoiceLabel::new(state.clone(), RECT);
    assert!(label.wrap, "wrapping is the default");
    assert!(label.left_enabled() && label.right_enabled());
    assert_eq!(press(&label, click(LEFT)), Some(ControlAction::StepLeft));
    assert_eq!(
        selected(&state).as_deref(),
        Some("c"),
        "left of the first is the last"
    );
    assert_eq!(press(&label, click(RIGHT)), Some(ControlAction::StepRight));
    assert_eq!(
        selected(&state).as_deref(),
        Some("a"),
        "right of the last is the first"
    );
    assert_eq!(label.shown_text(), "A");
    assert_eq!(label.read_value().as_deref(), Some("a"));
    let scroll = MouseEvent::Scroll {
        pos: [100.0, 20.0],
        delta: [0.0, -1.0],
    };
    assert_eq!(press(&label, scroll), Some(ControlAction::StepRight));
    assert_eq!(selected(&state).as_deref(), Some("b"));
    let keys =
        |key| label.handle_keyboard(&KeyboardEvent::KeyDown { key }, &EventContext::default());
    assert_eq!(keys(Key::Right), Some(ControlAction::StepRight));
    assert_eq!(keys(Key::Up), Some(ControlAction::StepLeft));
    assert_eq!(
        keys(Key::Enter),
        Some(ControlAction::Activated {
            part: ControlPart::Value
        })
    );
    assert_eq!(
        press(&label, click([100.0, 20.0])),
        Some(ControlAction::Activated {
            part: ControlPart::Value
        })
    );
}

#[test]
fn without_wrap_the_chevrons_stop_and_dim() {
    let state = ChoiceState::new(items(&["a", "b"]), 0);
    let label = ChoiceLabel::new(state.clone(), RECT).with_wrap(false);
    assert!(!label.left_enabled() && label.right_enabled());
    assert_eq!(
        press(&label, click(LEFT)),
        None,
        "a closed end does not step"
    );
    assert_eq!(selected(&state).as_deref(), Some("a"));
    assert_eq!(press(&label, click(RIGHT)), Some(ControlAction::StepRight));
    assert_eq!(press(&label, click(RIGHT)), None);
    assert_eq!(selected(&state).as_deref(), Some("b"));

    let mut list = DrawList::default();
    label.draw(&mut list, &DrawContext::default());
    let alphas: Vec<f32> = list
        .instances
        .iter()
        .filter(|i| is_line(&i.kind))
        .map(|i| i.color[3])
        .collect();
    let full = DrawContext::default().theme.arrow_color[3];
    assert_eq!(alphas.len(), 4, "two lines per chevron");
    assert_eq!(&alphas[..2], &[full, full], "the left chevron can step");
    assert!(
        alphas[2..].iter().all(|a| (a - full * 0.35).abs() < 1e-6),
        "{alphas:?}"
    );
}

#[test]
fn one_item_does_not_step() {
    let state = ChoiceState::new(items(&["only"]), 0);
    let label = ChoiceLabel::new(state.clone(), RECT);
    let before = state.version();
    assert!(!label.left_enabled() && !label.right_enabled());
    assert_eq!(press(&label, click(LEFT)), None);
    assert_eq!(press(&label, click(RIGHT)), None);
    assert_eq!(state.version(), before);
    assert_eq!(selected(&state).as_deref(), Some("only"));
}

#[test]
fn an_empty_label_draws_its_text_muted_and_ignores_input() {
    let state = ChoiceState::<String>::new(Vec::new(), 0);
    let label = ChoiceLabel::new(state.clone(), RECT).with_empty_text("No voices yet");
    assert_eq!(label.shown_text(), "No voices yet");
    assert_eq!(label.read_value(), None);
    assert_eq!(press(&label, click(RIGHT)), None);
    assert_eq!(press(&label, click([100.0, 20.0])), None);
    let key = KeyboardEvent::KeyDown { key: Key::Enter };
    assert_eq!(label.handle_keyboard(&key, &EventContext::default()), None);

    let (atlas, shaper) = face();
    let ctx = DrawContext::new(Some(&atlas), Some(&shaper));
    let mut list = DrawList::default();
    label.draw(&mut list, &ctx);
    let muted = ctx.theme.muted_text_color;
    let text: Vec<_> = list.instances.iter().filter(|i| is_text(&i.kind)).collect();
    assert!(!text.is_empty());
    assert!(
        text.iter().all(|i| i.color == muted),
        "the empty text is muted"
    );
}

#[test]
fn the_tooltip_comes_from_the_value() {
    let state = ChoiceState::new(items(&["en-gb", "en-us"]), 0);
    let label = ChoiceLabel::new(state.clone(), RECT)
        .with_tooltip_fn(|v: &String| v.ends_with("gb").then(|| "British".to_string()));
    assert_eq!(label.tooltip().as_deref(), Some("British"));
    state.step(1, true);
    assert_eq!(label.tooltip(), None);
}

#[test]
fn the_version_moves_on_every_change_and_not_on_a_step_that_moves_nothing() {
    let state = ChoiceState::new(items(&["a", "b"]), 0);
    let v0 = state.version();
    assert!(state.step(1, true));
    let v1 = state.version();
    assert!(v1 > v0);
    assert!(!state.step(1, false), "a closed end");
    assert!(!state.step(0, true));
    assert_eq!(state.version(), v1);
    assert!(state.select_value(&"b".to_string()), "already selected");
    assert_eq!(
        state.version(),
        v1,
        "selecting the selected value is no change"
    );
    state.set_items(items(&["a", "b"]));
    assert!(state.version() > v1, "new items always count");
}

fn face() -> (FontAtlas, TextShaper) {
    (
        FontAtlas::from_bytes(ROBOTO_MSYMBOLS_ATLAS).expect("the bundled atlas parses"),
        TextShaper::new(ROBOTO_ASCII_MSYMBOLS.to_vec()).expect("the bundled face parses"),
    )
}

#[test]
fn chevron_icons_draw_as_glyphs_and_fall_back_to_lines() {
    let state = ChoiceState::new(items(&["a", "b"]), 0);
    let label = ChoiceLabel::new(state, RECT).with_chevron_icons(CHEVRON_LEFT, CHEVRON_RIGHT);

    // No shaper: line chevrons.
    let mut list = DrawList::default();
    label.draw(&mut list, &DrawContext::default());
    assert_eq!(count(&list, is_line), 4);

    // The bundled face has both: two glyphs and no lines, each centred on
    // its ink in its arrow rectangle.
    let (atlas, shaper) = face();
    let ctx = DrawContext::new(Some(&atlas), Some(&shaper));
    let mut list = DrawList::default();
    label.draw(&mut list, &ctx);
    assert_eq!(count(&list, is_line), 0);
    let (left, _, right) = label.sub_rects();
    for (c, rect) in [(CHEVRON_LEFT, left), (CHEVRON_RIGHT, right)] {
        let em = rect.w.min(rect.h) * 0.6;
        let ink = ctx
            .ink_bounds(c.encode_utf8(&mut [0; 4]), em)
            .expect("the glyph has ink");
        assert!(ink.w > 0.0 && ink.h > 0.0);
    }

    // A glyph the face lacks: lines for that chevron only.
    let missing = ChoiceLabel::new(ChoiceState::new(items(&["a", "b"]), 0), RECT)
        .with_chevron_icons('\u{10FFFD}', CHEVRON_RIGHT);
    let mut list = DrawList::default();
    missing.draw(&mut list, &ctx);
    assert_eq!(
        count(&list, is_line),
        2,
        "the left chevron falls back to lines"
    );
}

#[test]
fn in_a_router_a_click_on_the_right_chevron_changes_the_selection() {
    let state = ChoiceState::new(items(&["a", "b", "c"]), 0);
    let mut router = Router::new();
    let id = router.add(None, ChoiceLabel::new(state.clone(), RECT));
    router.deliver_mouse(MouseEvent::Down {
        pos: RIGHT,
        button: MouseButton::Left,
    });
    router.deliver_mouse(MouseEvent::Up {
        pos: RIGHT,
        button: MouseButton::Left,
    });
    // It steps on the Click, as a Button activates: one tap, one step.
    assert_eq!(selected(&state).as_deref(), Some("a"));
    router.deliver_mouse(MouseEvent::Click {
        pos: RIGHT,
        button: MouseButton::Left,
    });
    assert_eq!(selected(&state).as_deref(), Some("b"));
    let label = router.get::<ChoiceLabel<String>>(id).expect("the node");
    assert_eq!(label.shown_text(), "B");
}
