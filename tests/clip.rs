//! The clip flag (docs/design/20261127_01_CLIP_FLAG_PLAN.md, step 1).

use libcontrols::{
    ControlAction, ControlPart, DrawContext, DrawControl, EventContext, HostedControl,
    KeyboardEvent, MouseEvent, NodeFlags, Rect, Router, ScrollAxis, ScrollPane,
};
use libmsdf::drawlist::{DrawList, SdfInstance, SdfKind};

/// Draws a box in each pass, so a test can tell the passes apart.
struct Marker(Rect);

impl Marker {
    fn box_at(&self, list: &mut DrawList, color: [f32; 4]) {
        list.push(SdfInstance {
            kind: SdfKind::Box,
            position: self.0.pos(),
            size: self.0.size(),
            color,
            anim: 0,
        });
    }
}

impl DrawControl for Marker {
    fn draw(&self, list: &mut DrawList, _ctx: &DrawContext) {
        self.box_at(list, [1.0, 0.0, 0.0, 1.0]);
    }

    fn draw_overlay(&self, list: &mut DrawList, _ctx: &DrawContext) {
        self.box_at(list, [0.0, 1.0, 0.0, 1.0]);
    }
}

impl HostedControl for Marker {
    fn bounds(&self) -> Rect {
        self.0
    }
    fn hit_test(&self, pos: [f32; 2]) -> Option<(ControlPart, f32)> {
        self.0.contains(pos).then_some((ControlPart::Body, 0.0))
    }
    fn handle_mouse(&self, _e: &MouseEvent, _c: &EventContext) -> Option<ControlAction> {
        None
    }
    fn handle_keyboard(&self, _e: &KeyboardEvent, _c: &EventContext) -> Option<ControlAction> {
        None
    }
}

fn render(router: &Router) -> DrawList {
    let mut list = DrawList::default();
    router.render(&mut list, &DrawContext::default());
    list
}

const ROOT: Rect = Rect::new(10.0, 10.0, 100.0, 50.0);

/// A root at (10, 10, 100 x 50) holding a child drawn at (80, 10, 100 x 50).
fn tree(clip: bool) -> Router {
    let mut router = Router::new();
    let root = router.add(None, Marker(ROOT));
    router.add(Some(root), Marker(Rect::new(80.0, 10.0, 100.0, 50.0)));
    router.set_flags(root, NodeFlags::CLIP, clip);
    router
}

#[test]
fn clip_is_not_set_by_default() {
    let mut router = Router::new();
    let root = router.add(None, Marker(ROOT));
    assert!(!router.flags(root).contains(NodeFlags::CLIP));
}

#[test]
fn a_clipped_node_and_its_subtree_are_clipped_to_its_bounds_in_both_passes() {
    let drawn = render(&tree(true));
    // Root and child, in the draw pass then the overlay pass.
    assert_eq!(drawn.instances.len(), 4);
    for i in 0..4 {
        let clip = drawn.instance_clip(i).expect("clipped");
        assert_eq!((clip.min, clip.max), ([10.0, 10.0], [110.0, 60.0]), "{i}");
    }
}

#[test]
fn without_the_flag_nothing_is_clipped() {
    let drawn = render(&tree(false));
    assert_eq!(drawn.instances.len(), 4);
    for i in 0..4 {
        assert!(drawn.instance_clip(i).is_none(), "{i}");
    }
}

#[test]
fn a_child_wholly_outside_the_clipped_node_is_not_drawn() {
    let mut router = Router::new();
    let root = router.add(None, Marker(ROOT));
    router.add(Some(root), Marker(Rect::new(300.0, 10.0, 20.0, 20.0)));
    router.set_flags(root, NodeFlags::CLIP, true);
    assert_eq!(render(&router).instances.len(), 2, "the root's two passes");
    router.set_flags(root, NodeFlags::CLIP, false);
    assert_eq!(render(&router).instances.len(), 4);
}

#[test]
fn inside_a_scrolled_pane_the_clip_is_the_nodes_bounds_on_screen_cut_by_the_viewport() {
    let mut router = Router::new();
    let pane = router.add(
        None,
        ScrollPane::new(Rect::new(0.0, 0.0, 200.0, 100.0), ScrollAxis::Vertical)
            .with_indicator(false),
    );
    let node = router.add(Some(pane), Marker(Rect::new(20.0, 40.0, 100.0, 80.0)));
    router.add(Some(node), Marker(Rect::new(20.0, 40.0, 300.0, 20.0)));
    router.add(Some(pane), Marker(Rect::new(0.0, 300.0, 10.0, 10.0)));
    router.set_flags(node, NodeFlags::CLIP, true);
    router.scroll_to(pane, [0.0, 30.0]);
    let drawn = render(&router);
    // The node is at 40..120 in the content, 10..90 on the screen.
    let clip = drawn.instance_clip(0).expect("clipped");
    assert_eq!((clip.min, clip.max), ([20.0, 10.0], [120.0, 90.0]));
    // Scrolled further, its bounds on screen (-30..50) are cut by the
    // viewport's top.
    router.scroll_to(pane, [0.0, 70.0]);
    let drawn = render(&router);
    let clip = drawn.instance_clip(0).expect("clipped");
    assert_eq!((clip.min, clip.max), ([20.0, 0.0], [120.0, 50.0]));
}
