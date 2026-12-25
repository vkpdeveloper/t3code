//! The floating button over a pull request, and the comment and review form it opens.

use rune::{Cx, El, Key as Press, KeyEvent, TextEdit, Tx, col, el, row, text};
use t3_core::{App, motion};
use t3_prefs::t;
use t3_ui::{
    Button, ButtonKind, ButtonSize, FieldSize, Icon, Placement, Popover, Segmented, Select, font,
    text_area,
};

use crate::act;
use crate::drafts;
use crate::load::{self, Part};
use crate::model::Verdict;
use crate::state::{Key, Review, find, find_mut};

pub const POPUP: &str = "pr-review";

pub fn button(app: &App, cx: &mut Cx<App>, key: &Key) -> El {
    let (opened, closed) = (key.clone(), key.clone());
    let place = el()
        .key(format!("pr-review-{}-{}", key.environment, key.url))
        .on_mount(move |app: &mut App, tx: &mut Tx| load::open(app, tx, &opened, Part::Button))
        .on_unmount(move |app: &mut App, tx: &mut Tx| {
            load::close(app, tx, &closed, Part::Button);
            t3_ui::close(app, tx, POPUP);
        });
    let Some(review) = find(app, key) else { return place };
    let (comments, reviews) = (review.can_comment(), !review.verdicts().is_empty());
    if !comments && !reviews {
        return place;
    }
    let c = &app.colors;
    let count = review.drafts.pending.len();
    let label = if reviews { "Write a review" } else { "Leave a comment" };
    let badge = (count > 0).then(|| {
        row()
            .key("pr-review-count")
            .pin(None, Some(-5.0), Some(-5.0), None)
            .h(18.0)
            .min_w(18.0)
            .px(4.0)
            .center()
            .radius(9.0)
            .fill(c.accent)
            .transition(t3_ui::motion::pop())
            .child(t3_ui::motion::number(
                app,
                "pr-review-count-value",
                count,
                font::TINY_MEDIUM,
                rune::Color::WHITE,
            ))
    });
    let trigger = el()
        .size(40.0, 40.0)
        .radius(20.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .hover_fill(c.raised)
        .press_scale(0.96)
        .role("button")
        .label(t(app, label, &[]))
        .help(t(app, label, &[]))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 1.0, c.focus)
        .child(
            row()
                .w_full()
                .h_full()
                .center()
                .child(t3_ui::icon(Icon::MessageSquare, 16.0).color(c.text)),
        )
        .children(badge);
    let width = (cx.window_width() - 32.0).min(448.0);
    let popover = Popover::new(POPUP)
        .label(t(app, label, &[]))
        .placement(Placement::TopEnd)
        .padding(12.0)
        .width(width);
    place.child(popover.build(app, trigger, || form(app, key, review, comments, reviews)))
}

fn form(app: &App, key: &Key, review: &Review, comments: bool, reviews: bool) -> El {
    let reviewing = reviews && (review.reviewing || !comments);
    let count = review.drafts.pending.len();
    let modes = (comments && reviews).then(|| {
        let review_label = match count {
            0 => t(app, "Review", &[]),
            _ => t(app, "Review ({count})", &[("count", count.into())]),
        };
        let key = key.clone();
        Segmented::new("pr-review-mode", &[t(app, "Comment", &[]), review_label], reviewing.into())
            .on_change(move |app, index, tx| {
                if let Some(review) = find_mut(app, &key) {
                    review.reviewing = index == 1;
                }
                tx.motion(motion::LAYOUT);
            })
            .build(app)
    });
    let discard = (reviewing && count > 0).then(|| {
        let key = key.clone();
        Button::icon(Icon::Trash2, t(app, "Discard pending line comments", &[]))
            .key("pr-review-discard")
            .size(ButtonSize::Xs)
            .disabled(review.sending)
            .on_press(move |app, _| act::discard_pending(app, &key))
            .build(app)
    });
    let close = Button::icon(Icon::X, t(app, "Close composer", &[]))
        .key("pr-review-close")
        .size(ButtonSize::Xs)
        .on_press(|app, tx| t3_ui::close(app, tx, POPUP));
    let head = row()
        .w_full()
        .gap(4.0)
        .items_center()
        .children(modes)
        .child(el().grow(1.0))
        .children(discard)
        .child(close.build(app));
    let body = if reviewing { review_form(app, key, review) } else { comment(app, key, review) };
    col().w_full().gap(10.0).child(head).child(body)
}

struct Field<'a> {
    name: &'a str,
    label: String,
    placeholder: String,
    edit: &'a TextEdit,
    get: fn(&mut Review) -> &mut TextEdit,
    send: fn(&mut App, &Key, String),
}

