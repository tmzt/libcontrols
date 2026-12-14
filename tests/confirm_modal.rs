//! ConfirmModal through the router: its answer, given once, and a card as
//! tall as its text (docs/design/20261213_01_EDITABLE_DROPDOWN_PLAN.md,
//! step 4).

use std::sync::{Arc, Mutex};

use libcontrols::{
    ConfirmModal, ConfirmModalOptions, ControlTheme, DrawContext, HostedControl, Key,
    KeyboardEvent, ModalStack, ModalState, ModalTransition, MouseButton, MouseEvent, NodeId, Rect,
    Router,
};
use libmsdf::drawlist::DrawList;
use libmsdf::{FontAtlas, ROBOTO_ASCII_MSYMBOLS, ROBOTO_MSYMBOLS_ATLAS, TextShaper};

const VIEWPORT: Rect = Rect::new(0.0, 0.0, 400.0, 600.0);
const ID: &str = "confirm";
const OUTSIDE: [f32; 2] = [20.0, 20.0];

fn tap(router: &Router, p: [f32; 2]) {
    let button = MouseButton::Left;
    router.deliver_mouse(MouseEvent::Down { pos: p, button });
    router.deliver_mouse(MouseEvent::Up { pos: p, button });
    router.deliver_mouse(MouseEvent::Click { pos: p, button });
}

fn key(router: &Router, k: Key) {
    router.deliver_keyboard(KeyboardEvent::KeyDown { key: k });
}

fn render_with(router: &Router, ctx: &DrawContext) -> DrawList {
    let mut list = DrawList::new();
    router.render(&mut list, ctx);
    list
}

fn face() -> (FontAtlas, TextShaper) {
    (
        FontAtlas::from_bytes(ROBOTO_MSYMBOLS_ATLAS).expect("the bundled atlas parses"),
        TextShaper::new(ROBOTO_ASCII_MSYMBOLS.to_vec()).expect("the bundled face parses"),
    )
}

type Answers = Arc<Mutex<Vec<bool>>>;

struct Fixture {
    router: Router,
    modal: Arc<ModalState>,
    stack: NodeId,
    answers: Answers,
}

/// `confirm` pushed on a fresh stack, at once, and drawn.
fn pushed(confirm: ConfirmModal) -> Fixture {
    let mut router = Router::new();
    let modal = Arc::new(ModalState::new());
    let stack = ModalStack::install(&mut router, modal.clone(), VIEWPORT).unwrap();
    let answers: Answers = Arc::default();
    let a = answers.clone();
    let confirm = confirm.on_answer(move |yes| a.lock().unwrap().push(yes));
    router
        .push_modal_with(ID, confirm, ModalTransition::Instant)
        .unwrap();
    render_with(&router, &DrawContext::default());
    Fixture {
        router,
        modal,
        stack,
        answers,
    }
}

fn remove_question() -> ConfirmModal {
    ConfirmModal::new(
        VIEWPORT,
        300.0,
        "Remove profile",
        "Remove the profile Work?",
    )
    .with_confirm_text("Remove")
    .destructive(true)
}

impl Fixture {
    fn answers(&self) -> Vec<bool> {
        self.answers.lock().unwrap().clone()
    }

    fn card(&self) -> Rect {
        let stack = self.router.get::<ModalStack>(self.stack).unwrap();
        stack.modal::<ConfirmModal>(ID).expect("open").bounds()
    }

    /// The centres of Cancel and the confirming button: a row 42 px tall,
    /// 16 px above the card's bottom, each half the inner width less 4.
    fn buttons(&self) -> ([f32; 2], [f32; 2]) {
        let card = self.card();
        let inner_w = card.w - 32.0;
        let w = inner_w / 2.0 - 4.0;
        let y = card.bottom() - 16.0 - 21.0;
        (
            [card.x + 16.0 + w / 2.0, y],
            [card.right() - 16.0 - w / 2.0, y],
        )
    }
}

#[test]
fn the_confirming_button_answers_true() {
    let f = pushed(remove_question());
    let card = f.card();
    assert_eq!(card.w, 300.0);
    assert_eq!(card.x, 50.0, "centred");
    let (_, confirm) = f.buttons();
    tap(&f.router, confirm);
    assert_eq!(f.answers(), vec![true]);
    assert!(!f.modal.contains(ID), "it closed");
}

