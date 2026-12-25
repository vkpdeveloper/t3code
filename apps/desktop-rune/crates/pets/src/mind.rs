//! How the pet on the desktop behaves: what it plays, what it says and for how long, its strolls
//! and its visitors. Knows nothing of windows. Every wait is a deadline, so between them nothing
//! runs and nothing is drawn.

mod roam;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet, VecDeque};

use rune::TextEdit;

use crate::layout::Area;
use crate::presence::{Care, care_motion};
use crate::sheets::{Art, FRAME};
use crate::snapshot::*;
use crate::speech;

pub use roam::{Visit, VisitPhase, Walk};

const PLAY: f64 = 2.4;
const CALLING_REPEAT: f64 = 10.0;
const ERROR: f64 = 6.0;
const TRANSCRIPT: f64 = 2.0;
const SWAP: f64 = 0.7;
const CHAT: f64 = 12.0;
const HOP: f64 = 0.9;
/// Two loops of a sitting motion: a blink, a head tilt, a look around.
const FIDGET: f64 = 1.7;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Timer {
    Play,
    Swap,
    Error,
    Transcript,
    Read,
    Answered,
    Greeting,
    Care,
    Calling,
    Chat,
    Visit,
    Stroll,
    StrollEnd,
    Fidget,
    FidgetEnd,
    Frame,
    /// A single click waits to see whether it is the first of two.
    Click,
    /// Holding the pet talks to it.
    Hold,
}

pub struct Showing {
    pub bubble: Bubble,
    pub fit: speech::Bubble,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Submenu {
    Switch,
    Size,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Menu {
    pub at: [f32; 2],
    /// The menu of a call to another bot, rather than the pet's own.
    pub call: bool,
    pub open: Option<Submenu>,
}

pub struct Mind {
    pub shown: Snapshot,
    pub reduced: bool,
    pub area: Area,
    /// The width of the whole display, docks included.
    pub screen: f32,
    /// The middle of the pet's feet.
    pub anchor: [f32; 2],
    /// Where the person left it. Strolls stay near.
    home: f32,
    pub walk: Option<Walk>,
    pub faces_right: bool,
    pub dragging: bool,
    /// Held long enough to talk; letting go sends what was said.
    pub holding: bool,
    pub on_pet: bool,
    pub on_bubble: bool,
    pub leaving: Option<Art>,
    pub showing: Option<Showing>,
    pub queue: VecDeque<Bubble>,
    pub unread: Option<String>,
    pub chat_open: bool,
    /// The reply field has the keyboard.
    pub typing: bool,
    pub draft: TextEdit,
    pub answered_card: Option<t3_store::Id>,
    pub error: Option<String>,
    pub transcript: Option<String>,
    pub visit: Option<Visit>,
    pub menu: Option<Menu>,
    pub step: usize,
    timers: HashMap<Timer, f64>,
    outbox: Vec<Action>,
    random: fn() -> f64,
    seen: HashSet<String>,
    /// The bubble whose arrival was already acted out.
    acted: Option<String>,
    /// What is left of the time to read the bubble that shows.
    reading: f64,
    playing: bool,
    answered: Option<&'static str>,
    greeting: bool,
    cared: Option<String>,
    fidget: Option<f64>,
    visited: HashSet<String>,
    /// A reply on its way, which goes back in the field if it does not arrive.
    sent: Option<String>,
    /// What moves now. A new motion starts at its first drawing.
    moving: Option<String>,
}

impl Mind {
    pub fn new(shown: Snapshot, area: Area, screen: f32, random: fn() -> f64) -> Self {
        // Replies already there when the pet appears are old news.
        let seen = shown.bubbles.iter().filter(|it| matches!(it.kind, Kind::Message { .. }));
        let anchor = area.default_anchor(area.pet_size(shown.scale));
        Self {
            seen: seen.map(|bubble| bubble.id.clone()).collect(),
            shown,
            reduced: false,
            area,
            screen,
            anchor,
            home: anchor[0],
            walk: None,
            faces_right: false,
            dragging: false,
            holding: false,
            on_pet: false,
            on_bubble: false,
            leaving: None,
            showing: None,
            queue: VecDeque::new(),
            unread: None,
            chat_open: false,
            typing: false,
            draft: TextEdit::default(),
            answered_card: None,
            error: None,
            transcript: None,
            visit: None,
            menu: None,
            step: 0,
            timers: HashMap::new(),
            outbox: Vec::new(),
            random,
            acted: None,
            reading: 0.0,
            playing: false,
            answered: None,
            greeting: false,
            cared: None,
            fidget: None,
            visited: HashSet::new(),
            sent: None,
            moving: None,
        }
    }

    pub fn size(&self) -> f32 {
        self.area.pet_size(self.shown.scale)
    }

    /// Bubbles and badges grow a little with the pet.
    pub fn text_scale(&self) -> f32 {
        (self.size() / 96.0).clamp(1.0, 1.3)
    }

    pub fn act(&mut self, action: Action) {
        self.outbox.push(action);
    }

    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.outbox)
    }