fn field(app: &App, key: &Key, field: Field, disabled: bool) -> El {
    let Field { get, send, .. } = field;
    let (edited, changed, pressed) = (key.clone(), key.clone(), key.clone());
    text_area(field.edit, field.label, 3, 14)
        .placeholder(field.placeholder)
        .disabled(disabled)
        .autofocus()
        .on_edit_opt(move |app: &mut App| find_mut(app, &edited).map(get))
        .on_change(move |app: &mut App, _: &mut Tx| drafts::save(app, &changed))
        .on_key_preview(move |app: &mut App, event: &KeyEvent, _: &mut Tx| {
            let sends = event.key == Press::Enter && (event.mods.cmd || event.mods.ctrl);
            if sends {
                send(app, &pressed, POPUP.to_owned());
            }
            sends
        })
        .build(&app.kit)
        .key(field.name)
}

fn comment(app: &App, key: &Key, review: &Review) -> El {
    let label = t(app, "Leave a comment", &[]);
    let area = Field {
        name: "pr-review-comment",
        label: label.clone(),
        placeholder: label,
        edit: &review.drafts.comment,
        get: |review| &mut review.drafts.comment,
        send: act::post_comment,
    };
    let owner = key.clone();
    let send = Button::new(t(app, "Comment", &[]))
        .key("pr-review-post")
        .primary()
        .size(ButtonSize::Xs)
        .busy(review.sending)
        .disabled(review.drafts.comment.text.trim().is_empty())
        .on_press(move |app, _| act::post_comment(app, &owner, POPUP.to_owned()));
    col()
        .key("pr-review-comment-form")
        .w_full()
        .gap(8.0)
        .child(field(app, key, area, review.sending))
        .child(row().w_full().justify_end().child(send.build(app)))
}

fn name(verdict: Verdict) -> (&'static str, &'static str) {
    match verdict {
        Verdict::Comment => ("comment", "Comment"),
        Verdict::Approve => ("approve", "Approve"),
        Verdict::RequestChanges => ("request-changes", "Request changes"),
    }
}

fn review_form(app: &App, key: &Key, review: &Review) -> El {
    let c = &app.colors;
    let verdict = act::verdict(review);
    let placeholder = if act::needs_summary(review, verdict) {
        "Summarize your review (required to request changes)"
    } else if verdict == Verdict::Approve || !review.drafts.pending.is_empty() {
        "Summarize your review (optional)"
    } else {
        "Summarize your review or add line comments"
    };
    let area = Field {
        name: "pr-review-summary",
        label: t(app, "Review summary", &[]),
        placeholder: t(app, placeholder, &[]),
        edit: &review.drafts.summary,
        get: |review| &mut review.drafts.summary,
        send: act::submit,
    };
    let advisory = review.detail.as_ref().is_some_and(|it| it.viewer_permissions.approval_advisory);
    let advice = (advisory && verdict == Verdict::Approve).then(|| {
        let words = "Without write access, your approval is visible but doesn't count toward required reviews.";
        text(t(app, words, &[])).font(font::SMALL).color(c.text_muted).wrap()
    });
    let offered = [Verdict::Comment, Verdict::Approve, Verdict::RequestChanges]
        .into_iter()
        .filter(|verdict| review.verdicts().contains(verdict))
        .collect::<Vec<_>>();
    let choose = (offered.len() > 1).then(|| {
        let owner = key.clone();
        let select = Select::new("pr-review-verdict", t(app, "Review verdict", &[]))
            .size(FieldSize::Compact)
            .width(184.0)
            .current(name(verdict).0)
            .disabled(review.sending)
            .on_change(move |app, id, _| {
                let Some(review) = find_mut(app, &owner) else { return };
                let all = [Verdict::Comment, Verdict::Approve, Verdict::RequestChanges];
                if let Some(chosen) = all.into_iter().find(|verdict| name(*verdict).0 == id) {
                    review.drafts.verdict = chosen;
                }
            });
        let select = offered.iter().fold(select, |select, verdict| {
            let (id, label) = name(*verdict);
            select.option(id, t(app, label, &[]))
        });
        select.build(app)
    });
    let owner = key.clone();
    let label = if review.sending { "Submitting..." } else { "Submit review" };
    let send = Button::new(t(app, label, &[]))
        .key("pr-review-submit")
        .kind(ButtonKind::Primary)
        .size(ButtonSize::Compact)
        .busy(review.sending)
        .disabled(!act::can_submit(review))
        .on_press(move |app, _| act::submit(app, &owner, POPUP.to_owned()));
    col()
        .key("pr-review-form")
        .w_full()
        .gap(8.0)
        .child(field(app, key, area, review.sending))
        .children(advice)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .items_center()
                .children(choose)
                .child(send.build(app)),
        )
}