#[test]
fn cancel_an_outside_tap_and_back_answer_false() {
    let f = pushed(remove_question());
    let (cancel, _) = f.buttons();
    tap(&f.router, cancel);
    assert_eq!(f.answers(), vec![false]);
    assert!(!f.modal.contains(ID));

    let f = pushed(remove_question());
    tap(&f.router, OUTSIDE);
    assert_eq!(f.answers(), vec![false]);
    assert!(!f.modal.contains(ID));

    let f = pushed(remove_question());
    key(&f.router, Key::Back);
    assert_eq!(f.answers(), vec![false]);
    assert!(!f.modal.contains(ID));

    let f = pushed(remove_question());
    key(&f.router, Key::Escape);
    assert_eq!(f.answers(), vec![false]);

    // Enter confirms.
    let f = pushed(remove_question());
    key(&f.router, Key::Enter);
    assert_eq!(f.answers(), vec![true]);
    assert!(!f.modal.contains(ID));
}

#[test]
fn the_answer_comes_once() {
    let f = pushed(remove_question());
    let (cancel, confirm) = f.buttons();
    tap(&f.router, confirm);
    tap(&f.router, cancel);
    key(&f.router, Key::Back);
    render_with(&f.router, &DrawContext::default());
    drop(f.router);
    assert_eq!(*f.answers.lock().unwrap(), vec![true]);

    // Closed by the app: false, once, when the layer goes.
    let f = pushed(remove_question());
    f.modal.close(ID);
    render_with(&f.router, &DrawContext::default());
    assert_eq!(f.answers(), vec![false]);
    drop(f.router);
    assert_eq!(*f.answers.lock().unwrap(), vec![false]);

    // Never pushed: never answered.
    let answers: Answers = Arc::default();
    let a = answers.clone();
    drop(remove_question().on_answer(move |yes| a.lock().unwrap().push(yes)));
    assert!(answers.lock().unwrap().is_empty());
}

#[test]
fn a_long_message_wraps_and_the_card_grows_to_hold_it() {
    let short = pushed(remove_question());
    let long_text = "Remove the profile Work? Its settings, its saved games and every \
                     lesson it has finished go with it, and this cannot be undone.";
    let long = pushed(
        ConfirmModal::new(VIEWPORT, 300.0, "Remove profile", long_text)
            .with_confirm_text("Remove")
            .destructive(true),
    );
    let line = 14.0 * libmsdf::drawlist::LINE_BOX_RATIO;
    let (s, l) = (short.card(), long.card());
    assert!(
        l.h >= s.h + 2.0 * line - 0.01,
        "at least two more lines: {} vs {}",
        l.h,
        s.h
    );
    assert_eq!(l.w, s.w, "the width is the width asked for");
    assert!((l.center()[1] - 300.0).abs() < 0.01, "still centred");

    // With a real face the card is laid out again for its measures, and
    // the buttons stay inside it.
    let (atlas, shaper) = face();
    let ctx = DrawContext::new(Some(&atlas), Some(&shaper));
    render_with(&long.router, &ctx);
    let c = long.card();
    assert!(c.h > s.h);
    let (_, confirm) = long.buttons();
    tap(&long.router, confirm);
    assert_eq!(long.answers(), vec![true]);
}

#[test]
fn the_confirming_button_is_red_when_destructive_and_the_accent_otherwise() {
    let red = ConfirmModalOptions::default().destructive_color;
    let accent = ControlTheme::default().accent_color;
    let has = |f: &Fixture, color: [f32; 4]| {
        render_with(&f.router, &DrawContext::default())
            .instances
            .iter()
            .any(|i| i.color == color && i.size[1] == 42.0)
    };
    let f = pushed(remove_question());
    assert!(has(&f, red));
    let f = pushed(ConfirmModal::new(VIEWPORT, 300.0, "Sure?", "Go on?"));
    assert!(has(&f, accent));
    assert!(!has(&f, red));

    // The width is clamped to the viewport less 32 px.
    let f = pushed(ConfirmModal::new(VIEWPORT, 900.0, "Sure?", "Go on?"));
    assert_eq!(f.card().w, 368.0);
}
