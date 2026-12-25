//! Which items a row shows on which line, from the person's setting. The rules match
//! `packages/client-runtime/src/threadRowLayout.ts`, so both apps read a stored layout alike.

use std::collections::BTreeMap;

pub type Stored = BTreeMap<String, Vec<String>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    Title,
    ProjectIcon,
    ProjectName,
    Environment,
    Branch,
    Terminals,
    PullRequest,
    Issues,
    Agents,
    Subagents,
    Time,
    Spacer,
}

/// `second` picks the item's other form: `compact` for environment and branch, `wrap` for the title.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Token {
    pub item: Item,
    pub second: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Line {
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Layout {
    lines: [Vec<Token>; 3],
    hidden: Vec<Token>,
    /// The person has not arranged anything.
    pub standard: bool,
    /// Lines with nothing to show keep their height.
    pub keep: bool,
}

const LINES: [&str; 4] = ["top", "middle", "bottom", "hidden"];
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

fn parse(stored: &str) -> Option<Token> {
    let (id, form) = stored.split_once(':').unwrap_or((stored, ""));
    let item = match id {
        "title" => Item::Title,
        "projectIcon" => Item::ProjectIcon,
        "projectName" => Item::ProjectName,
        "environment" => Item::Environment,
        "branch" => Item::Branch,
        "terminals" => Item::Terminals,
        "pullRequest" => Item::PullRequest,
        "issues" => Item::Issues,
        "agents" => Item::Agents,
        "subagents" => Item::Subagents,
        "time" => Item::Time,
        "spacer" => Item::Spacer,
        _ => return None,
    };
    let second = match item {
        Item::Title => form == "wrap",
        Item::Environment | Item::Branch => form == "compact",
        _ => false,
    };
    Some(Token { item, second })
}

impl Layout {
    pub fn resolve(stored: &Stored) -> Self {
        let line = |name: &str| stored.get(name).map_or(&[][..], Vec::as_slice);
        let mut layout = Self::default();
        let has_stored = LINES.iter().any(|name| !line(name).is_empty());
        layout.standard = !has_stored;
        if has_stored {
            layout.keep = line("keep").iter().any(|kept| kept == "middle" || kept == "bottom");
            for (index, name) in LINES.iter().enumerate() {
                line(name).iter().filter_map(|t| parse(t)).for_each(|t| layout.place(index, t));
            }
        }
        // An item a newer version added takes its default line in an older stored layout.
        for (index, tokens) in DEFAULT.iter().enumerate() {
            let tokens = tokens.iter().filter_map(|token| parse(token));
            tokens
                .filter(|token| !has_stored || token.item != Item::Spacer)
                .for_each(|token| layout.place(index, token));
        }
        layout
    }

    fn place(&mut self, line: usize, token: Token) {
        let line = if token.item == Item::Title && line == 3 { 1 } else { line };
        if token.item == Item::Spacer {
            if line == 3 {
                return;
            }
        } else if self.lines.iter().chain([&self.hidden]).flatten().any(|t| t.item == token.item) {
            return;
        }
        self.lines.get_mut(line).unwrap_or(&mut self.hidden).push(token);
    }

    pub fn line(&self, line: Line) -> &[Token] {
        &self.lines[line as usize]
    }

    pub fn shows(&self, item: Item) -> bool {
        !self.hidden.iter().any(|token| token.item == item)
    }

    pub fn title_line(&self) -> Line {
        let on = |line: Line| self.line(line).iter().any(|token| token.item == Item::Title);
        [Line::Top, Line::Bottom].into_iter().find(|line| on(*line)).unwrap_or(Line::Middle)
    }

    pub fn title_wraps(&self) -> bool {
        self.lines.iter().flatten().any(|token| token.item == Item::Title && token.second)
    }

    /// The lines of a card, `None` where a line folds away because this thread has nothing for it.
    pub fn card(&self, has: impl Fn(Item) -> bool) -> [Option<Vec<Token>>; 3] {
        let title = self.title_line();
        let folds = |line: Line| {
            let tokens = self.line(line);
            line != Line::Top
                && line != title
                && !(self.keep && !tokens.is_empty())
                && !tokens.iter().any(|token| !is_quiet(token.item) && has(token.item))
        };
        let folded = [Line::Middle, Line::Bottom].into_iter().filter(|line| folds(*line));
        let agents: Vec<Token> = folded
            .flat_map(|line| self.line(line).iter().copied())
            .filter(|token| token.item == Item::Agents)
            .collect();
        [Line::Top, Line::Middle, Line::Bottom].map(|line| {
            let shown = |token: &Token| token.item == Item::Spacer || has(token.item);
            let mut tokens = self.line(line).to_vec();
            if line == title {
                let time = tokens.iter().position(|token| token.item == Item::Time);
                let at = time.unwrap_or(tokens.len());
                tokens.splice(at..at, agents.iter().copied());
            }
            tokens.retain(shown);
            (!folds(line)).then_some(tokens)
        })
    }

    /// The one line under the title of a row in a project folder, whose heading already says what
    /// the project is.
    pub fn under_title(&self, has: impl Fn(Item) -> bool, news: bool) -> Option<Vec<Token>> {
        let implied =
            |item| matches!(item, Item::Title | Item::ProjectIcon | Item::ProjectName | Item::Time);
        let title = self.title_line();
        let others = [Line::Top, Line::Middle, Line::Bottom].into_iter().filter(|l| *l != title);
        let line = others
            .flat_map(|line| self.line(line).iter().copied())
            .filter(|token| !implied(token.item));
        let mut line = without_stray_spacers(line);
        let own = |token: &Token| !is_quiet(token.item) && has(token.item);
        if !line.iter().any(own) && !news && !self.keep {
            return None;
        }
        line.retain(|token| token.item == Item::Spacer || has(token.item));
        Some(line)
    }
}

/// A provider logo alone does not hold a line open; it joins the title.
fn is_quiet(item: Item) -> bool {
    matches!(item, Item::Agents | Item::Spacer)
}

/// Lines joined into one keep a spacer only where the layout has an item on both its sides.
fn without_stray_spacers(tokens: impl Iterator<Item = Token>) -> Vec<Token> {
    let mut line: Vec<Token> = Vec::new();
    for token in tokens {
        let after_item = line.last().is_some_and(|last| last.item != Item::Spacer);
        if token.item != Item::Spacer || after_item {
            line.push(token);
        }
    }
    line.pop_if(|last| last.item == Item::Spacer);
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(lines: &[(&str, &[&str])]) -> Stored {
        let owned = |tokens: &[&str]| tokens.iter().map(|token| (*token).into()).collect();
        lines.iter().map(|(name, tokens)| ((*name).into(), owned(tokens))).collect()
    }

    fn items(line: &Option<Vec<Token>>) -> Option<Vec<Item>> {
        line.as_ref().map(|line| line.iter().map(|token| token.item).collect())
    }

    #[test]
    fn a_stored_layout_keeps_its_places_and_gains_new_items() {
        let layout = Layout::resolve(&stored(&[
            ("top", &["title:wrap", "spacer", "time", "nonsense", "title"]),
            ("bottom", &["branch:compact"]),
            ("hidden", &["projectName", "spacer"]),
        ]));
        assert_eq!(layout.title_line(), Line::Top);
        assert!(layout.title_wraps());
        assert!(!layout.shows(Item::ProjectName));
        assert!(layout.shows(Item::PullRequest));
        let bottom = layout.line(Line::Bottom);
        assert_eq!(bottom[0], Token { item: Item::Branch, second: true });
        assert!(bottom.iter().all(|token| token.item != Item::Spacer));
    }

    #[test]
    fn a_hidden_title_comes_back() {
        let layout = Layout::resolve(&stored(&[("hidden", &["title"])]));
        assert_eq!(layout.title_line(), Line::Middle);
    }

    #[test]
    fn a_line_with_only_a_logo_folds_into_the_title() {
        let layout = Layout::resolve(&Stored::new());
        let has = |item| matches!(item, Item::Title | Item::Agents | Item::Time);
        let [top, middle, bottom] = layout.card(has);
        assert_eq!(items(&top), Some(vec![Item::Title, Item::Agents, Item::Time]));
        assert_eq!((middle, bottom), (None, None));
    }

    #[test]
    fn a_folder_row_leaves_out_what_its_heading_says() {
        let layout = Layout::resolve(&Stored::new());
        let has = |item| {
            matches!(item, Item::Title | Item::ProjectName | Item::Environment | Item::Agents)
        };
        let line = layout.under_title(has, false);
        assert_eq!(items(&line), Some(vec![Item::Environment, Item::Spacer, Item::Agents]));
        let logo = |item| matches!(item, Item::ProjectName | Item::Agents);
        assert_eq!(layout.under_title(logo, false), None);
        assert!(layout.under_title(logo, true).is_some());
    }
}
