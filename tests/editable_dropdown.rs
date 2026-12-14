//! EditableDropdown through the router: the field and its edit
//! (docs/design/20261213_01_EDITABLE_DROPDOWN_PLAN.md, step 2), and its
//! list as a layer of the modal stack (step 3).

use std::sync::{Arc, Mutex};

use libcontrols::{
    ControlAction, ControlPart, ControlTheme, DrawContext, DropdownEdit, EditableDropdown,
    EditableDropdownList, EditableDropdownState, HostedControl, Key, KeyboardEvent, ModalDialog,
    ModalStack, ModalState, ModalTransition, MouseButton, MouseEvent, NodeFlags, NodeId,
    PopupMenuTheme, ReadValue, Rect, Router, Symbol,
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

fn part_at(router: &Router, id: NodeId, p: [f32; 2]) -> ControlPart {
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

// Step 3: the list, opened from a dropdown inside a ModalDialog's content
// (as Felt's settings drawer holds it), as a layer above the dialog.
//
// The viewport is 400 x 600. The dialog is 320 x 300, centred: its frame
// is x 40..360, y 150..450, its content inset 16 px. The dropdown is at
// (56, 180) 288 x 32, with no add callback, so the field is all of it.
// With the default popup theme the list opens 4 px below it, 288 wide,
// 6 px padding: rows at x 62..338, y 222..262, 262..302, 302..342. A row
// is a 40 px mark column, the label, then the pencil (258..298) and the X
// (298..338) when both are on; the pencil alone sits at 298..338.
const VIEWPORT: Rect = Rect::new(0.0, 0.0, 400.0, 600.0);
const DD_RECT: Rect = Rect::new(56.0, 180.0, 288.0, 32.0);
const DD_FIELD: [f32; 2] = [100.0, 196.0];
const LIST: &str = "profiles/list";
const DIALOG: &str = "settings";

fn row_y(i: usize) -> f32 {
    242.0 + 40.0 * i as f32
}

fn label_at(i: usize) -> [f32; 2] {
    [180.0, row_y(i)]
}

fn pencil_at(i: usize) -> [f32; 2] {
    [278.0, row_y(i)]
}

fn x_at(i: usize) -> [f32; 2] {
    [318.0, row_y(i)]
}

struct InDialog {
    router: Router,
    modal: Arc<ModalState>,
    stack: NodeId,
    state: Arc<EditableDropdownState<u32>>,
    calls: Calls,
}

/// The dropdown over `items` in a dialog, its list attached to the outer
/// router. `full` turns on select, rename and remove; otherwise select only.
fn in_dialog(items: Vec<(String, u32)>, full: bool) -> InDialog {
    let mut router = Router::new();
    let modal = Arc::new(ModalState::new());
    let stack = ModalStack::install(&mut router, modal.clone(), VIEWPORT).unwrap();
    let state = EditableDropdownState::new(items, 0);
    let calls: Calls = Arc::default();
    let (c1, c2, c3) = (calls.clone(), calls.clone(), calls.clone());
    let weak = Arc::downgrade(&state);
    let mut dropdown = EditableDropdown::new(state.clone(), DD_RECT)
        .on_select(move |v| c1.lock().unwrap().push(format!("select {v}")));
    if full {
        dropdown = dropdown
            .on_rename(move |v, name| {
                c2.lock().unwrap().push(format!("rename {v} {name}"));
                Ok(())
            })
            .on_remove(move |v| {
                let open = weak.upgrade().unwrap().is_open();
                c3.lock().unwrap().push(format!("remove {v} open={open}"));
            });
    }
    let mut dialog = ModalDialog::centered(VIEWPORT, [320.0, 300.0], 16.0);
    dialog.content_mut().add(None, dropdown);
    router
        .attach_editable_dropdown(LIST, state.clone(), VIEWPORT)
        .unwrap();
    router
        .push_modal_with(DIALOG, dialog, ModalTransition::Instant)
        .unwrap();
    render(&router);
    InDialog {
        router,
        modal,
        stack,
        state,
        calls,
    }
}

impl InDialog {
    /// Tap the field and draw, so the list is laid out.
    fn open(&self) {
        assert_eq!(
            tap(&self.router, DD_FIELD),
            Some(ControlAction::Activated {
                part: EditableDropdown::<u32>::FIELD
            }),
            "the dialog passes its content's action on"
        );
        render(&self.router);
    }

    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }

    fn list_hit(&self, p: [f32; 2]) -> Option<ControlPart> {
        let stack = self.router.get::<ModalStack>(self.stack).unwrap();
        let list = stack.modal::<EditableDropdownList<u32>>(LIST)?;
        list.hit_test(p).map(|(part, _)| part)
    }
}

#[test]
fn a_tap_on_the_field_opens_the_list_above_the_dialog() {
    let f = in_dialog(items(), true);
    f.open();
    assert!(f.state.is_open());
    assert_eq!(f.modal.depth(), 2);
    assert_eq!(
        f.modal.top(),
        Some(Symbol::intern(LIST)),
        "above the dialog"
    );
    assert!(f.modal.contains(DIALOG));

    let list = render(&f.router);
    let bg = PopupMenuTheme::default().bg;
    let frame = list
        .instances
        .iter()
        .position(|i| i.color == bg && i.position == [56.0, 216.0])
        .expect("the list's frame, below the field");
    assert_eq!(list.instances[frame].size, [288.0, 132.0]);
    let dialog_bg = ControlTheme::default().bg_color;
    let dialog = list
        .instances
        .iter()
        .position(|i| i.color == dialog_bg && i.position == [40.0, 150.0])
        .expect("the dialog's frame");
    assert!(dialog < frame, "the list is drawn over the dialog");
    assert_eq!(f.list_hit(label_at(1)), Some(ControlPart::Custom(4)));
    assert_eq!(f.list_hit(pencil_at(1)), Some(ControlPart::Custom(5)));
    assert_eq!(f.list_hit(x_at(1)), Some(ControlPart::Custom(6)));
}

#[test]
fn a_tap_on_the_second_row_selects_it_and_calls_select() {
    let f = in_dialog(items(), true);
    f.open();
    let v = f.state.version();
    let action = tap(&f.router, label_at(1));
    assert_eq!(
        action,
        Some(ControlAction::Activated {
            part: ControlPart::Custom(4)
        })
    );
    assert_eq!(f.calls(), vec!["select 2".to_owned()]);
    assert_eq!(f.state.selected(), Some(("Work".into(), 2)));
    assert!(!f.state.is_open());
    assert!(f.state.version() > v);
    render(&f.router);
    assert_eq!(f.modal.top(), Some(Symbol::intern(DIALOG)));
    assert_eq!(f.modal.depth(), 1);

    // The mark selects too.
    f.open();
    tap(&f.router, [80.0, row_y(2)]);
    assert_eq!(f.calls(), vec!["select 3".to_owned()]);
}

#[test]
fn a_pencil_starts_a_rename_edit_with_that_rows_label() {
    let f = in_dialog(items(), true);
    f.open();
    tap(&f.router, pencil_at(2));
    assert!(!f.state.is_open(), "the list closed");
    assert_eq!(f.state.editing(), Some(DropdownEdit::Rename(3)));
    assert_eq!(f.state.draft().as_deref(), Some("Travel"));
    assert!(f.calls().is_empty());
    render(&f.router);

    // The dropdown kept the focus from the tap that opened the list, so
    // keys reach it through the dialog.
    type_str(&f.router, "s");
    key(&f.router, Key::Enter);
    assert_eq!(f.calls(), vec!["rename 3 Travels".to_owned()]);
    assert_eq!(f.state.editing(), None);
    assert!(f.modal.contains(DIALOG), "the dialog stays");
}

#[test]
fn an_x_closes_the_list_and_calls_remove_with_that_rows_value() {
    let f = in_dialog(items(), true);
    f.open();
    tap(&f.router, x_at(0));
    assert_eq!(f.calls(), vec!["remove 1 open=false".to_owned()]);
    assert!(!f.state.is_open());
    assert_eq!(f.state.len(), 3, "the control never changes its items");
}

#[test]
fn the_only_item_has_no_x() {
    let f = in_dialog(vec![("Home".into(), 1)], true);
    f.open();
    // The pencil takes the X's place at the right.
    assert_eq!(f.list_hit(x_at(0)), Some(ControlPart::Custom(1)));
    assert_eq!(f.list_hit(pencil_at(0)), Some(ControlPart::Custom(0)));
    let list = render(&f.router);
    let in_row = lines(&list)
        .into_iter()
        .filter(|l| l.position[1] >= 222.0 && l.position[1] <= 262.0)
        .count();
    assert_eq!(in_row, 6, "the pencil's six segments, no X");
}

#[test]
fn no_pencil_or_x_without_their_callbacks() {
    let f = in_dialog(items(), false);
    f.open();
    assert_eq!(f.list_hit(x_at(0)), Some(ControlPart::Custom(0)));
    assert_eq!(f.list_hit(pencil_at(0)), Some(ControlPart::Custom(0)));
    let list = render(&f.router);
    let in_list = lines(&list)
        .into_iter()
        .filter(|l| l.position[1] >= 216.0)
        .count();
    assert_eq!(in_list, 0, "no buttons drawn");
    tap(&f.router, x_at(1));
    assert_eq!(f.calls(), vec!["select 2".to_owned()]);
    assert_eq!(f.state.editing(), None);
}

#[test]
fn an_outside_tap_closes_the_list_with_no_callback() {
    let f = in_dialog(items(), true);
    f.open();
    let v = f.state.version();
    tap(&f.router, [20.0, 20.0]);
    assert!(!f.state.is_open());
    assert!(f.state.version() > v);
    assert!(f.calls().is_empty());
    assert_eq!(f.state.selected_index(), 0);
    assert!(f.modal.contains(DIALOG), "the dialog is not dismissed");
    assert_eq!(f.modal.depth(), 1);

    // Escape closes it too, and only it.
    f.open();
    key(&f.router, Key::Escape);
    assert!(!f.state.is_open());
    assert!(f.modal.contains(DIALOG));
    assert!(f.calls().is_empty());
}

#[test]
fn a_press_that_moves_off_its_part_does_nothing() {
    let f = in_dialog(items(), true);
    f.open();
    let button = MouseButton::Left;
    f.router.deliver_mouse(MouseEvent::Down {
        pos: x_at(0),
        button,
    });
    f.router.deliver_mouse(MouseEvent::Up {
        pos: label_at(0),
        button,
    });
    f.router.deliver_mouse(MouseEvent::Click {
        pos: label_at(0),
        button,
    });
    assert!(f.calls().is_empty());
    assert!(f.state.is_open());
}

#[test]
fn a_list_too_tall_for_below_opens_above_and_scrolls() {
    let many: Vec<(String, u32)> = (0..30).map(|i| (format!("Item {i}"), i)).collect();
    let mut router = Router::new();
    let modal = Arc::new(ModalState::new());
    ModalStack::install(&mut router, modal.clone(), VIEWPORT).unwrap();
    let state = EditableDropdownState::new(many, 0);
    // Low on the screen: more room above.
    let rect = Rect::new(20.0, 500.0, 200.0, 32.0);
    router.add(None, EditableDropdown::new(state.clone(), rect));
    router
        .attach_editable_dropdown(LIST, state.clone(), VIEWPORT)
        .unwrap();
    render(&router);
    tap(&router, [60.0, 516.0]);
    assert!(state.is_open());
    let list = render(&router);
    let bg = PopupMenuTheme::default().bg;
    let frame = list
        .instances
        .iter()
        .find(|i| i.color == bg)
        .expect("the list's frame");
    // Above: from the margin (8) to 4 px over the field (496).
    assert_eq!(frame.position, [20.0, 8.0]);
    assert_eq!(frame.size, [200.0, 488.0]);

    // Dragging up scrolls; the drag's Click does not select.
    let button = MouseButton::Left;
    router.deliver_mouse(MouseEvent::Down {
        pos: [100.0, 300.0],
        button,
    });
    router.deliver_mouse(MouseEvent::Drag {
        start_pos: [100.0, 300.0],
        current_pos: [100.0, 100.0],
        delta: [0.0, -200.0],
        button,
    });
    router.deliver_mouse(MouseEvent::Up {
        pos: [100.0, 100.0],
        button,
    });
    router.deliver_mouse(MouseEvent::Click {
        pos: [100.0, 100.0],
        button,
    });
    assert!(state.is_open());
    assert_eq!(state.selected_index(), 0);
    render(&router);
    // Row k starts at 14 + 40k - 200: y 114 is row 7's middle.
    tap(&router, [100.0, 114.0]);
    assert_eq!(state.selected_index(), 7);
}
