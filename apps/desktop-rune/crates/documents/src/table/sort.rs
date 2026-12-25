use super::Rows;

/// Row numbers in sorted order. A column of numbers sorts by value, any other by its text
/// without regard to case. Empty cells come last either way, and equal ones keep their order.
pub fn order(rows: &dyn Rows, column: usize, down: bool) -> Vec<u32> {
    let mut order: Vec<u32> = (0..rows.count() as u32).collect();
    let mut arena = String::new();
    let mut ends = Vec::with_capacity(order.len() + 1);
    ends.push(0);
    let mut numbers = Some(Vec::with_capacity(order.len()));
    for row in 0..rows.count() {
        if let Some(cell) = rows.cells(row, column..column + 1).first() {
            let cell = cell.trim();
            numbers = numbers.and_then(|mut numbers| {
                numbers.push(if cell.is_empty() { f64::NAN } else { number(cell)? });
                Some(numbers)
            });
            arena.extend(cell.chars().flat_map(char::to_lowercase));
        }
        ends.push(arena.len());
    }
    let turn = |ordering: std::cmp::Ordering| if down { ordering.reverse() } else { ordering };
    match numbers {
        Some(numbers) => order.sort_by(|a, b| {
            let (a, b) = (numbers[*a as usize], numbers[*b as usize]);
            a.is_nan().cmp(&b.is_nan()).then_with(|| turn(a.total_cmp(&b)))
        }),
        None => {
            let text = |row: u32| &arena[ends[row as usize]..ends[row as usize + 1]];
            order.sort_by(|a, b| {
                let (a, b) = (text(*a), text(*b));
                a.is_empty().cmp(&b.is_empty()).then_with(|| turn(a.cmp(b)))
            });
        }
    }
    order
}

/// `1,204.5`, `$12`, `-3%` and plain numbers.
fn number(text: &str) -> Option<f64> {
    let digits = text.trim_start_matches(['$', '€', '£', '¥']).trim_end_matches('%');
    if !digits.ends_with(|c: char| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let value: f64 = match digits.contains(',') {
        true => digits.replace(',', "").parse().ok()?,
        false => digits.parse().ok()?,
    };
    // Adding zero makes the two zeros equal.
    value.is_finite().then_some(value + 0.0)
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::ops::Range;

    use super::*;

    struct Column(&'static [&'static str]);

    impl Rows for Column {
        fn count(&self) -> usize {
            self.0.len()
        }
        fn columns(&self) -> &[String] {
            &[]
        }
        fn cells(&self, row: usize, _: Range<usize>) -> Vec<Cow<'_, str>> {
            vec![self.0[row].into()]
        }
    }

    #[test]
    fn numbers_sort_by_value_and_blanks_stay_last() {
        let column = Column(&["10", "", "9", "1,200", "$9"]);
        assert_eq!(order(&column, 0, false), [2, 4, 0, 3, 1]);
        assert_eq!(order(&column, 0, true), [3, 0, 2, 4, 1]);
    }

    #[test]
    fn one_word_makes_the_column_text() {
        assert_eq!(order(&Column(&["b", "10", "A", "9"]), 0, false), [1, 3, 2, 0]);
    }
}
