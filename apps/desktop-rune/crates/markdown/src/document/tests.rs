use super::*;
use crate::links::ThreadLink;

fn read(text: &str, math: bool) -> Doc {
    let mut doc = Doc::default();
    doc.update(text, false, &rules(math), 0);
    doc
}

fn rules(math: bool) -> Rules<'static> {
    Rules {
        math,
        files: true,
        root: Some("/work/app"),
        folder: None,
        threads: &|_: &ThreadLink| None,
    }
}

fn written(parts: &[Part]) -> String {
    let each = |part: &Part| match part {
        Part::Text(piece) => piece.text.clone(),
        Part::Details(details) => {
            format!("<{}:{}>\n{}</>\n", details.summary, details.open, written(&details.body))
        }
        Part::Alert(alert) => format!("<{:?}>\n{}</>\n", alert.kind, written(&alert.body)),
    };
    parts.iter().map(each).collect()
}

#[track_caller]
fn reads(text: &str, expected: &str) {
    assert_eq!(written(&read(text, false).parts).trim(), expected.trim());
}

#[test]
fn html_becomes_markdown() {
    reads("a<br>b", "a\\\nb");
    reads("<p align=\"center\">\n  <b>Hi</b> there\n</p>\nnext", "**Hi** there\n\nnext");
    reads("<h2>One <i>two</i></h2>", "## One *two*");
    reads("<ul>\n  <li>one</li>\n  <li>two</li>\n</ul>", "- one\n- two");
    reads("x <script>alert(1)</script> y", "x \ny");
    reads(
        "<a href=\"javascript:alert(1)\">go</a> <a href=\"https://a.dev\">there</a>",
        "go [there](<https://a.dev>)",
    );
    reads("Vec<T> and a <-- b", "Vec\\<T> and a \\<-- b");
    reads("a <!-- one\ntwo --> b", "a \n b");
    reads(
        "<table><tr><th>A</th><th>B</th></tr>\n<tr><td>1|2</td><td><b>x</b></td></tr></table>",
        "| A | B |\n| --- | --- |\n| 1\\|2 | **x** |",
    );
    reads("<pre><code class=\"language-rs\">a &lt; b\n</code></pre>", "```rs\na < b\n```");
}

#[test]
fn details_and_alerts_hold_their_own_blocks() {
    reads(
        "<details open><summary><b>More</b></summary>\n\ninside\n\n</details>\nafter",
        "<**More**:true>\n\ninside\n\n</>\nafter",
    );
    reads(
        "> [!WARNING]\n> careful\n> ```\n> x\n> ```\n\nafter",
        "<Warning>\ncareful\n```\nx\n```\n</>\n\nafter",
    );
}

#[test]
fn math_marks_are_words_when_math_is_off() {
    reads("costs $5 and `$x` or \\(a\\)", "costs \\$5 and `$x` or (a\\)");
    assert_eq!(written(&read("costs $5", true).parts).trim(), "costs $5");
}

#[test]
fn files_with_the_same_name_show_their_folder() {
    let doc = read("`src/a/mod.rs:3` and `src/b/mod.rs`", false);
    let text = written(&doc.parts);
    assert!(text.contains("[mod.rs\u{a0}\u{b7}\u{a0}a\u{a0}\u{b7}\u{a0}L3]"), "{text}");
    assert!(text.contains("[mod.rs\u{a0}\u{b7}\u{a0}b]"), "{text}");
}

#[test]
fn footnotes_are_numbered_by_first_use() {
    let doc = read("b[^b] a[^a] c[^c]\n\n[^a]: first\n[^b]: second\n  more", false);
    assert_eq!(written(&doc.parts).trim(), "b[\u{b9}](<#fn-1>) a[\u{b2}](<#fn-2>) c\\[^c]");
    assert_eq!(doc.found.notes, ["b", "a"]);
    assert_eq!(doc.notes[1].1, "second\nmore");
}

#[test]
fn a_fence_names_its_file() {
    assert_eq!(fence_info("ts title=\"src/a b.ts\""), ("ts".into(), Some("src/a b.ts".into())));
    assert_eq!(fence_info("src/main.rs").1.as_deref(), Some("src/main.rs"));
    assert_eq!(fence_info("ts:src/a.ts"), ("ts".into(), Some("src/a.ts".into())));
    assert_eq!(fence_info("rust,ignore"), ("rust".into(), None));
    let doc = read("```ts a.ts\nlet a\n```\n```ts\nlet b\n```", false);
    let [Part::Text(piece)] = &doc.parts[..] else { panic!("one piece") };
    assert_eq!(title(&piece.fences, 0, Some("ts"), "let a"), Some("a.ts"));
    assert_eq!(title(&piece.fences, 1, Some("ts"), "let b"), None);
}

