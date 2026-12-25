//! Requests that were answered, task lists, notices, and kinds this build does not know.

use rune::{Cx, El, col, el, row, text};
use serde_json::Value;
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_store::{
    ApprovalRequest, DynamicTool, Item, NotificationItem, PlanStep, Question, Status, SystemNotice,
    TodoList, UserInputRequest,
};
use t3_ui::{Icon, font, icon, text_button};

use crate::line::{self, Line};
use crate::{lifecycle, text as plain, tool_sign_in};

pub(crate) fn todo_list(app: &App, item: &Item, list: &TodoList) -> El {
    let done = list.steps.iter().filter(|step| step.status == Status::Completed).count();
    let next = |step: &&PlanStep| step.status == Status::Running;
    let current = list.steps.iter().find(next);
    let current = current.or_else(|| {
        list.steps
            .iter()
            .find(|step| !step.status.is_terminal())
            .filter(|_| item.status.is_active())
    });
    let args = [("done", done.into()), ("total", list.steps.len().into())];
    let mut label = t(app, "Tasks {done}/{total}", &args);
    if let Some(step) = current {
        label = format!("{label} \u{b7} {}", plain::one_line(&step.text));
    }
    let words = line::words(app, label.clone());
    Line::new(format!("todo-{}", item.id), line::mark(app, Icon::ListTodo), words, label)
        .detail(app, || {
            let why = list.explanation.as_deref().map(str::trim).filter(|why| !why.is_empty());
            col()
                .w_full()
                .gap(4.0)
                .children(why.map(|why| line::prose(why, app.colors.text_muted)))
                .children(list.steps.iter().map(|step| todo_step(app, step)))
        })
        .build(app)
}

fn todo_step(app: &App, step: &PlanStep) -> El {
    let c = &app.colors;
    let (glyph, ink) = match step.status {
        Status::Completed => (Icon::Check, c.success),
        Status::Failed => (Icon::X, c.error),
        Status::Running => (Icon::ArrowRight, c.text_strong),
        Status::Cancelled | Status::Interrupted => (Icon::Minus, c.text_faint),
        _ => (Icon::Circle, c.text_faint),
    };
    let words = if step.status == Status::Running { c.text } else { c.text_muted };
    row()
        .w_full()
        .gap(8.0)
        .items_start()
        .child(row().h(22.0).items_center().child(icon(glyph, 14.0).color(ink)))
        .child(line::prose(step.text.clone(), words))
}

/// Something the person answered, by question id: `{answers, attachmentsByQuestionId}`, or just
/// the answers from older servers.
struct Answers<'a> {
    answers: &'a Value,
    files: &'a Value,
}

impl<'a> Answers<'a> {
    fn new(answer: &'a Value) -> Self {
        let answers = answer.get("answers").filter(|answers| answers.is_object());
        Self { answers: answers.unwrap_or(answer), files: &answer["attachmentsByQuestionId"] }
    }

    fn of(&self, question: &Question) -> Vec<String> {
        let label = |value: &str| {
            let picked =
                question.options.iter().find(|option| option.value.as_deref() == Some(value));
            picked.map_or(value, |option| &option.label).to_owned()
        };
        let given = match &self.answers[&*question.id] {
            Value::Array(many) => many.iter().filter_map(Value::as_str).map(label).collect(),
            Value::String(one) if !one.trim().is_empty() => vec![label(one)],
            Value::Bool(yes) => vec![yes.to_string()],
            Value::Number(number) => vec![number.to_string()],
            _ => Vec::new(),
        };
        let files = self.files[&*question.id].as_array().into_iter().flatten();
        let files: Vec<&str> = files.filter_map(|file| file["name"].as_str()).collect();
        if files.is_empty() { given } else { given.into_iter().chain([files.join(", ")]).collect() }
    }
}

