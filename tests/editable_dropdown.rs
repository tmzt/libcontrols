//! EditableDropdown through the router: the field and its edit
//! (docs/design/20261213_01_EDITABLE_DROPDOWN_PLAN.md, step 2).

use std::sync::{Arc, Mutex};

use libcontrols::{
    ControlAction, ControlTheme, DrawContext, DropdownEdit, EditableDropdown,
    EditableDropdownState, HostedControl, Key, KeyboardEvent, MouseButton, MouseEvent, NodeFlags,
    NodeId, ReadValue, Rect, Router,
};
use libmsdf::drawlist::{DrawList, SdfInstance, SdfKind};
use libmsdf::{FontAtlas, ROBOTO_ASCII_MSYMBOLS, ROBOTO_MSYMBOLS_ATLAS, TextShaper};

// The control is at (10, 10) 240 x 32. With the default 32 px buttons and
// 4 px gap: closed with add, the + is x 218..250 and the field 10..214;
// editing, the check is 218..250, the X 186..218 and the edit 10..182.
const RECT: Rect = Rect::new(10.0, 10.0, 240.0, 32.0);
const BUTTON: [f32; 2] = [234.0, 26.0];
const X_BUTTON: [f32; 2] = [202.0, 26.0];
const FIELD: [f32; 2] = [60.0, 26.0];

fn tap(router: &Router, p: [f32; 2]) -> Option<ControlAction> {
    let button = MouseButton::Left;
    router.deliver_mouse(MouseEvent::Down { pos: p, button });
    router.deliver_mouse(MouseEvent::Up { pos: p, button });
    router
        .deliver_mouse(MouseEvent::Click { pos: p, button })
        .action
}

fn key(router: &Router, k: Key) -> Option<ControlAction> {
    router
        .deliver_keyboard(KeyboardEvent::KeyDown { key: k })
        .action
}

fn type_str(router: &Router, s: &str) {
    for ch in s.chars() {
        router.deliver_keyboard(KeyboardEvent::Char { ch });
    }
}

fn render_with(router: &Router, ctx: &DrawContext) -> DrawList {
    let mut list = DrawList::new();
    router.render(&mut list, ctx);
    list
}

fn render(router: &Router) -> DrawList {
    render_with(router, &DrawContext::default())
}

fn lines(list: &DrawList) -> Vec<&SdfInstance> {
    list.instances
        .iter()
        .filter(|i| matches!(i.kind, SdfKind::Line { .. }))
        .collect()
}

fn face() -> (FontAtlas, TextShaper) {
    (
        FontAtlas::from_bytes(ROBOTO_MSYMBOLS_ATLAS).expect("the bundled atlas parses"),
        TextShaper::new(ROBOTO_ASCII_MSYMBOLS.to_vec()).expect("the bundled face parses"),
    )
}

fn items() -> Vec<(String, u32)> {
    vec![("Home".into(), 1), ("Work".into(), 2), ("Travel".into(), 3)]
}

type Calls = Arc<Mutex<Vec<String>>>;

/// A dropdown whose add callback records its names and answers `answer`.
fn with_add(answer: Result<(), String>) -> (EditableDropdown<u32>, Calls) {
    let calls: Calls = Arc::default();
    let c = calls.clone();
    let dropdown =
        EditableDropdown::new(EditableDropdownState::new(items(), 0), RECT).on_add(move |name| {
            c.lock().unwrap().push(name.to_owned());
            answer.clone()
        });
    (dropdown, calls)
}

/// A router holding `dropdown`, drawn once so hit testing has its layout.
fn setup(dropdown: EditableDropdown<u32>) -> (Router, NodeId, Arc<EditableDropdownState<u32>>) {
    let state = dropdown.state.clone();
    let mut router = Router::new();
    let id = router.add(None, dropdown);
    render(&router);
    (router, id, state)
}

fn part_at(router: &Router, id: NodeId, p: [f32; 2]) -> libcontrols::ControlPart {
    let dropdown = router.get::<EditableDropdown<u32>>(id).unwrap();
    dropdown.hit_test(p).unwrap().0
}

#[test]
fn without_an_add_callback_there_is_no_plus() {
    let (router, id, state) = setup(EditableDropdown::new(
        EditableDropdownState::new(items(), 1),
        RECT,
    ));
    assert_eq!(part_at(&router, id, BUTTON), EditableDropdown::<u32>::FIELD);
    let list = render(&router);
    assert_eq!(lines(&list).len(), 2, "the chevron only");
    assert_eq!(
        tap(&router, BUTTON),
        Some(ControlAction::Activated {
            part: EditableDropdown::<u32>::FIELD
        }),
        "the field's right end opens the list"
    );
    assert!(state.is_open());
    state.close();
    assert_eq!(state.editing(), None);
    assert!(router.flags(id).contains(NodeFlags::FOCUSABLE));
    let dropdown = router.get::<EditableDropdown<u32>>(id).unwrap();
    assert_eq!(dropdown.read_value(), 2);

    let (dropdown, _) = with_add(Ok(()));
    let (router, id, _) = setup(dropdown);
    assert_eq!(part_at(&router, id, BUTTON), EditableDropdown::<u32>::ADD);
    let list = render(&router);
    let segs = lines(&list);
    assert_eq!(segs.len(), 4, "the chevron and the +");
    let accent = ControlTheme::default().accent_color;
    assert_eq!(segs.iter().filter(|l| l.color == accent).count(), 2);
}

