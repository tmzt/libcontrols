//! `Router` — a persistent tree of controls that routes input to them and
//! draws them each frame.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};

use libmsdf::drawlist::DrawList;

use crate::control::Control;
use crate::event::{
    ControlAction, ControlPart, EventContext, FocusEvent, GestureEvent, InputEvent, Key,
    KeyboardEvent, Modifiers, MouseButton, MouseEvent,
};
use crate::filter::{FilterContext, FilterStack, Filtered};
use crate::flags::{NodeFlags, NodeState};
use crate::fling::{Boundaries, FlingEvent, FlingProfile, FlingStop, Release, Stop, Target};
use crate::rect::Rect;
use crate::scroll::{Flight, PressStart, ScrollAxis, ScrollPane};
use crate::scrollbar::{Scrollbar, ScrollbarTheme, draw_bar};
use crate::sections::SectionId;
use crate::symbol::Symbol;
use crate::theme::ScrollTheme;
use crate::traits::{DrawContext, DrawControl};

/// The prefix of the aliases the library keeps for its own nodes.
pub(crate) const LIBRARY_PREFIX: &str = "libcontrols/";

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// A node's identity: a number from one process-wide counter, never reused,
/// so an id kept after its node was removed never names another node, in
/// this router or any other. It is also the node's name, written `@<n>`.
#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(u64);

impl NodeId {
    fn next() -> Self {
        Self(NEXT_ID.fetch_add(1, Ordering::Relaxed))
    }

    /// The number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "@{}", self.0)
    }
}

impl fmt::Debug for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// The text was not of the form `@<n>`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ParseNodeIdError;

impl fmt::Display for ParseNodeIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a node id is written @<number>")
    }
}

impl std::error::Error for ParseNodeIdError {}

impl FromStr for NodeId {
    type Err = ParseNodeIdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let digits = s.strip_prefix('@').ok_or(ParseNodeIdError)?;
        if digits.is_empty()
            || !digits.bytes().all(|b| b.is_ascii_digit())
            || (digits.len() > 1 && digits.starts_with('0'))
        {
            return Err(ParseNodeIdError);
        }
        digits.parse().map(Self).map_err(|_| ParseNodeIdError)
    }
}

/// Why `Router::add_named` refused an alias.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NameError {
    /// Another node of this router already has this alias.
    Taken(NodeId),
    /// The alias starts with '@' (the id form) or with `libcontrols/` (the
    /// library's own namespace).
    Reserved,
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Taken(id) => write!(f, "the alias is taken by {id}"),
            Self::Reserved => f.write_str("the alias is reserved"),
        }
    }
}

impl std::error::Error for NameError {}

/// A control the router can own and reach by its concrete type.
pub(crate) trait NodeControl: Control + Any {}

impl<T: Control + Any> NodeControl for T {}

pub(crate) struct Node {
    pub(crate) id: NodeId,
    pub(crate) control: Box<dyn NodeControl>,
    pub(crate) alias: Option<Symbol>,
    pub(crate) parent: Option<usize>,
    pub(crate) children: Vec<usize>,
    pub(crate) flags: NodeFlags,
    pub(crate) state: std::cell::Cell<NodeState>,
}

/// A persistent tree of controls. It owns them, routes input to them and
/// draws them; the app edits the tree when its UI changes and draws it every
/// frame.
#[derive(Default)]
pub struct Router {
    pub(crate) nodes: Vec<Option<Node>>,
    free: Vec<usize>,
    by_id: HashMap<NodeId, usize>,
    by_alias: HashMap<Symbol, usize>,
    pub(crate) roots: Vec<usize>,
    pub(crate) tab_stale: Cell<bool>,
    tab_order: RefCell<Vec<usize>>,
    filters: Option<FilterStack>,
    focus: Cell<Option<usize>>,
    hover: Cell<Option<(usize, ControlPart)>>,
    grab: Cell<Option<Grab>>,
    pointer: Cell<Option<[f32; 2]>>,
    modifiers: Cell<Modifiers>,
    /// Who took each button's press in progress: the rest of it (drags, its
    /// release, the Click after) goes only to that owner, and is consumed if
    /// another now receives input (a layer closed or opened mid-press).
    presses: RefCell<Vec<Press>>,
    /// Router time in seconds, the sum of every `advance`.
    time: Cell<f64>,
    /// Whether `advance` has ever been called.
    clocked: Cell<bool>,
    /// The scroll values of the theme last drawn with.
    scroll_theme: Cell<ScrollTheme>,
    /// The scrollbar values of the theme last drawn with.
    scrollbar_theme: Cell<ScrollbarTheme>,
    /// The pane a press moved to, and by which button.
    pane_drag: Cell<Option<(usize, MouseButton)>>,
    /// The pane whose scrollbar thumb a press holds, and by which button.
    bar_drag: Cell<Option<(usize, MouseButton)>>,
    /// The `Click` to drop: it ends a press a pane took.
    drop_click: Cell<Option<MouseButton>>,
    /// The fingers down, as the host last said.
    fingers: Cell<u8>,
    /// When the count last went from 2 or more to fewer, on router time.
    pair_lifted_at: Cell<Option<f64>>,
    /// The press in progress has had 2 or more fingers: it is no tap.
    multi_press: Cell<bool>,
}

/// Who receives input at the root: the app's nodes, or a layer of the modal
/// stack (by the serial of its entry).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Owner {
    App,
    Layer(u64),
}

/// One button's press: who took it, and whether its release was seen (then
/// only the Click right after it still belongs to the press).
#[derive(Copy, Clone, Debug)]
struct Press {
    button: MouseButton,
    owner: Owner,
    released: bool,
}

/// The press grab: which node, by which button, and what was held.
#[derive(Copy, Clone, Debug)]
struct Grab {
    index: usize,
    button: MouseButton,
    start_pos: [f32; 2],
    press_modifiers: Modifiers,
    /// The part the press landed on.
    part: ControlPart,
    /// The drag passed the touch slop and stayed with the node.
    kept: bool,
    /// Router time of the press.
    pressed_at: f64,
}

/// A drag in progress: the node the press grabbed and how.
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct DragGrab {
    /// The node being dragged.
    pub node: NodeId,
    /// Where the press that started it landed.
    pub start_pos: [f32; 2],
    /// The button holding it.
    pub button: MouseButton,
    /// The modifiers held at the press.
    pub press_modifiers: Modifiers,
}

/// What a router reports for one event it was given.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct EventResponse {
    /// Whether any node, or a filter, took the event.
    pub handled: bool,
    /// The node it went to, if any.
    pub target: Option<NodeId>,
    /// The part of that node it was for.
    pub target_part: Option<ControlPart>,
    /// What the node (or a filter) answered.
    pub action: Option<ControlAction>,
    /// The focused node after the event.
    pub focused: Option<NodeId>,
}

impl EventResponse {
    /// Taken by nothing.
    #[must_use]
    pub fn ignored(focused: Option<NodeId>) -> Self {
        Self {
            handled: false,
            target: None,
            target_part: None,
            action: None,
            focused,
        }
    }

    /// Taken, naming no node: a filter spent it, or it was blocked.
    #[must_use]
    pub fn consumed(action: Option<ControlAction>, focused: Option<NodeId>) -> Self {
        Self {
            handled: true,
            target: None,
            target_part: None,
            action,
            focused,
        }
    }

    /// Taken by `target`.
    #[must_use]
    pub fn handled(
        target: NodeId,
        part: ControlPart,
        action: Option<ControlAction>,
        focused: Option<NodeId>,
    ) -> Self {
        Self {
            handled: true,
            target: Some(target),
            target_part: Some(part),
            action,
            focused,
        }
    }
}

impl fmt::Debug for Router {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Router")
            .field("nodes", &self.by_id.len())
            .field("roots", &self.roots.len())
            .finish()
    }
}

impl Router {
    /// An empty router.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add `control` under `parent` (or as a root), with no alias. Returns
    /// its id. A parent that is not in this router makes it a root.
    pub fn add(&mut self, parent: Option<NodeId>, control: impl Control + 'static) -> NodeId {
        self.insert(parent, None, Box::new(control))
    }

    /// Add `control` under `parent` with an alias unique within this router.
    pub fn add_named(
        &mut self,
        parent: Option<NodeId>,
        alias: impl Into<Symbol>,
        control: impl Control + 'static,
    ) -> Result<NodeId, NameError> {
        let alias = alias.into();
        let text = alias.as_str();
        if text.starts_with('@') || text.starts_with(LIBRARY_PREFIX) {
            return Err(NameError::Reserved);
        }
        if let Some(&index) = self.by_alias.get(&alias) {
            return Err(NameError::Taken(self.node(index).id));
        }
        Ok(self.insert(parent, Some(alias), Box::new(control)))
    }

    /// Add one of the library's own nodes as a root under a `libcontrols/`
    /// alias, kept above every app root.
    pub(crate) fn add_reserved(
        &mut self,
        alias: Symbol,
        control: Box<dyn NodeControl>,
    ) -> Result<NodeId, NameError> {
        debug_assert!(alias.as_str().starts_with(LIBRARY_PREFIX));
        if let Some(&index) = self.by_alias.get(&alias) {
            return Err(NameError::Taken(self.node(index).id));
        }
        Ok(self.insert(None, Some(alias), control))
    }

    fn insert(
        &mut self,
        parent: Option<NodeId>,
        alias: Option<Symbol>,
        control: Box<dyn NodeControl>,
    ) -> NodeId {
        let id = NodeId::next();
        let parent = parent.and_then(|p| self.index(p));
        let flags = control.default_flags();
        let node = Node {
            id,
            control,
            alias,
            parent,
            children: Vec::new(),
            flags,
            state: std::cell::Cell::new(NodeState::NONE),
        };
        let index = match self.free.pop() {
            Some(index) => {
                self.nodes[index] = Some(node);
                index
            }
            None => {
                self.nodes.push(Some(node));
                self.nodes.len() - 1
            }
        };
        self.by_id.insert(id, index);
        if let Some(alias) = alias {
            self.by_alias.insert(alias, index);
        }
        match parent {
            Some(p) => self.node_mut(p).children.push(index),
            None => {
                let library = alias.is_some_and(|a| a.as_str().starts_with(LIBRARY_PREFIX));
                if library {
                    self.roots.push(index);
                } else {
                    // App roots go before the library's, which stay on top.
                    let at = self
                        .roots
                        .iter()
                        .position(|&r| self.is_library(r))
                        .unwrap_or(self.roots.len());
                    self.roots.insert(at, index);
                }
            }
        }
        self.tab_stale.set(true);
        id
    }

    fn is_library(&self, index: usize) -> bool {
        self.node(index)
            .alias
            .is_some_and(|a| a.as_str().starts_with(LIBRARY_PREFIX))
    }

