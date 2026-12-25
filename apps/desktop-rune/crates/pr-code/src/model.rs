//! What the server says about a pull request, as far as the code and guide tabs need it.
//! Mirrors `packages/contracts/src/pullRequest.ts` and `pullRequestReviewGuide.ts`.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    #[default]
    Comment,
    Approve,
    RequestChanges,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ViewedStore {
    #[default]
    Host,
    /// The host keeps no record, so the environment does.
    Environment,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Detail {
    pub provider: String,
    pub capabilities: Capabilities,
    pub viewer_permissions: Permissions,
    pub workspace_root: Option<String>,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: String,
    pub is_draft: bool,
    pub changed_files: usize,
    pub head_branch: String,
    pub head_sha: Option<String>,
    pub base_branch: String,
    pub viewer: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Capabilities {
    pub diff: bool,
    pub comment: bool,
    pub reactions: bool,
    pub viewed_files: Option<ViewedStore>,
    pub withheld_file_diff: bool,
    pub review: ReviewCapabilities,
    pub edit: EditCapabilities,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReviewCapabilities {
    pub inline_comment: bool,
    pub range_comment: bool,
    pub reply: bool,
    pub resolve: bool,
    pub verdicts: Vec<Verdict>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct EditCapabilities {
    pub comment: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Permissions {
    pub comment: bool,
    pub resolve: bool,
    pub verdicts: Vec<Verdict>,
    /// The viewer's approval shows but does not count towards required reviews.
    pub approval_advisory: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Activity {
    pub review_threads: Vec<Thread>,
    pub commits: Vec<Commit>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Commit {
    pub oid: String,
    #[serde(default)]
    pub message_headline: String,
    #[serde(default)]
    pub committed_date: String,
    pub changed_files: Option<usize>,
}

impl Commit {
    pub fn short(&self) -> &str {
        self.oid.get(..7).unwrap_or(&self.oid)
    }
}

/// Which half of the diff a line is numbered in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffSide {
    Left,
    #[default]
    Right,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub id: String,
    pub path: String,
    pub line: Option<u32>,
    #[serde(default)]
    pub side: DiffSide,
    #[serde(default)]
    pub is_resolved: bool,
    #[serde(default)]
    pub is_outdated: bool,
    #[serde(default)]
    pub comments: Vec<Comment>,
    pub comment_count: Option<usize>,
    pub next_comments_cursor: Option<String>,
    pub can_resolve: Option<bool>,
}

impl Thread {
    pub fn count(&self) -> usize {
        self.comment_count.unwrap_or(0).max(self.comments.len())
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub id: String,
    pub author: Option<Actor>,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub reactions: Vec<Reaction>,
    pub can_edit: Option<bool>,
}

impl Comment {
    pub fn login(&self) -> &str {
        self.author.as_ref().map_or("ghost", |author| &author.login)
    }

    pub fn face(&self, app: &t3_core::App, size: f32) -> rune::El {
        let picture = self.author.as_ref().and_then(|author| author.avatar_url.as_deref());
        t3_images::person(app, self.login(), picture, size)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Actor {
    pub login: String,
    pub name: Option<String>,
    pub avatar_url: Option<String>,
    pub is_bot: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Emoji {
    ThumbsUp,
    ThumbsDown,
    Laugh,
    Hooray,
    Confused,
    Heart,
    Rocket,
    Eyes,
}

impl Emoji {
    pub const ALL: [Self; 8] = [
        Self::ThumbsUp,
        Self::ThumbsDown,
        Self::Laugh,
        Self::Hooray,
        Self::Confused,
        Self::Heart,
        Self::Rocket,
        Self::Eyes,
    ];

    pub fn glyph(self) -> &'static str {
        match self {
            Self::ThumbsUp => "👍",
            Self::ThumbsDown => "👎",
            Self::Laugh => "😄",
            Self::Hooray => "🎉",
            Self::Confused => "😕",
            Self::Heart => "❤️",
            Self::Rocket => "🚀",
            Self::Eyes => "👀",
        }
    }

    /// Read out and shown in tooltips.
    pub fn name(self) -> &'static str {
        match self {
            Self::ThumbsUp => "thumbs up",
            Self::ThumbsDown => "thumbs down",
            Self::Laugh => "laugh",
            Self::Hooray => "hooray",
            Self::Confused => "confused",
            Self::Heart => "heart",
            Self::Rocket => "rocket",
            Self::Eyes => "eyes",
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reaction {
    pub content: Emoji,
    #[serde(default)]
    pub count: u32,
    #[serde(default)]
    pub actors: Vec<String>,
    #[serde(default)]
    pub viewer_has_reacted: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CommentPage {
    pub comments: Vec<Comment>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DiffPage {
    pub patch: String,
    pub truncated: bool,
    pub next_cursor: Option<String>,
    pub omitted_file_stats: Vec<FileStat>,
    pub withheld_files_readable: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct FileStat {
    pub path: String,
    pub additions: usize,
    pub deletions: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewedState {
    #[default]
    Unviewed,
    Viewed,
    /// Viewed once, and pushed to since.
    Dismissed,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct FilesViewed {
    pub files: Vec<FileViewed>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct FileViewed {
    pub path: String,
    pub state: ViewedState,
}

/// Where a comment is attached, in the form hosts take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum Position {
    Added { new_line: u32 },
    Deleted { old_line: u32 },
    Context { old_line: u32, new_line: u32, side: PositionSide },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PositionSide {
    Left,
    Right,
}

impl Position {
    /// The side and line the comment is drawn under.
    pub fn anchor(self) -> (DiffSide, u32) {
        match self {
            Self::Added { new_line } => (DiffSide::Right, new_line),
            Self::Deleted { old_line } => (DiffSide::Left, old_line),
            Self::Context { old_line, side: PositionSide::Left, .. } => (DiffSide::Left, old_line),
            Self::Context { new_line, .. } => (DiffSide::Right, new_line),
        }
    }
}

/// A line comment written but not sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    pub id: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub position: Position,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_position: Option<Position>,
    pub body: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GuideAnswer {
    pub guide: Option<Guide>,
    pub run: Option<GuideRun>,
    pub current_head_sha: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "_tag", rename_all_fields = "camelCase")]
pub enum GuideRun {
    Running {},
    Failed { head_sha: String, detail: String },
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Guide {
    pub head_sha: String,
    pub generated_at: String,
    pub stops: Vec<Stop>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Stop {
    pub title: String,
    pub summary: String,
    pub attention: Option<Attention>,
    pub excerpts: Vec<Excerpt>,
    pub files: Vec<StopFile>,
    pub notes: Vec<Note>,
    pub questions: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Attention {
    pub kind: AttentionKind,
    pub note: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AttentionKind {
    Tradeoff,
    Contract,
    Product,
    Risk,
    Accessibility,
}

impl AttentionKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Tradeoff => "A tradeoff to weigh",
            Self::Contract => "A contract to check",
            Self::Product => "A product call",
            Self::Risk => "A risk to judge",
            Self::Accessibility => "An accessibility call",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExcerptSide {
    #[default]
    New,
    Old,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Excerpt {
    pub path: String,
    pub side: ExcerptSide,
    pub start: u32,
    pub end: u32,
    pub caption: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct StopFile {
    pub path: String,
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Note {
    pub path: String,
    pub line: u32,
    pub title: String,
    pub body: String,
}
