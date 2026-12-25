//! Where a dragged card lands, and how far the others move aside for it. Heights include the gap
//! below each card.

/// The place a card taken from `from` holds once moved by `dy`: past every card whose middle its
/// leading edge has crossed.
pub fn target(heights: &[f32], from: usize, dy: f32) -> usize {
    let top: f32 = heights[..from].iter().sum::<f32>() + dy;
    let bottom = top + heights[from];
    let mut to = from;
    if dy > 0.0 {
        let mut edge: f32 = heights[..=from].iter().sum();
        while to + 1 < heights.len() && bottom > edge + heights[to + 1] / 2.0 {
            to += 1;
            edge += heights[to];
        }
    } else {
        let mut edge: f32 = heights[..from].iter().sum();
        while to > 0 && top < edge - heights[to - 1] / 2.0 {
            to -= 1;
            edge -= heights[to];
        }
    }
    to
}

/// How far the card at `index` stands from its place while another is held over `to`.
pub fn shift(heights: &[f32], from: usize, to: usize, index: usize) -> f32 {
    if from < index && index <= to {
        -heights[from]
    } else if to <= index && index < from {
        heights[from]
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEIGHTS: [f32; 4] = [60.0, 100.0, 40.0, 60.0];

    #[test]
    fn a_card_passes_the_ones_whose_middle_it_crosses() {
        assert_eq!(target(&HEIGHTS, 0, 49.0), 0);
        assert_eq!(target(&HEIGHTS, 0, 51.0), 1);
        assert_eq!(target(&HEIGHTS, 0, 121.0), 2);
        assert_eq!(target(&HEIGHTS, 0, 9000.0), 3);
        assert_eq!(target(&HEIGHTS, 3, -19.0), 3);
        assert_eq!(target(&HEIGHTS, 3, -21.0), 2);
        assert_eq!(target(&HEIGHTS, 3, -9000.0), 0);
    }

    #[test]
    fn the_cards_between_close_the_gap() {
        let shifts = |from, to| [0, 1, 2, 3].map(|index| shift(&HEIGHTS, from, to, index));
        assert_eq!(shifts(0, 2), [0.0, -60.0, -60.0, 0.0]);
        assert_eq!(shifts(3, 1), [0.0, 60.0, 60.0, 0.0]);
        assert_eq!(shifts(1, 1), [0.0; 4]);
    }
}
