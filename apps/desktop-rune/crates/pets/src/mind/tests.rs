use super::*;
use crate::speech::CallPhase;

const AREA: Area = Area { left: 0.0, top: 0.0, right: 1920.0, bottom: 1040.0 };

fn quiet() -> Snapshot {
    Snapshot {
        key: "mochi".into(),
        name: "Mochi".into(),
        art: Art::blank("cat"),
        state: "idle".into(),
        status: "idle".into(),
        flourish: false,
        celebrating: false,
        unread: 0,
        chat: Chat::default(),
        visitor: None,
        scale: 1.0,
        voice: Voice::Idle,
        transcript: None,
        error: None,
        bubbles: Vec::new(),
        relay: None,
        call: None,
        bots: Vec::new(),
        language: "en",
    }
}

fn message(id: &str, answers: bool) -> Bubble {
    let kind = Kind::Message { answers, read: false };
    Bubble { id: id.into(), text: "It is done.".into(), kind, from: None }
}

fn mind(shown: Snapshot) -> Mind {
    let mut mind = Mind::new(shown, AREA, 1920.0, || 0.5);
    mind.settle(0.0);
    mind
}

fn says(mind: &Mind) -> Option<&str> {
    mind.showing.as_ref().map(|showing| showing.bubble.id.as_str())
}

/// Runs until `end`, waking only when something is due. Returns each time it woke.
fn run(mind: &mut Mind, end: f64) -> Vec<f64> {
    let mut woke = Vec::new();
    while let Some(due) = mind.due().filter(|due| *due <= end) {
        assert!(mind.tick(due));
        woke.push(due);
    }
    woke
}

#[test]
fn a_quiet_pet_holds_still_between_its_own_moments() {
    let mut pet = mind(quiet());
    // The first look around comes after 8 seconds and lasts under two; then nothing for 8 more.
    assert_eq!(pet.due(), Some(8.0));
    let woke = run(&mut pet, 17.0);
    assert!(woke.iter().all(|at| (8.0..9.8).contains(at)), "{woke:?}");
    assert!(!pet.animates());

    let mut still = mind(Snapshot { state: "sleeping".into(), status: "asleep".into(), ..quiet() });
    assert!(run(&mut still, 3600.0).is_empty());
    let mut reduced = mind(quiet());
    reduced.reduced = true;
    reduced.settle(0.0);
    assert!(run(&mut reduced, 3600.0).is_empty());
}

#[test]
fn strolls_stay_near_where_the_person_left_it() {
    let mut pet = mind(quiet());
    pet.place([900.0, 1000.0]);
    let mut farthest = 0.0_f32;
    for minute in 1..60 {
        run(&mut pet, f64::from(minute) * 60.0);
        farthest = farthest.max((pet.anchor[0] - 900.0).abs());
    }
    assert!((100.0..=220.5).contains(&farthest), "{farthest}");
}

#[test]
fn an_answer_goes_ahead_and_the_rest_waits_its_turn() {
    let mut pet = mind(quiet());
    let mut shown = Snapshot { bubbles: vec![message("news", false)], ..quiet() };
    pet.show(shown.clone(), 1.0);
    assert_eq!(says(&pet), Some("news"));
    shown.bubbles.push(message("answer", true));
    pet.show(shown.clone(), 2.0);
    assert_eq!(says(&pet), Some("answer"));

    // The pointer on it stops the clock.
    pet.on_bubble = true;
    pet.settle(3.0);
    run(&mut pet, 60.0);
    assert_eq!(says(&pet), Some("answer"));
    pet.on_bubble = false;
    pet.settle(60.0);
    run(&mut pet, 67.0);
    assert_eq!(says(&pet), Some("news"));
    assert_eq!(pet.unread.as_deref(), Some("answer"));

    run(&mut pet, 80.0);
    assert_eq!(says(&pet), None);
    // Said once, never again.
    pet.show(Snapshot { unread: 1, ..shown }, 81.0);
    assert_eq!(says(&pet), None);
}

#[test]
fn what_was_said_before_it_appeared_is_old_news() {
    let mut pet = mind(Snapshot { bubbles: vec![message("old", false)], ..quiet() });
    pet.show(Snapshot { unread: 1, bubbles: vec![message("old", false)], ..quiet() }, 1.0);
    assert_eq!(says(&pet), None);
}

#[test]
fn a_reply_that_did_not_arrive_goes_back_in_the_field() {
    let mut pet = mind(quiet());
    pet.open_chat();
    pet.draft = TextEdit::new("  Book it ".to_owned());
    pet.send();
    let reply = Action::Reply { to: "mochi".into(), text: "Book it".into() };
    assert_eq!(pet.take_actions(), [reply]);
    pet.show(Snapshot { voice: Voice::Sending, ..quiet() }, 1.0);
    pet.show(Snapshot { error: Some("Offline".into()), ..quiet() }, 2.0);
    assert_eq!((pet.draft.text.as_str(), pet.error.as_deref()), ("Book it", Some("Offline")));
    run(&mut pet, 9.0);
    assert_eq!(pet.error, None);
}

#[test]
fn a_visitor_comes_once_a_call_and_leaves_when_it_ends() {
    let art = Art::blank("parrot");
    let visitor = Visitor { id: "call".into(), name: "Bolt".into(), art, asks: false };
    let call = Call { id: "call".into(), phase: CallPhase::Slow, art: None, text: String::new() };
    let talking = Snapshot { visitor: Some(visitor), call: Some(call), ..quiet() };
    let mut pet = mind(quiet());
    pet.show(talking.clone(), 1.0);
    let phase = |pet: &Mind| pet.visit.as_ref().map(|visit| visit.phase);
    assert_eq!(phase(&pet), Some(VisitPhase::In));
    run(&mut pet, 8.0);
    assert_eq!(phase(&pet), Some(VisitPhase::Here));
    pet.show(quiet(), 9.0);
    assert_eq!(phase(&pet), Some(VisitPhase::Bye));
    run(&mut pet, 18.0);
    assert_eq!(phase(&pet), None);
    pet.show(talking, 19.0);
    assert_eq!(phase(&pet), None);
}
