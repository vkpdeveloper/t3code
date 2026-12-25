//! The publish dialog's three pages.

use rune::{El, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Dialog, FieldSize, Icon, Segmented, Tone, close,
    disclosure_chevron, font, host_icon, icon, input, labelled, motion, notice, open_link,
};

use crate::hosts::{Host, host_of};
use crate::publish::{
    KEY, Page, Publish, Ready, go, offered, open_settings, pick, result_words, send,
};
use crate::repos::Git;

pub(crate) fn draw(app: &App) {
    let publish = &app.get::<Git>().publish;
    let dialog = Dialog::new(KEY, t!(app, "Publish repository"))
        .description(t!(app, "Pick where to host it, then point us at a repo to push to."));
    dialog.build(app, |dialog| {
        let host = publish.host(offered(app));
        let dialog = dialog.child(steps(app, publish, host));
        match publish.page {
            Page::Provider => {
                dialog.child(providers(app, publish, host)).cancel(t!(app, "Cancel")).action(
                    Button::new(t!(app, "Next"))
                        .key("git-publish-next")
                        .primary()
                        .disabled(host.is_none())
                        .on_press(|app, tx| go(app, tx, Page::Repository)),
                )
            }
            Page::Repository => dialog
                .child(repository(app, publish, host))
                .action(
                    Button::new(t!(app, "Back"))
                        .key("git-publish-back")
                        .disabled(publish.sending)
                        .on_press(|app, tx| go(app, tx, Page::Provider)),
                )
                .action(
                    Button::new(if publish.sending {
                        t!(app, "Publishing...")
                    } else {
                        t_in(app, "verb", "Publish", &[])
                    })
                    .key("git-publish-send")
                    .primary()
                    .busy(publish.sending)
                    .disabled(!publish.sending && !host.is_some_and(|host| publish.can_send(host)))
                    .on_press(send),
                ),
            Page::Summary => dialog.child(summary(app, publish)).action(
                Button::new(t_in(app, "button, closes the finished publish dialog", "Done", &[]))
                    .key("git-publish-done")
                    .primary()
                    .on_press(|app, tx| close(app, tx, KEY)),
            ),
        }
    });
}

/// Where in the wizard this is. A finished step says what was chosen and goes back to it.
fn steps(app: &App, publish: &Publish, host: Option<&Host>) -> El {
    let c = &app.colors;
    let pages = [
        (Page::Provider, t!(app, "Provider"), host.map(|host| host.label.to_owned())),
        (
            Page::Repository,
            t!(app, "Repository"),
            publish.done.as_ref().map(|done| done.repository.name_with_owner.clone()),
        ),
        (Page::Summary, t!(app, "Summary"), None),
    ];
    let step = |(page, name, chosen): (Page, String, Option<String>)| {
        let (done, here) = (page < publish.page, page == publish.page);
        let ink = if here { c.text_strong } else { c.text_muted };
        let words = col()
            .w_full()
            .child(text(name.clone()).font(font::SMALL_MEDIUM).color(ink).truncate())
            .child(
                text(chosen.filter(|_| done).unwrap_or_default())
                    .font(font::SMALL)
                    .color(c.text_faint)
                    .truncate(),
            );
        let line = if here || done { c.accent } else { c.border };
        let step = col()
            .key(name.clone())
            .grow(1.0)
            .w(0.0)
            .gap(8.0)
            .child(el().w_full().h(2.0).radius(1.0).fill(line))
            .child(words);
        if !done || publish.page == Page::Summary || publish.sending {
            return step;
        }
        step.role("button")
            .label(name)
            .focusable(true)
            .press_on_return()
            .radius(4.0)
            .focus_ring(1.5, 2.0, c.focus)
            .on_press(move |app: &mut App, tx: &mut Tx| go(app, tx, page))
    };
    row().w_full().gap(8.0).children(pages.map(step))
}

/// A card that is one of several exclusive choices.
fn choice(
    app: &App,
    group: &str,
    key: String,
    lead: El,
    words: El,
    label: &str,
    selected: bool,
    press: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let c = &app.colors;
    let card = card(key).fill(c.raised);
    let card = if selected {
        card.child(t3_ui::motion::selection(app, group, 8.0))
    } else {
        card.hover_fill(c.row_highlight)
    };
    card.role("radio")
        .label(label)
        .checked(selected)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 2.0, c.focus)
        .on_press(press)
        .child(lead.key("lead"))
        .child(words.key("words").grow(1.0).w(0.0))
}

