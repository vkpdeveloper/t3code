//! Picks an icon, an emoji or letters for a project.

use rune::{El, ScrollSpec, TextEdit, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::{t, t_in};
use t3_sidebar_chrome::Member;
use t3_store::{ProjectChange, ProjectIcon};
use t3_ui::{
    Button, Dialog, FieldSize, ProjectMark, Segmented, font, input, labelled, lucide, lucide_icons,
    monogram, palette, palette_color, project_color, project_icon, search_input,
};
use unicode_segmentation::UnicodeSegmentation;

use super::icon_data::{EMOJI, ICONS};
use super::update;

const DIALOG: &str = "project-icon-picker";
const LIMIT: usize = 60;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Icon,
    Emoji,
    Letters,
}

struct Draft {
    title: String,
    members: Vec<Member>,
    mode: Mode,
    icon: String,
    /// The icon the project has now, which stays on offer whatever is picked.
    saved: Option<String>,
    color: String,
    letters: TextEdit,
    /// Picked from the grid. A pasted one goes first.
    emoji: String,
    pasted: TextEdit,
    search: TextEdit,
}

#[derive(Default)]
struct Picker(Option<Draft>);

pub fn register(app: &mut App) {
    app.insert(Picker::default());
}

pub fn open(app: &mut App, tx: &mut Tx, title: &str, members: &[Member]) {
    let now = members.first().and_then(|member| member.project.project_icon.clone());
    let now = now.unwrap_or_default();
    let own = project_color(title);
    let own = palette().map(|(name, _)| name).find(|name| palette_color(name) == Some(own));
    let string = |value: &Option<String>| value.clone().unwrap_or_default();
    let emoji = string(&now.emoji);
    let listed = EMOJI.iter().flat_map(|(_, all)| *all).any(|(known, _)| *known == emoji);
    let saved = now.name.clone().filter(|_| &*now.kind == "lucide");
    let draft = Draft {
        title: title.to_owned(),
        members: members.to_vec(),
        mode: match &*now.kind {
            "emoji" => Mode::Emoji,
            "monogram" => Mode::Letters,
            _ => Mode::Icon,
        },
        icon: saved.clone().unwrap_or_else(|| "folder-code".into()),
        saved,
        color: now.color.as_deref().or(own).unwrap_or("gray").to_owned(),
        letters: TextEdit::new(now.text.clone().unwrap_or_else(|| monogram(title))),
        pasted: TextEdit::new(if listed { "" } else { &emoji }),
        emoji: if listed || emoji.is_empty() { "💻".into() } else { String::new() },
        search: TextEdit::new(""),
    };
    let draft = if listed { Draft { emoji, ..draft } } else { draft };
    app.get_mut::<Picker>().0 = Some(draft);
    t3_ui::open(app, tx, DIALOG);
}

fn edit(app: &mut App) -> Option<&mut Draft> {
    app.get_mut::<Picker>().0.as_mut()
}

/// One or two letters or digits, with the marks that belong to them.
fn letters(typed: &str) -> Option<String> {
    let typed = typed.trim().to_uppercase();
    let fits = (1..=2).contains(&typed.graphemes(true).count()) && typed.len() <= 32;
    let first = typed.chars().next()?.is_alphanumeric();
    let mark = |c: char| c.is_alphanumeric() || !c.is_ascii() && !c.is_whitespace();
    (fits && first && typed.chars().all(mark)).then_some(typed)
}

fn first_emoji(typed: &str) -> Option<String> {
    let first = typed.trim().graphemes(true).next()?;
    let keycap = first.ends_with('\u{20e3}');
    let pictured = first.chars().any(|c| {
        matches!(c as u32, 0xa9 | 0xae | 0x203c..=0x3299 | 0x1f000..=0x1faff)
            && !matches!(c as u32, 0x3000..=0x302f | 0x3031..=0x3296)
    });
    (keycap || pictured).then(|| first.to_owned())
}

