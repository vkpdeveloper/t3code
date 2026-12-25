//! Every widget in its states: `cargo run -p t3-ui --example gallery -- --snap out.png`.

use rune::{Cx, El, ScrollSpec, TextEdit, Tx, col, el, row, text};
use t3_core::App;
use t3_ui::*;

struct Gallery {
    on: bool,
    wrap: bool,
    choice: usize,
    tab: usize,
    level: f32,
    density: String,
    theme: String,
    model: String,
    name: TextEdit,
    rename: TextEdit,
    search: TextEdit,
    notes: TextEdit,
    secret: TextEdit,
    open: bool,
    split: f32,
    count: u32,
    sort: &'static str,
    items: Vec<u32>,
}

fn main() {
    t3_core::demo::run("Widgets", (1240.0, 1560.0), setup, view);
}

fn setup(app: &mut App) {
    register(app);
    if let Some(handle) = app.handle.clone() {
        handle.update(|_: &mut App, tx: &mut Tx| font::apply(tx, None, None));
    }
    app.insert(Gallery {
        on: true,
        wrap: false,
        choice: 1,
        tab: 0,
        level: 14.0,
        density: "comfortable".into(),
        theme: "dark".into(),
        model: "opus".into(),
        name: TextEdit::new("desktop-rune"),
        rename: TextEdit::new("Port the sidebar"),
        search: TextEdit::new(""),
        notes: TextEdit::new("Keep the diff small.\nCheck it at two sizes."),
        secret: TextEdit::new("letmein"),
        open: true,
        split: 180.0,
        count: 128,
        sort: "recent",
        items: vec![1, 2, 3],
    });
}

fn state(app: &mut App) -> &mut Gallery {
    app.get_mut::<Gallery>()
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let blocks: [Vec<El>; 3] = [
        vec![buttons(app), toggles(app), fields(app), badges(app), motions(app)],
        vec![popups(app), settings(app), splits(app)],
        vec![icons(app), projects(app), states(app)],
    ];
    let columns = ((cx.window_width() / 400.0) as usize).clamp(1, 3);
    let mut lanes: Vec<El> = (0..columns).map(|_| col().grow(1.0).w(0.0).gap(32.0)).collect();
    for (index, block) in blocks.into_iter().enumerate() {
        let lane = &mut lanes[index.min(columns - 1)];
        *lane = std::mem::replace(lane, el()).children(block);
    }
    let page = row().w_full().padding(24.0).gap(32.0).items_start().children(lanes);
    dialogs(app);
    col().w_full().h_full().key("page").scroll(ScrollSpec::default()).child(page)
}

fn block(app: &App, title: &str, content: impl IntoIterator<Item = El>) -> El {
    col().w_full().gap(12.0).child(section_label(app, title)).children(content)
}

fn line(items: impl IntoIterator<Item = El>) -> El {
    row().w_full().gap(8.0).items_center().flex_wrap().children(items)
}

fn nothing(_: &mut App, _: &mut Tx) {}

fn buttons(app: &App) -> El {
    use ButtonKind::*;
    let kinds = [
        ("Primary", Primary),
        ("Outline", Outline),
        ("Secondary", Secondary),
        ("Ghost", Ghost),
        ("Muted", GhostMuted),
        ("Remove", GhostDanger),
        ("Delete", Danger),
        ("Discard", DangerOutline),
        ("Overwrite", WarningOutline),
        ("Overlay", Overlay),
    ];
    let kinds =
        kinds.map(|(label, kind)| Button::new(label).kind(kind).on_press(nothing).build(app));
    let sizes = [
        ("Xl", ButtonSize::Xl),
        ("Lg", ButtonSize::Lg),
        ("Md", ButtonSize::Md),
        ("Sm", ButtonSize::Sm),
        ("Compact", ButtonSize::Compact),
        ("Xs", ButtonSize::Xs),
        ("Micro", ButtonSize::Micro),
        ("Tiny", ButtonSize::Tiny),
    ];
    let sizes =
        sizes.map(|(label, size)| Button::new(label).size(size).on_press(nothing).build(app));
    let icons = [ButtonSize::Lg, ButtonSize::Md, ButtonSize::Sm, ButtonSize::Xs, ButtonSize::Micro];
    let icons = icons.into_iter().enumerate().map(|(index, size)| {
        Button::icon(Icon::Settings, "Settings")
            .key(format!("icon-button-{index}"))
            .size(size)
            .shortcut("mod+,")
            .on_press(nothing)
            .build(app)
    });
    let extras = [
        Button::new("New thread").lead(Icon::Plus).primary().on_press(nothing).build(app),
        Button::new("main").lead(Icon::GitBranch).chevron().on_press(nothing).build(app),
        Button::new("Saving").busy(true).build(app),
        Button::new("Disabled").key("off").disabled(true).on_press(nothing).build(app),
        Button::new("Off").key("off-primary").primary().disabled(true).on_press(nothing).build(app),
        Button::icon(Icon::Pin, "Pin").ghost().pressed(true).on_press(nothing).build(app),
        copy_button(app, "copy-path", "Copy path", ButtonSize::Md, |_| "/srv/app".into()),
        text_button(app, "clear", "Clear all", nothing),
        link(app, "Read more", "https://example.com"),
    ];
    block(app, "Buttons", [line(kinds), line(sizes), line(icons), line(extras)])
}

