//! Fractional order keys, compared as text: a smaller key sorts higher. The same scheme as
//! `packages/shared/src/pinOrderKey.ts` and `activeOrderKeyAt`, so every client agrees on places.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

/// Prefix of a tier that sorts before every plain key.
const LEADING: &str = "0";
const BASE: i64 = 26;
const TIME_DIGITS: u32 = 10;

fn is_valid(key: &str) -> bool {
    let digits = key.strip_prefix(LEADING).unwrap_or(key);
    // A trailing "a" leaves no room before the key, so no client ever writes one.
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_lowercase()) && !digits.ends_with('a')
}

fn letter(digit: i64) -> char {
    (b'a' + digit as u8) as char
}

/// Halfway between two digit strings read as fractions. Empty means the open bound on that side.
fn midpoint(a: &str, b: &str) -> String {
    let digit = |text: &str, n: usize| text.as_bytes().get(n).map(|b| i64::from(b - b'a'));
    if !b.is_empty() {
        let shared =
            (0..b.len()).take_while(|&n| digit(a, n).unwrap_or(0) == digit(b, n).unwrap()).count();
        if shared > 0 {
            let rest = midpoint(a.get(shared..).unwrap_or(""), &b[shared..]);
            return format!("{}{rest}", &b[..shared]);
        }
    }
    let low = digit(a, 0).unwrap_or(0);
    let high = digit(b, 0).unwrap_or(BASE);
    if high - low > 1 {
        return letter((low + high + 1) / 2).to_string();
    }
    if b.len() > 1 {
        return b[..1].to_string();
    }
    format!("{}{}", letter(low), midpoint(a.get(1..).unwrap_or(""), ""))
}

/// A key strictly between two neighbours. None when the existing keys are corrupt or out of order.
pub fn between(before: Option<&str>, after: Option<&str>) -> Option<String> {
    let usable = |key: Option<&str>| key.is_none_or(is_valid);
    if !usable(before) || !usable(after) {
        return None;
    }
    let (a, b) = (before.unwrap_or(""), after.unwrap_or(""));
    if !b.is_empty() && a >= b {
        return None;
    }
    let bare = |key: &str| key.strip_prefix(LEADING).unwrap_or(key).to_string();
    Some(if b.starts_with(LEADING) {
        format!("{LEADING}{}", midpoint(&bare(a), &bare(b)))
    } else if a.starts_with(LEADING) {
        format!("{LEADING}{}", midpoint(&bare(a), ""))
    } else {
        midpoint(a, b)
    })
}

/// Evenly spaced keys for writing a whole section again.
pub fn spread(count: usize) -> Vec<String> {
    let mut width = 2;
    while BASE.pow(width) <= (count as i64 + 1) * 2 {
        width += 1;
    }
    let step = BASE.pow(width) as f64 / (count as f64 + 1.0);
    let key = |index: usize| {
        let value = (step * (index as f64 + 1.0)).round() as i64;
        // Never end in "a".
        digits(if value % BASE == 0 { value + 1 } else { value }, width)
    };
    (0..count).map(key).collect()
}

fn digits(mut value: i64, width: u32) -> String {
    let mut digits = vec!['a'; width as usize];
    for slot in digits.iter_mut().rev() {
        *slot = letter(value % BASE);
        value /= BASE;
    }
    digits.into_iter().collect()
}

/// Where a thread that became active at `millis` sorts: newer first, above every plain key.
pub fn active_at(millis: i64) -> String {
    let latest = BASE.pow(TIME_DIGITS) - 1;
    format!("{LEADING}{}n", digits((latest - millis).clamp(0, latest), TIME_DIGITS))
}

/// The writes that make `ids` sort as listed after `moved` changed place. Usually one key; the
/// whole section when its neighbours have none. `keys` may also hold ids outside the list, whose
/// keys are then avoided. `top` is the key a row at the very top should sort below.
pub fn plan_move<T: Clone + Eq + Hash>(
    ids: &[T],
    keys: &HashMap<T, String>,
    moved: &[T],
    top: Option<&str>,
) -> Vec<(T, String)> {
    let listed: HashSet<&T> = ids.iter().collect();
    let reserved: HashSet<&str> =
        keys.iter().filter(|(id, _)| !listed.contains(id)).map(|(_, key)| key.as_str()).collect();
    if let Some(writes) = place_between(ids, keys, moved, top, &reserved) {
        return writes;
    }
    let mut spare = spread(ids.len() + reserved.len())
        .into_iter()
        .filter(|key| !reserved.contains(key.as_str()));
    ids.iter()
        .filter_map(|id| Some((id.clone(), spare.next()?)))
        .filter(|(id, key)| keys.get(id) != Some(key))
        .collect()
}