impl Draft {
    fn result(&self) -> Option<ProjectIcon> {
        let color = Some(self.color.as_str().into());
        Some(match self.mode {
            Mode::Icon => ProjectIcon {
                kind: "lucide".into(),
                name: Some(self.icon.as_str().into()),
                color,
                ..Default::default()
            },
            Mode::Emoji => {
                let pasted = self.pasted.text.trim();
                let emoji = if pasted.is_empty() { &self.emoji } else { pasted };
                let emoji = Some(first_emoji(emoji)?.into());
                ProjectIcon { kind: "emoji".into(), emoji, ..Default::default() }
            }
            Mode::Letters => {
                let text = Some(letters(&self.letters.text)?.into());
                ProjectIcon { kind: "monogram".into(), text, color, ..Default::default() }
            }
        })
    }
}

fn save(app: &mut App, tx: &mut Tx) {
    let Some(draft) = &app.get::<Picker>().0 else { return };
    let Some(icon) = draft.result() else { return };
    let members = draft.members.clone();
    let change = ProjectChange {
        project_icon: Some(Some(icon)),
        favicon_path: Some(None),
        ..Default::default()
    };
    t3_ui::close(app, tx, DIALOG);
    update(app, tx, &members, &change, "Failed to update project icon");
}

pub fn dialog(app: &App) {
    let Some(draft) = &app.get::<Picker>().0 else { return };
    Dialog::new(DIALOG, t(app, "Choose project icon", &[]))
        .description(t(app, "Choose an icon, emoji, or monogram.", &[]))
        .width(448.0)
        .build(app, |dialog| {
            let modes = [Mode::Icon, Mode::Emoji, Mode::Letters];
            let labels = ["Icons", "Emoji", "Monogram"].map(|label| t(app, label, &[]));
            let at = modes.iter().position(|mode| *mode == draft.mode).unwrap_or(0);
            let kinds = Segmented::new("project-icon-kind", &labels, at)
                .on_change(move |app, at, _| {
                    if let Some(draft) = edit(app) {
                        draft.mode = modes[at];
                    }
                })
                .build(app);
            let mut dialog = dialog.child(preview(app, draft)).child(kinds);
            if draft.mode != Mode::Emoji {
                dialog = dialog.child(colors(app, draft));
            }
            dialog
                .child(match draft.mode {
                    Mode::Icon => icons(app, draft),
                    Mode::Emoji => emoji(app, draft),
                    Mode::Letters => letters_field(app, draft),
                })
                .cancel(t(app, "Cancel", &[]))
                .action(
                    Button::new(t(app, "Save icon", &[]))
                        .key("project-icon-save")
                        .primary()
                        .disabled(draft.result().is_none())
                        .on_press(save),
                )
        });
}

fn preview(app: &App, draft: &Draft) -> El {
    let c = &app.colors;
    let color = Some(draft.color.clone());
    let (mark, kind) = match draft.result() {
        Some(ProjectIcon { name: Some(name), .. }) => {
            let label = label(&name);
            (ProjectMark::Icon { name, color }, label)
        }
        Some(ProjectIcon { emoji: Some(emoji), .. }) => {
            (ProjectMark::Emoji(emoji), t(app, "Emoji", &[]))
        }
        other => {
            let text = other.and_then(|icon| icon.text).unwrap_or_else(|| monogram(&draft.title));
            (ProjectMark::Monogram { text, color }, t(app, "Monogram", &[]))
        }
    };
    let words = col()
        .min_w(0.0)
        .gap(2.0)
        .child(text(draft.title.clone()).font(font::BODY_MEDIUM).color(c.text).truncate())
        .child(text(kind).font(font::SMALL).color(c.text_muted));
    row()
        .w_full()
        .gap(12.0)
        .padding(10.0)
        .items_center()
        .radius(8.0)
        .border(1.0, c.hairline)
        .child(row().size(36.0, 36.0).center().child(project_icon(
            app,
            &draft.title,
            Some(&mark),
            26.0,
        )))
        .child(words)
}

fn label(name: &str) -> String {
    let words = name.split('-').map(|word| {
        let mut letters = word.chars();
        let first = letters.next().map(|c| c.to_ascii_uppercase());
        first.into_iter().chain(letters).collect::<String>()
    });
    words.collect::<Vec<_>>().join(" ")
}