fn card(key: String) -> El {
    row()
        .key(key)
        .grow(1.0)
        .w(0.0)
        .min_h(48.0)
        .px(12.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .radius(8.0)
}

/// Two cards to a row, the last one keeping its width when it is alone.
fn pairs(cards: Vec<El>) -> El {
    let mut lines = col().w_full().gap(8.0);
    let mut cards = cards.into_iter();
    while let Some(first) = cards.next() {
        let second = cards.next().unwrap_or_else(|| el().grow(1.0).w(0.0));
        lines = lines.child(row().w_full().gap(8.0).child(first).child(second));
    }
    lines
}

fn titled(app: &App, title: String, content: El) -> El {
    let title_line = text(title.clone()).font(font::SMALL_MEDIUM).color(app.colors.text);
    col().w_full().gap(8.0).child(title_line).child(content.role("radiogroup").label(title))
}

fn providers(app: &App, publish: &Publish, host: Option<&Host>) -> El {
    let c = &app.colors;
    if let Some(error) = &publish.error {
        return notice(app, Tone::Error, error, None);
    }
    if publish.found.is_none() {
        return t3_ui::busy_mark(app, 16.0);
    }
    let option = |it: &'static Host| {
        let name = text(it.label).font(font::ROW_MEDIUM).color(c.text).truncate();
        let mark = host_icon(app, it.kind, 20.0);
        let key = format!("git-host-{}", it.kind);
        let missing = match publish.ready(it) {
            Ready::Yes => {
                let selected = host.is_some_and(|host| host.kind == it.kind);
                return choice(
                    app,
                    "git-hosts",
                    key,
                    mark,
                    name,
                    it.label,
                    selected,
                    move |app, _| {
                        pick(app, it);
                    },
                );
            }
            Ready::NotLooked => t!(
                app,
                "Provider status unavailable. Open Settings -> Source control & issues and rescan."
            ),
            Ready::NoTool(hint) => hint,
            Ready::SignedOut { detail: Some(detail), .. } => detail,
            Ready::SignedOut { host, detail: None } => t!(
                app,
                "{provider} is not authenticated. Open Settings -> Source control & issues for \
                 setup guidance.",
                provider = host.as_str()
            ),
        };
        let set_up = Button::new(t!(app, "Setup Required"))
            .key(format!("git-host-setup-{}", it.kind))
            .kind(ButtonKind::WarningOutline)
            .size(ButtonSize::Micro)
            .tooltip(missing)
            .on_press(open_settings);
        card(key)
            .fill(c.raised)
            .child(mark.opacity(0.64))
            .child(name.color(c.text_muted).grow(1.0).w(0.0))
            .child(set_up.build(app))
    };
    let cards = publish.hosts(offered(app)).into_iter().map(option).collect();
    titled(app, t!(app, "Provider"), pairs(cards))
}

fn repository(app: &App, publish: &Publish, host: Option<&Host>) -> El {
    let c = &app.colors;
    let Some(host) = host else { return el() };
    let mut before = row().gap(6.0).items_center().child(host_icon(app, host.kind, 14.0));
    if let Some(address) = publish.address(host) {
        let address = text(format!("{address}/")).font(font::MONO).color(c.text_muted);
        before = before.child(address.truncate().max_w(200.0));
    }
    let path = input(&publish.repository, t!(app, "Repository"), FieldSize::Md)
        .placeholder(host.path_hint)
        .leading(before)
        .disabled(publish.sending)
        .on_edit(|app: &mut App| &mut app.get_mut::<Git>().publish.repository)
        .on_submit(send)
        .build(&app.kit)
        .key("git-publish-repository");
    let access = |private: bool, mark, title: String, who: String| {
        let words = col()
            .child(text(title.clone()).font(font::ROW_MEDIUM).color(c.text).truncate())
            .child(text(who).font(font::SMALL).color(c.text_muted).truncate());
        let key = format!("git-publish-{}", if private { "private" } else { "public" });
        let mark = icon(mark, 16.0).color(c.text_muted);
        choice(
            app,
            "git-visibility",
            key,
            mark,
            words,
            &title,
            publish.private == private,
            move |app, _| {
                let publish = &mut app.get_mut::<Git>().publish;
                publish.private = if publish.sending { publish.private } else { private };
            },
        )
    };
    let access = pairs(vec![
        access(true, Icon::Lock, t!(app, "Private"), t!(app, "Only invited people")),
        access(false, Icon::Globe, t!(app, "Public"), t!(app, "Anyone on the web")),
    ]);
    let mut page = col()
        .w_full()
        .gap(16.0)
        .child(labelled(app, t!(app, "Repository"), path, None))
        .child(titled(app, t!(app, "Visibility"), access))
        .child(advanced(app, publish));
    if let Some(error) = &publish.error {
        let failed = format!("{}: {error}", t!(app, "Publish failed"));
        page = page.child(notice(app, Tone::Error, failed, None).key("git-publish-error"));
    }
    page
}