    /// When something next happens on its own.
    pub fn due(&self) -> Option<f64> {
        self.timers.values().copied().reduce(f64::min)
    }

    pub fn start(&mut self, timer: Timer, due: f64) {
        self.timers.insert(timer, due);
    }

    pub fn stop(&mut self, timer: Timer) -> bool {
        self.timers.remove(&timer).is_some()
    }

    pub fn hovered(&self) -> bool {
        self.on_pet || self.on_bubble
    }

    pub fn listening(&self) -> bool {
        self.shown.voice != Voice::Idle
    }

    /// The person put the pet somewhere, or its display changed.
    pub fn place(&mut self, anchor: [f32; 2]) {
        self.walk = None;
        self.anchor = self.area.keep(anchor, self.size());
        self.home = self.anchor[0];
    }

    /// Takes what the app now says about the pet.
    pub fn show(&mut self, next: Snapshot, now: f64) {
        let resized = next.scale != self.shown.scale;
        let before = std::mem::replace(&mut self.shown, next);
        if before.key != self.shown.key {
            // The old one dozes off and fades; the new one says hello in the same spot.
            self.leaving = Some(before.art);
            self.stop(Timer::Swap);
            self.playing = true;
            self.chat_open = false;
            self.draft = TextEdit::default();
        }
        if before.status != self.shown.status {
            self.playing = true;
        }
        if resized {
            self.halt(now);
            self.anchor = self.area.keep(self.anchor, self.size());
        }
        let card = self.shown.chat.card.as_ref().map(|card| &card.id);
        if self.answered_card.as_ref() != card {
            self.answered_card = None;
        }
        self.hear();
        if before.voice == Voice::Sending
            && self.shown.voice != Voice::Sending
            && let Some(sent) = self.sent.take()
            && self.shown.error.is_some()
            && self.draft.text.is_empty()
        {
            self.draft = TextEdit::new(sent);
        }
        if before.error != self.shown.error {
            self.error = self.shown.error.clone();
            self.answered_card = None;
            self.stop(Timer::Error);
        }
        if before.transcript != self.shown.transcript {
            self.transcript = self.shown.transcript.clone();
            self.stop(Timer::Transcript);
        }
        self.settle(now);
    }

