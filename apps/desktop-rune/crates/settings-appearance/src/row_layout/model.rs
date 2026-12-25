//! Editing which items a thread row shows on which line. Reading and saving match
//! `packages/client-runtime/src/threadRowLayout.ts`, so every app shares one stored layout.

use std::collections::BTreeMap;

pub type Stored = BTreeMap<String, Vec<String>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Top,
    Middle,
    Bottom,
    Hidden,
}

impl Line {
    pub const ALL: [Self; 4] = [Self::Top, Self::Middle, Self::Bottom, Self::Hidden];

    fn name(self) -> &'static str {
        ["top", "middle", "bottom", "hidden"][self as usize]
    }
}

pub struct Item {
    pub id: &'static str,
    /// How it can look, the default first. Empty for items with one look.
    pub forms: &'static [&'static str],
}

const fn item(id: &'static str, forms: &'static [&'static str]) -> Item {
    Item { id, forms }
}

const WIDTHS: &[&str] = &["wide", "compact"];
const ITEMS: [Item; 12] = [
    item("title", &["truncate", "wrap"]),
    item("projectIcon", &[]),
    item("projectName", &[]),
    item("environment", WIDTHS),
    item("branch", WIDTHS),
    item("terminals", &[]),
    item("pullRequest", &[]),
    item("issues", &[]),
    item("agents", &[]),
    item("subagents", &[]),
    item("time", &[]),
    item(SPACER, &[]),
];
pub const SPACER: &str = "spacer";
/// The same as in `t3-sidebar-row`, which draws the rows.
const DEFAULT: [&[&str]; 4] = [
    &["title", "time"],
    &[
        "projectIcon",
        "projectName",
        "environment",
        "spacer",
        "terminals",
        "subagents",
        "pullRequest",
        "issues",
        "agents",
    ],
    &[],
    &["branch"],
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub id: &'static str,
    pub form: Option<&'static str>,
    /// Unique within a layout, so several spacers can be told apart.
    pub key: String,
}

impl Token {
    pub fn is_spacer(&self) -> bool {
        self.id == SPACER
    }

    pub fn forms(&self) -> &'static [&'static str] {
        forms(self.id)
    }
}

fn forms(id: &str) -> &'static [&'static str] {
    ITEMS.iter().find(|item| item.id == id).map_or(&[], |item| item.forms)
}

fn parse(stored: &str) -> Option<(&'static str, Option<&'static str>)> {
    let (id, form) = stored.split_once(':').unwrap_or((stored, ""));
    let item = ITEMS.iter().find(|item| item.id == id)?;
    let known = item.forms.iter().find(|known| **known == form);
    Some((item.id, known.or(item.forms.first()).copied()))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    lines: [Vec<Token>; 4],
    /// Lines keep their height with nothing on them, so every row is as tall.
    pub same_height: bool,
}

impl Layout {
    pub fn resolve(stored: &Stored) -> Self {
        let line = |line: Line| stored.get(line.name()).map_or(&[][..], Vec::as_slice);
        let mut layout = Self::default();
        let has_stored = Line::ALL.iter().any(|name| !line(*name).is_empty());
        if has_stored {
            let keep = stored.get("keep").map_or(&[][..], Vec::as_slice);
            layout.same_height = keep.iter().any(|kept| kept == "middle" || kept == "bottom");
            for at in Line::ALL {
                line(at)
                    .iter()
                    .filter_map(|token| parse(token))
                    .for_each(|it| layout.place(at, it));
            }
        }
        // Items a saved layout never mentions, such as ones added later, take their default line.
        for (at, tokens) in Line::ALL.into_iter().zip(DEFAULT) {
            let tokens = tokens.iter().filter_map(|token| parse(token));
            tokens
                .filter(|(id, _)| !has_stored || *id != SPACER)
                .for_each(|token| layout.place(at, token));
        }
        layout
    }

    fn place(&mut self, line: Line, (id, form): (&'static str, Option<&'static str>)) {
        if id == SPACER {
            if line != Line::Hidden {
                let key = self.free_spacer();
                self.lines[line as usize].push(Token { id, form, key });
            }
            return;
        }
        if self.find(id).is_some() {
            return;
        }
        // Every row needs its title.
        let line = if id == "title" && line == Line::Hidden { Line::Middle } else { line };
        self.lines[line as usize].push(Token { id, form, key: id.into() });
    }

    fn free_spacer(&self) -> String {
        let mut keys = (0..).map(|number| format!("{SPACER}-{number}"));
        keys.find(|key| self.find(key).is_none()).unwrap_or_default()
    }

    pub fn line(&self, line: Line) -> &[Token] {
        &self.lines[line as usize]
    }

    pub fn find(&self, key: &str) -> Option<(Line, usize)> {
        Line::ALL.into_iter().find_map(|line| {
            Some((line, self.line(line).iter().position(|token| token.key == key)?))
        })
    }

    pub fn token(&self, key: &str) -> Option<&Token> {
        self.find(key).map(|(line, at)| &self.line(line)[at])
    }