fn toggles(app: &App) -> El {
    let s = app.get::<Gallery>();
    let set_on = |app: &mut App, on, _: &mut Tx| state(app).on = on;
    let set_wrap = |app: &mut App, on, _: &mut Tx| state(app).wrap = on;
    let choose = |app: &mut App, index, _: &mut Tx| state(app).choice = index;
    let switches = [
        switch(app, "switch-a", "Notifications", s.on, set_on),
        switch(app, "switch-b", "Wrap lines", s.wrap, set_wrap),
        Toggle::new("switch-c", "Locked", true).disabled(true).switch(app),
    ];
    let checks = [
        checkbox(app, "check-a", "Run checks", s.on, set_on),
        checkbox(app, "check-b", "Wrap lines", s.wrap, set_wrap),
        Toggle::new("check-c", "Some files", false).mixed(true).checkbox(app),
        Toggle::new("check-d", "Locked", true).disabled(true).checkbox(app),
    ];
    let radio = radio_group(
        app,
        "density",
        "Density",
        &[("compact", "Compact"), ("comfortable", "Comfortable")],
        &s.density,
        |app, id, _| state(app).density = id.into(),
    );
    let segmented =
        Segmented::new("view", &["Unified", "Split", "Files"], s.choice).on_change(choose);
    let glyphs = Segmented::new("layout", &["List", "Grid"], s.choice.min(1))
        .icon(0, Icon::ListTree)
        .icon(1, Icon::LayoutGrid)
        .icon_only()
        .on_change(choose);
    let size = slider(app, "size", "Text size", s.level, 10.0..=20.0, 1.0, |app, value, _, tx| {
        state(app).level = value;
        tx.instant();
    });
    let value = text(format!("{}px", s.level)).font(font::SMALL).color(app.colors.text_muted);
    let tabs = tabs(app, "tabs", &["Changes", "Files", "Terminal"], s.tab, |app, tab, _| {
        state(app).tab = tab;
    });
    let rows = [
        line(switches),
        line(checks),
        radio,
        line([segmented.build(app), glyphs.build(app)]),
        line([size, value]),
        tabs,
    ];
    block(app, "Choices", rows)
}

fn fields(app: &App) -> El {
    let s = app.get::<Gallery>();
    let name = |size| input(&s.name, "Name", size).on_edit(|app: &mut App| &mut state(app).name);
    let wrong = name(FieldSize::Md).invalid(true).build(&app.kit).key("name-wrong");
    let search = search_input(&s.search, "Search threads", FieldSize::Sm)
        .on_edit(|app: &mut App| &mut state(app).search);
    let secret = input(&s.secret, "API key", FieldSize::Md)
        .secure()
        .on_edit(|app: &mut App| &mut state(app).secret);
    let notes = text_area(&s.notes, "Notes", 3, 8).on_edit(|app: &mut App| &mut state(app).notes);
    let rows = [
        labelled(app, "Name", name(FieldSize::Md).build(&app.kit).key("name"), None),
        labelled(app, "Branch", wrong, Some("A branch with this name exists.")),
        search.build(&app.kit).key("search"),
        secret.build(&app.kit).key("secret"),
        input(&s.name, "Name", FieldSize::Md).disabled(true).build(&app.kit).key("name-off"),
        notes.build(&app.kit).key("notes"),
        row().w_full().gap(8.0).child(theme_select(app, "theme-field")).child(model_select(app)),
    ];
    block(app, "Fields", rows)
}

