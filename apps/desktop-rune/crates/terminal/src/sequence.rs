//! A server that trims long history may cut it inside a control sequence. The snapshot says which
//! kind, and the rest of that sequence arrives as the first output, where it must not be printed.

use std::borrow::Cow;

/// `HistorySequenceState` in `packages/contracts/src/terminal.ts`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cut {
    #[default]
    Ground,
    Escape,
    Intermediate,
    Csi,
    Dcs,
    Text,
    Osc,
}

impl Cut {
    pub fn from_wire(state: u64) -> Self {
        match state {
            1 => Self::Escape,
            2 => Self::Intermediate,
            3 => Self::Csi,
            4 => Self::Dcs,
            5 => Self::Text,
            6 => Self::Osc,
            _ => Self::Ground,
        }
    }

    fn next(self, c: char) -> Self {
        match (self, c) {
            (_, '\x1b') => Self::Escape,
            (_, '\x18' | '\x1a') => Self::Ground,
            (Self::Escape, '\0'..' ' | '\x7f') => Self::Escape,
            (Self::Escape, ' '..'0') => Self::Intermediate,
            (Self::Escape, '[') => Self::Csi,
            (Self::Escape, ']') => Self::Osc,
            (Self::Escape, 'P') => Self::Dcs,
            (Self::Escape, 'X' | '^' | '_') => Self::Text,
            (Self::Escape, _) => Self::Ground,
            (Self::Intermediate, '0'..='~') => Self::Ground,
            (Self::Csi, '@'..='~') => Self::Ground,
            (Self::Osc, '\x07') => Self::Ground,
            (state, _) => state,
        }
    }

    /// What is left of `data` once the cut sequence has ended.
    pub fn skip<'a>(&mut self, data: &'a str) -> Cow<'a, str> {
        if data.is_empty() {
            return Cow::Borrowed(data);
        }
        if *self == Self::Escape {
            *self = Self::Ground;
            return match data.strip_prefix('\\') {
                Some(rest) => Cow::Borrowed(rest),
                None => Cow::Owned(format!("\x1b{data}")),
            };
        }
        for (at, c) in data.char_indices() {
            if *self == Self::Ground {
                return Cow::Borrowed(&data[at..]);
            }
            if c == '\x1b' {
                let rest = &data[at..];
                // The next output decides whether this ends the string or starts something new.
                let last = rest.len() == 1;
                *self = if last { Self::Escape } else { Self::Ground };
                let rest = if last { "" } else { rest };
                return Cow::Borrowed(rest.strip_prefix("\x1b\\").unwrap_or(rest));
            }
            *self = self.next(c);
        }
        Cow::Borrowed("")
    }
}

#[cfg(test)]
mod tests {
    use super::Cut;

    fn run(mut cut: Cut, pieces: &[&str]) -> (Cut, String) {
        let text = pieces.iter().map(|piece| cut.skip(piece).into_owned()).collect();
        (cut, text)
    }

    #[test]
    fn drops_the_rest_of_a_cut_sequence() {
        assert_eq!(run(Cut::Ground, &["plain"]), (Cut::Ground, "plain".into()));
        assert_eq!(run(Cut::Csi, &["38;5", ";1mred"]), (Cut::Ground, "red".into()));
        assert_eq!(run(Cut::Osc, &["0;title\x07ok"]), (Cut::Ground, "ok".into()));
        assert_eq!(run(Cut::Osc, &["0;title\x1b\\ok"]), (Cut::Ground, "ok".into()));
        assert_eq!(run(Cut::Dcs, &["q", "\x1b", "\\ok"]), (Cut::Ground, "ok".into()));
        assert_eq!(run(Cut::Csi, &["1\x1b[31mred"]), (Cut::Ground, "\x1b[31mred".into()));
        assert_eq!(run(Cut::Escape, &["[31mred"]), (Cut::Ground, "\x1b[31mred".into()));
    }
}
