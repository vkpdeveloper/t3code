use t3_store::{Attachment, Id};

use crate::text::*;
use crate::zoom::Zoom;

fn ids(text: &str) -> Vec<String> {
    references(text).into_iter().map(|found| format!("{}/{}", found.kind, found.id)).collect()
}

#[test]
fn references_are_found_outside_closed_code_blocks() {
    let link = "[a.rs](t3-context://v1/mention/m1)";
    assert_eq!(ids(&format!("see {link} and !{link}")), ["mention/m1", "mention/m1"]);
    assert_eq!(ids(&format!("```\n{link}\n```\n{link}")), ["mention/m1"]);
    assert_eq!(ids(&format!("```\n{link}")), ["mention/m1"], "a block still being written");
    assert!(ids("[a](t3-context://v1/Bad/m1) [b](t3-context://v1/ok/no spaces)").is_empty());
}

#[test]
fn a_reference_keeps_only_its_own_brackets() {
    let text = "arr[0] ![shot \\ one](t3-context://v1/image/i-1) end";
    let found = &references(text)[0];
    assert_eq!(found.label, "shot one");
    assert_eq!(&text[..found.range.start], "arr[0] ");
    assert_eq!(replace_references(text, |found| found.label.clone()), "arr[0] shot one end");
    assert_eq!(without_references(text, |_| true), "arr[0] end");
}

#[test]
fn voice_length_comes_from_the_name_or_the_size() {
    let file = |name: &str, size_bytes| Attachment {
        kind: "file".into(),
        id: "a".into(),
        name: name.into(),
        mime_type: "audio/wav".into(),
        size_bytes,
        full_size_bytes: None,
        source: None,
    };
    assert_eq!(voice_seconds(&file("recording-1700000000000-4200ms.m4a", 9)), Some(4.2));
    assert_eq!(voice_seconds(&file("Voice 2.wav", 64_044)), Some(2.0));
    assert_eq!(voice_seconds(&file("Voice memo.wav", 64_044)), None);
}

#[test]
fn links_into_the_workspace_carry_their_line() {
    assert_eq!(file_link("src/app.ts:12:4"), Some(("src/app.ts".into(), Some(12))));
    assert_eq!(file_link("src/app.ts#L7-L9"), Some(("src/app.ts".into(), Some(7))));
    assert_eq!(file_link("C:/code/app.ts:3"), Some(("C:/code/app.ts".into(), Some(3))));
    assert_eq!(file_link("https://t3.chat:80/a"), None);
}

#[test]
fn a_message_rewinds_to_the_turn_before_it() {
    let turns: Vec<Id> = vec!["one".into(), "two".into(), "three".into()];
    let saved = |run: &Id| (&**run != "two").then_some(1);
    assert_eq!(rewind_target(&turns, &turns[1], true, saved), Some(1));
    assert_eq!(rewind_target(&turns, &turns[2], true, saved), None, "no checkpoint before it");
    assert_eq!(rewind_target(&turns, &turns[0], true, saved), Some(0));
    assert_eq!(rewind_target(&turns, &turns[0], false, saved), None, "older turns not loaded");
}

#[test]
fn zooming_keeps_the_point_under_the_pointer() {
    let (fit, stage) = ([800.0, 600.0], [1000.0, 700.0]);
    let zoom = Zoom::default().by(2.0, [100.0, -50.0], fit, stage);
    // The picture point under the pointer, before and after, from the picture's centre.
    let under =
        |zoom: Zoom| [(100.0 - zoom.offset[0]) / zoom.scale, (-50.0 - zoom.offset[1]) / zoom.scale];
    assert_eq!(under(zoom), under(Zoom::default()));
    assert_eq!(zoom.by(0.1, [0.0, 0.0], fit, stage), Zoom::default(), "never smaller than fitted");
}

#[test]
fn panning_stops_at_the_edges() {
    let (fit, stage) = ([800.0, 600.0], [1000.0, 700.0]);
    let zoom = Zoom::default().by(2.0, [0.0, 0.0], fit, stage).pan([9999.0, -9999.0], fit, stage);
    assert_eq!(zoom.offset, [300.0, -250.0]);
    assert_eq!(Zoom::default().pan([50.0, 50.0], fit, stage).offset, [0.0, 0.0]);
}