    /// Moves an item to `at` among the others of `line`. A spacer that gets hidden is gone, and the
    /// title cannot be hidden.
    pub fn moved(&self, key: &str, line: Line, at: usize) -> Self {
        let mut next = self.clone();
        let Some((from, index)) = self.find(key) else {
            return next;
        };
        if key == "title" && line == Line::Hidden {
            return next;
        }
        let token = next.lines[from as usize].remove(index);
        if !(token.is_spacer() && line == Line::Hidden) {
            let line = &mut next.lines[line as usize];
            line.insert(at.min(line.len()), token);
        }
        next
    }

    pub fn with_form(&self, key: &str, form: &str) -> Self {
        let mut next = self.clone();
        for token in next.lines.iter_mut().flatten().filter(|token| token.key == key) {
            token.form =
                forms(token.id).iter().find(|known| **known == form).copied().or(token.form);
        }
        next
    }

    pub fn with_spacer(&self) -> Self {
        let mut next = self.clone();
        next.place(Line::Bottom, (SPACER, None));
        next
    }

    pub fn is_default(&self) -> bool {
        self.lines() == Self::resolve(&Stored::new()).lines()
    }

    /// The default saves as nothing, so later changes to it still reach this person.
    pub fn stored(&self) -> Stored {
        if self.is_default() { Stored::new() } else { self.lines() }
    }

    fn lines(&self) -> Stored {
        let token = |token: &Token| match token.form {
            Some(form) => format!("{}:{form}", token.id),
            None => token.id.to_owned(),
        };
        let keep = if self.same_height { vec!["middle".into(), "bottom".into()] } else { vec![] };
        let lines = Line::ALL
            .into_iter()
            .map(|line| (line.name().to_owned(), self.line(line).iter().map(token).collect()));
        lines.chain([("keep".to_owned(), keep)]).collect()
    }
}

/// The line under the pointer and how many of its other items come before it. `lines` and `items`
/// are window rectangles.
pub fn drop_target(
    lines: &[(Line, [f32; 4])],
    items: &[(Line, String, [f32; 4])],
    key: &str,
    [x, y]: [f32; 2],
) -> Option<(Line, usize)> {
    let under = |[_, top, _, height]: [f32; 4]| y >= top - 4.0 && y <= top + height + 4.0;
    let (line, _) = lines.iter().find(|(_, rect)| under(*rect))?;
    if *line == Line::Hidden && key == "title" {
        return None;
    }
    let before = |[left, top, width, height]: [f32; 4]| {
        top + height < y || (top <= y && left + width / 2.0 < x)
    };
    let others = items.iter().filter(|(on, other, _)| on == line && other != key);
    Some((*line, others.filter(|(.., rect)| before(*rect)).count()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(layout: &Layout, line: Line) -> Vec<&str> {
        layout.line(line).iter().map(|token| token.id).collect()
    }

    #[test]
    fn a_layout_survives_saving_and_the_default_saves_as_nothing() {
        let default = Layout::resolve(&Stored::new());
        assert!(default.is_default() && default.stored().is_empty());
        let moved = default.moved("branch", Line::Bottom, 0).with_form("branch", "compact");
        let stored = moved.stored();
        assert_eq!(stored["bottom"], ["branch:compact"]);
        assert_eq!(Layout::resolve(&stored), moved);
        assert!(moved.moved("branch", Line::Hidden, 0).with_form("branch", "wide").is_default());
    }

    #[test]
    fn the_title_stays_and_a_hidden_spacer_goes() {
        let layout = Layout::resolve(&Stored::new());
        assert_eq!(layout.moved("title", Line::Hidden, 0), layout);
        let without = layout.moved("spacer-0", Line::Hidden, 0);
        assert_eq!(ids(&without, Line::Middle)[2..4], ["environment", "terminals"]);
        // It stays gone after a reload, though the default has one there.
        assert_eq!(ids(&Layout::resolve(&without.stored()), Line::Middle).len(), 8);
        let hidden = [("hidden".to_owned(), vec!["title".to_owned()])].into();
        assert_eq!(ids(&Layout::resolve(&hidden), Line::Middle)[0], "title");
    }

    #[test]
    fn a_drop_lands_between_the_items_around_the_pointer() {
        let lines =
            [(Line::Top, [0.0, 0.0, 300.0, 40.0]), (Line::Hidden, [0.0, 46.0, 300.0, 40.0])];
        let items = [
            (Line::Top, "a".to_owned(), [60.0, 6.0, 50.0, 28.0]),
            (Line::Top, "b".to_owned(), [120.0, 6.0, 50.0, 28.0]),
        ];
        let at = |key: &str, x: f32, y: f32| drop_target(&lines, &items, key, [x, y]);
        assert_eq!(at("c", 100.0, 20.0), Some((Line::Top, 1)));
        // The dragged item does not count itself.
        assert_eq!(at("a", 200.0, 20.0), Some((Line::Top, 1)));
        assert_eq!(at("title", 100.0, 60.0), None);
        assert_eq!(at("a", 100.0, 60.0), Some((Line::Hidden, 0)));
        assert_eq!(at("a", 100.0, 200.0), None);
    }
}