fn theme_select(app: &App, key: &str) -> El {
    Select::new(key, "Theme")
        .option("system", "System")
        .option("light", "Light")
        .option("dark", "Dark")
        .current(&app.get::<Gallery>().theme)
        .width(160.0)
        .on_change(|app, id, _| state(app).theme = id.into())
        .build(app)
}

fn model_select(app: &App) -> El {
    let models = ["Opus", "Sonnet", "Haiku", "Fable"];
    let options = models.map(|name| ComboboxOption::new(name.to_lowercase(), name)).to_vec();
    SearchSelect::new("model", "Model")
        .options(options)
        .current(&app.get::<Gallery>().model)
        .search_placeholder("Search models")
        .empty("No models found")
        .width(180.0)
        .on_change(|app, id, _| state(app).model = id.into())
        .build(app)
}

fn badges(app: &App) -> El {
    let tones =
        [Tone::Neutral, Tone::Accent, Tone::Info, Tone::Success, Tone::Warning, Tone::Error];
    let badges = tones.map(|tone| badge(app, format!("{tone:?}"), tone));
    let others = [
        outline_badge(app, "v0.4.1"),
        label_badge(app, "bug", rgb(0xd73a4a)),
        count_badge(app, 12),
        status_dot(app.colors.success, 8.0),
        keycaps(app, "mod+shift+k"),
        keycaps(app, "esc"),
        status_line(app, Icon::GitMerge, "Merged", Tone::Accent),
    ];
    block(app, "Badges and keys", [line(badges), line(others)])
}

fn motions(app: &App) -> El {
    let s = app.get::<Gallery>();
    let c = &app.colors;
    let count = motion::number(app, "count", s.count, font::HEADING, c.text);
    let bump = Button::new("Add").key("add-item").size(ButtonSize::Xs).on_press(|app, tx| {
        let s = state(app);
        s.count += 7;
        s.items.insert(0, s.count);
        tx.animated();
    });
    let items = s.items.iter().map(|item| {
        let item = *item;
        let remove = Button::icon(Icon::X, "Remove")
            .key("remove")
            .size(ButtonSize::Micro)
            .on_press(move |app, tx| {
                state(app).items.retain(|other| *other != item);
                tx.animated();
            })
            .build(app);
        let key = format!("item-{item}");
        let content = row()
            .key(key.clone())
            .w_full()
            .h(28.0)
            .px(8.0)
            .items_center()
            .radius(6.0)
            .hover_group()
            .hover_fill(c.row_hover)
            .child(text(format!("Item {item}")).font(font::ROW).color(c.text))
            .child(el().grow(1.0))
            .child(motion::reveal_on_hover(remove, key));
        motion::list_item(content, 0)
    });
    let list = col().w_full().children(items);
    let section = collapsible(
        app,
        "threads",
        "Threads",
        s.open,
        Some(count_badge(app, s.items.len())),
        list,
        |app, tx| {
            let s = state(app);
            s.open = !s.open;
            tx.animated();
        },
    );
    block(app, "Movement", [line([count, bump.build(app)]), section])
}

fn more_menu(menu: Menu) -> Menu {
    menu.label("Thread")
        .item(MenuItem::new("Rename").icon(Icon::Pencil).shortcut("f2").on_select(|app, tx| {
            open(app, tx, "rename");
        }))
        .item(MenuItem::new("Copy link").icon(Icon::Link).on_select(|_, tx| copy(tx, "link")))
        .item(MenuItem::new("Open in").icon(Icon::ExternalLink).submenu(|menu| {
            menu.item(MenuItem::new("VS Code").brand(Brand::VsCode).on_select(nothing))
                .item(MenuItem::new("Zed").brand(Brand::Zed).on_select(nothing))
        }))
        .item(MenuItem::new("Merge").icon(Icon::GitMerge).disabled_because("Checks are running"))
        .separator()
        .item(
            MenuItem::new("Delete")
                .icon(Icon::Trash2)
                .danger()
                .shortcut("mod+backspace")
                .on_select(ask),
        )
}

fn ask(app: &mut App, tx: &mut Tx) {
    let question = Confirm::new("Delete thread?")
        .body("Its messages and checkpoints are removed. This cannot be undone.")
        .action("Delete")
        .danger()
        .on_confirm(|app, tx| toast(app, tx, Toast::success("Thread deleted")));
    confirm(app, tx, question);
}