    /// Queues the bubbles that are new, shows the one that matters most, and drops old needs.
    fn hear(&mut self) {
        let news = self.shown.bubbles.iter().filter(|bubble| !self.seen.contains(&bubble.id));
        let fresh: Vec<_> = news.cloned().collect();
        self.seen.extend(fresh.iter().map(|bubble| bubble.id.clone()));
        if self.chat_open {
            // The open chat shows a new message itself; anything else waits until it closes.
            let waits = |bubble: &Bubble| !matches!(bubble.kind, Kind::Message { .. });
            self.queue.extend(fresh.into_iter().filter(waits));
        } else {
            let first = |bubble: &Bubble| {
                matches!(bubble.kind, Kind::Brief | Kind::Message { answers: true, .. })
            };
            let (mut replies, rest): (Vec<_>, Vec<_>) = fresh.into_iter().partition(first);
            self.queue.extend(rest);
            if let Some(reply) = replies.pop() {
                // What the person asked for goes ahead of anything waiting.
                if let Some(showing) = self.showing.take() {
                    self.queue.push_front(showing.bubble);
                }
                self.say(reply);
            } else if self.showing.is_none() {
                self.say_next();
            }
        }
        // A need another bot no longer has is not worth saying.
        let live: HashSet<_> = self.shown.bubbles.iter().map(|bubble| &bubble.id).collect();
        self.queue.retain(|it| !matches!(it.kind, Kind::Relay(_)) || live.contains(&it.id));
        let read = |bubble: &Bubble| {
            Some(&bubble.id) == self.unread.as_ref()
                && matches!(bubble.kind, Kind::Message { read: true, .. })
        };
        if self.shown.bubbles.iter().any(read) {
            self.unread = None;
        }
    }

    fn say(&mut self, bubble: Bubble) {
        if self.acted.as_ref() != Some(&bubble.id) {
            match bubble.kind {
                Kind::Brief => self.greeting = true,
                // Answers from another bot: a happy hop, then the pet tells it.
                Kind::Message { answers: true, .. } => {
                    let own = bubble.from.is_none();
                    self.answered = Some(if own { "talking" } else { "happy" });
                }
                _ => {}
            }
            self.acted = Some(bubble.id.clone());
        }
        let fit = speech::bubble(&bubble.text);
        self.reading = fit.seconds;
        self.stop(Timer::Read);
        self.on_bubble = false;
        self.showing = Some(Showing { bubble, fit });
    }

    fn say_next(&mut self) {
        self.showing = None;
        self.on_bubble = false;
        self.stop(Timer::Read);
        if let Some(next) = self.queue.pop_front() {
            self.say(next);
        }
    }

    /// Puts away the bubble that shows, for the next one.
    pub fn next(&mut self) {
        self.brief_seen();
        self.say_next();
    }

    fn brief_seen(&mut self) {
        if self.showing.as_ref().is_some_and(|showing| showing.bubble.kind == Kind::Brief) {
            self.act(Action::BriefSeen);
        }
    }

    pub fn open_chat(&mut self) {
        self.brief_seen();
        self.showing = None;
        self.on_bubble = false;
        self.unread = None;
        self.error = None;
        self.chat_open = true;
    }

    pub fn close_chat(&mut self) {
        self.chat_open = false;
        self.typing = false;
        self.on_bubble = false;
        if self.showing.is_none() {
            self.say_next();
        }
    }

    pub fn clicked(&mut self) {
        if self.listening() {
            self.act(Action::StopTalking);
        } else if self.chat_open {
            self.close_chat();
        } else {
            self.open_chat();
        }
    }

    /// Sends what is in the reply field.
    pub fn send(&mut self) {
        let text = self.draft.text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.draft = TextEdit::default();
        self.sent = Some(text.clone());
        let to = self.shown.key.clone();
        self.act(Action::Reply { to, text });
        self.close_chat();
    }

    pub fn answer_card(&mut self, approve: bool) {
        let Some(card) = self.shown.chat.card.as_ref().map(|card| card.id.clone()) else { return };
        self.answered_card = Some(card.clone());
        let of = self.shown.key.clone();
        self.act(Action::AnswerCard { of, card, approve });
    }

    /// One motion for being fed or petted, then back to what it was doing.
    pub fn care(&mut self, care: Care) {
        self.stop(Timer::Care);
        self.moving = None;
        self.cared = Some(care_motion(care, &self.shown.art.motions).to_owned());
    }

    /// Nothing else is going on, so it may do something of its own.
    fn resting(&self) -> bool {
        !self.reduced
            && self.shown.status == "idle"
            && !self.listening()
            && !self.dragging
            && self.showing.is_none()
            && !self.chat_open
            && self.menu.is_none()
            && self.shown.call.is_none()
            && self.leaving.is_none()
            && self.visit.is_none()
    }

