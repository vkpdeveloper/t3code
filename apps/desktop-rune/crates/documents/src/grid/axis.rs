/// Sizes of the rows or columns of a grid. Equal ones take no room, however many there are.
#[derive(Clone, Debug)]
pub struct Axis {
    count: usize,
    base: f32,
    /// Where each begins and the last one ends, once any differs from `base`.
    edges: Option<Vec<f64>>,
}

impl Axis {
    pub fn even(count: usize, base: f32) -> Self {
        Self { count, base, edges: None }
    }

    pub fn of(sizes: impl IntoIterator<Item = f32>) -> Self {
        let mut edges = vec![0.0];
        let mut end = 0.0;
        for size in sizes {
            end += f64::from(size.max(0.0));
            edges.push(end);
        }
        Self { count: edges.len() - 1, base: 0.0, edges: Some(edges) }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// Where `index` begins. One past the last is the end.
    pub fn start(&self, index: usize) -> f64 {
        let index = index.min(self.count);
        match &self.edges {
            Some(edges) => edges[index],
            None => index as f64 * f64::from(self.base),
        }
    }

    pub fn size(&self, index: usize) -> f32 {
        (self.start(index + 1) - self.start(index)) as f32
    }

    pub fn total(&self) -> f64 {
        self.start(self.count)
    }

    /// The one at a distance along, or the nearest.
    pub fn at(&self, place: f64) -> usize {
        let last = self.count.saturating_sub(1);
        let index = match &self.edges {
            // Hidden ones share an edge with the next; the last to begin there is the visible one.
            Some(edges) => edges.partition_point(|edge| *edge <= place).saturating_sub(1),
            None => (place / f64::from(self.base)).max(0.0) as usize,
        };
        index.min(last)
    }

    pub fn resize(&mut self, index: usize, size: f32) {
        let change = f64::from(size - self.size(index));
        let base = f64::from(self.base);
        let count = self.count;
        let edges = self
            .edges
            .get_or_insert_with(|| (0..=count).map(|index| index as f64 * base).collect());
        for edge in &mut edges[index + 1..] {
            *edge += change;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_places_among_even_and_uneven_sizes() {
        let mut axis = Axis::even(1_000_000, 29.0);
        assert_eq!(axis.at(29.0 * 999_999.0 + 1.0), 999_999);
        assert_eq!(axis.at(-5.0), 0);
        assert_eq!(axis.at(f64::MAX), 999_999);
        axis.resize(1, 50.0);
        assert_eq!((axis.at(78.0), axis.at(79.0)), (1, 2));
        assert_eq!(axis.size(999_999), 29.0);
    }

    #[test]
    fn skips_hidden_ones() {
        let axis = Axis::of([10.0, 0.0, 0.0, 10.0]);
        assert_eq!((axis.at(9.0), axis.at(10.0), axis.at(100.0)), (0, 3, 3));
    }
}
