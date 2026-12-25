//! Where a dragged tab would land, from the widths of the tabs alone.

/// The place in the row the tab at `from` takes after moving `dx`: past each neighbour whose
/// middle its leading edge has crossed.
pub fn landing(widths: &[f32], gap: f32, from: usize, dx: f32) -> usize {
    let left = |index: usize| widths[..index].iter().map(|width| width + gap).sum::<f32>();
    let middle = |index: usize| left(index) + widths[index] / 2.0;
    let start = left(from) + dx;
    let end = start + widths[from];
    let after = (from + 1..widths.len()).filter(|&index| end > middle(index)).count();
    let before = (0..from).filter(|&index| start < middle(index)).count();
    from + after - before
}

/// How far the tab at `index` steps aside while the one at `from` hovers over `to`.
pub fn shift(widths: &[f32], gap: f32, from: usize, to: usize, index: usize) -> f32 {
    let room = widths[from] + gap;
    if from < index && index <= to {
        -room
    } else if to <= index && index < from {
        room
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTHS: [f32; 4] = [60.0, 100.0, 40.0, 80.0];

    #[test]
    fn a_tab_lands_past_each_neighbour_it_half_covers() {
        let land = |from, dx| landing(&WIDTHS, 2.0, from, dx);
        assert_eq!(land(0, 0.0), 0);
        assert_eq!(land(0, 51.0), 0);
        assert_eq!(land(0, 53.0), 1);
        assert_eq!(land(0, 1000.0), 3);
        assert_eq!(land(3, -21.0), 3);
        assert_eq!(land(3, -23.0), 2);
        assert_eq!(land(2, -1000.0), 0);
    }

    #[test]
    fn only_the_tabs_between_step_aside() {
        let shifts = |from, to| [0, 1, 2, 3].map(|index| shift(&WIDTHS, 2.0, from, to, index));
        assert_eq!(shifts(0, 2), [0.0, -62.0, -62.0, 0.0]);
        assert_eq!(shifts(3, 1), [0.0, 82.0, 82.0, 0.0]);
        assert_eq!(shifts(1, 1), [0.0; 4]);
    }
}