    fn can_roam(&self) -> bool {
        self.resting() && !self.hovered() && self.walk.is_none()
    }

    /// Waiting on another bot holds still, with one calling motion every ten seconds.
    fn calling(&self) -> bool {
        let with = self.visit.as_ref().is_some_and(|visit| visit.phase == VisitPhase::Here);
        !self.reduced && (with || matches!(self.shown.state.as_str(), "calling" | "answering"))
    }

    /// Brings every wait in line with what is going on. Call after any change.
    pub fn settle(&mut self, now: f64) {
        if !self.resting() {
            self.halt(now);
            self.stop(Timer::StrollEnd);
        }
        match (&self.visit, &self.shown.visitor) {
            (None, Some(visitor)) if !self.dragging && !self.visited.contains(&visitor.id) => {
                self.begin_visit(visitor.clone(), now);
            }
            (Some(visit), incoming)
                if visit.phase == VisitPhase::Here
                    && incoming.as_ref().is_none_or(|incoming| incoming.id != visit.visitor.id) =>
            {
                self.end_visit(now);
            }
            _ => {}
        }
        let roams = self.can_roam();
        if !roams {
            self.fidget = None;
        }
        self.typing &= self.chat_open;
        let answering = if self.answered == Some("happy") { HOP } else { PLAY };
        let waits = [
            (Timer::Play, self.playing, PLAY),
            (Timer::Swap, self.leaving.is_some(), SWAP),
            (Timer::Error, self.error.is_some(), ERROR),
            (Timer::Transcript, self.transcript.is_some(), TRANSCRIPT),
            (Timer::Answered, self.answered.is_some(), answering),
            (Timer::Greeting, self.greeting, PLAY),
            (Timer::Care, self.cared.is_some(), PLAY),
            (Timer::Calling, self.calling(), CALLING_REPEAT),
            (Timer::Chat, self.chat_open && !self.hovered() && !self.typing, CHAT),
            (Timer::FidgetEnd, self.fidget.is_some(), FIDGET),
        ];
        for (timer, active, seconds) in waits {
            self.wait(timer, active, now, |_| seconds);
        }
        self.wait(Timer::Stroll, roams, now, |random| 20.0 + random() * 40.0);
        let fidgets = roams && self.fidget.is_none();
        self.wait(Timer::Fidget, fidgets, now, |random| 5.0 + random() * 6.0);

        // The time to read a bubble stops while the pointer is on it. The brief has none.
        let brief = |showing: &Showing| showing.bubble.kind == Kind::Brief;
        let reads = self.showing.as_ref().is_some_and(|it| !brief(it)) && !self.hovered();
        match self.timers.get(&Timer::Read) {
            Some(due) if !reads => {
                self.reading = (due - now).max(1.0);
                self.stop(Timer::Read);
            }
            None if reads => self.start(Timer::Read, now + self.reading),
            _ => {}
        }

        let moving = self.moving_now();
        if moving != self.moving {
            self.moving = moving;
            self.step = 0;
            self.stop(Timer::Frame);
        }
        self.wait(Timer::Frame, self.moving.is_some(), now, |_| FRAME);
    }

    fn wait(&mut self, timer: Timer, active: bool, now: f64, seconds: impl Fn(fn() -> f64) -> f64) {
        if active {
            self.timers.entry(timer).or_insert_with(|| now + seconds(self.random));
        } else {
            self.timers.remove(&timer);
        }
    }

    /// Lets everything that is due happen. Returns whether anything did.
    pub fn tick(&mut self, now: f64) -> bool {
        let mut due: Vec<_> = self.timers.iter().filter(|(_, at)| **at <= now).collect();
        due.sort_by(|a, b| a.1.total_cmp(b.1));
        let due: Vec<_> = due.into_iter().map(|(timer, _)| *timer).collect();
        for &timer in &due {
            // An earlier one may have called this one off.
            if let Some(at) = self.timers.remove(&timer) {
                self.fire(timer, at, now);
            }
        }
        if !due.is_empty() {
            self.settle(now);
        }
        !due.is_empty()
    }

