---
title: A node flag that clips a subtree's drawing to the node's bounds
date: 2026-11-27
status: Implemented
covers: "NodeFlags::CLIP: a node with it draws itself and its subtree, in both passes, under a push_clip of its own bounds, so nothing it holds is drawn outside it. Hit testing is unchanged, since it already reaches a node's children only through the node. Released as 0.13.1 (additive: a new constant on NodeFlags)."
sources:
  - "The owner's request of 2026-11-27 in highbay-nx: the device frame should clip the screen's contents; libmsdf already clips (DrawList::push_clip), but the router clips only inside scroll panes, and highbay-nx's libbglui draws the shell and the framed view as roots of one router."
  - "libcontrols at dafd580 (0.13.0): src/flags.rs (NodeFlags), src/router.rs (draw_subtree, the scroll pane's push_clip in screen pixels, hit_path)."
related:
  - "docs/design/20261028_02_LIBCONTROLS_SPEC.md (the living spec; section 4.3 gains CLIP, section 4.1 the clipped drawing; amended when this is implemented)"
  - "highbay-nx docs/design/20261127_01_DEVICE_FRAME_PLAN.md (the user: it sets CLIP on the framed view's roots)"
depends_on: []
living_sections: []
---

# A clip flag

## 1. What it is

A scroll pane clips its children to its viewport. Nothing else in the router
clips, so a control drawn past its node's bounds is drawn over its
neighbours: for example, a label longer than its rect, or a whole tree laid
out wider than the space it was given. libmsdf already has the clip:
`DrawList::push_clip(pos, size)` and `push_clip_end()`, nestable, with each
instance keeping the clip that was in force. This plan lets a caller ask the
router for that clip on any node.

## 2. Decisions

1. **`NodeFlags::CLIP = 4`**, in `src/flags.rs`:

   ```rust
   /// Its own drawing and its subtree's, in both passes, are clipped to
   /// its bounds.
   CLIP = 4;
   ```

   It is off by default. No control declares it in `default_flags`; a
   caller sets it with `Router::set_flags`.

2. **Drawing** (`Router::draw_subtree`). For a node with `CLIP`, in both the
   `draw` and the `draw_overlay` pass:
   - **Before the node is drawn:** `list.push_clip` of its bounds. Like the
     scroll pane's clip, this is in screen pixels: the bounds' origin less
     the `shift` in force, and its size.
   - **After its subtree is drawn:** `push_clip_end`.
   - **Culling:** the `visible` rect passed to the children is intersected
     with those bounds, so children wholly outside them are skipped.
   - **Nesting:** the clip nests with a scroll pane's and with an outer
     `CLIP`. libmsdf intersects nested clips.
   - **The overlay pass is clipped too.** A scroll pane does not clip its
     overlays, so a tooltip can extend past it. A `CLIP` node does, so
     nothing in its subtree, focus rings included, is drawn outside it.

3. **Hit testing is unchanged.** `hit_path` reaches a node's children only
   after the node itself was hit, so a point outside a node never reaches
   its subtree. That is already the clip's rule for input.

4. **Version.** libcontrols 0.13.1: a constant added to `NodeFlags` is
   additive, and drawing changes only for a node that sets the new flag.

## 3. Steps

**Step 0. Adopt.** Status `In implementation`; a `CHANGES.md` addendum.
**Done when:** the plan is frozen.

**Step 1. The flag and the clip** (`src/flags.rs`, `src/router.rs`).
Decisions 1 to 3.
**Done when:** headless tests show the following:
- a root with `CLIP` at (10, 10, 100 × 50), holding a child drawn at
  (80, 10, 100 × 50), gives every instance of both the clip
  `[10, 10, 110, 60]`, and so does their overlay pass;
- the same tree without `CLIP` has no clip on them;
- a child wholly outside the clipped node's bounds is not drawn;
- inside a scrolled pane, a `CLIP` node's clip is its bounds on screen,
  intersected with the pane's viewport;
- the gates pass.

**Step 2. Spec and release.** The spec's sections 4.1 and 4.3 amended;
libcontrols 0.13.1, with its `VERSIONS.md` entry and tag `v0.13.1`.
**Done when:** the tag names the release commit.

## Amendment — 2026-11-27 12:33 EST: implementation started

Approved by the owner on 2026-11-27. Implementation has started (step 0).
The document is now immutable; it changes only on the owner's explicit
instruction.

## Amendment — 2026-11-27 12:34 EST: implemented

Every step is done and its **Done when:** holds, with no departures. Status:
`Implemented`. The commits:

| Step | Commits |
| --- | --- |
| 0 | 7777bb7, 90782f5 |
| 1 | a2674f8 (`tests/clip.rs`, five tests) |
| 2 | the spec amendment and 8e9119d (tag `v0.13.1`) |
