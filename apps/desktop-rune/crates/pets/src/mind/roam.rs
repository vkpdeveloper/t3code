//! Where the pet goes on its own, and the other bots' pets that come over.

use std::time::Duration;

use rune::Tween;

use super::{Mind, Timer};
use crate::sheets::Gait;
use crate::snapshot::Visitor;

const VISIT_STAY: f64 = 45.0;
const VISIT_BYE: f64 = 1.5;
const VISIT_SPEED: f32 = 140.0;
/// How far strolls take it from where the person left it.
const RANGE: f32 = 220.0;
const LONGEST_STROLL: f32 = 20.0;

/// A glide in a straight line at an even pace.
pub struct Walk {
    pub track: Tween<[f32; 2]>,
    pub dx: f32,
    from: f64,
    seconds: f64,
}

impl Walk {
    fn new(from: f32, to: f32, seconds: f32, now: f64) -> Self {
        let track = Tween::linear([from, 0.0], [to, 0.0], Duration::from_secs_f32(seconds));
        Self { track, dx: to - from, from: now, seconds: seconds.into() }
    }

    fn progress(&self, now: f64) -> f32 {
        ((now - self.from) / self.seconds).clamp(0.0, 1.0) as f32
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VisitPhase {
    In,
    Here,
    Bye,
    Out,
}

/// Another bot's pet, over while the two bots talk.
pub struct Visit {
    pub visitor: Visitor,
    pub phase: VisitPhase,
    /// The side of the pet it stands on, and of the screen it comes from.
    pub left: bool,
    pub walk: Option<Walk>,
}

impl Visit {
    pub fn faces_right(&self) -> bool {
        self.left == (self.phase != VisitPhase::Out)
    }

    pub fn state(&self) -> &str {
        match self.phase {
            VisitPhase::In | VisitPhase::Out => self.visitor.art.moving(),
            VisitPhase::Bye => "greeting",
            VisitPhase::Here if self.visitor.asks => "calling",
            VisitPhase::Here => "answering",
        }
    }
}

impl Mind {
    /// Ends a stroll where it got to.
    pub fn halt(&mut self, now: f64) {
        if let Some(walk) = self.walk.take() {
            self.anchor[0] += walk.dx * walk.progress(now);
        }
    }

    pub(super) fn stroll(&mut self, now: f64) {
        let gait = self.shown.art.gait();
        let (direction, roll) = ((self.random)(), (self.random)() as f32);
        let distance = match gait {
            Gait::Swim => 16.0 + 24.0 * roll,
            Gait::Flutter => 60.0 + 200.0 * roll,
            Gait::Walk | Gait::Hop => 80.0 + 160.0 * roll,
        };
        let distance = distance.min(gait.speed() * LONGEST_STROLL);
        let to = self.anchor[0] + if direction < 0.5 { -distance } else { distance };
        let near = to.clamp(self.home - RANGE, self.home + RANGE);
        let dx = self.area.keep([near, self.anchor[1]], self.size())[0] - self.anchor[0];
        // Against an edge there is nowhere to go this time.
        if dx.abs() < 8.0 {
            return;
        }
        self.faces_right = dx > 0.0;
        let seconds = dx.abs() / gait.speed();
        self.walk = Some(Walk::new(0.0, dx, seconds, now));
        self.start(Timer::StrollEnd, now + f64::from(seconds));
    }

    /// How far beside the pet a visitor stands, from the pet's own left edge.
    pub fn visitor_spot(&self, left: bool) -> f32 {
        let step = (self.size() * 0.9).round();
        if left { -step } else { step }
    }

    fn visitor_edge(&self, left: bool) -> f32 {
        let pet = self.anchor[0] - self.size() / 2.0;
        if left { -(pet + self.size()) } else { self.screen - pet }
    }

    pub(super) fn begin_visit(&mut self, visitor: Visitor, now: f64) {
        self.halt(now);
        let size = self.size();
        let [x, _] = self.anchor;
        let nearer_left = x < (self.area.left + self.area.right) / 2.0;
        let room = |left: bool| {
            let to_edge = if left { x - self.area.left } else { self.area.right - x };
            to_edge - size / 2.0 >= (size * 1.5 + 8.0).round()
        };
        let left =
            if room(nearer_left) || !room(!nearer_left) { nearer_left } else { !nearer_left };
        let phase = if self.reduced { VisitPhase::Here } else { VisitPhase::In };
        self.visit = Some(Visit { visitor, phase, left, walk: None });
        self.enter_phase(phase, now);
    }

    pub(super) fn enter_phase(&mut self, phase: VisitPhase, now: f64) {
        let Some(left) = self.visit.as_ref().map(|visit| visit.left) else { return };
        let away = self.visitor_edge(left) - self.visitor_spot(left);
        let seconds = (away.abs() / VISIT_SPEED).clamp(0.8, 6.0);
        let (walk, seconds) = match phase {
            VisitPhase::In => (Some(Walk::new(away, 0.0, seconds, now)), f64::from(seconds)),
            VisitPhase::Out => (Some(Walk::new(0.0, away, seconds, now)), f64::from(seconds)),
            VisitPhase::Here => (None, VISIT_STAY),
            VisitPhase::Bye => (None, VISIT_BYE),
        };
        if let Some(visit) = &mut self.visit {
            visit.phase = phase;
            visit.walk = walk;
        }
        self.start(Timer::Visit, now + seconds);
    }

    /// The visitor's stay is over, or the bots are done talking.
    pub(super) fn end_visit(&mut self, now: f64) {
        if self.reduced { self.visitor_left() } else { self.enter_phase(VisitPhase::Bye, now) }
    }

    pub(super) fn visitor_left(&mut self) {
        self.stop(Timer::Visit);
        if let Some(visit) = self.visit.take() {
            self.visited.insert(visit.visitor.id);
        }
    }
}