fn place_between<T: Clone + Eq + Hash>(
    ids: &[T],
    keys: &HashMap<T, String>,
    moved: &[T],
    top: Option<&str>,
    reserved: &HashSet<&str>,
) -> Option<Vec<(T, String)>> {
    let start = ids.iter().position(|id| moved.contains(id))?;
    let block: Vec<&T> = ids[start..].iter().take_while(|id| moved.contains(id)).collect();
    if block.len() != moved.len() {
        return None;
    }
    let key_at = |index: usize| match ids.get(index) {
        None => Some(None),
        Some(id) => keys.get(id).map(|key| Some(key.as_str())),
    };
    let before = if start == 0 { None } else { key_at(start - 1)? };
    let after = key_at(start + block.len())?;
    let mut lower = match (before, top) {
        (None, Some(top)) if after.is_none_or(|after| top < after) => Some(top.to_string()),
        _ => before.map(str::to_string),
    };
    let mut writes = Vec::with_capacity(block.len());
    for id in block {
        loop {
            let key = between(lower.as_deref(), after)?;
            lower = Some(key.clone());
            if !reserved.contains(key.as_str()) {
                writes.push((id.clone(), key));
                break;
            }
        }
    }
    Some(writes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(pairs: &[(&'static str, &str)]) -> HashMap<&'static str, String> {
        pairs.iter().map(|(id, key)| (*id, key.to_string())).collect()
    }

    #[test]
    fn keys_land_strictly_between_their_neighbours() {
        for (a, b) in [
            (None, None),
            (Some("n"), None),
            (None, Some("b")),
            (None, Some("ab")),
            (Some("b"), Some("c")),
            (Some("bz"), Some("c")),
            (Some("ab"), Some("abab")),
            (Some("0abz"), Some("b")),
            (None, Some("0b")),
            (Some("z"), None),
        ] {
            let key = between(a, b).unwrap();
            assert!(a.is_none_or(|a| a < key.as_str()), "{a:?} < {key}");
            assert!(b.is_none_or(|b| key.as_str() < b), "{key} < {b:?}");
            assert!(is_valid(&key), "{key}");
        }
        assert_eq!(between(Some("c"), Some("b")), None);
        assert_eq!(between(Some("ba"), None), None);
        assert_eq!(between(Some("B"), None), None);
    }

    #[test]
    fn repeated_inserts_at_one_place_never_run_out() {
        let mut after = "n".to_string();
        for _ in 0..200 {
            let key = between(Some("m"), Some(&after)).unwrap();
            assert!("m" < key.as_str() && key < after);
            after = key;
        }
    }

    #[test]
    fn spread_keys_are_ordered_and_leave_room() {
        for count in [1, 2, 25, 400, 2000] {
            let keys = spread(count);
            assert_eq!(keys.len(), count);
            assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
            assert!(keys.iter().all(|key| is_valid(key)));
        }
    }

    #[test]
    fn later_activity_sorts_first_and_above_arranged_rows() {
        let (old, new) = (active_at(1_700_000_000_000), active_at(1_800_000_000_000));
        assert!(new < old && old.as_str() < "b");
        assert!(is_valid(&new));
    }

    #[test]
    fn a_move_writes_one_key_when_neighbours_have_them() {
        let keys = keys(&[("a", "d"), ("b", "h"), ("c", "p")]);
        let writes = plan_move(&["a", "c", "b"], &keys, &["c"], None);
        assert_eq!(writes.len(), 1);
        assert!("d" < writes[0].1.as_str() && writes[0].1.as_str() < "h");
    }

    #[test]
    fn a_move_beside_a_row_without_a_key_writes_the_section() {
        let keys = keys(&[("a", "d")]);
        let writes = plan_move(&["b", "a", "c"], &keys, &["b"], None);
        assert_eq!(writes.len(), 1, "both neighbours of b are usable");
        let writes = plan_move(&["a", "b", "c"], &keys, &["b"], None);
        assert_eq!(writes.len(), 3);
        assert!(writes.windows(2).all(|pair| pair[0].1 < pair[1].1));
    }

    #[test]
    fn a_group_moves_as_a_block_and_avoids_hidden_keys() {
        let keys = keys(&[("a", "d"), ("b", "f"), ("x", "r"), ("y", "s"), ("hidden", "e")]);
        let writes = plan_move(&["a", "x", "y", "b"], &keys, &["x", "y"], None);
        assert_eq!(writes.len(), 2);
        assert!("d" < writes[0].1.as_str() && writes[0].1 < writes[1].1);
        assert!(writes[1].1.as_str() < "f" && writes.iter().all(|(_, key)| key != "e"));
    }
}