fn colors(app: &App, draft: &Draft) -> El {
    let c = &app.colors;
    let context = "colour name, project icon colour";
    let swatches = palette().map(|(name, swatch)| {
        let chosen = draft.color == name;
        row()
            .key(format!("color:{name}"))
            .size(24.0, 24.0)
            .center()
            .radius(12.0)
            .border(1.5, if chosen { c.text } else { c.text.alpha(0.0) })
            .role("button")
            .label(t_in(app, context, &label(name), &[]))
            .checked(chosen)
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, 1.0, c.focus)
            .cursor(rune::Cursor::Pointer)
            .on_press(move |app: &mut App, _: &mut Tx| {
                if let Some(draft) = edit(app) {
                    draft.color = name.to_owned();
                }
            })
            .child(el().size(16.0, 16.0).radius(8.0).fill(swatch))
    });
    let swatches = row().w_full().gap(2.0).flex_wrap().children(swatches);
    labelled(app, t(app, "Color", &[]), swatches, None)
}

/// A cell of either grid.
fn cell(app: &App, key: String, name: String, chosen: bool, glyph: El) -> El {
    let c = &app.colors;
    let cell = row()
        .key(key)
        .size(36.0, 36.0)
        .center()
        .radius(6.0)
        .role("button")
        .label(name.clone())
        .help(name)
        .checked(chosen)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .cursor(rune::Cursor::Pointer)
        .child(glyph);
    if chosen {
        cell.fill(c.row_selected).border(1.0, c.overlay_border)
    } else {
        cell.hover_fill(c.row_hover)
    }
}

fn section(app: &App, name: String, cells: impl Iterator<Item = El>) -> El {
    let title = text(name).font(font::SMALL_MEDIUM).color(app.colors.text_muted);
    col().w_full().gap(4.0).child(title).child(row().w_full().gap(2.0).flex_wrap().children(cells))
}

/// One height, so the dialog stays still while results change.
fn pane(inside: El) -> El {
    col()
        .key("project-icon-pane")
        .w_full()
        .h(256.0)
        .scroll(ScrollSpec::default())
        .child(inside.w_full())
}

fn found(typed: &str) -> Vec<&'static str> {
    let wanted = typed.trim().to_lowercase();
    let wanted = wanted.split_whitespace().collect::<Vec<_>>().join("-");
    // Lucide splits sizes after the x: Grid2x2 is `grid-2x-2`.
    let mut filter = String::with_capacity(wanted.len() + 1);
    let letters: Vec<char> = wanted.chars().collect();
    for (at, letter) in letters.iter().enumerate() {
        filter.push(*letter);
        let digit = |at: usize| letters.get(at).is_some_and(char::is_ascii_digit);
        if *letter == 'x' && at > 0 && digit(at - 1) && digit(at + 1) {
            filter.push('-');
        }
    }
    let names = || lucide_icons().iter().map(|icon| icon.name);
    let exact = names().find(|name| *name == filter);
    let rest = names().filter(|name| *name != filter && name.contains(&filter));
    exact.into_iter().chain(rest).take(LIMIT).collect()
}

fn icons(app: &App, draft: &Draft) -> El {
    let tint = palette_color(&draft.color).unwrap_or(app.colors.text);
    let one = |name: &str| {
        let glyph = lucide(name)?;
        let glyph = rune::icon(glyph, 18.0).color(tint).a11y_hidden();
        let chosen = draft.icon == name;
        let picked = name.to_owned();
        let cell = cell(app, format!("icon:{name}"), label(name), chosen, glyph);
        Some(cell.on_press(move |app: &mut App, _: &mut Tx| {
            if let Some(draft) = edit(app) {
                draft.icon = picked.clone();
            }
        }))
    };
    let typed = &draft.search.text;
    let inside = if typed.trim().is_empty() {
        let listed = |name: &str| ICONS.iter().any(|(_, names)| names.contains(&name));
        let mut current: Vec<&str> = vec![&draft.icon];
        current.extend(draft.saved.as_deref().filter(|saved| *saved != draft.icon));
        current.retain(|name| !listed(name));
        let current = (!current.is_empty())
            .then(|| section(app, t(app, "Current", &[]), current.into_iter().filter_map(one)));
        let context = "icon picker section";
        let all = ICONS.iter().map(|(name, names)| {
            section(app, t_in(app, context, name, &[]), names.iter().filter_map(|name| one(name)))
        });
        col().gap(12.0).children(current).children(all)
    } else {
        let names = found(typed);
        if names.is_empty() {
            let none = text(t(app, "No icons found.", &[])).font(font::ROW);
            col().py(24.0).items_center().child(none.color(app.colors.text_muted))
        } else {
            row().gap(2.0).flex_wrap().children(names.into_iter().filter_map(one))
        }
    };
    let search = search_input(&draft.search, t(app, "Search all Lucide icons", &[]), FieldSize::Md)
        .on_edit_opt(|app: &mut App| edit(app).map(|draft| &mut draft.search))
        .build(&app.kit);
    col().w_full().gap(10.0).child(search).child(pane(inside))
}

