//! The panel with the details, beside or under a list: how large it opens depends on the window, so on the screen too.

use gpui_kit::component::resizable::{ResizablePanel, ResizableState, resizable_panel};
use gpui_kit::*;

/// The second panel of a group of two. The library keeps its size in pixels, and forgets the first one if the panel is born
/// hidden: here it is a share of the window, also after the user has dragged its edge.
pub struct SizedPanel {
    state: Entity<ResizableState>,
    /// As it opens, until the user changes it.
    usual: Usual,
    /// The share given by the user.
    chosen: Option<f32>,
    /// While it is open: the room it was measured for, and the size it got.
    placed: Option<(Pixels, Pixels)>,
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
    pub fn new(usual: Usual, cx: &mut App) -> Self {
        Self { state: cx.new(|_| ResizableState::default()), usual, chosen: None, placed: None }
    }

    /// To be called before each drawing. `room`: the width or the height of the window.
    pub fn place(&mut self, is_open: bool, room: Pixels, cx: &mut App) {
        if let Some((room, placed)) = self.placed {
            let now = self.state.read(cx).sizes().get(1).copied().unwrap_or(placed);
            if now > px(0.) && (now - placed).abs() > px(1.) {
                self.chosen = Some(now / room);
            }
        }
        if !is_open {
            self.placed = None;
        } else if self.placed.is_none_or(|(before, _)| before != room) {
            // Only a new state takes the size that it is given.
            self.state = cx.new(|_| ResizableState::default());
            self.placed = Some((room, self.usual.size(self.chosen, room)));
        }
    }

    pub fn state(&self) -> &Entity<ResizableState> {
        &self.state
    }

    /// Without its content.
    pub fn panel(&self) -> ResizablePanel {
        let panel = resizable_panel().fixed().visible(self.placed.is_some());
        match self.placed {
            Some((room, size)) => panel.size(size).size_range(self.usual.least..self.usual.largest(room)),
            None => panel.size(self.usual.least),
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring in GPUI's own `test`.
    use super::Usual;
    use gpui_kit::px;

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
