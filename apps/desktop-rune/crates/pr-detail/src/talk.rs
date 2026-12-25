//! The conversation in order: loose comments, threads, commits and what happened to the request.

use std::collections::HashMap;
use std::rc::Rc;

use t3_prefs::parse_time;

use crate::logic::Outcome;
use crate::wire::*;

/// One thing said, with its replies when it is a thread.
#[derive(Clone, Debug)]
pub enum Item {
    Comment(Rc<Comment>),
    Thread(Rc<Thread>),
}

impl Item {
    /// The comment that started it. Threads without comments never become items.
    pub fn root(&self) -> &Comment {
        match self {
            Item::Comment(comment) => comment,
            Item::Thread(thread) => &thread.comments[0],
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Item::Comment(comment) => &comment.id,
            Item::Thread(thread) => &thread.id,
        }
    }

    pub fn is_dismissed(&self) -> bool {
        self.root().outcome() == Some(Outcome::Dismissed)
    }

    pub fn is_settled(&self) -> bool {
        self.is_dismissed() || matches!(self, Item::Thread(thread) if thread.is_resolved)
    }
}

/// How many replies the server has beyond the ones here, and whether it has more at all.
pub fn more_replies(thread: &Thread) -> (usize, bool) {
    let more = thread.comment_count.unwrap_or(0).saturating_sub(thread.comments.len());
    (more, more > 0 || thread.next_comments_cursor.is_some())
}

/// Comments and threads, oldest first. A comment that belongs to a thread shows only there.
pub fn conversation(activity: &Activity) -> Vec<Item> {
    let threads = activity.review_threads.iter().chain(&activity.overview_threads);
    let threads: Vec<&Thread> = threads.filter(|thread| !thread.comments.is_empty()).collect();
    let mut loose: HashMap<&str, &Comment> =
        activity.comments.iter().map(|comment| (comment.id.as_str(), comment)).collect();
    for comment in threads.iter().flat_map(|thread| &thread.comments) {
        loose.remove(comment.id.as_str());
    }
    let comments = activity.comments.iter().filter(|comment| loose.contains_key(&*comment.id));
    let mut items: Vec<Item> = comments
        .filter(|comment| {
            comment.outcome().is_some() || crate::logic::visible_body(&comment.body).is_some()
        })
        .map(|comment| Item::Comment(Rc::new(comment.clone())))
        .collect();
    items.extend(threads.into_iter().map(|thread| {
        let mut thread = thread.clone();
        for comment in &mut thread.comments {
            comment.kind = CommentKind::Line;
        }
        Item::Thread(Rc::new(thread))
    }));
    items.sort_by_key(|item| item.root().at());
    items
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Filter {
    pub bots: bool,
    pub resolved: bool,
}

impl Filter {
    pub fn shows(self, item: &Item, keeps_dismissed: bool) -> bool {
        let root = item.root();
        let bot = root.author.as_ref().is_some_and(|author| author.is_bot == Some(true));
        if bot && !self.bots && root.outcome().is_none() {
            return false;
        }
        self.resolved || !item.is_settled() || (keeps_dismissed && item.is_dismissed())
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    Opened,
    Commit(Rc<Commit>),
    Said(Item),
    /// Plain comments with nothing between them, newest first.
    Comments(Vec<Rc<Comment>>),
    Merged,
    Closed,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub key: String,
    pub at: i64,
    pub event: Event,
}

/// Everything that happened, newest first.
pub fn timeline(detail: &Detail, activity: &Activity) -> Vec<Row> {
    let row = |key: String, at: i64, event| Row { key, at, event };
    let mut rows = vec![row(
        "opened".into(),
        parse_time(&detail.created_at).unwrap_or_default(),
        Event::Opened,
    )];
    rows.extend(activity.commits.iter().map(|commit| {
        let at = parse_time(&commit.committed_date).unwrap_or_default();
        row(format!("commit-{}", commit.oid), at, Event::Commit(Rc::new(commit.clone())))
    }));
    rows.extend(
        conversation(activity)
            .into_iter()
            .map(|item| row(format!("said-{}", item.id()), item.root().at(), Event::Said(item))),
    );
    if let Some(at) = detail.merged_at.as_deref().and_then(parse_time) {
        rows.push(row("merged".into(), at, Event::Merged));
    } else if let Some(at) = detail.closed_at.as_deref().and_then(parse_time) {
        rows.push(row("closed".into(), at, Event::Closed));
    }
    rows.sort_by_key(|row| row.at);
    rows.reverse();
    group(rows)
}

fn plain(row: &Row) -> Option<&Rc<Comment>> {
    match &row.event {
        Event::Said(Item::Comment(comment)) if comment.outcome().is_none() => Some(comment),
        _ => None,
    }
}

fn group(rows: Vec<Row>) -> Vec<Row> {
    let mut grouped = Vec::with_capacity(rows.len());
    let mut rest = rows.into_iter().peekable();
    while let Some(first) = rest.next() {
        let mut comments: Vec<Rc<Comment>> = plain(&first).cloned().into_iter().collect();
        while let Some(next) = rest.next_if(|next| !comments.is_empty() && plain(next).is_some()) {
            comments.extend(plain(&next).cloned());
        }
        if comments.len() < 2 {
            grouped.push(first);
            continue;
        }
        // The oldest names the group, so a new comment does not close an open one.
        let oldest = comments.last().map(|comment| comment.id.clone()).unwrap_or_default();
        grouped.push(Row {
            key: format!("group-{oldest}"),
            at: first.at,
            event: Event::Comments(comments),
        });
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comment(id: &str, at: &str) -> Comment {
        Comment {
            id: id.into(),
            kind: CommentKind::Issue,
            body: "hello".into(),
            created_at: format!("2026-01-01T{at}:00Z"),
            ..Default::default()
        }
    }

    #[test]
    fn threads_claim_their_comments_and_neighbours_group() {
        let thread =
            Thread { id: "t".into(), comments: vec![comment("b", "02:00")], ..Default::default() };
        let activity = Activity {
            comments: ["01:00", "02:00", "03:00", "04:00"]
                .iter()
                .zip(["a", "b", "c", "d"])
                .map(|(at, id)| comment(id, at))
                .collect(),
            review_threads: vec![thread],
            ..Default::default()
        };
        let items: Vec<String> =
            conversation(&activity).iter().map(|item| item.id().to_owned()).collect();
        assert_eq!(items, ["a", "t", "c", "d"]);

        let detail = Detail { created_at: "2026-01-01T00:00:00Z".into(), ..Default::default() };
        let keys: Vec<String> =
            timeline(&detail, &activity).into_iter().map(|row| row.key).collect();
        assert_eq!(keys, ["group-c", "said-t", "said-a", "opened"]);
    }

    #[test]
    fn a_verdict_from_a_bot_is_never_hidden() {
        let bot = Some(Actor { is_bot: Some(true), login: "ci".into(), ..Default::default() });
        let mut said = Comment { author: bot, ..comment("a", "01:00") };
        assert!(!Filter::default().shows(&Item::Comment(Rc::new(said.clone())), false));
        said.review_state = Some("CHANGES_REQUESTED".into());
        assert!(Filter::default().shows(&Item::Comment(Rc::new(said)), false));
    }
}
