//! The panel beside or under a list: how large it opens depends on the window, so on the screen too, and it slides in and out.

use gpui_kit::component::resizable::{ResizablePanel, ResizableState, resizable_panel};
use gpui_kit::*;
use std::time::{Duration, Instant};

/// Short enough not to be waited for.
const SLIDE: Duration = Duration::from_millis(180);

/// One of the two panels of a group. The library keeps its size in pixels, and forgets the first one if the panel is born
/// hidden: here it is a share of the window, also after the user has dragged its edge.
pub struct SizedPanel {
    state: Entity<ResizableState>,
    edge: Edge,
    /// As it opens, until the user changes it.
    usual: Usual,
    /// The share given by the user.
    chosen: Option<f32>,
    /// While it is seen: the room it was measured for, and the size it has when it is all open.
    placed: Option<(Pixels, Pixels)>,
    slide: Slide,
    /// How much of it is seen, from 0 to 1.
    seen: f32,
}

/// Where it is, and comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Bottom,
}

/// From closed to open and back.
#[derive(Default)]
struct Slide {
    /// `None`: not drawn yet.
    is_open: Option<bool>,
    /// While it moves: since when, and from where.
    moving: Option<(Instant, f32)>,
}

impl Slide {
    fn seen(&self, now: Instant) -> f32 {
        let end = if self.is_open == Some(true) { 1. } else { 0. };
        let Some((since, from)) = self.moving else { return end };
        let part = (now.duration_since(since).as_secs_f32() / SLIDE.as_secs_f32()).min(1.);
        // Fast at the beginning, then slower.
        from + (end - from) * (1. - (1. - part).powi(3))
    }

    /// How much is seen now. `at_once`: without moving.
    fn turn(&mut self, is_open: bool, at_once: bool, now: Instant) -> f32 {
        let from = self.seen(now);
        let before = self.is_open.replace(is_open);
        if at_once || before.is_none() {
            self.moving = None;
        } else if before != Some(is_open) {
            // Also halfway, from where it is.
            self.moving = Some((now, from));
        } else if self.moving.is_some_and(|(since, _)| now.duration_since(since) >= SLIDE) {
            self.moving = None;
        }
        self.seen(now)
    }
}

#[derive(Clone, Copy)]
pub struct Usual {
    pub share: f32,
    /// It does not open smaller than this, but can be made so.
    pub opens_from: Pixels,
    pub least: Pixels,
    /// The largest share that the user can give it.
    pub most: f32,
}

impl Usual {
    fn largest(self, room: Pixels) -> Pixels {
        (room * self.most).max(self.least)
    }

    fn size(self, chosen: Option<f32>, room: Pixels) -> Pixels {
        let size = chosen.map_or_else(|| (room * self.share).max(self.opens_from), |share| room * share);
        size.min(self.largest(room)).max(self.least)
    }
}

impl SizedPanel {
    pub fn new(edge: Edge, usual: Usual, cx: &mut App) -> Self {
        Self {
            state: cx.new(|_| ResizableState::default()),
            edge,
            usual,
            chosen: None,
            placed: None,
            slide: Slide::default(),
            seen: 0.,
        }
    }

    /// To be called before each drawing. `room`: the width or the height of the window. `at_once`: it opens or closes without
    /// moving, as it always does if Windows is asked not to show animations.
    pub fn place(&mut self, is_open: bool, at_once: bool, room: Pixels, window: &mut Window, cx: &mut App) {
        let was_moving = self.slide.moving.is_some();
        if let Some((room, placed)) = self.placed.filter(|_| !was_moving) {
            let ix = usize::from(self.edge != Edge::Left);
            let now = self.state.read(cx).sizes().get(ix).copied().unwrap_or(placed);
            if now > px(0.) && (now - placed).abs() > px(1.) {
                self.chosen = Some(now / room);
            }
        }
        // The tests look at how it ends.
        let at_once = at_once || cfg!(test) || cx.reduce_motion();
        self.seen = self.slide.turn(is_open, at_once, Instant::now());
        let is_moving = self.slide.moving.is_some();
        if is_moving {
            window.request_animation_frame();
        }
        if self.seen <= 0. {
            self.placed = None;
        } else if is_moving || was_moving || self.placed.is_none_or(|(before, _)| before != room) {
            // Only a new state takes the size that it is given.
            self.state = cx.new(|_| ResizableState::default());
            self.placed = Some((room, self.usual.size(self.chosen, room)));
        }
    }

