//! The finger on the glass, as the touch controller's driver says it and
//! the display makes gestures of it (`ui::gestures`).

/// What the finger did, in pixels from the top left.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TouchEvent {
    /// A finger is on the glass at this place (sent again as it moves).
    Down { x: u16, y: u16 },
    /// The finger was lifted.
    Up,
}