fn popups(app: &App) -> El {
    let sort = app.get::<Gallery>().sort;
    let c = &app.colors;
    let more = Button::icon(Icon::Ellipsis, "More actions").build(app);
    let sorting = Button::new("Sort").key("sort-button").chevron().build(app);
    let choice = move |id: &'static str, label: &str| {
        MenuItem::new(label).radio(sort == id).on_select(move |app, _| state(app).sort = id)
    };
    let wrap = app.get::<Gallery>().wrap;
    let menus = [
        menu(app, "more", more, more_menu),
        menu(app, "sort", sorting, |menu| {
            menu.item(choice("recent", "Recent")).item(choice("name", "Name")).separator().item(
                MenuItem::new("Wrap lines").checked(wrap).keep_open().on_select(|app, _| {
                    let s = state(app);
                    s.wrap = !s.wrap;
                }),
            )
        }),
        Popover::new("info").label("Context").width(260.0).build(
            app,
            Button::new("Popover").build(app),
            || {
                col()
                    .gap(10.0)
                    .child(text("Context").font(font::BODY_MEDIUM).color(c.text))
                    .child(progress(app, "Context used", 0.42))
                    .child(theme_select(app, "theme-popover"))
            },
        ),
        hover_card(
            app,
            "card",
            Button::new("Hover card").build(app),
            Placement::BottomStart,
            || text("Opened by resting the pointer").font(font::SMALL).color(c.text_muted),
        ),
    ];
    let opener = |label: &str, key: &'static str| {
        Button::new(label).key(format!("open-{key}")).on_press(move |app, tx| open(app, tx, key))
    };
    let windows = [
        opener("Dialog", "rename").build(app),
        opener("Sheet", "sheet").build(app),
        Button::new("Confirm").key("open-confirm").on_press(ask).build(app),
    ];
    let say = |key: &str, make: fn() -> Toast| {
        Button::new(key).key(format!("toast-{key}")).size(ButtonSize::Xs).on_press(
            move |app, tx| {
                toast(app, tx, make());
            },
        )
    };
    let toasts = [
        say("Info", || Toast::info("Update ready").action("Restart", nothing)),
        say("Success", || Toast::success("Pushed to main").description("3 commits, 12 files")),
        say("Warning", || Toast::warning("Branch is behind").description("Pull before you push.")),
        say("Error", || {
            Toast::error("Could not push")
                .description("The remote has work you do not have locally.")
                .details("error: failed to push some refs\nhint: fetch first")
        }),
        say("Loading", || Toast::loading("Creating worktree").key("worktree")),
        say("Done", || Toast::success("Worktree ready").key("worktree")),
    ];
    let area = row()
        .key("area")
        .w_full()
        .h(56.0)
        .center()
        .radius(8.0)
        .border(1.0, c.border)
        .child(text("Right-click").font(font::SMALL).color(c.text_muted));
    let rows = [
        line(menus),
        line(windows),
        line(toasts.map(|button| button.build(app))),
        context_menu(app, "area-menu", area, more_menu),
    ];
    block(app, "Popups", rows)
}

fn dialogs(app: &App) {
    let s = app.get::<Gallery>();
    Dialog::new("rename", "Rename thread").build(app, |dialog| {
        let field = input(&s.rename, "Name", FieldSize::Md)
            .autofocus()
            .on_edit(|app: &mut App| &mut state(app).rename);
        dialog
            .description("The new name shows on every device.")
            .child(labelled(app, "Name", field.build(&app.kit).key("rename-field"), None))
            .child(theme_select(app, "theme-dialog"))
            .cancel("Cancel")
            .action(Button::new("Rename").key("rename-go").primary().on_press(|app, tx| {
                close(app, tx, "rename");
                toast(app, tx, Toast::success("Renamed"));
            }))
    });
    Sheet::new("sheet", "Thread details").description("What this thread can reach.").build(
        app,
        || {
            let rows = (0..4).map(|index| {
                SettingsRow::new(format!("sheet-{index}"), format!("Tool {}", index + 1))
                    .control(switch(
                        app,
                        format!("sheet-switch-{index}"),
                        "Allow",
                        index % 2 == 0,
                        |_, _, _| {},
                    ))
                    .build(app)
            });
            SettingsSection::new("Tools").rows(rows).build(app)
        },
    );
}