pub(crate) fn questions(
    app: &App,
    thread: &ThreadRef,
    item: &Item,
    request: &UserInputRequest,
) -> El {
    let c = &app.colors;
    let answers = request.question_answer.as_ref().map(Answers::new);
    let label = if answers.is_some() { "Answered questions" } else { "Input requested" };
    let label = t(app, label, &[]);
    let given: Vec<Vec<String>> = request
        .questions
        .iter()
        .map(|question| answers.as_ref().map_or(Vec::new(), |answers| answers.of(question)))
        .collect();
    let asked = request.questions.first().map(|question| plain::one_line(&question.question));
    let said = given.iter().filter(|given| !given.is_empty()).map(|given| given.join(", "));
    let said = plain::one_line(&said.collect::<Vec<_>>().join(" \u{b7} "));
    let preview = if said.is_empty() { asked.unwrap_or_default() } else { said };

    let words = row()
        .gap(8.0)
        .items_center()
        .min_w(0.0)
        .shrink()
        .child(line::words(app, label.clone()).shrink_by(0.0))
        .child(text(preview).font(line::TEXT).color(c.text_faint).truncate().shrink());
    let by = request.answered_by.as_ref().map(|by| {
        row()
            .gap(4.0)
            .items_center()
            .child(text(t(app, "answered by", &[])).font(font::SMALL).color(c.text_faint))
            .child(lifecycle::thread_link(app, &item.id, thread, by))
    });
    let mark = line::mark(app, Icon::MessageCircleQuestion);
    let line = Line::new(format!("questions-{}", item.id), mark, words, label).end_opt(by);
    line.detail(app, || {
        let entries = request.questions.iter().zip(given).map(|(question, given)| {
            let answer = match (given.is_empty(), answers.is_some()) {
                (false, _) => Some(given.join(", ")),
                (true, true) if question.multi_select => Some(t(app, "None selected", &[])),
                _ => None,
            };
            col()
                .w_full()
                .gap(2.0)
                .child(line::prose(question.question.clone(), c.text_muted))
                .children(answer.map(|answer| line::prose(answer, c.text)))
        });
        col().w_full().gap(10.0).children(entries)
    })
    .build(app)
}

pub(crate) fn approval(app: &App, item: &Item, request: &ApprovalRequest) -> El {
    let title = item.title.as_deref().map(str::trim).filter(|title| !title.is_empty());
    let label = title.map_or_else(|| t(app, "Approval requested", &[]), str::to_owned);
    let kind = request.request_kind.as_str().replace(['_', '-'], " ");
    let prompt = request.prompt.as_deref().map(str::trim).filter(|prompt| !prompt.is_empty());
    let what = plain::one_line(prompt.unwrap_or(&kind));
    let words = row()
        .gap(8.0)
        .items_center()
        .min_w(0.0)
        .shrink()
        .child(line::words(app, label.clone()))
        .child(text(what).font(line::TEXT).color(app.colors.text_faint).truncate().shrink());
    let line = Line::new(
        format!("approval-{}", item.id),
        line::mark(app, Icon::ShieldCheck),
        words,
        label,
    );
    match prompt.or(request.reason.as_deref()) {
        Some(_) => line.detail(app, || {
            let parts = [prompt, request.reason.as_deref()].into_iter().flatten();
            col()
                .w_full()
                .gap(6.0)
                .children(parts.map(|part| line::prose(part.trim(), app.colors.text_muted)))
        }),
        None => line,
    }
    .build(app)
}

pub(crate) fn notice(app: &App, thread: &ThreadRef, item: &Item, notice: &SystemNotice) -> El {
    if let Some(card) = tool_sign_in::card(app, thread, item, notice) {
        return card;
    }
    let c = &app.colors;
    let quiet = notice.level.as_deref().is_none_or(|level| level == "info");
    let (glyph, ink) = match quiet {
        true => (Icon::Zap, c.text_faint),
        false => (Icon::TriangleAlert, c.attention),
    };
    let words = line::prose(notice.message.trim(), if quiet { c.text_muted } else { c.attention });
    let key = format!("notice-{}", item.id);
    Line::new(key, icon(glyph, 16.0).color(ink), words, notice.message.clone())
        .end_opt(tool_sign_in::offer(app, thread, item, notice))
        .build(app)
}