    /// Remove a node and its subtree. An id that is not here does nothing.
    pub fn remove(&mut self, id: NodeId) {
        let Some(index) = self.index(id) else {
            return;
        };
        self.before_remove(index);
        match self.node(index).parent {
            Some(p) => self.node_mut(p).children.retain(|&c| c != index),
            None => self.roots.retain(|&r| r != index),
        }
        let mut doomed = vec![index];
        while let Some(i) = doomed.pop() {
            let node = self.nodes[i].take().expect("a live node");
            doomed.extend(node.children.iter().copied());
            self.by_id.remove(&node.id);
            if let Some(alias) = node.alias {
                self.by_alias.remove(&alias);
            }
            self.free.push(i);
        }
        self.tab_stale.set(true);
    }

    /// Let the focus, hover and grab go before a subtree leaves, telling the
    /// nodes concerned (`Lost`, `set_hover(None)`) while they still exist.
    fn before_remove(&mut self, index: usize) {
        if self.focus.get().is_some_and(|f| self.is_within(f, index)) {
            self.change_focus(None);
        }
        if self
            .hover
            .get()
            .is_some_and(|(h, _)| self.is_within(h, index))
        {
            self.update_hover(&[]);
        }
        if self
            .grab
            .get()
            .is_some_and(|g| self.is_within(g.index, index))
        {
            self.set_grab(None);
        }
        if let Some((pane, _)) = self.pane_drag.get()
            && self.is_within(pane, index)
        {
            if let Some(p) = self.scroll_at(pane) {
                p.state().with(|s| s.cancel_drag());
            }
            self.pane_drag.set(None);
        }
    }

    /// Whether `index` is `ancestor` or below it.
    fn is_within(&self, index: usize, ancestor: usize) -> bool {
        let mut at = Some(index);
        while let Some(i) = at {
            if i == ancestor {
                return true;
            }
            at = self.node(i).parent;
        }
        false
    }

    /// The node an alias or an `@<n>` id names.
    pub fn find(&self, name: &str) -> Option<NodeId> {
        if let Ok(id) = name.parse::<NodeId>() {
            return self.contains(id).then_some(id);
        }
        if name.starts_with('@') {
            return None;
        }
        self.find_alias(Symbol::lookup(name)?)
    }

    /// The node an alias names, with no parsing.
    pub fn find_alias(&self, alias: Symbol) -> Option<NodeId> {
        self.by_alias.get(&alias).map(|&i| self.node(i).id)
    }

    /// The control of a node, if it is a `T`.
    pub fn get<T: Control + 'static>(&self, id: NodeId) -> Option<&T> {
        let node = self.node(self.index(id)?);
        let any: &dyn Any = node.control.as_ref();
        any.downcast_ref::<T>()
    }

    /// The control of a node, mutably, if it is a `T`: for layout, labels and
    /// styles. What affects routing is changed with `set_flags`.
    pub fn get_mut<T: Control + 'static>(&mut self, id: NodeId) -> Option<&mut T> {
        let index = self.index(id)?;
        let any: &mut dyn Any = self.node_mut(index).control.as_mut();
        any.downcast_mut::<T>()
    }

    /// A node's parent.
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        let parent = self.node(self.index(id)?).parent?;
        Some(self.node(parent).id)
    }

    /// The children of a node, or the roots for `None`, in draw and Tab
    /// order.
    pub fn children(&self, id: Option<NodeId>) -> impl Iterator<Item = NodeId> + '_ {
        let list: &[usize] = match id {
            None => &self.roots,
            Some(id) => self
                .index(id)
                .map_or(&[][..], |i| self.node(i).children.as_slice()),
        };
        list.iter().map(|&i| self.node(i).id)
    }

    /// Whether a node is in this router.
    pub fn contains(&self, id: NodeId) -> bool {
        self.by_id.contains_key(&id)
    }

    /// How many nodes the router holds.
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// Whether the router holds no node.
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// A node's declared flags.
    pub fn flags(&self, id: NodeId) -> NodeFlags {
        self.index(id)
            .map_or(NodeFlags::NONE, |i| self.node(i).flags)
    }

    /// Set or clear declared flags on a node. Marks the router's derived
    /// state stale.
    pub fn set_flags(&mut self, id: NodeId, flags: NodeFlags, on: bool) {
        let Some(index) = self.index(id) else {
            return;
        };
        let node = self.node_mut(index);
        node.flags = node.flags.with(flags, on);
        self.tab_stale.set(true);
        // Focus, hover and a grab cannot stay on a node that can no longer
        // take them.
        if self.focus.get().is_some_and(|f| !self.can_focus(f)) {
            self.change_focus(None);
        }
        if self
            .hover
            .get()
            .is_some_and(|(h, _)| !self.hover_reachable(h))
        {
            self.update_hover(&[]);
        }
        if self.grab.get().is_some_and(|g| !self.takes_input(g.index)) {
            self.set_grab(None);
        }
    }

    /// What the router knows about a node right now.
    pub fn state(&self, id: NodeId) -> NodeState {
        self.index(id)
            .map_or(NodeState::NONE, |i| self.node(i).state.get())
    }

    pub(crate) fn index(&self, id: NodeId) -> Option<usize> {
        self.by_id.get(&id).copied()
    }

    pub(crate) fn node(&self, index: usize) -> &Node {
        self.nodes[index].as_ref().expect("a live node")
    }

    pub(crate) fn node_mut(&mut self, index: usize) -> &mut Node {
        self.nodes[index].as_mut().expect("a live node")
    }

    /// Draw one node with `pass`, halving the alpha of what it pushed when it
    /// is disabled: the disabled look, the same for every control.
    fn draw_node(
        list: &mut DrawList,
        ctx: &DrawContext,
        node: &Node,
        disabled: bool,
        pass: impl FnOnce(&dyn NodeControl, &mut DrawList, &DrawContext),
    ) {
        let start = list.instances.len();
        pass(node.control.as_ref(), list, &Self::node_context(ctx, node));
        if disabled {
            for instance in &mut list.instances[start..] {
                instance.color[3] *= 0.5;
            }
        }
    }

    fn node_context<'c>(ctx: &DrawContext<'c>, node: &Node) -> DrawContext<'c> {
        let mut own = ctx.clone();
        own.flags = node.flags;
        own.state = node.state.get();
        own
    }
}

impl Router {
    /// Draw the whole tree: every node's `draw`, then every node's
    /// `draw_overlay`. A root router is drawn with this each frame; a nested
    /// router is drawn by its parent's two passes instead.
    pub fn render(&self, list: &mut DrawList, ctx: &DrawContext) {
        self.draw(list, ctx);
        self.draw_overlay(list, ctx);
    }

    /// [`Router::render`] for a root drawn under a `push_translate` of
    /// `origin` (a drawer's sheet, docs/design/20261028_04_DRAWER_LAYOUT_PLAN.md):
    /// scroll panes place their clips, which are in screen pixels, moved by
    /// `origin`. With `origin` zero it is `render`.
    pub(crate) fn render_at(&self, list: &mut DrawList, ctx: &DrawContext, origin: [f32; 2]) {
        let shift = [-origin[0], -origin[1]];
        self.scroll_theme.set(ctx.theme.scroll);
        self.scrollbar_theme.set(ctx.theme.scrollbar);
        self.update_panes();
        for &r in &self.roots {
            self.draw_subtree(list, ctx, r, false, None, shift, false);
        }
        for &r in &self.roots {
            self.draw_subtree(list, ctx, r, false, None, shift, true);
        }
    }
}

impl DrawControl for Router {
    /// Every visible node's `draw`, in pre-order. A scroll pane's children
    /// are clipped to its viewport and moved by its offset, and those out
    /// of view are skipped. Brings every pane's range up to date first, and
    /// keeps the theme's scroll values for input.
    fn draw(&self, list: &mut DrawList, ctx: &DrawContext) {
        self.scroll_theme.set(ctx.theme.scroll);
        self.scrollbar_theme.set(ctx.theme.scrollbar);
        self.update_panes();
        for &r in &self.roots {
            self.draw_subtree(list, ctx, r, false, None, [0.0, 0.0], false);
        }
    }

    /// Every visible node's `draw_overlay`, in pre-order, after every
    /// node's `draw`. A pane's children are moved by its offset but not
    /// clipped, so a tooltip may extend past the viewport.
    fn draw_overlay(&self, list: &mut DrawList, ctx: &DrawContext) {
        for &r in &self.roots {
            self.draw_subtree(list, ctx, r, false, None, [0.0, 0.0], true);
        }
    }
}

/// Whether two rectangles overlap.
fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

/// The overlap of two rectangles (empty when they do not overlap).
fn intersect(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    Rect::new(
        x,
        y,
        (a.right().min(b.right()) - x).max(0.0),
        (a.bottom().min(b.bottom()) - y).max(0.0),
    )
}