    pub fn state(&self) -> &Entity<ResizableState> {
        &self.state
    }

    /// Also while it closes: it still has to be drawn.
    pub fn is_seen(&self) -> bool {
        self.seen > 0.
    }

    /// The room that it takes when it is all open, also while it slides.
    pub fn size(&self, cx: &App) -> Pixels {
        let Some((_, placed)) = self.placed else { return px(0.) };
        let ix = usize::from(self.edge != Edge::Left);
        let dragged = self.state.read(cx).sizes().get(ix).copied().filter(|_| self.slide.moving.is_none());
        dragged.filter(|size| *size > px(0.)).unwrap_or(placed)
    }

    /// How much of it is not seen, from 0 to 1: for what takes its place.
    pub fn hidden(&self) -> f32 {
        1. - self.seen
    }

    pub fn panel(&self, content: Option<AnyElement>) -> ResizablePanel {
        let panel = resizable_panel().fixed().visible(self.placed.is_some());
        let Some((room, size)) = self.placed else { return panel.size(self.usual.least) };
        if self.slide.moving.is_none() {
            return panel.size(size).size_range(self.usual.least..self.usual.largest(room)).children(content);
        }
        // What is in it keeps its size, so that its texts do not move, and is uncovered little by little.
        let now = (size * self.seen).max(px(1.));
        let inside = div().absolute().top_0().children(content);
        let inside = match self.edge {
            Edge::Left => inside.right_0().h_full().w(size),
            Edge::Right => inside.left_0().h_full().w(size),
            Edge::Bottom => inside.left_0().w_full().h(size),
        };
        let window = div().relative().size_full().overflow_hidden().child(inside);
        panel.size(now).size_range(px(0.)..now).child(window)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring in GPUI's own `test`.
    use super::{SLIDE, Slide, Usual};
    use gpui_kit::px;
    use std::time::Instant;

    #[test]
    fn it_slides_and_turns_back_from_where_it_is() {
        let start = Instant::now();
        let mut slide = Slide::default();
        assert_eq!(slide.turn(true, false, start), 1., "as it is the first time it is drawn");
        assert_eq!(slide.turn(false, false, start), 1.);
        let half = slide.turn(false, false, start + SLIDE / 2);
        assert!(half > 0. && half < 0.5, "{half}: faster at the beginning");
        let back = start + SLIDE / 2;
        assert_eq!(slide.turn(true, false, back), half);
        assert!(slide.turn(true, false, back + SLIDE / 4) > half);
        assert_eq!(slide.turn(true, false, back + SLIDE), 1.);
        assert!(slide.moving.is_none(), "nothing more to draw");
        assert_eq!(slide.turn(false, true, back + SLIDE), 0., "at once, if so it is asked");
        assert!(slide.moving.is_none());
    }

    #[test]
    fn the_size_follows_the_window() {
        let usual = Usual { share: 0.25, opens_from: px(380.), least: px(300.), most: 0.5 };
        assert_eq!(usual.size(None, px(1300.)), px(380.));
        assert_eq!(usual.size(None, px(2560.)), px(640.));
        assert_eq!(usual.size(None, px(700.)), px(350.), "never more than its largest share");
        assert_eq!(usual.size(None, px(400.)), px(300.));
        assert_eq!(usual.size(Some(0.4), px(2000.)), px(800.));
        assert_eq!(usual.size(Some(0.24), px(1300.)), px(312.), "smaller than it opens, if the user wants");
    }
}