#[test]
fn plus_starts_an_add_edit() {
    let (dropdown, calls) = with_add(Ok(()));
    let (router, id, state) = setup(dropdown);
    assert_eq!(
        tap(&router, BUTTON),
        Some(ControlAction::Activated {
            part: EditableDropdown::<u32>::ADD
        })
    );
    assert_eq!(state.editing(), Some(DropdownEdit::Add));
    assert_eq!(state.draft().as_deref(), Some(""));
    assert_eq!(router.focused(), Some(id), "the press focused it");
    assert!(calls.lock().unwrap().is_empty());
    render(&router);
    assert_eq!(
        part_at(&router, id, BUTTON),
        EditableDropdown::<u32>::CONFIRM
    );
    assert_eq!(
        part_at(&router, id, X_BUTTON),
        EditableDropdown::<u32>::CANCEL
    );
    assert_eq!(part_at(&router, id, FIELD), EditableDropdown::<u32>::EDIT);
}

#[test]
fn typed_keys_then_enter_call_add_with_the_trimmed_name() {
    let (dropdown, calls) = with_add(Ok(()));
    let (router, _, state) = setup(dropdown);
    tap(&router, BUTTON);
    let v = state.version();
    type_str(&router, "  Gym ");
    assert!(state.version() > v, "typing moves the version");
    assert_eq!(state.draft().as_deref(), Some("  Gym "));
    key(&router, Key::Enter);
    assert_eq!(*calls.lock().unwrap(), vec!["Gym".to_owned()]);
    assert_eq!(state.editing(), None, "Ok ends the edit");
}

#[test]
fn a_refusal_keeps_the_edit_and_draws_its_note() {
    let (dropdown, calls) = with_add(Err("That name is taken".into()));
    let (router, _, state) = setup(dropdown);
    tap(&router, BUTTON);
    type_str(&router, "Home");
    key(&router, Key::Enter);
    assert_eq!(calls.lock().unwrap().len(), 1);
    assert_eq!(state.editing(), Some(DropdownEdit::Add), "still editing");
    assert_eq!(state.draft().as_deref(), Some("Home"));

    let (atlas, shaper) = face();
    let ctx = DrawContext::new(Some(&atlas), Some(&shaper));
    let muted = ControlTheme::default().muted_text_color;
    let note_glyphs = |list: &DrawList| {
        list.instances
            .iter()
            .filter(|i| !matches!(i.kind, SdfKind::Line { .. }))
            .filter(|i| i.color == muted && i.position[1] >= RECT.bottom())
            .count()
    };
    let list = render_with(&router, &ctx);
    assert!(note_glyphs(&list) > 0, "the note is drawn under the field");

    // A changed draft clears it.
    type_str(&router, "s");
    let list = render_with(&router, &ctx);
    assert_eq!(note_glyphs(&list), 0);
}

#[test]
fn escape_cancels_with_no_callback() {
    let (dropdown, calls) = with_add(Ok(()));
    let (router, _, state) = setup(dropdown);
    tap(&router, BUTTON);
    type_str(&router, "Gym");
    key(&router, Key::Escape);
    assert_eq!(state.editing(), None);
    assert!(calls.lock().unwrap().is_empty());

    // The X cancels too.
    tap(&router, BUTTON);
    render(&router);
    type_str(&router, "Gym");
    tap(&router, X_BUTTON);
    assert_eq!(state.editing(), None);
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn the_empty_drafts_check_takes_no_tap() {
    let (dropdown, calls) = with_add(Ok(()));
    let (router, _, state) = setup(dropdown);
    tap(&router, BUTTON);
    let list = render(&router);
    let placeholder = ControlTheme::default().muted_text_color;
    let segs = lines(&list);
    assert_eq!(segs.len(), 4, "the X and the check");
    assert!(
        segs.iter()
            .filter(|l| l.position[0] >= 218.0)
            .all(|l| l.color == placeholder),
        "the check is in the placeholder colour"
    );
    assert_eq!(tap(&router, BUTTON), None);
    type_str(&router, "   ");
    assert_eq!(tap(&router, BUTTON), None, "blank once trimmed");
    assert_eq!(state.editing(), Some(DropdownEdit::Add));
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn with_no_items_a_tap_does_not_open_the_list() {
    let state = EditableDropdownState::<u32>::new(Vec::new(), 0);
    let (router, id, state) = setup(EditableDropdown::new(state, RECT));
    assert_eq!(tap(&router, FIELD), None);
    assert!(!state.is_open());
    assert_eq!(key(&router, Key::Enter), None);
    assert!(!state.is_open());
    let dropdown = router.get::<EditableDropdown<u32>>(id).unwrap();
    assert_eq!(dropdown.read_value(), 0, "the default with no items");
}