fn add(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

impl Router {
    /// Draw one subtree in one pass. `visible` is the part of the nearest
    /// pane's content in view, in this node's coordinates; `shift` turns a
    /// screen point into this node's coordinates.
    ///
    /// A node with [`NodeFlags::CLIP`] is drawn, with its subtree, under a
    /// clip of its bounds (in screen pixels, like a pane's), in both passes;
    /// its children wholly outside them are skipped.
    #[allow(clippy::too_many_arguments)]
    fn draw_subtree(
        &self,
        list: &mut DrawList,
        ctx: &DrawContext,
        index: usize,
        inherited: bool,
        visible: Option<Rect>,
        shift: [f32; 2],
        overlay: bool,
    ) {
        let node = self.node(index);
        if node.flags.contains(NodeFlags::HIDDEN) {
            return;
        }
        if !node.flags.contains(NodeFlags::CLIP) {
            self.draw_subtree_unclipped(list, ctx, index, inherited, visible, shift, overlay);
            return;
        }
        let b = node.control.bounds();
        list.push_clip([b.x - shift[0], b.y - shift[1]], b.size());
        let visible = Some(visible.map_or(b, |v| intersect(v, b)));
        self.draw_subtree_unclipped(list, ctx, index, inherited, visible, shift, overlay);
        list.push_clip_end();
    }

    /// [`Router::draw_subtree`] without the node's own clip.
    #[allow(clippy::too_many_arguments)]
    fn draw_subtree_unclipped(
        &self,
        list: &mut DrawList,
        ctx: &DrawContext,
        index: usize,
        inherited: bool,
        visible: Option<Rect>,
        shift: [f32; 2],
        overlay: bool,
    ) {
        let node = self.node(index);
        if visible.is_some_and(|v| !overlaps(node.control.bounds(), v)) {
            return;
        }
        let disabled = inherited || node.flags.contains(NodeFlags::DISABLED);
        if overlay {
            Self::draw_node(list, ctx, node, disabled, |c, l, x| c.draw_overlay(l, x));
        } else {
            Self::draw_node(list, ctx, node, disabled, |c, l, x| c.draw(l, x));
        }
        let Some(pane) = self.scroll_at(index) else {
            for &c in &node.children {
                self.draw_subtree(list, ctx, c, disabled, visible, shift, overlay);
            }
            return;
        };
        if !overlay {
            // Draw the sections that need it first: a reported height may
            // move the offset (anchoring) before anything is placed.
            self.render_sections(index, pane, &Self::node_context(ctx, node));
        }
        let vp = pane.viewport();
        let off = pane.drawn_offset();
        if !overlay {
            // Clips are in screen pixels; the pane's coordinates are the
            // screen's plus `shift`.
            list.push_clip([vp.x - shift[0], vp.y - shift[1]], vp.size());
        }
        list.push_translate(-off[0], -off[1]);
        if !overlay && let Some(content) = pane.sections() {
            // Each kept section under the pane's clip and translate, at its
            // top in content coordinates, before the children.
            let axis = pane.axis();
            let (_, len) = axis.span(vp);
            let start = axis.of(off);
            let first = list.instances.len();
            content.draw_into(list, start, len, |top| match axis {
                ScrollAxis::Vertical => [vp.x, vp.y + top],
                ScrollAxis::Horizontal => [vp.x + top, vp.y],
            });
            if disabled {
                for instance in &mut list.instances[first..] {
                    instance.color[3] *= 0.5;
                }
            }
            content.evict(start, len);
        }
        let mut inner = visible.map_or(vp, |v| intersect(vp, v));
        inner.x += off[0];
        inner.y += off[1];
        for &c in &node.children {
            self.draw_subtree(
                list,
                ctx,
                c,
                disabled,
                Some(inner),
                add(shift, off),
                overlay,
            );
        }
        list.push_translate_end();
        if !overlay {
            list.push_clip_end();
            let start = list.instances.len();
            if pane.shows_indicator() {
                pane.draw_indicator(list, &ctx.theme.scroll, self.time.get());
            }
            if let Some(bar) = pane.scrollbar() {
                // The bookmarks are clipped to the track, in screen pixels.
                let clip = Rect::new(vp.x - shift[0], vp.y - shift[1], vp.w, vp.h);
                draw_bar(list, ctx, bar, Some(clip));
            }
            if disabled {
                for instance in &mut list.instances[start..] {
                    instance.color[3] *= 0.5;
                }
            }
        }
    }
}

/// One step of a hit descent: a node and the part its own `hit_test` gave.
type Hit = (usize, ControlPart);

impl Router {
    /// Give this router the filter chain it runs before routing. Only the
    /// root router of an input surface is given one.
    #[must_use]
    pub fn with_filter_stack(mut self, filters: FilterStack) -> Self {
        self.filters = Some(filters);
        self
    }

    /// The filter chain this router runs, if it was given one.
    pub fn filter_stack(&self) -> Option<&FilterStack> {
        self.filters.as_ref()
    }

    /// The focused node.
    pub fn focused(&self) -> Option<NodeId> {
        self.focus.get().map(|i| self.node(i).id)
    }

    /// Focus a node (or nothing). The node that had the focus is told
    /// `Lost` and the new one `Gained`, only if the focus actually changes.
    /// A node that is not here, or cannot take the focus, clears it.
    /// A node inside scroll panes is scrolled into view.
    pub fn set_focus(&self, id: Option<NodeId>) {
        let index = id
            .and_then(|id| self.index(id))
            .filter(|&i| self.can_focus(i));
        self.change_focus(index);
        if let Some(i) = index {
            self.bring_into_view(i);
        }
    }

    /// The innermost node under the pointer.
    pub fn hovered(&self) -> Option<NodeId> {
        self.hover.get().map(|(i, _)| self.node(i).id)
    }

    /// Tell the hovered nodes the pointer left, and forget the hover.
    pub fn clear_hover(&self) {
        self.update_hover(&[]);
    }

    /// The drag in progress.
    pub fn active_drag(&self) -> Option<DragGrab> {
        self.grab.get().map(|g| DragGrab {
            node: self.node(g.index).id,
            start_pos: g.start_pos,
            button: g.button,
            press_modifiers: g.press_modifiers,
        })
    }

    /// The last pointer position seen.
    pub fn pointer(&self) -> Option<[f32; 2]> {
        self.pointer.get()
    }

    /// The modifier keys held, as last reported.
    pub fn modifiers(&self) -> Modifiers {
        self.modifiers.get()
    }

    /// Record the modifier keys held without telling anything (for a router
    /// nested in another, which hands it its modifiers).
    pub fn set_modifiers(&self, modifiers: Modifiers) {
        self.modifiers.set(modifiers);
    }

    /// Deliver one event.
    pub fn deliver_event(&self, event: InputEvent) -> EventResponse {
        match event {
            InputEvent::Mouse(m) => self.deliver_mouse(m),
            InputEvent::Keyboard(k) => self.deliver_keyboard(k),
            InputEvent::Gesture(g) => self.deliver_gesture(g),
            InputEvent::Modifiers(m) => self.deliver_modifiers(m),
        }
    }

    /// Record the modifier keys now held. No node is told.
    pub fn deliver_modifiers(&self, modifiers: Modifiers) -> EventResponse {
        self.modifiers.set(modifiers);
        if let Some(resp) = self.run_filters(InputEvent::Modifiers(modifiers)) {
            return resp;
        }
        if let Some(resp) = self.run_layers(InputEvent::Modifiers(modifiers)) {
            return resp;
        }
        EventResponse::ignored(self.focused())
    }

    /// Deliver a pointer event: to the grab, or to the innermost node under
    /// the pointer.
    pub fn deliver_mouse(&self, event: MouseEvent) -> EventResponse {
        self.pointer.set(Some(event.pos()));
        if let Some(resp) = self.run_filters(InputEvent::Mouse(event)) {
            return resp;
        }
        match event {
            MouseEvent::Down { .. } => self.multi_press.set(self.fingers.get() >= 2),
            // Two fingers are never a tap (flankr's `Drag::multi`).
            MouseEvent::Click { .. } if self.multi_press.replace(false) => {
                self.press_belongs_elsewhere(&event);
                if let MouseEvent::Click { button, .. } = event
                    && self.drop_click.get() == Some(button)
                {
                    self.drop_click.set(None);
                }
                return EventResponse::consumed(None, self.focused());
            }
            _ => {}
        }
        if self.press_belongs_elsewhere(&event) {
            return EventResponse::consumed(None, self.focused());
        }
        if let Some(resp) = self.run_layers(InputEvent::Mouse(event)) {
            return resp;
        }
        if let Some(resp) = self.pane_input(&event) {
            return resp;
        }

        if let Some(grab) = self.grab.get() {
            let grabbed = match event {
                MouseEvent::Up { button, .. } if button == grab.button => {
                    self.set_grab(None);
                    true
                }
                MouseEvent::Move { .. } | MouseEvent::Drag { .. } => true,
                _ => false,
            };
            if grabbed {
                let local = self.map_event(grab.index, event);
                let part = self
                    .node(grab.index)
                    .control
                    .hit_test(local.pos())
                    .map_or(ControlPart::Body, |(p, _)| p);
                let ctx = self
                    .context(grab.index, part)
                    .with_press_modifiers(Some(grab.press_modifiers));
                let node = self.node(grab.index);
                let action = node.control.handle_mouse(&local, &ctx);
                return EventResponse::handled(node.id, part, action, self.focused());
            }
        }

        let path = self.hit_path(event.pos());
        if self.grab.get().is_none() {
            self.update_hover(&path);
        }
        if matches!(event, MouseEvent::Move { .. }) {
            // A plain move reaches no handler, except a nested router's: it
            // routes the move as hover in its own tree.
            if let Some(&(index, part)) = path.last()
                && self.router_at(index).is_some()
                && self.takes_input(index)
            {
                let ctx = self.context(index, part);
                let local = self.map_event(index, event);
                self.node(index).control.handle_mouse(&local, &ctx);
            }
            return EventResponse::ignored(self.focused());
        }
        let presses = matches!(event, MouseEvent::Down { .. } | MouseEvent::Click { .. });
        let Some(&(index, part)) = path.last() else {
            if presses {
                self.change_focus(None);
            }
            return EventResponse::ignored(self.focused());
        };
        if !self.takes_input(index) {
            // Consumed, naming the disabled node that took it.
            return EventResponse::handled(self.node(index).id, part, None, self.focused());
        }
        if presses && self.node(index).flags.contains(NodeFlags::FOCUSABLE) {
            self.change_focus(Some(index));
        }
        if let MouseEvent::Down { button, pos } = event {
            self.set_grab(Some(Grab {
                index,
                button,
                start_pos: pos,
                press_modifiers: self.modifiers.get(),
                part,
                kept: false,
                pressed_at: self.time.get(),
            }));
        }
        let ctx = self.context(index, part);
        let node = self.node(index);
        let action = node
            .control
            .handle_mouse(&self.map_event(index, event), &ctx);
        // A wheel the node did not use scrolls the pane around it.
        if action.is_none()
            && let Some(pane) = self.wheel(index, &event)
        {
            return EventResponse::handled(
                self.node(pane).id,
                ControlPart::Body,
                None,
                self.focused(),
            );
        }
        // A press that focused something inside a nested router moves this
        // router's focus to it, so only one node is ever focused.
        if presses
            && let Some(inner) = self.router_at(index)
            && inner.focused().is_some()
        {
            self.change_focus(Some(index));
        }
        EventResponse::handled(node.id, part, action, self.focused())
    }

    /// Who receives input at the root right now.
    fn input_owner(&self) -> Owner {
        match self.modal_stack() {
            Some((id, stack)) if !self.flags(id).contains(NodeFlags::HIDDEN) => {
                stack.top_serial().map_or(Owner::App, Owner::Layer)
            }
            _ => Owner::App,
        }
    }

    /// Track each button's press and say whether this event is the rest of a
    /// press another owner took: a layer that closed, a layer pushed over the
    /// app mid-press, or the layer beneath a closed one must not get it.
    fn press_belongs_elsewhere(&self, event: &MouseEvent) -> bool {
        let now = self.input_owner();
        let mut presses = self.presses.borrow_mut();
        // A release is followed by at most its Click; anything else ends it.
        presses.retain(|p| {
            !p.released || matches!(*event, MouseEvent::Click { button, .. } if button == p.button)
        });
        let entry = event
            .button()
            .and_then(|b| presses.iter().position(|p| p.button == b));
        match *event {
            MouseEvent::Down { button, .. } => {
                if let Some(i) = entry {
                    presses.remove(i);
                }
                presses.push(Press {
                    button,
                    owner: now,
                    released: false,
                });
                false
            }
            MouseEvent::Up { .. } => entry.is_some_and(|i| {
                presses[i].released = true;
                presses[i].owner != now
            }),
            MouseEvent::Click { .. } => entry.is_some_and(|i| presses.remove(i).owner != now),
            MouseEvent::Drag { .. } => entry.is_some_and(|i| presses[i].owner != now),
            _ => false,
        }
    }

    /// Deliver a key: Tab and BackTab move the focus, Escape clears it, and
    /// every other key goes to the focused node.
    pub fn deliver_keyboard(&self, event: KeyboardEvent) -> EventResponse {
        if let Some(resp) = self.run_filters(InputEvent::Keyboard(event)) {
            return resp;
        }
        if let Some(resp) = self.run_layers(InputEvent::Keyboard(event)) {
            return resp;
        }
        if let Some(key @ (Key::Tab | Key::BackTab | Key::Escape)) = event.key() {
            if !event.is_down() {
                return EventResponse::ignored(self.focused());
            }
            if key == Key::Escape {
                self.change_focus(None);
                return EventResponse::consumed(None, None);
            }
            self.tab_step(key == Key::Tab, true);
            return EventResponse::consumed(None, self.focused());
        }
        let Some(index) = self.focus.get() else {
            return EventResponse::ignored(None);
        };
        let ctx = self.context(index, ControlPart::Body);
        let node = self.node(index);
        let action = node.control.handle_keyboard(&event, &ctx);
        // A key the focused node did not use may page the pane around it.
        if action.is_none()
            && let Some(pane) = self.pane_key(index, &event)
        {
            return EventResponse::handled(
                self.node(pane).id,
                ControlPart::Body,
                None,
                self.focused(),
            );
        }
        EventResponse::handled(node.id, ControlPart::Body, action, self.focused())
    }

    /// Deliver a gesture to the innermost node under the last pointer.
    pub fn deliver_gesture(&self, event: GestureEvent) -> EventResponse {
        if let Some(resp) = self.run_filters(InputEvent::Gesture(event)) {
            return resp;
        }
        if let Some(resp) = self.run_layers(InputEvent::Gesture(event)) {
            return resp;
        }
        let path = self
            .pointer
            .get()
            .map(|p| self.hit_path(p))
            .unwrap_or_default();
        let Some(&(index, part)) = path.last() else {
            return EventResponse::ignored(self.focused());
        };
        if !self.takes_input(index) {
            return EventResponse::handled(self.node(index).id, part, None, self.focused());
        }
        let ctx = self.context(index, part);
        let node = self.node(index);
        let action = node.control.handle_gesture(&event, &ctx);
        EventResponse::handled(node.id, part, action, self.focused())
    }

    /// Run the filter chain, if this router was given one. `None` means route.
    fn run_filters(&self, event: InputEvent) -> Option<EventResponse> {
        let filters = self.filters.as_ref()?;
        let ctx = FilterContext {
            pointer: self.pointer.get(),
            modifiers: self.modifiers.get(),
            focused: self.focused(),
            grab: self.grab.get().map(|g| self.node(g.index).id),
        };
        match filters.run(&event, &ctx) {
            Filtered::Pass => None,
            Filtered::Consumed(action) => Some(EventResponse::consumed(action, self.focused())),
            Filtered::Redirect(id) => Some(self.deliver_redirected(id, event)),
        }
    }

    /// Run the layer chain: the installed modal stack's top layer, if any
    /// layer exists. `None` means route as usual.
    fn run_layers(&self, event: InputEvent) -> Option<EventResponse> {
        let (stack_id, stack) = self.modal_stack()?;
        // A hidden stack draws nothing, so it traps nothing either.
        let stack_flags = self.flags(stack_id);
        if stack_flags.contains(NodeFlags::HIDDEN) {
            return None;
        }
        if stack_flags.contains(NodeFlags::DISABLED) {
            // A disabled stack is inert: its layers take nothing, and while
            // any is up the app beneath gets nothing either.
            return stack
                .state()
                .captures_input()
                .then(|| EventResponse::consumed(None, self.focused()));
        }
        let ctx = FilterContext {
            pointer: self.pointer.get(),
            modifiers: self.modifiers.get(),
            focused: self.focused(),
            grab: self.grab.get().map(|g| self.node(g.index).id),
        };
        let outcome = stack.route(event, &ctx, self.modifiers.get())?;
        // While a layer is up the app's nodes are under it: nothing of them
        // stays hovered or grabbed.
        if self.hover.get().is_some() {
            self.update_hover(&[]);
        }
        if self.grab.get().is_some() {
            self.set_grab(None);
        }
        Some(match outcome {
            crate::modal::LayerOutcome::Consumed(action) => {
                EventResponse::consumed(action, self.focused())
            }
            crate::modal::LayerOutcome::Handled(action) => {
                EventResponse::handled(stack_id, ControlPart::Body, action, self.focused())
            }
        })
    }

    /// Let go of the press grab without telling anything (a layer opened
    /// over this router).
    pub(crate) fn cancel_grab(&self) {
        self.end_bar_grabs();
        self.set_grab(None);
    }

    /// A held scrollbar thumb, on a pane or a `Scrollbar` node, is let go
    /// of as the press goes away.
    fn end_bar_grabs(&self) {
        if let Some((pane, _)) = self.bar_drag.take()
            && let Some(bar) = self.scroll_at(pane).and_then(|p| p.scrollbar())
        {
            bar.cancel();
        }
        if let Some(grab) = self.grab.get() {
            let any: &dyn Any = self.node(grab.index).control.as_ref();
            if let Some(bar) = any.downcast_ref::<Scrollbar>() {
                bar.state().cancel();
            }
        }
    }

    /// A layer was pushed: the app's nodes beneath stop being hovered or
    /// grabbed.
    pub(crate) fn layer_opened(&self) {
        self.update_hover(&[]);
        self.end_bar_grabs();
        self.set_grab(None);
    }

    /// Deliver `event` to one node alone: no focus change, no grab, no Tab or
    /// Escape handling. A missing node, and any modifier change, are consumed.
    fn deliver_redirected(&self, id: NodeId, event: InputEvent) -> EventResponse {
        let focused = self.focused();
        let Some(index) = self.index(id) else {
            return EventResponse::consumed(None, focused);
        };
        if self.grab.get().is_some_and(|g| g.index != index) {
            self.set_grab(None);
        }
        if matches!(event, InputEvent::Modifiers(_)) {
            return EventResponse::consumed(None, focused);
        }
        if !self.takes_input(index) {
            // A disabled or hidden node takes nothing, redirected or not.
            if !self
                .hover
                .get()
                .is_some_and(|(h, _)| self.hover_reachable(h))
            {
                self.update_hover(&[]);
            }
            return EventResponse::handled(id, ControlPart::Body, None, focused);
        }
        let part_at = |pos: Option<[f32; 2]>| {
            pos.and_then(|p| self.node(index).control.hit_test(self.local(index, p)))
                .map(|(part, _)| part)
        };
        let node = self.node(index);
        match event {
            InputEvent::Mouse(mouse) => {
                let hit = part_at(Some(mouse.pos()));
                match hit {
                    Some(part) => {
                        // The target and its ancestors, outermost first, so
                        // HOVER_WITHIN stays on the chain.
                        let mut path: Vec<Hit> = self
                            .chain(index)
                            .into_iter()
                            .rev()
                            .map(|i| {
                                let p = self
                                    .node(i)
                                    .control
                                    .hit_test(self.local(i, mouse.pos()))
                                    .map_or(ControlPart::Body, |(p, _)| p);
                                (i, p)
                            })
                            .collect();
                        if let Some(last) = path.last_mut() {
                            last.1 = part;
                        }
                        self.update_hover(&path);
                    }
                    None => self.update_hover(&[]),
                }
                let part = hit.unwrap_or(ControlPart::Body);
                let ctx = self.context(index, part);
                if let MouseEvent::Up { button, .. } = mouse
                    && self
                        .grab
                        .get()
                        .is_some_and(|g| g.index == index && g.button == button)
                {
                    self.set_grab(None);
                }
                let action = node
                    .control
                    .handle_mouse(&self.map_event(index, mouse), &ctx);
                self.follow_inner_focus(index);
                EventResponse::handled(id, part, action, self.focused())
            }
            InputEvent::Keyboard(key) => {
                let ctx = self.context(index, ControlPart::Body);
                let action = node.control.handle_keyboard(&key, &ctx);
                self.follow_inner_focus(index);
                EventResponse::handled(id, ControlPart::Body, action, self.focused())
            }
            InputEvent::Gesture(gesture) => {
                let part = part_at(self.pointer.get()).unwrap_or(ControlPart::Body);
                let ctx = self.context(index, part);
                let action = node.control.handle_gesture(&gesture, &ctx);
                self.follow_inner_focus(index);
                EventResponse::handled(id, part, action, self.focused())
            }
            InputEvent::Modifiers(_) => EventResponse::consumed(None, focused),
        }
    }

    /// If the nested router at `index` now holds a focus of its own, move
    /// this router's focus to it, so only one node is ever focused.
    fn follow_inner_focus(&self, index: usize) {
        if self.focus.get() != Some(index)
            && self
                .router_at(index)
                .is_some_and(|inner| inner.focused().is_some())
        {
            self.change_focus(Some(index));
        }
    }

    /// Whether a node can hold the focus: focusable and taking input.
    fn can_focus(&self, index: usize) -> bool {
        if !self.takes_input(index) {
            return false;
        }
        let flags = self.node(index).flags;
        flags.contains(NodeFlags::FOCUSABLE)
            || self.router_at(index).is_some_and(|inner| {
                flags.contains(NodeFlags::TAB_THROUGH) || inner.focused().is_some()
            })
    }

    /// Whether hit testing could still reach a hovered node: it is not
    /// hidden, and no ancestor is hidden or disabled (a disabled node itself
    /// is still hit, as the target).
    fn hover_reachable(&self, index: usize) -> bool {
        if self.node(index).flags.contains(NodeFlags::HIDDEN) {
            return false;
        }
        let mut at = self.node(index).parent;
        while let Some(i) = at {
            let node = self.node(i);
            if node
                .flags
                .intersects(NodeFlags::DISABLED | NodeFlags::HIDDEN)
            {
                return false;
            }
            at = node.parent;
        }
        true
    }

    /// Whether a router has any Tab stop that can really take the focus.
    fn has_stops(&self) -> bool {
        let order: Vec<usize> = self.tab_order().clone();
        order.iter().any(|&i| self.is_stop(i))
    }

    /// Whether a node in the Tab order can really take the focus: a nested
    /// router only if it has stops of its own, anything else if focusable.
    fn is_stop(&self, index: usize) -> bool {
        match self.router_at(index) {
            Some(inner) => inner.has_stops(),
            None => self.node(index).flags.contains(NodeFlags::FOCUSABLE),
        }
    }

    /// The context handed to the node at `index` for an event on `part`.
    fn context(&self, index: usize, part: ControlPart) -> EventContext {
        let node = self.node(index);
        let press = self
            .grab
            .get()
            .filter(|g| g.index == index)
            .map(|g| g.press_modifiers);
        let mut ctx = EventContext::new(part)
            .with_modifiers(self.modifiers.get())
            .with_press_modifiers(press);
        ctx.flags = node.flags;
        ctx.state = node.state.get();
        ctx.fingers = self.fingers.get();
        ctx.pair_lifted_at = self.pair_lifted_at.get();
        ctx
    }

    /// How many fingers are down now; the host calls it when the count
    /// changes (a [`TouchTracker`](crate::TouchTracker) says when), before
    /// delivering the events of that touch. 0 or 1 is the plain pointer.
    /// Every [`EventContext`] carries the count and when a pair last
    /// lifted; a press that saw 2 or more fingers gives no `Click`. Routers
    /// nested in this one are told too.
    pub fn set_fingers(&self, count: u8) {
        let before = self.fingers.get();
        if before >= 2 && count < 2 {
            self.pair_lifted_at.set(Some(self.time.get()));
        }
        if count >= 2 {
            self.multi_press.set(true);
        }
        self.fingers.set(count);
        for node in self.nodes.iter().flatten() {
            let any: &dyn Any = node.control.as_ref();
            if let Some(inner) = any.downcast_ref::<Router>() {
                inner.set_fingers(count);
            }
        }
    }

    /// The fingers down, as last set.
    pub fn fingers(&self) -> u8 {
        self.fingers.get()
    }

    /// The nodes under `pos`, outermost first, each with the part it gave:
    /// the roots last to first, then the hit node's children last to first,
    /// down to the deepest hit. Hidden subtrees are skipped; the descent stops
    /// at a disabled node, which is then the target.
    ///
    /// Each level is tested in its own coordinates: below a scroll pane, the
    /// point moves by the pane's offset, and the pane's children are reached
    /// only through its viewport.
    fn hit_path(&self, pos: [f32; 2]) -> Vec<Hit> {
        let mut path = Vec::new();
        let mut level: &[usize] = &self.roots;
        let mut pos = pos;
        loop {
            let hit = level.iter().rev().find_map(|&i| {
                let node = self.node(i);
                if node.flags.contains(NodeFlags::HIDDEN) {
                    return None;
                }
                node.control.hit_test(pos).map(|(part, _)| (i, part))
            });
            let Some((index, part)) = hit else {
                return path;
            };
            path.push((index, part));
            let node = self.node(index);
            if node.flags.contains(NodeFlags::DISABLED) {
                return path;
            }
            if let Some(pane) = self.scroll_at(index) {
                pos = add(pos, pane.drawn_offset());
            }
            level = &node.children;
        }
    }

    /// Whether a node and every ancestor can take input (not disabled, not
    /// hidden).
    fn takes_input(&self, index: usize) -> bool {
        let mut at = Some(index);
        while let Some(i) = at {
            let node = self.node(i);
            if node
                .flags
                .intersects(NodeFlags::DISABLED | NodeFlags::HIDDEN)
            {
                return false;
            }
            at = node.parent;
        }
        true
    }

    /// The node and its ancestors, innermost first.
    fn chain(&self, index: usize) -> Vec<usize> {
        let mut chain = Vec::new();
        let mut at = Some(index);
        while let Some(i) = at {
            chain.push(i);
            at = self.node(i).parent;
        }
        chain
    }

    fn set_state(&self, index: usize, flag: NodeState, on: bool) {
        let node = self.node(index);
        node.state.set(node.state.get().with(flag, on));
    }

    /// Move the focus, keeping FOCUSED and FOCUS_WITHIN along both chains and
    /// telling the old node `Lost` and the new one `Gained`.
    fn change_focus(&self, new: Option<usize>) {
        let old = self.focus.get();
        if old == new {
            return;
        }
        let old_chain = old.map(|i| self.chain(i)).unwrap_or_default();
        let new_chain = new.map(|i| self.chain(i)).unwrap_or_default();
        self.focus.set(new);
        for &i in &old_chain {
            if !new_chain.contains(&i) || Some(i) == old {
                self.set_state(i, NodeState::FOCUSED | NodeState::FOCUS_WITHIN, false);
            }
        }
        for (depth, &i) in new_chain.iter().enumerate() {
            let (on, off) = if depth == 0 {
                (NodeState::FOCUSED, NodeState::FOCUS_WITHIN)
            } else {
                (NodeState::FOCUS_WITHIN, NodeState::FOCUSED)
            };
            self.set_state(i, off, false);
            self.set_state(i, on, true);
        }
        if let Some(i) = old {
            self.node(i).control.handle_focus(FocusEvent::Lost);
        }
        if let Some(i) = new {
            self.node(i).control.handle_focus(FocusEvent::Gained);
        }
    }

    /// Move the hover to `path` (outermost first, as `hit_path` gives it):
    /// nodes left are told `set_hover(None)` innermost first, nodes entered
    /// `set_hover(Some(part))` outermost first, and the target alone when only
    /// its part changed. HOVERED and HOVER_WITHIN follow.
    fn update_hover(&self, path: &[Hit]) {
        let old = self.hover.get();
        let old_chain = old.map(|(i, _)| self.chain(i)).unwrap_or_default();
        let new_target = path.last().copied();
        if old.map(|(i, _)| i) == new_target.map(|(i, _)| i) {
            if let (Some((i, old_part)), Some((_, part))) = (old, new_target)
                && old_part != part
            {
                self.node(i).control.set_hover(Some(part));
                self.hover.set(Some((i, part)));
            }
            return;
        }
        let new_set: Vec<usize> = path.iter().map(|&(i, _)| i).collect();
        for &i in &old_chain {
            if !new_set.contains(&i) {
                self.set_state(i, NodeState::HOVERED | NodeState::HOVER_WITHIN, false);
                self.node(i).control.set_hover(None);
            }
        }
        let last = path.len().saturating_sub(1);
        for (depth, &(i, part)) in path.iter().enumerate() {
            let flag = if depth == last {
                NodeState::HOVERED
            } else {
                NodeState::HOVER_WITHIN
            };
            let entered = !old_chain.contains(&i);
            if depth != last {
                self.set_state(i, NodeState::HOVERED, false);
            } else if !entered {
                self.set_state(i, NodeState::HOVER_WITHIN, false);
            }
            self.set_state(i, flag, true);
            if entered {
                self.node(i).control.set_hover(Some(part));
            }
        }
        self.hover.set(new_target);
    }

    fn set_grab(&self, grab: Option<Grab>) {
        if let Some(old) = self.grab.get() {
            self.set_state(old.index, NodeState::GRABBED, false);
        }
        if let Some(new) = grab {
            self.set_state(new.index, NodeState::GRABBED, true);
        }
        self.grab.set(grab);
    }

    /// The focus stops, in pre-order: focusable, not disabled, not inside a
    /// hidden or disabled subtree. Rebuilt only after it was marked stale.
    fn tab_order(&self) -> std::cell::Ref<'_, Vec<usize>> {
        if self.tab_stale.get() {
            let mut order = self.tab_order.borrow_mut();
            order.clear();
            let mut stack: Vec<usize> = self.roots.iter().rev().copied().collect();
            while let Some(index) = stack.pop() {
                let node = self.node(index);
                if node
                    .flags
                    .intersects(NodeFlags::HIDDEN | NodeFlags::DISABLED)
                {
                    continue;
                }
                if node
                    .flags
                    .intersects(NodeFlags::FOCUSABLE | NodeFlags::TAB_THROUGH)
                {
                    order.push(index);
                }
                stack.extend(node.children.iter().rev().copied());
            }
            self.tab_stale.set(false);
        }
        self.tab_order.borrow()
    }

    /// The router a node is, if it is a nested router.
    fn router_at(&self, index: usize) -> Option<&Router> {
        let any: &dyn Any = self.node(index).control.as_ref();
        any.downcast_ref::<Router>()
    }

    /// The scroll pane a node is, if it is one.
    fn scroll_at(&self, index: usize) -> Option<&ScrollPane> {
        let any: &dyn Any = self.node(index).control.as_ref();
        any.downcast_ref::<ScrollPane>()
    }

    /// Move the focus one Tab stop forward (or back). With `wrap`, it wraps
    /// at the ends; without, it returns false at an end instead of moving
    /// (for a router whose stops a parent walks through).
    ///
    /// A focused nested router keeps the step: one that traps Tab (no
    /// `TAB_THROUGH` on its node) cycles its own stops; one with
    /// `TAB_THROUGH` steps inside and lets the focus go on only at its end.
    /// A `TAB_THROUGH` router reached by stepping is entered at its first
    /// (or last) stop, and skipped if it has none.
    fn tab_step(&self, forward: bool, wrap: bool) -> bool {
        if let Some(focused) = self.focus.get()
            && let Some(inner) = self.router_at(focused)
        {
            // A trapping router cycles its own stops; one with no stop lets
            // the focus go on.
            if !self.node(focused).flags.contains(NodeFlags::TAB_THROUGH)
                && inner.tab_step(forward, true)
            {
                return true;
            }
            if inner.tab_step(forward, false) {
                return true;
            }
            inner.set_focus(None);
        }
        let order: Vec<usize> = self.tab_order().clone();
        let n = order.len();
        let mut at = self
            .focus
            .get()
            .and_then(|f| order.iter().position(|&i| i == f));
        for _ in 0..n {
            let next = match at {
                Some(p) => {
                    let stepped = if forward {
                        (p + 1 < n).then_some(p + 1)
                    } else {
                        p.checked_sub(1)
                    };
                    match stepped {
                        Some(q) => q,
                        None if !wrap => return false,
                        None if forward => 0,
                        None => n - 1,
                    }
                }
                None if forward => 0,
                None => n - 1,
            };
            at = Some(next);
            let candidate = order[next];
            if let Some(inner) = self.router_at(candidate)
                && self.node(candidate).flags.contains(NodeFlags::TAB_THROUGH)
            {
                inner.set_focus(None);
                if !inner.tab_step(forward, false) {
                    continue;
                }
            } else if let Some(inner) = self.router_at(candidate)
                && !inner.has_stops()
            {
                continue;
            } else if self.router_at(candidate).is_none()
                && !self.node(candidate).flags.contains(NodeFlags::FOCUSABLE)
            {
                continue;
            }
            self.change_focus(Some(candidate));
            self.bring_into_view(candidate);
            return true;
        }
        if wrap {
            self.change_focus(None);
        }
        false
    }
}