/// News about background work. A subagent's is drawn as its row, when it is known.
pub(crate) fn notification(
    app: &App,
    thread: &ThreadRef,
    item: &Item,
    news: &NotificationItem,
) -> El {
    let c = &app.colors;
    let kind = news.source["kind"].as_str().unwrap_or_default();
    let failed = &*news.outcome == "failed";
    let glyph = match kind {
        _ if failed => Icon::CircleAlert,
        "subagent" | "delegated_task" => Icon::Bot,
        "command" => Icon::Terminal,
        "monitor" => Icon::Eye,
        _ => Icon::Zap,
    };
    let mark = icon(glyph, 16.0).color(if failed { c.error } else { c.text_faint });
    let key = format!("news-{}", item.id);
    let mut line = Line::new(
        key.clone(),
        mark,
        line::words(app, plain::one_line(&news.summary)),
        news.summary.clone(),
    );
    let child = news.source["childThreadId"].as_str().filter(|_| kind == "subagent");
    if let Some(child) = child {
        let (parent, child) = (
            thread.clone(),
            ThreadRef { environment: thread.environment.clone(), thread: child.into() },
        );
        let open = text_button(app, format!("{key}-open"), t(app, "Open subagent", &[]), {
            move |app, tx| crate::subagent::open(app, tx, &parent, &child)
        });
        line = line.end(open);
    }
    let detail = news.detail.as_deref().map(str::trim).filter(|detail| !detail.is_empty());
    let line = match detail {
        Some(detail) => line.detail(app, || output(app, detail)),
        None => line,
    };
    let links = news.threads.iter().map(|to| lifecycle::thread_link(app, &key, thread, to));
    match news.threads.is_empty() {
        true => line,
        false => line.below(row().w_full().gap(8.0).flex_wrap().children(links)),
    }
    .build(app)
}

/// What an agent told the person with `send_to_user`, which reads as its own words.
pub(crate) fn sent<'a>(item: &Item, tool: &'a DynamicTool) -> Option<&'a str> {
    let is_message = tool.tool_name.as_deref()?.ends_with("send_to_user");
    let said = tool.input["message"].as_str()?.trim();
    (is_message && item.status == Status::Completed && !said.is_empty()).then_some(said)
}

pub(crate) fn message(
    app: &App,
    cx: &mut Cx<App>,
    thread: &ThreadRef,
    item: &Item,
    said: &str,
) -> El {
    let key = format!("sent-{}", item.id);
    let said = t3_markdown::markdown(app, cx, &key, said, false, Some(thread));
    col()
        .key(format!("{key}-row"))
        .w_full()
        .gap(4.0)
        .role("article")
        .label("T3 Code")
        .child(text("T3 Code").font(font::SMALL_MEDIUM).color(app.colors.text_muted))
        .child(said)
}

/// Raw output: monospaced, cut to what reads at a glance.
pub(crate) fn output(app: &App, value: &str) -> El {
    let c = &app.colors;
    let style = font::MONO;
    col()
        .w_full()
        .max_h(320.0)
        .radius(12.0)
        .fill(t3_markdown::code_fill(c))
        .scroll(rune::ScrollSpec::default())
        .child(
            el().w_full().px(12.0).py(10.0).child(
                text(plain::cut(value, 20_000, "\n..."))
                    .font(style)
                    .color(c.text_muted)
                    .wrap()
                    .w_full()
                    .selectable(true),
            ),
        )
}

/// A kind this build has never heard of still says that it happened.
pub(crate) fn unknown(app: &App, item: &Item, value: &Value) -> El {
    let kind = value["type"].as_str().unwrap_or_default().replace('_', " ");
    let title = item.title.clone().filter(|title| !title.trim().is_empty()).unwrap_or(kind);
    if title.trim().is_empty() {
        return el();
    }
    let words = line::words(app, title.clone());
    Line::new(format!("item-{}", item.id), line::mark(app, Icon::Zap), words, title).build(app)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn question(id: &str) -> Question {
        serde_json::from_value(json!({
            "id": id, "question": "Which?", "options": [{ "label": "Fifty", "value": "50" }],
        }))
        .unwrap()
    }

    #[test]
    fn answers_are_read_in_both_shapes_and_by_their_label() {
        let new = json!({
            "answers": { "a": ["50", "more"] },
            "attachmentsByQuestionId": { "b": [{ "name": "x.png" }, { "name": "y.png" }] },
        });
        let answers = Answers::new(&new);
        assert_eq!(answers.of(&question("a")), ["Fifty", "more"]);
        assert_eq!(answers.of(&question("b")), ["x.png, y.png"]);
        let old = json!({ "a": "50 MB" });
        assert_eq!(Answers::new(&old).of(&question("a")), ["50 MB"]);
        assert!(Answers::new(&old).of(&question("c")).is_empty());
    }
}