fn advanced(app: &App, publish: &Publish) -> El {
    let c = &app.colors;
    let label = t_in(app, "publish dialog section of advanced options", "Advanced", &[]);
    let header = row()
        .key("git-publish-advanced")
        .gap(4.0)
        .items_center()
        .radius(4.0)
        .role("button")
        .label(label.clone())
        .expanded(publish.advanced)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 2.0, c.focus)
        .on_press(|app: &mut App, tx: &mut Tx| {
            let publish = &mut app.get_mut::<Git>().publish;
            publish.advanced = !publish.advanced;
            tx.animated();
        })
        .child(disclosure_chevron(app, publish.advanced, 14.0))
        .child(text(label).font(font::SMALL_MEDIUM).color(c.text_muted));
    let remote = input(&publish.remote, t_in(app, "git remote name", "Remote", &[]), FieldSize::Md)
        .placeholder("origin")
        .disabled(publish.sending)
        .on_edit(|app: &mut App| &mut app.get_mut::<Git>().publish.remote)
        .build(&app.kit);
    let remote = labelled(app, t_in(app, "git remote name", "Remote", &[]), remote, None);
    let protocol = Segmented::new("git-protocol", &["SSH", "HTTPS"], usize::from(!publish.ssh))
        .disabled(publish.sending)
        .on_change(|app, index, _| app.get_mut::<Git>().publish.ssh = index == 0)
        .build(app);
    let protocol = labelled(app, t!(app, "Protocol"), protocol, None);
    let fields = row()
        .w_full()
        .pt(12.0)
        .gap(16.0)
        .items_start()
        .child(remote.grow(1.0).w(0.0))
        .child(protocol.grow(1.0).w(0.0));
    col().w_full().child(row().child(header)).child(motion::expand(
        "git-publish-advanced-fields",
        publish.advanced,
        fields,
    ))
}

fn summary(app: &App, publish: &Publish) -> El {
    let c = &app.colors;
    let Some(done) = &publish.done else { return el() };
    let (title, words) = result_words(app, done);
    let provider = done.repository.provider.as_str();
    let label = host_of(provider).map_or(provider, |host| host.label);
    let url = done.repository.url.clone();
    let line = |content: rune::El| content.wrap().align(rune::Align::Center);
    col()
        .w_full()
        .gap(16.0)
        .child(
            col()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(icon(Icon::CircleCheck, 24.0).color(c.success))
                .child(line(text(title).font(font::HEADING).color(c.text_strong)))
                .child(line(text(words).font(font::ROW).color(c.text_muted)).max_w(340.0)),
        )
        .child(
            t3_ui::card(app).child(
                row()
                    .w_full()
                    .h(36.0)
                    .px(12.0)
                    .gap(8.0)
                    .items_center()
                    .child(host_icon(app, provider, 14.0))
                    .child(
                        text(&done.repository.name_with_owner)
                            .font(font::MONO)
                            .color(c.text)
                            .truncate()
                            .shrink(),
                    ),
            ),
        )
        .child(
            Button::new(t!(app, "Open on {provider}", provider = label))
                .key("git-publish-open")
                .fill_width()
                .on_press(move |app, tx| open_link(app, tx, &url))
                .build(app),
        )
}