/// A router is a layer: a node another router hands events to, which then
/// routes them in its own tree with its own focus, hover and grab.
impl crate::control::HostedControl for Router {
    /// The union of its visible roots' bounds.
    fn bounds(&self) -> crate::rect::Rect {
        let mut bounds: Option<crate::rect::Rect> = None;
        for &r in &self.roots {
            let node = self.node(r);
            if node.flags.contains(NodeFlags::HIDDEN) {
                continue;
            }
            let b = node.control.bounds();
            bounds = Some(match bounds {
                None => b,
                Some(a) => {
                    let x = a.x.min(b.x);
                    let y = a.y.min(b.y);
                    crate::rect::Rect::new(
                        x,
                        y,
                        a.right().max(b.right()) - x,
                        a.bottom().max(b.bottom()) - y,
                    )
                }
            });
        }
        bounds.unwrap_or_default()
    }

    /// Hit where any of its nodes would be hit.
    fn hit_test(&self, pos: [f32; 2]) -> Option<(ControlPart, f32)> {
        (!self.hit_path(pos).is_empty()).then_some((ControlPart::Body, 0.0))
    }

    fn handle_mouse(&self, event: &MouseEvent, ctx: &EventContext) -> Option<ControlAction> {
        self.set_modifiers(ctx.modifiers);
        self.deliver_mouse(*event).action
    }

