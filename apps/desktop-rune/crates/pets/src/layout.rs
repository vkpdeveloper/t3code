//! Where the pet stands and where its bubble fits. Points from the top left of its display.

pub const BUBBLE_GAP: f32 = 6.0;
const MARGIN: f32 = 24.0;
/// Room for what sits on a bubble's corner.
const BUBBLE_MARGIN: f32 = 10.0;
const MIN_SIZE: f32 = 56.0;
const MAX_SIZE: f32 = 220.0;

/// The part of a display without docks, menu bars and panels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Area {
    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    /// The pet's size on this display before the person scales it.
    pub fn base_size(&self) -> f32 {
        (0.06 * self.width().min(self.bottom - self.top)).round().clamp(72.0, 160.0)
    }

    pub fn pet_size(&self, scale: f32) -> f32 {
        (self.base_size() * scale).round().clamp(MIN_SIZE, MAX_SIZE)
    }

    /// The scale after one notch of zoom, so it never leaves what `pet_size` can show.
    pub fn zoomed(&self, scale: f32, bigger: bool) -> f32 {
        let next = scale * if bigger { 1.08 } else { 1.0 / 1.08 };
        let base = self.base_size();
        (next.clamp(MIN_SIZE / base, MAX_SIZE / base) * 100.0).round() / 100.0
    }

    /// Where a pet stands until the person moves it.
    pub fn default_anchor(&self, size: f32) -> [f32; 2] {
        self.keep([self.right - MARGIN - size / 2.0, self.bottom - 12.0], size)
    }

    /// Keeps the whole pet on the display. The anchor is the middle of its feet.
    pub fn keep(&self, [x, y]: [f32; 2], size: f32) -> [f32; 2] {
        let within = |value: f32, low: f32, high: f32| value.min(high).max(low);
        [
            within(x, self.left + size / 2.0, self.right - size / 2.0),
            within(y, self.top + size, self.bottom),
        ]
    }

    /// The left edge of something `width` wide, centred on `x` where it fits.
    pub fn centred(&self, x: f32, width: f32) -> f32 {
        (x - width / 2.0).min(self.right - BUBBLE_MARGIN - width).max(self.left + BUBBLE_MARGIN)
    }

    /// Whether a bubble goes under the pet, as there is no room above.
    pub fn bubble_below(&self, anchor: [f32; 2], size: f32, bubble: f32, text_scale: f32) -> bool {
        let pad = (10.0 * text_scale).round().max(bubble + BUBBLE_GAP);
        anchor[1] - size - pad < self.top
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Area = Area { left: 0.0, top: 30.0, right: 1920.0, bottom: 1040.0 };

    #[test]
    fn a_pet_stays_whole_on_its_display() {
        let size = AREA.pet_size(1.0);
        assert_eq!(size, 72.0);
        assert_eq!(AREA.default_anchor(size), [1860.0, 1028.0]);
        assert_eq!(AREA.keep([-50.0, 0.0], size), [36.0, 102.0]);
        assert_eq!(AREA.keep([5000.0, 5000.0], size), [1884.0, 1040.0]);
        assert_eq!(AREA.pet_size(9.0), MAX_SIZE);
    }

    #[test]
    fn zoom_stops_at_what_can_be_shown() {
        assert_eq!(AREA.zoomed(1.0, true), 1.08);
        assert_eq!(AREA.zoomed(0.78, false), 0.78);
        assert_eq!(AREA.zoomed(3.05, true), 3.06);
    }

    #[test]
    fn bubbles_move_under_a_pet_near_the_top() {
        assert!(!AREA.bubble_below([900.0, 400.0], 72.0, 90.0, 1.0));
        assert!(AREA.bubble_below([900.0, 190.0], 72.0, 90.0, 1.0));
        assert_eq!(AREA.centred(1900.0, 260.0), 1650.0);
        assert_eq!(AREA.centred(10.0, 260.0), 10.0);
    }
}