/// Growing one character at a time ends as reading it whole does, and what was drawn only grows.
#[test]
fn a_growing_message_only_grows() {
    let text = "# Title\n\nSee `src/main.rs:12`, [docs](https://a.dev/x_(y)) and /work/app/b.rs, **bold** $5.\n\
        \n- one\n- two `x y`\n  1. deep\n\n| a | b |\n|---|---|\n| 1 | `c.rs` |\n\n```rust src/lib.rs\nfn a() {}\n```\n\
        \n> quote\n> more\n\n<details><summary>S</summary>\n\nbody ![p](a.png) t\n\n</details>\n\nsee <b>x</b> 1 < 2\n\
        \n> [!NOTE]\n> hi there\n\nend https://github.com/a/b/pull/3 é\n";
    let mut doc = Doc::default();
    let mut last: Vec<(u64, String)> = Vec::new();
    fn pieces(parts: &[Part], out: &mut Vec<(u64, String)>) {
        for part in parts {
            match part {
                Part::Text(piece) => out.push((piece.epoch, piece.text.clone())),
                Part::Details(details) => pieces(&details.body, out),
                Part::Alert(alert) => pieces(&alert.body, out),
            }
        }
    }
    for (at, c) in text.char_indices() {
        doc.update(&text[..at + c.len_utf8()], true, &rules(false), 0);
        let mut now = Vec::new();
        pieces(&doc.parts, &mut now);
        for ((_, before), (_, after)) in last.iter().zip(&now) {
            assert!(
                after.starts_with(before.as_str()),
                "at {:?}\n{before:?}\n{after:?}",
                &text[..at]
            );
        }
        last = now;
    }
    doc.update(text, false, &rules(false), 0);
    assert_eq!(written(&doc.parts), written(&read(text, false).parts));
    assert!(last.iter().all(|(epoch, _)| *epoch == last[0].0));
}

#[test]
fn a_long_message_is_cut_where_nothing_carries_over() {
    let item = format!("- {}\n\n  more\n\n", "word ".repeat(300));
    let code = format!("```\n{}\n\nlet x\n```\n\n", "x".repeat(1500));
    let text =
        format!("See [docs].\n\n{item}{code}After [docs] and [docs][b]\n\n[docs]: https://a.dev\n");
    let whole = read(&text, false);
    let runs: Vec<&str> = whole
        .parts
        .iter()
        .map(|part| match part {
            Part::Text(piece) => &*piece.text,
            _ => panic!("only text was written"),
        })
        .collect();
    assert_eq!(runs.len(), 3);
    assert!(runs[1].starts_with("```\n") && runs[1].trim_end().ends_with("```"));
    assert!(runs[0].contains("[docs]: https://a.dev") && !runs[1].contains("[docs]"));

    let mut grown = Doc::default();
    for end in (0..=text.len()).step_by(7) {
        grown.update(&text[..end], true, &rules(false), 0);
    }
    grown.update(&text, false, &rules(false), 0);
    assert_eq!(written(&grown.parts), written(&whole.parts));
}

#[test]
fn a_table_waits_for_its_columns() {
    let text = "Hi\n\n| a | b |\n| --- | ---: |\n| 1 | 2 |\n| 3 | 4 |\n\nafter";
    let ruled = text.find("---: |\n").unwrap() + "---: |\n".len();
    for end in 0..=text.len() {
        let expected = if (4..ruled).contains(&end) { "Hi\n\n" } else { &text[..end] };
        assert_eq!(drawable(&text[..end]), expected, "at {end}");
    }
    assert_eq!(drawable("| a |\nwords"), "| a |\nwords");
}

#[test]
fn a_file_links_from_its_own_folder() {
    let mut doc = Doc::default();
    let folder = Some("/work/app/docs/guide");
    let text = "![Shot](../../assets/a%20b.png) and [setup.md](./setup.md), [site](https://t3.gg)";
    doc.update(text, false, &Rules { folder, ..rules(false) }, 0);
    assert_eq!(doc.found.images, ["/work/app/assets/a b.png"]);
    assert_eq!(doc.found.files["setup.md"], ["docs/guide/setup.md"]);
}