    fn handle_keyboard(&self, event: &KeyboardEvent, ctx: &EventContext) -> Option<ControlAction> {
        self.set_modifiers(ctx.modifiers);
        self.deliver_keyboard(*event).action
    }

    fn handle_gesture(&self, event: &GestureEvent, ctx: &EventContext) -> Option<ControlAction> {
        self.set_modifiers(ctx.modifiers);
        self.deliver_gesture(*event).action
    }

    fn set_hover(&self, hover: Option<ControlPart>) {
        if hover.is_none() {
            self.clear_hover();
        }
    }

    fn handle_focus(&self, event: FocusEvent) {
        if event == FocusEvent::Lost {
            self.set_focus(None);
        }
    }

    /// Whatever its grabbed node says.
    fn claims_drag(&self, _part: ControlPart) -> bool {
        self.grab
            .get()
            .is_some_and(|g| self.node(g.index).control.claims_drag(g.part))
    }
}

/// Scroll panes (docs/design/20261023_02_SCROLL_PANE_PLAN.md).
impl Router {
    /// Move time on by `dt_secs`: flings, overscroll springs and scroll
    /// indicators move on, in this router and in the routers nested in it.
    /// Returns whether anything is still moving or fading, so the host keeps
    /// drawing frames while it is.
    pub fn advance(&self, dt_secs: f32) -> bool {
        self.clocked.set(true);
        let dt = dt_secs.max(0.0);
        let now = self.time.get() + f64::from(dt);
        self.time.set(now);
        let theme = self.scroll_theme.get();
        let bar_theme = self.scrollbar_theme.get();
        // Scrollbars' clocks move on, each fed first so a pane that stopped
        // is not counted as scrolling for this step.
        for node in self.nodes.iter().flatten() {
            let any: &dyn Any = node.control.as_ref();
            if let Some(pane) = any.downcast_ref::<ScrollPane>()
                && let Some(bar) = pane.scrollbar()
            {
                pane.feed_scrollbar(&bar_theme, &theme, now);
                bar.with(|b| b.tick(dt));
            }
        }
        self.update_panes();
        let mut busy = false;
        for node in self.nodes.iter().flatten() {
            let any: &dyn Any = node.control.as_ref();
            if let Some(pane) = any.downcast_ref::<ScrollPane>() {
                self.resolve_stops(pane);
                let limit = pane.overscroll_limit();
                let shows = pane.shows_indicator();
                let fling = pane.fling_profile(&theme);
                busy |= pane.state().with(|s| {
                    let moved = s.tick(dt, now, &theme, &fling, limit);
                    moved
                        || s.is_coasting(&fling)
                        || (shows && s.indicator_alpha(now, &theme, &fling) > 0.0)
                });
                if let Some(bar) = pane.scrollbar() {
                    pane.feed_scrollbar(&bar_theme, &theme, now);
                    busy |= bar.with(|b| b.busy());
                }
            } else if let Some(bar) = any.downcast_ref::<Scrollbar>() {
                busy |= bar.state().advance(dt);
            } else if let Some(inner) = any.downcast_ref::<Router>() {
                busy |= inner.advance(dt);
            }
        }
        busy
    }