fn emoji(app: &App, draft: &Draft) -> El {
    let pasted = draft.pasted.text.trim();
    let sections = EMOJI.iter().map(|(name, all)| {
        let cells = all.iter().map(|(emoji, name)| {
            let name = t_in(app, "emoji name, project icon", name, &[]);
            let glyph = text(*emoji).font(rune::TextStyle::new(20.0, 400.0)).a11y_hidden();
            let chosen = pasted.is_empty() && draft.emoji == *emoji;
            cell(app, format!("emoji:{emoji}"), name, chosen, glyph).on_press(
                move |app: &mut App, _: &mut Tx| {
                    if let Some(draft) = edit(app) {
                        draft.emoji = (*emoji).to_owned();
                        draft.pasted = TextEdit::new("");
                    }
                },
            )
        });
        section(app, t_in(app, "emoji picker section", name, &[]), cells)
    });
    let field = input(&draft.pasted, t(app, "Custom emoji", &[]), FieldSize::Md)
        .placeholder(t(app, "Paste an emoji", &[]))
        .invalid(!pasted.is_empty() && first_emoji(pasted).is_none())
        .on_edit_opt(|app: &mut App| edit(app).map(|draft| &mut draft.pasted))
        .on_submit(save)
        .build(&app.kit);
    col().w_full().gap(10.0).child(pane(col().gap(12.0).children(sections))).child(labelled(
        app,
        t(app, "Or paste any emoji", &[]),
        field,
        None,
    ))
}

fn letters_field(app: &App, draft: &Draft) -> El {
    let field = input(&draft.letters, t(app, "Letters", &[]), FieldSize::Md)
        .invalid(letters(&draft.letters.text).is_none())
        .on_edit_opt(|app: &mut App| edit(app).map(|draft| &mut draft.letters))
        .on_submit(save)
        .build(&app.kit);
    let hint = text(t(app, "One or two letters or numbers.", &[]))
        .font(font::SMALL)
        .color(app.colors.text_muted);
    let field = labelled(app, t(app, "Letters", &[]), field, None);
    col().w_full().gap(6.0).child(field).child(hint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_emoji_are_checked_as_the_server_does() {
        assert_eq!(letters(" ab "), Some("AB".into()));
        assert_eq!(letters("abc"), None);
        assert_eq!(letters("-a"), None);
        assert_eq!(letters(""), None);
        assert_eq!(first_emoji("🛠️🚀").as_deref(), Some("🛠️"));
        assert_eq!(first_emoji("🇮🇳").as_deref(), Some("🇮🇳"));
        assert_eq!(first_emoji("1️⃣").as_deref(), Some("1️⃣"));
        assert_eq!(first_emoji("a"), None);
        assert_eq!(first_emoji("5"), None);
    }

    #[test]
    fn every_offered_icon_can_be_drawn() {
        for name in ICONS.iter().flat_map(|(_, names)| *names) {
            assert!(lucide(name).is_some(), "{name}");
        }
    }

    #[test]
    fn a_search_puts_the_exact_name_first() {
        assert_eq!(found("rocket").first(), Some(&"rocket"));
        assert!(found("Git Branch").contains(&"git-branch"));
        assert!(found("zzzz").is_empty());
    }
}