    fn fire(&mut self, timer: Timer, at: f64, now: f64) {
        match timer {
            Timer::Play => self.playing = false,
            Timer::Swap => self.leaving = None,
            Timer::Error => self.error = None,
            Timer::Transcript => self.transcript = None,
            Timer::Answered => {
                self.answered = (self.answered == Some("happy")).then_some("talking");
            }
            Timer::Greeting => self.greeting = false,
            Timer::Care => self.cared = None,
            Timer::Calling => {
                self.playing = true;
                self.moving = None;
            }
            Timer::Read => {
                // Not read: it folds into a dot on the pet.
                let bubble = self.showing.as_ref().map(|showing| &showing.bubble);
                if let Some(bubble) = bubble.filter(|bubble| bubble.kind.is_message()) {
                    self.unread = Some(bubble.id.clone());
                }
                self.next();
            }
            Timer::Chat => self.close_chat(),
            Timer::Visit => match self.visit.as_ref().map(|visit| visit.phase) {
                Some(VisitPhase::In) => self.enter_phase(VisitPhase::Here, now),
                Some(VisitPhase::Here) => {
                    self.end_visit(now);
                }
                Some(VisitPhase::Bye) => self.enter_phase(VisitPhase::Out, now),
                Some(VisitPhase::Out) | None => self.visitor_left(),
            },
            // A flourish finishes first; the wait is not started over.
            Timer::Stroll if self.shown.flourish => self.start(Timer::Stroll, now + 2.0),
            Timer::Stroll => self.stroll(now),
            Timer::StrollEnd => self.halt(now),
            Timer::Fidget => self.fidget = Some((self.random)()),
            Timer::FidgetEnd => self.fidget = None,
            Timer::Frame => {
                self.step += 1;
                // Keeps its pace after a late frame, without catching up on missed ones.
                self.start(Timer::Frame, (at + FRAME).max(now + FRAME / 2.0));
            }
            Timer::Click => self.clicked(),
            Timer::Hold => {
                self.holding = true;
                self.chat_open = false;
                if !self.listening() {
                    self.act(Action::Talk);
                }
            }
        }
    }

    /// The state to draw.
    pub fn state(&self) -> &str {
        let art = &self.shown.art;
        let greets = self.greeting || self.hovered() && self.shown.status == "idle";
        if self.leaving.is_some() {
            "greeting"
        } else if let Some(cared) = &self.cared {
            cared
        } else if self.walk.is_some() {
            art.moving()
        } else if self.listening() {
            "thinking"
        } else if let Some(answered) = self.answered {
            answered
        } else if greets {
            "greeting"
        } else if let Some(roll) = self.fidget {
            match roll {
                _ if art.has("resting") => "resting",
                ..0.65 => "idle",
                _ => "searching",
            }
        } else {
            &self.shown.state
        }
    }

    /// Whether its drawings change, rather than holding the first one still.
    pub fn animates(&self) -> bool {
        !self.reduced
            && (self.walk.is_some()
                || self.fidget.is_some()
                || self.cared.is_some()
                || self.playing
                || self.shown.flourish
                || self.hovered()
                || self.answered.is_some()
                || self.greeting)
    }

    pub fn visitor_animates(&self) -> bool {
        let Some(visit) = &self.visit else { return false };
        !self.reduced && (visit.phase != VisitPhase::Here || self.playing)
    }

    fn moving_now(&self) -> Option<String> {
        let pet = self.animates();
        let visitor = self.visit.as_ref().filter(|_| self.visitor_animates());
        let leaves = self.leaving.is_some() && !self.reduced;
        let any = pet || visitor.is_some() || leaves;
        any.then(|| {
            let pet = if pet { self.state() } else { "" };
            format!("{pet}/{}/{leaves}", visitor.map_or("", Visit::state))
        })
    }

    pub fn celebrates(&self) -> bool {
        self.shown.celebrating && !self.reduced && self.state() == self.shown.state
    }
}