    /// Scroll a pane to `offset` (its component along the pane's axis,
    /// clamped to the range), stopping any fling. A sticky pane follows its
    /// edge again when this reaches it.
    pub fn scroll_to(&self, pane: NodeId, offset: [f32; 2]) {
        let Some(index) = self.index(pane) else {
            return;
        };
        let Some(p) = self.scroll_at(index) else {
            return;
        };
        self.update_pane(index, p);
        let now = self.time.get();
        p.state().with(|s| s.scroll_to(p.axis().of(offset), now));
    }

    /// Scroll a pane by `delta` (positive: towards the end of the content).
    pub fn scroll_by(&self, pane: NodeId, delta: [f32; 2]) {
        let Some(index) = self.index(pane) else {
            return;
        };
        let Some(p) = self.scroll_at(index) else {
            return;
        };
        self.update_pane(index, p);
        let now = self.time.get();
        p.state().with(|s| {
            let to = s.offset() + p.axis().of(delta);
            s.scroll_to(to, now);
        });
    }

    /// Scroll every pane above `node` the least that brings it into view:
    /// all of it when it fits, else its leading edge.
    pub fn scroll_into_view(&self, node: NodeId) {
        if let Some(index) = self.index(node) {
            self.bring_into_view(index);
        }
    }

    /// A screen point in `node`'s coordinates: the screen's, plus the offset
    /// of every pane above it.
    pub fn to_content(&self, node: NodeId, screen: [f32; 2]) -> [f32; 2] {
        self.index(node)
            .map_or(screen, |index| self.local(index, screen))
    }

    /// `node`'s bounds on the screen, clipped by every pane above it; `None`
    /// when none of it is in view or it is hidden.
    pub fn visible_bounds(&self, node: NodeId) -> Option<Rect> {
        let index = self.index(node)?;
        if !self.shown(index) {
            return None;
        }
        let mut rect = self.node(index).control.bounds();
        let mut at = self.node(index).parent;
        while let Some(i) = at {
            if let Some(p) = self.scroll_at(i) {
                let d = p.drawn_offset();
                rect.x -= d[0];
                rect.y -= d[1];
                rect = intersect(rect, p.viewport());
                if rect.w <= 0.0 || rect.h <= 0.0 {
                    return None;
                }
            }
            at = self.node(i).parent;
        }
        Some(rect)
    }

    /// Whether neither a node nor any ancestor is hidden.
    fn shown(&self, index: usize) -> bool {
        self.chain(index)
            .iter()
            .all(|&i| !self.node(i).flags.contains(NodeFlags::HIDDEN))
    }

    /// What turns a screen point into the coordinates of the node at
    /// `index`: the drawn offsets of the panes above it.
    fn shift_of(&self, index: usize) -> [f32; 2] {
        let mut shift = [0.0, 0.0];
        let mut at = self.node(index).parent;
        while let Some(i) = at {
            if let Some(p) = self.scroll_at(i) {
                shift = add(shift, p.drawn_offset());
            }
            at = self.node(i).parent;
        }
        shift
    }

    /// A screen point in the coordinates of the node at `index`.
    fn local(&self, index: usize, pos: [f32; 2]) -> [f32; 2] {
        add(pos, self.shift_of(index))
    }

    /// A pointer event in the coordinates of the node at `index`.
    fn map_event(&self, index: usize, event: MouseEvent) -> MouseEvent {
        let s = self.shift_of(index);
        if s == [0.0, 0.0] {
            return event;
        }
        match event {
            MouseEvent::Move { pos } => MouseEvent::Move { pos: add(pos, s) },
            MouseEvent::Down { pos, button } => MouseEvent::Down {
                pos: add(pos, s),
                button,
            },
            MouseEvent::Up { pos, button } => MouseEvent::Up {
                pos: add(pos, s),
                button,
            },
            MouseEvent::Click { pos, button } => MouseEvent::Click {
                pos: add(pos, s),
                button,
            },
            MouseEvent::Scroll { pos, delta } => MouseEvent::Scroll {
                pos: add(pos, s),
                delta,
            },
            MouseEvent::ScrollPixels { pos, delta } => MouseEvent::ScrollPixels {
                pos: add(pos, s),
                delta,
            },
            MouseEvent::Drag {
                start_pos,
                current_pos,
                delta,
                button,
            } => MouseEvent::Drag {
                start_pos: add(start_pos, s),
                current_pos: add(current_pos, s),
                delta,
                button,
            },
        }
    }

    /// Bring every visible pane's range up to date.
    fn update_panes(&self) {
        for (index, slot) in self.nodes.iter().enumerate() {
            let Some(node) = slot else {
                continue;
            };
            let any: &dyn Any = node.control.as_ref();
            if let Some(pane) = any.downcast_ref::<ScrollPane>()
                && self.shown(index)
            {
                self.update_pane(index, pane);
            }
        }
    }

    /// Ask the source of a pane's sections for those in or near its window
    /// with no fresh drawing, and keep them. A reported height that changes
    /// the list re-anchors the pane at once, and the sections then in view
    /// are drawn too (one more round, no more).
    fn render_sections(&self, index: usize, pane: &ScrollPane, ctx: &DrawContext) {
        let Some(content) = pane.sections() else {
            return;
        };
        let axis = pane.axis();
        let width = pane.viewport().w;
        let mut done: HashSet<SectionId> = HashSet::new();
        let mut prefetched = 0;
        for _ in 0..2 {
            let len = axis.span(pane.viewport()).1;
            let start = axis.of(pane.drawn_offset());
            let jobs = content.prepare(width, &ctx.theme, start, len, &done, prefetched);
            if jobs.is_empty() {
                return;
            }
            prefetched += jobs.iter().filter(|j| j.ahead).count();
            done.extend(jobs.iter().map(|j| j.id));
            if !content.render(&jobs, width, ctx) {
                return;
            }
            self.update_pane(index, pane);
        }
    }

    /// Scroll a pane so section `id`'s top is at the window's top, clamped
    /// to the range and stopping a fling, as [`Router::scroll_to`] does.
    /// Returns `false` when the pane has no sections or no such section.
    pub fn scroll_to_section(&self, pane: NodeId, id: SectionId) -> bool {
        let Some(index) = self.index(pane) else {
            return false;
        };
        let Some(p) = self.scroll_at(index) else {
            return false;
        };
        let Some(top) = p.sections().and_then(|c| c.offset_of(id)) else {
            return false;
        };
        self.update_pane(index, p);
        let now = self.time.get();
        p.state().with(|s| s.scroll_to(top, now));
        // Anchor on what is in view now, not where it was.
        self.record_section_anchors(p);
        true
    }