fn settings(app: &App) -> El {
    let s = app.get::<Gallery>();
    let add = Button::new("Add")
        .key("add-setting")
        .size(ButtonSize::Xs)
        .lead(Icon::Plus)
        .on_press(nothing);
    let mut wrap = SettingsRow::new("setting-wrap", "Wrap lines")
        .description("Long lines in diffs continue on the next row.")
        .control(
            Toggle::new("setting-wrap-switch", "Wrap lines", s.wrap)
                .hide_label()
                .on_change(|app, on, _| state(app).wrap = on)
                .switch(app),
        );
    if s.on {
        wrap = wrap.on_reset(|app, _| state(app).wrap = false);
    }
    SettingsSection::new("Appearance")
        .icon(Icon::Settings2)
        .action(add.build(app))
        .row(
            SettingsRow::new("setting-theme", "Theme")
                .control(theme_select(app, "theme-setting"))
                .build(app),
        )
        .row(wrap.build(app))
        .row(
            SettingsRow::new("setting-locked", "Telemetry")
                .description("Anonymous counts of what is used.")
                .locked(Some("Set by your organization".into()))
                .control(Toggle::new("telemetry", "Telemetry", true).hide_label().switch(app))
                .build(app),
        )
        .build(app)
}

fn splits(app: &App) -> El {
    let s = app.get::<Gallery>();
    let c = &app.colors;
    let handle = SplitHandle::new("split", SplitAxis::Horizontal, s.split, 100.0..=260.0)
        .reset(180.0)
        .on_resize(|app, size, _, _| state(app).split = size)
        .build(app);
    let pane = |label: &str| {
        row().center().child(text(label).font(font::SMALL).color(c.text_faint).truncate().shrink())
    };
    let panes = card(app).child(
        row()
            .w_full()
            .h(80.0)
            .child(pane("Sidebar").w(s.split).h_full())
            .child(handle)
            .child(pane("Content").grow(1.0).h_full()),
    );
    block(app, "Panes", [panes])
}

fn icons(app: &App) -> El {
    let c = &app.colors;
    let glyphs = Icon::ALL.iter().step_by(6).map(|glyph| icon(*glyph, 16.0).color(c.text_muted));
    let marks = Brand::ALL.iter().map(|mark| brand(app, *mark, 18.0));
    let files =
        ["main.rs", "app.tsx", "package.json", "README.md", "style.css", "Dockerfile", "a.py"];
    let files = files.map(|path| file_icon(path, 16.0));
    let sizes =
        [12.0, 16.0, 24.0, 40.0].map(|size| icon(Icon::GitPullRequestArrow, size).color(c.accent));
    let folder = [folder_icon(app, 16.0)];
    let rows = [line(glyphs), line(marks), line(files.into_iter().chain(folder)), line(sizes)];
    block(app, "Icons", rows)
}

fn projects(app: &App) -> El {
    let names = ["t3code", "Desktop Rune", "atom", "medzimi", "fikrabot"];
    let marks = [
        ProjectMark::Emoji("🦊".into()),
        ProjectMark::Icon { name: "Rocket".into(), color: Some("orange".into()) },
        ProjectMark::Monogram { text: "AB".into(), color: Some("pink".into()) },
    ];
    let own = names.iter().map(|name| project_icon(app, name, None, 20.0));
    let set = marks.iter().map(|mark| project_icon(app, "x", Some(mark), 20.0));
    let people = [avatar(app, "Ada", None, 24.0), avatar(app, "Lin", None, 32.0)];
    block(app, "Projects and people", [line(own.chain(set).chain(people))])
}

fn states(app: &App) -> El {
    let empty = Empty::new("No threads yet")
        .description("Start one to put an agent to work.")
        .icon(Icon::MessageSquare)
        .action(Button::new("New thread").key("empty-new").primary().on_press(nothing));
    let failed =
        error_state(app, "Could not load files", "The server closed the connection.", nothing);
    let update = Button::new("Pull").key("notice-pull").on_press(nothing);
    let rows = [
        card(app).child(empty.build(app)),
        card(app).child(failed),
        notice(app, Tone::Warning, "This branch is 4 commits behind main.", Some(update)),
        notice(app, Tone::Error, "Codex is not signed in.", None),
        line([busy(app, "Loading history"), progress_ring(app, "Context", 0.35, 20.0)]),
        progress(app, "Upload", 0.6),
        separator(app),
    ];
    block(app, "Empty, failed and busy", rows)
}
