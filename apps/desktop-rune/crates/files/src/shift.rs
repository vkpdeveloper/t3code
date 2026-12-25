//! Turns one list of rows into another by letting blocks of rows arrive and leave, so the rest can
//! make room. A block is one element of the list while it moves and separate rows before and after.

use std::collections::HashSet;
use std::ops::Range;

use crate::tree::{Path, Row};

/// More than fits a tall window. The rest of a long block is out of sight below it.
const MAX_BLOCK: usize = 100;

#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    Row(Row),
    Block(Block),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub rows: Vec<Row>,
    /// Whether its rows are new, rather than on their way out.
    pub arriving: bool,
    /// Whether it takes up room, or is on its way to.
    pub open: bool,
}

pub struct Plan {
    pub shown: Vec<Shown>,
    /// The row to hold still, by key. None is the top of the list.
    pub anchor: Option<Path>,
}

/// How to get from `old` to `new`, with blocks that arrive still shut and ones that leave still
/// open. `visible` is what the window shows of `old`, counting the space above the first row as 0;
/// changes outside it land at once. None when nothing in sight comes or goes, or when rows change
/// places.
pub fn plan(old: &[Row], new: &[Row], visible: Range<usize>) -> Option<Plan> {
    let same = |(a, b): &(&Row, &Row)| a.key == b.key;
    let start = old.iter().zip(new).take_while(same).count();
    let rest = (&old[start..], &new[start..]);
    let end = rest.0.iter().rev().zip(rest.1.iter().rev()).take_while(same).count();
    let (leaving, arriving) = (&old[start..old.len() - end], &new[start..new.len() - end]);
    let before: HashSet<&str> = leaving.iter().map(|row| &*row.key).collect();
    let after: HashSet<&str> = arriving.iter().map(|row| &*row.key).collect();

    let mut shown: Vec<Shown> = new[..start].iter().cloned().map(Shown::Row).collect();
    let mut anchor = None;
    let mut moves = false;
    let (mut i, mut j) = (0, 0);
    while i < leaving.len() || j < arriving.len() {
        let gone = leaving[i..].iter().take_while(|row| !after.contains(&*row.key)).count();
        let come = arriving[j..].iter().take_while(|row| !before.contains(&*row.key)).count();
        if gone + come == 0 {
            if leaving.get(i).map(|row| &row.key) != arriving.get(j).map(|row| &row.key) {
                return None;
            }
            shown.push(Shown::Row(arriving[j].clone()));
            (i, j) = (i + 1, j + 1);
            continue;
        }
        // The row above has to be in sight, as that is what stays put.
        let in_sight = visible.contains(&(start + i));
        if in_sight && !moves {
            moves = true;
            anchor = shown.iter().rev().find_map(|shown| match shown {
                Shown::Row(row) => Some(row.key.clone()),
                Shown::Block(_) => None,
            });
        }
        let block = |rows: &[Row], arriving: bool| {
            let rows = rows.iter().take(MAX_BLOCK).cloned().collect();
            Shown::Block(Block { rows, arriving, open: !arriving })
        };
        if in_sight && gone > 0 {
            shown.push(block(&leaving[i..i + gone], false));
        }
        if in_sight && come > 0 {
            shown.push(block(&arriving[j..j + come], true));
        } else {
            shown.extend(arriving[j..j + come].iter().cloned().map(Shown::Row));
        }
        (i, j) = (i + gone, j + come);
    }
    shown.extend(new[new.len() - end..].iter().cloned().map(Shown::Row));
    moves.then_some(Plan { shown, anchor })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Kind;

    fn rows(keys: &str) -> Vec<Row> {
        let row = |key: &str| Row {
            key: key.into(),
            path: key.into(),
            name_at: 0,
            depth: 0,
            ignored: false,
            kind: Kind::File,
        };
        keys.split_whitespace().map(row).collect()
    }

    /// `+` marks a block arriving and `-` one leaving.
    fn steps(old: &str, new: &str, visible: Range<usize>) -> Option<(String, String)> {
        let plan = plan(&rows(old), &rows(new), visible)?;
        let name = |shown: &Shown| match shown {
            Shown::Row(row) => row.key.to_string(),
            Shown::Block(block) => {
                let sign = if block.arriving { "+" } else { "-" };
                let keys: String = block.rows.iter().map(|row| &*row.key).collect();
                format!("{sign}{keys}")
            }
        };
        let shown: Vec<String> = plan.shown.iter().map(name).collect();
        Some((shown.join(" "), plan.anchor.map_or("top".into(), |key| key.to_string())))
    }

    #[test]
    fn rows_come_and_go_in_blocks() {
        let all = 0..99;
        let step = |old, new| steps(old, new, all.clone()).unwrap();
        assert_eq!(step("a b", "a x y b"), ("a +xy b".into(), "a".into()));
        assert_eq!(step("a x y b", "a b"), ("a -xy b".into(), "a".into()));
        assert_eq!(step("a x b c", "a b y c"), ("a -x b +y c".into(), "a".into()));
        assert_eq!(step("a x", "a y"), ("a -x +y".into(), "a".into()));
    }

    #[test]
    fn what_is_out_of_sight_lands_at_once() {
        assert_eq!(steps("a b c d e", "a x b c d e", 2..4), None);
        assert_eq!(steps("a b c d e", "a b c d e x", 0..2), None);
        let (shown, anchor) = steps("a b c d e", "a x b c d y e", 2..5).unwrap();
        assert_eq!((&*shown, &*anchor), ("a x b c d +y e", "d"));
    }

    #[test]
    fn rows_that_swap_or_stay_do_not_move() {
        assert_eq!(steps("a b c", "a c b", 0..9), None);
        assert_eq!(steps("a b", "a b", 0..9), None);
    }
}