    /// Keep the sections in a pane's window, with their tops, as its
    /// section anchors.
    fn record_section_anchors(&self, pane: &ScrollPane) {
        let Some(content) = pane.sections() else {
            return;
        };
        let (_, vlen) = pane.axis().span(pane.viewport());
        let offset = pane.state().with(|s| s.offset());
        let anchors = content.tops_in(offset, offset + vlen.max(f32::MIN_POSITIVE));
        pane.state().with(|s| s.section_anchors = anchors);
    }

    /// One pane's range: the content's length from the app, the children
    /// or the sections, then anchoring, then the offset clamped, then the
    /// anchors for next time.
    fn update_pane(&self, index: usize, pane: &ScrollPane) {
        let axis = pane.axis();
        let (vlead, vlen) = axis.span(pane.viewport());
        let children: Vec<(NodeId, Rect)> = self
            .node(index)
            .children
            .iter()
            .map(|&c| self.node(c))
            .filter(|n| !n.flags.contains(NodeFlags::HIDDEN))
            .map(|n| (n.id, n.control.bounds()))
            .collect();
        let sections = pane.sections();
        let content = match pane.content_size() {
            Some(size) => axis.of(size),
            None => children
                .iter()
                .map(|&(_, b)| {
                    let (lead, len) = axis.span(b);
                    lead + len - vlead
                })
                .fold(sections.map_or(0.0, |c| c.total_height()), f32::max),
        }
        .max(0.0);
        let max = (content - vlen).max(0.0);
        // Where the section anchors are now (read outside the pane's lock).
        let section_moved = sections.and_then(|c| {
            let anchors = pane.state().with(|s| s.section_anchors.clone());
            let ids: Vec<SectionId> = anchors.iter().map(|&(id, _)| id).collect();
            c.tops_of(&ids)
                .into_iter()
                .zip(&anchors)
                .find_map(|(now, &(_, then))| now.map(|t| t - then))
        });
        let held = pane.scrollbar().is_some_and(|b| b.is_held());
        pane.state().with(|s| {
            let anchoring =
                pane.anchoring() && !s.is_following() && !s.is_dragged() && s.offset() > 0.0;
            // Scrolled into the content, the section the reader sees stays
            // where it is when sections before it change height; while the
            // thumb is held the shift waits for its release.
            let mut by_section = false;
            if let Some(d) = section_moved
                && d != 0.0
                && anchoring
            {
                by_section = true;
                if held {
                    s.held_shift += d;
                } else {
                    s.shift(d);
                }
            }
            if !held && s.held_shift != 0.0 {
                let d = std::mem::take(&mut s.held_shift);
                if anchoring {
                    s.shift(d);
                    by_section = true;
                }
            }
            // The children the reader sees stay where they are when content
            // above them changes.
            if !by_section
                && pane.anchoring()
                && !s.is_following()
                && !s.is_dragged()
                && s.offset() > 0.0
            {
                let moved = s.anchors.iter().find_map(|&(id, lead)| {
                    children
                        .iter()
                        .find(|&&(c, _)| c == id)
                        .map(|&(_, b)| axis.span(b).0 - lead)
                });
                if let Some(d) = moved
                    && d != 0.0
                {
                    s.shift(d);
                }
            }
            s.set_range(content, max);
            let (top, bottom) = (vlead + s.offset(), vlead + s.offset() + vlen);
            let mut anchors: Vec<(NodeId, f32)> = children
                .iter()
                .filter_map(|&(id, b)| {
                    let (lead, len) = axis.span(b);
                    (lead < bottom && lead + len > top).then_some((id, lead))
                })
                .collect();
            anchors.sort_by(|a, b| a.1.total_cmp(&b.1));
            s.anchors = anchors;
        });
        self.record_section_anchors(pane);
        if let Some(c) = pane.sections() {
            let (offset, following) = pane.state().with(|s| (s.offset(), s.is_following()));
            c.note_window(offset, vlen, following, held);
        }
        pane.feed_scrollbar(
            &self.scrollbar_theme.get(),
            &self.scroll_theme.get(),
            self.time.get(),
        );
    }

    /// Where a released fling on `pane` ends, by its profile's stop
    /// (the 18:31 EST amendment, items 3 and 4): a distance fling moved
    /// onto a boundary, or a counted flick's flight. A pane without
    /// sections, or a `Free` stop, keeps the fling as released.
    fn stop_fling(&self, pane: &ScrollPane, r: Release, p: &FlingProfile, pair: bool) {
        let Some(content) = pane.sections() else {
            return;
        };
        if content.is_empty() {
            return;
        }
        let state = pane.state();
        let (offset, max, carried) = state.with(|s| (s.offset(), s.max(), s.carried_flight.take()));
        let now = self.time.get();
        // Boundaries past the offset in the direction `dir`, nearest first.
        let ahead = |b: Boundaries, dir: f32| {
            let mut tops: Vec<(SectionId, usize, f32)> = content
                .boundary_tops(b)
                .into_iter()
                .filter(|&(_, _, t)| dir * (t.min(max) - offset) > 0.5)
                .collect();
            if dir < 0.0 {
                tops.reverse();
            }
            tops
        };
        let stop_at = |hit: Option<&(SectionId, usize, f32)>, dir: f32| match hit {
            Some(&(id, index, top)) => Some(Stop {
                target: Target::Section { id, index },
                top,
                id,
            }),
            None => content.locate(
                if dir > 0.0 {
                    Target::End
                } else {
                    Target::Start
                },
                dir,
            ),
        };
        match p.stop {
            FlingStop::Boundary { boundaries } => {
                let v = state.with(|s| s.fling());
                if v == 0.0 {
                    return;
                }
                let dir = -v.signum();
                let tops = ahead(boundaries, dir);
                let natural = offset + dir * v.abs() / p.decay;
                let Some(mut end) =
                    stop_at(tops.iter().find(|t| dir * (t.2 - natural) >= 0.0), dir)
                else {
                    return;
                };
                let speed =
                    |end: &Stop| (end.top.clamp(0.0, max) - offset).abs() * p.decay + p.min_speed;
                if speed(&end) > p.max_speed {
                    // The last boundary within reach.
                    let reach = (p.max_speed - p.min_speed) / p.decay;
                    let Some(hit) = tops.iter().rev().find(|t| dir * (t.2 - offset) <= reach)
                    else {
                        return;
                    };
                    let Some(e) = stop_at(Some(hit), dir) else {
                        return;
                    };
                    end = e;
                }
                if (end.top.clamp(0.0, max) - offset).abs() <= 0.5 {
                    return;
                }
                let s = speed(&end);
                state.with(|st| st.start_landing(end, dir, s));
            }
            FlingStop::Count { boundaries, skip } => {
                if !r.flick || r.v_r == 0.0 {
                    return;
                }
                let dir = -r.v_r.signum();
                let mut n = skip.count(r.v_r, pair);
                let mut added = false;
                let tops = ahead(boundaries, dir);
                if let Some((cdir, rem, target)) = carried
                    && cdir == dir
                    && r.quick
                {
                    // Its own count past the boundaries the stopped flight
                    // still had to pass (counted again from here, as the
                    // drag may have passed some).
                    let still = tops
                        .iter()
                        .position(|t| t.0 == target)
                        .map_or(rem, |k| k as u32 + 1);
                    n = (still + n).min(skip.two_finger_max);
                    added = true;
                }
                let path: Vec<(SectionId, usize, Option<f32>)> = tops
                    .iter()
                    .take(n as usize)
                    .map(|&(id, i, t)| (id, i, Some(t)))
                    .collect();
                let hit = (path.len() == n as usize).then(|| &tops[n as usize - 1]);
                let Some(end) = stop_at(hit, dir) else {
                    return;
                };
                if path.is_empty() && (end.top.clamp(0.0, max) - offset).abs() <= 0.5 {
                    return;
                }
                let flight = Flight::new(end, offset, max, skip.duration(n), path, n, dir);
                state.with(|s| {
                    s.start_flight(flight, now);
                    s.fling_events.push(if added {
                        FlingEvent::Retargeted { target: end.id }
                    } else {
                        FlingEvent::Counted { target: end.id, n }
                    });
                });
            }
            _ => {}
        }
    }

    /// Bring a pane's flight or landing up to date with its sections: the
    /// target's and the path's tops this frame, and a removed, split or
    /// merged target replaced (`Retargeted`).
    fn resolve_stops(&self, pane: &ScrollPane) {
        let Some(content) = pane.sections() else {
            return;
        };
        let (flight, landing) = pane.state().with(|s| {
            (
                s.flight
                    .as_ref()
                    .map(|f| (f.end, f.dir, f.path.iter().map(|p| p.0).collect::<Vec<_>>())),
                s.landing,
            )
        });
        if let Some((end, dir, ids)) = flight {
            let now = content.locate(end.target, dir);
            let tops = content.tops_of(&ids);
            pane.state().with(|s| {
                let Some(now) = now else {
                    s.flight = None;
                    return;
                };
                let Some(f) = s.flight.as_mut() else {
                    return;
                };
                f.end = now;
                for (p, t) in f.path.iter_mut().zip(tops) {
                    p.2 = t;
                }
                if now.id != end.id {
                    s.fling_events
                        .push(FlingEvent::Retargeted { target: now.id });
                }
            });
        }
        if let Some(l) = landing
            && let Some(now) = content.locate(l.end.target, l.dir)
        {
            pane.state().with(|s| {
                if let Some(land) = s.landing.as_mut() {
                    land.end = now;
                }
            });
        }
    }

    /// Apply the scrub the scrollbar of the pane at `index` asked for.
    fn apply_scrub(&self, index: usize) {
        let Some(p) = self.scroll_at(index) else {
            return;
        };
        let Some(bar) = p.scrollbar() else {
            return;
        };
        if let Some(to) = bar.with(|b| b.take_pending()) {
            let now = self.time.get();
            p.state().with(|s| s.scroll_to(to, now));
        }
    }

    /// The innermost pane on `path` whose scrollbar band holds `pos`.
    fn bar_at(&self, path: &[Hit], pos: [f32; 2]) -> Option<usize> {
        path.iter().rev().map(|&(i, _)| i).find(|&i| {
            let Some(p) = self.scroll_at(i) else {
                return false;
            };
            let Some(bar) = p.scrollbar() else {
                return false;
            };
            if !self.takes_input(i) {
                return false;
            }
            self.update_pane(i, p);
            let at = self.local(i, pos);
            bar.with(|b| b.band()).is_some_and(|r| r.contains(at))
        })
    }

    /// Scroll the panes above the node at `index` until it is in view.
    fn bring_into_view(&self, index: usize) {
        let now = self.time.get();
        let mut rect = self.node(index).control.bounds();
        let mut at = self.node(index).parent;
        while let Some(i) = at {
            if let Some(p) = self.scroll_at(i) {
                self.update_pane(i, p);
                let axis = p.axis();
                let (lead, len) = axis.span(rect);
                let (vlead, vlen) = axis.span(p.viewport());
                let off = p.state().with(|s| s.offset());
                let to = if len >= vlen || lead < vlead + off {
                    lead - vlead
                } else if lead + len > vlead + off + vlen {
                    lead + len - vlead - vlen
                } else {
                    off
                };
                if to != off {
                    p.state().with(|s| s.scroll_to(to, now));
                }
                let d = p.drawn_offset();
                rect.x -= d[0];
                rect.y -= d[1];
            }
            at = self.node(i).parent;
        }
    }

    fn pane_handled(&self, index: usize) -> EventResponse {
        EventResponse::handled(self.node(index).id, ControlPart::Body, None, self.focused())
    }

    /// Tap or scroll: a press inside a pane that moves past the touch slop
    /// along the pane's axis moves to the pane; a touch on a coasting pane
    /// holds it; the `Click` ending a press a pane took is dropped. `None`
    /// means route as usual.
    fn pane_input(&self, event: &MouseEvent) -> Option<EventResponse> {
        let theme = self.scroll_theme.get();
        let now = self.time.get();
        // A pane drag whose grab went elsewhere (a layer opened) is over.
        if let Some((pane, _)) = self.pane_drag.get()
            && self.grab.get().is_none_or(|g| g.index != pane)
        {
            if let Some(p) = self.scroll_at(pane) {
                p.state().with(|s| s.cancel_drag());
            }
            self.pane_drag.set(None);
        }
        if let Some((pane, _)) = self.bar_drag.get()
            && self.grab.get().is_none_or(|g| g.index != pane)
        {
            if let Some(bar) = self.scroll_at(pane).and_then(|p| p.scrollbar()) {
                bar.cancel();
            }
            self.bar_drag.set(None);
        }
        match *event {
            MouseEvent::Click { button, .. } if self.drop_click.get() == Some(button) => {
                self.drop_click.set(None);
                Some(EventResponse::consumed(None, self.focused()))
            }
            MouseEvent::Down { pos, button } => {
                self.drop_click.set(None);
                let path = self.hit_path(pos);
                // A press in a pane's scrollbar band grabs its thumb before
                // the children see it, and stops a fling.
                if let Some(index) = self.bar_at(&path, pos) {
                    let pane = self.scroll_at(index)?;
                    pane.state().with(|s| {
                        let o = s.offset();
                        s.scroll_to(o, now);
                    });
                    let bar = pane.scrollbar()?;
                    let at = self.local(index, pos);
                    bar.press(at);
                    self.apply_scrub(index);
                    self.set_grab(Some(Grab {
                        index,
                        button,
                        start_pos: pos,
                        press_modifiers: self.modifiers.get(),
                        part: ControlPart::Thumb,
                        kept: true,
                        pressed_at: now,
                    }));
                    self.bar_drag.set(Some((index, button)));
                    return Some(EventResponse::handled(
                        self.node(index).id,
                        ControlPart::Thumb,
                        None,
                        self.focused(),
                    ));
                }
                // A touch that stops a fling or a spring is not a tap.
                let (index, pane) = path.iter().rev().find_map(|&(i, _)| {
                    self.scroll_at(i)
                        .filter(|p| {
                            let fling = p.fling_profile(&theme);
                            self.takes_input(i) && p.state().with(|s| s.is_coasting(&fling))
                        })
                        .map(|p| (i, p))
                })?;
                let limit = pane.overscroll_limit();
                let finger = pane.axis().of(pos);
                let press = PressStart {
                    at: now,
                    pos: finger,
                };
                pane.state()
                    .with(|s| s.begin_drag(finger, now, limit, press));
                self.set_grab(Some(Grab {
                    index,
                    button,
                    start_pos: pos,
                    press_modifiers: self.modifiers.get(),
                    part: ControlPart::Body,
                    kept: false,
                    pressed_at: now,
                }));
                self.pane_drag.set(Some((index, button)));
                Some(self.pane_handled(index))
            }
            MouseEvent::Drag {
                current_pos,
                button,
                ..
            } => {
                if let Some((index, b)) = self.bar_drag.get()
                    && b == button
                {
                    let bar = self.scroll_at(index)?.scrollbar()?;
                    bar.drag_to(self.local(index, current_pos));
                    self.apply_scrub(index);
                    return Some(EventResponse::handled(
                        self.node(index).id,
                        ControlPart::Thumb,
                        None,
                        self.focused(),
                    ));
                }
                if let Some((index, b)) = self.pane_drag.get()
                    && b == button
                {
                    let pane = self.scroll_at(index)?;
                    let limit = pane.overscroll_limit();
                    let finger = pane.axis().of(current_pos);
                    // Two fingers drag `two_finger_factor` times as far;
                    // one again, 1x from where it is.
                    let factor = if self.fingers.get() >= 2 {
                        pane.fling_profile(&theme).two_finger_factor
                    } else {
                        1.0
                    };
                    pane.state().with(|s| s.drag_to(finger, now, limit, factor));
                    return Some(self.pane_handled(index));
                }
                let grab = self.grab.get().filter(|g| g.button == button && !g.kept)?;
                let d = [
                    current_pos[0] - grab.start_pos[0],
                    current_pos[1] - grab.start_pos[1],
                ];
                if d[0].abs().max(d[1].abs()) <= theme.touch_slop {
                    return None;
                }
                let vertical = d[1].abs() >= d[0].abs();
                let take = if self.node(grab.index).control.claims_drag(grab.part) {
                    None
                } else {
                    self.chain(grab.index).into_iter().find(|&i| {
                        self.scroll_at(i).is_some_and(|p| {
                            let along = match p.axis() {
                                ScrollAxis::Vertical => vertical,
                                ScrollAxis::Horizontal => !vertical,
                            };
                            along
                                && self.takes_input(i)
                                && (p.overscroll_limit().is_some()
                                    || p.state().with(|s| s.can_move(-p.axis().of(d))))
                        })
                    })
                };
                let Some(index) = take else {
                    self.grab.set(Some(Grab { kept: true, ..grab }));
                    return None;
                };
                self.take_press(grab, index, current_pos);
                Some(self.pane_handled(index))
            }
            MouseEvent::Up { button, .. } => {
                if let Some((index, b)) = self.bar_drag.get()
                    && b == button
                {
                    self.bar_drag.set(None);
                    self.set_grab(None);
                    self.drop_click.set(Some(button));
                    if let Some(bar) = self.scroll_at(index).and_then(|p| p.scrollbar()) {
                        bar.release();
                    }
                    return Some(EventResponse::handled(
                        self.node(index).id,
                        ControlPart::Thumb,
                        None,
                        self.focused(),
                    ));
                }
                let (index, b) = self.pane_drag.get()?;
                if b != button {
                    return None;
                }
                self.pane_drag.set(None);
                self.set_grab(None);
                self.drop_click.set(Some(button));
                if let Some(p) = self.scroll_at(index) {
                    let clocked = self.clocked.get();
                    let fling = p.fling_profile(&theme);
                    let pair = self
                        .pair_lifted_at
                        .get()
                        .is_some_and(|t| now - t <= f64::from(fling.two_finger_lift) + 1e-9);
                    let release = p.state().with(|s| s.release(now, &fling, clocked, pair));
                    if let Some(r) = release {
                        self.stop_fling(p, r, &fling, pair);
                    }
                }
                Some(self.pane_handled(index))
            }
            _ => None,
        }
    }

    /// The pane at `index` takes the press `grab` held: the node is told the
    /// press is up, and the pane follows the finger from `at`.
    fn take_press(&self, grab: Grab, index: usize, at: [f32; 2]) {
        if grab.index != index {
            let up = self.map_event(
                grab.index,
                MouseEvent::Up {
                    pos: at,
                    button: grab.button,
                },
            );
            let ctx = self
                .context(grab.index, grab.part)
                .with_press_modifiers(Some(grab.press_modifiers));
            self.node(grab.index).control.handle_mouse(&up, &ctx);
        }
        self.set_grab(Some(Grab {
            index,
            part: ControlPart::Body,
            kept: false,
            ..grab
        }));
        self.pane_drag.set(Some((index, grab.button)));
        if let Some(pane) = self.scroll_at(index) {
            let limit = pane.overscroll_limit();
            let finger = pane.axis().of(at);
            let now = self.time.get();
            let press = PressStart {
                at: grab.pressed_at,
                pos: pane.axis().of(grab.start_pos),
            };
            pane.state()
                .with(|s| s.begin_drag(finger, now, limit, press));
        }
    }

    /// A wheel or trackpad scroll the node at `index` did not use: the
    /// innermost pane around it that can move that way moves. Returns it.
    fn wheel(&self, index: usize, event: &MouseEvent) -> Option<usize> {
        let theme = self.scroll_theme.get();
        let (delta, scale) = match *event {
            MouseEvent::Scroll { delta, .. } => (delta, theme.wheel_line),
            MouseEvent::ScrollPixels { delta, .. } => (delta, 1.0),
            _ => return None,
        };
        let now = self.time.get();
        self.chain(index).into_iter().find(|&i| {
            self.scroll_at(i).is_some_and(|p| {
                // Positive moves the content towards its start.
                let d = -p.axis().of(delta) * scale;
                self.takes_input(i)
                    && d != 0.0
                    && p.state().with(|s| {
                        if !s.can_move(d) {
                            return false;
                        }
                        let to = s.offset() + d;
                        s.scroll_to(to, now);
                        true
                    })
            })
        })
    }

    /// A key the focused node at `index` did not use: the innermost pane
    /// around it that the key moves. Returns it.
    fn pane_key(&self, index: usize, event: &KeyboardEvent) -> Option<usize> {
        if !event.is_down() || matches!(event, KeyboardEvent::Char { .. }) {
            return None;
        }
        let key = event.key()?;
        let line = self.scroll_theme.get().wheel_line;
        let now = self.time.get();
        self.chain(index).into_iter().find(|&i| {
            self.scroll_at(i).is_some_and(|p| {
                let (_, len) = p.axis().span(p.viewport());
                let page = (len - line).max(line);
                let (back, forward) = match p.axis() {
                    ScrollAxis::Vertical => (Key::Up, Key::Down),
                    ScrollAxis::Horizontal => (Key::Left, Key::Right),
                };
                self.takes_input(i)
                    && p.state().with(|s| {
                        let o = s.offset();
                        let to = match key {
                            k if k == back => o - line,
                            k if k == forward => o + line,
                            Key::PageUp => o - page,
                            Key::PageDown => o + page,
                            Key::Home => 0.0,
                            Key::End => s.max(),
                            _ => return false,
                        };
                        s.scroll_to(to, now);
                        s.offset() != o
                    })
            })
        })
    }
}
