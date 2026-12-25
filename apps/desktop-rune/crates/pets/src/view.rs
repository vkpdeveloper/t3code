//! Draws the pet and what stands around it.

use std::f32::consts::TAU;
use std::time::Duration;

use rune::{Color, Cursor, Cx, El, TextStyle, Tween, Tx, WheelEvent, col, el, row, text};
use t3_ui::{Icon, icon};

use crate::chat;
use crate::layout::BUBBLE_GAP;
use crate::menu;
use crate::mind::{Menu, Mind, Showing};
use crate::overlay::{Pet, Piece};
use crate::sheets::Art;
use crate::snapshot::{Action, Kind, Voice};
use crate::speech::CallPhase;

impl Pet {
    /// The size its words are set in, which everything around them follows.
    pub fn em(&self) -> f32 {
        (12.0 * self.mind.text_scale()).round()
    }

    pub fn font(&self, weight: f32) -> TextStyle {
        TextStyle::new(self.em(), weight).lh((self.em() * 1.375).round())
    }

    /// Small pets on the shoulders of this one.
    fn shoulder(&self) -> f32 {
        (24.0 * self.mind.text_scale()).round()
    }

    fn t(&self, source: &'static str) -> String {
        self.words.t(source, &[])
    }

    /// Something floating by the pet: popup colour and a hairline, taking clicks.
    pub fn raised(&self, radius: f32) -> El {
        el().hit()
            .radius(radius)
            .fill(self.colors.overlay)
            .border(1.0, self.colors.overlay_border)
            .color(self.colors.text)
    }
}

/// Follows the pointer on and off a bubble, which stops its reading time.
pub fn hovers(bubble: El) -> El {
    bubble.on_hover_change(|pet: &mut Pet, over, tx| pet.turn(tx, |mind, _| mind.on_bubble = over))
}

pub fn view(pet: &Pet, cx: &mut Cx<Pet>) -> El {
    let mind = &pet.mind;
    let size = mind.size();
    let [x, y] = mind.anchor;
    let reduced = cx.is_reduced_motion();
    let standing =
        |key: &'static str| el().key(key).absolute(x - size / 2.0, y - size).size(size, size);

    let own = standing("pet").child(sprite(pet)).children(relay(pet)).children(slow_call(pet));
    let own = own.children(speech(pet));
    let own = match &mind.walk {
        Some(walk) => own.live_offset(&walk.track),
        None => own,
    };
    el().w_full()
        .h_full()
        .child(standing("visitor").children(visitor(mind)))
        .child(own)
        .children(mind.menu.map(|open| menu::view(pet, open)))
        .children((reduced != mind.reduced).then(|| {
            // Handlers cannot ask for this setting, so the view tells them when it changes.
            el().key(format!("reduced-{reduced}")).on_mount(move |pet: &mut Pet, tx: &mut Tx| {
                pet.turn(tx, |mind, _| mind.reduced = reduced);
            })
        }))
}

/// Pets without a walk cycle hop along, a little arc with every four drawings.
fn hop(art: &Art, step: usize, size: f32, drawing: El) -> El {
    if art.has("walking") {
        return drawing;
    }
    drawing.offset(0.0, -size * [0.0, 0.14, 0.18, 0.1][step % 4])
}

fn visitor(mind: &Mind) -> Option<El> {
    let visit = mind.visit.as_ref()?;
    let size = mind.size();
    let step = if mind.visitor_animates() { mind.step } else { 0 };
    let art = &visit.visitor.art;
    let drawing = art.draw(visit.state(), step, size, visit.faces_right());
    let drawing = if visit.walk.is_some() { hop(art, step, size, drawing) } else { drawing };
    let place = el().absolute(mind.visitor_spot(visit.left), 0.0).size(size, size);
    Some(
        match &visit.walk {
            Some(walk) => {
                place.key(format!("walks-{}", visit.phase as u8)).live_offset(&walk.track)
            }
            None => place.key("stands"),
        }
        .child(drawing),
    )
}

fn sprite(pet: &Pet) -> El {
    let mind = &pet.mind;
    let size = mind.size();
    if let Some(leaving) = &mind.leaving {
        let step = if mind.reduced { 0 } else { mind.step };
        return el()
            .size(size, size)
            .opacity(0.6)
            .child(leaving.draw("sleeping", step, size, false));
    }
    let art = &mind.shown.art;
    let step = if mind.animates() { mind.step } else { 0 };
    let drawing = art.draw(mind.state(), step, size, mind.faces_right);
    let drawing = if mind.walk.is_some() { hop(art, step, size, drawing) } else { drawing };
    el().key("sprite")
        .size(size, size)
        .hit()
        .role("button")
        .label(mind.shown.name.clone())
        .cursor(Cursor::Pointer)
        .child(drawing)
        .children(pieces(pet))
        .children(badge(pet))
        .on_drag(|pet: &mut Pet, drag, tx| pet.drag(drag, tx))
        .on_hover_change(|pet: &mut Pet, over, tx| pet.turn(tx, |mind, _| mind.on_pet = over))
        .on_secondary_press(|pet: &mut Pet, press, tx| {
            let at = [press.x, press.y];
            pet.turn(tx, |mind, _| mind.menu = Some(Menu { at, call: false, open: None }));
        })
        .on_wheel(|pet: &mut Pet, wheel: WheelEvent, tx| {
            let zooms = wheel.mods.cmd || wheel.mods.ctrl;
            if zooms && wheel.dy != 0.0 {
                pet.turn(tx, |mind, _| {
                    let scale = mind.area.zoomed(mind.shown.scale, wheel.dy > 0.0);
                    mind.act(Action::Scale(scale));
                });
            }
            zooms
        })
}

/// The microphone while it listens, else a dot for something not read.
fn badge(pet: &Pet) -> Option<El> {
    let (mind, em) = (&pet.mind, pet.em());
    if mind.listening() {
        let side = (em * 1.6).round();
        let mark = icon(Icon::Mic, em).color(pet.colors.canvas);
        let round = row().size(side, side).radius(side / 2.0).fill(pet.colors.error);
        let round = round.items_center().justify_center().child(mark);
        return Some(round.key("microphone").pin(None, None, Some(0.0), Some(4.0)));
    }
    mind.unread.as_ref()?;
    let inset = mind.size() * 0.08;
    let dot = dot(em * 0.8, pet.colors.accent).key("unread");
    Some(dot.pin(None, Some(inset), Some(inset), None))
}

fn dot(side: f32, color: Color) -> El {
    el().size(side, side).radius(side / 2.0).fill(color)
}

fn relay(pet: &Pet) -> Option<El> {
    let relay = pet.mind.shown.relay.as_ref().filter(|_| pet.mind.leaving.is_none())?;
    let side = pet.shoulder();
    let colors = &pet.colors;
    let mark = if relay.count > 1 {
        let count = text(relay.count.to_string()).font(t3_ui::font::MICRO).color(Color::WHITE);
        let chip = el().px(4.0).py(1.0).radius(7.0).fill(colors.accent).child(count);
        Some(chip.pin(None, None, Some(-4.0), Some(-4.0)))
    } else {
        let needs = relay.needs.then(|| dot(pet.em() * 0.7, colors.attention));
        needs.map(|dot| dot.pin(None, None, Some(-2.0), Some(-2.0)))
    };
    let chip = pet
        .raised(side / 2.0)
        .key("relay")
        .role("button")
        .label(pet.t("Open chat"))
        .cursor(Cursor::Pointer)
        .child(relay.art.draw("idle", 0, side, false))
        .children(mark)
        .on_press(|pet: &mut Pet, tx: &mut Tx| {
            pet.turn(tx, |mind, _| {
                if let Some(open) = mind.shown.relay.as_ref().map(|relay| relay.open.clone()) {
                    mind.act(Action::Open(open));
                }
            });
        });
    Some(chip.pin(None, Some(-side / 4.0), Some(-side / 3.0), None))
}

/// A call that takes long steps aside to a small badge.
fn slow_call(pet: &Pet) -> Option<El> {
    let call = pet.mind.shown.call.as_ref().filter(|call| call.phase == CallPhase::Slow)?;
    let side = pet.shoulder();
    let chip = pet.raised(side / 2.0).key("slow-call").label(call.text.clone());
    let chip = chip.child(call.art.as_ref()?.draw("idle", 0, side, false));
    Some(call_menu(chip).pin(Some(-side / 3.0), Some(-side / 4.0), None, None))
}

fn call_menu(chip: El) -> El {
    chip.on_secondary_press(|pet: &mut Pet, press, tx| {
        let at = [press.x, press.y];
        pet.turn(tx, |mind, _| mind.menu = Some(Menu { at, call: true, open: None }));
    })
}

/// What the pet says, most important first: what went wrong or what it is doing with the person's
/// words, its chat, a bubble, then a call under way.
fn speech(pet: &Pet) -> Option<El> {
    let mind = &pet.mind;
    let shown = &mind.shown;
    let doing = match shown.voice {
        _ if mind.error.is_some() => mind.error.clone(),
        Voice::Listening => Some(pet.t("Listening. Let go to send.")),
        Voice::Transcribing => Some(pet.t("Writing that down…")),
        Voice::Idle | Voice::Sending => None,
    };
    if let Some(doing) = doing {
        let error = mind.error.is_some();
        let color = if error { pet.colors.error } else { pet.colors.text };
        let words = text(doing.clone()).font(pet.font(400.0)).color(color).wrap();
        let bubble = pet.raised(12.0).role("status").px(12.0).py(8.0).child(words);
        return Some(above(pet, 260.0, lines(pet, &doing, 260.0), "doing", bubble));
    }
    if mind.chat_open {
        return Some(above(pet, 320.0, chat::height(pet), "chat", chat::view(pet)));
    }
    if let Some(showing) = &mind.showing {
        let width = showing.fit.width;
        let height = lines(pet, &showing.fit.text, width) + pet.em() * 1.6;
        let key = format!("says:{}", showing.bubble.id);
        return Some(above(pet, width, height, &key, bubble(pet, showing)));
    }
    if let Some(call) = shown.call.as_ref().filter(|call| call.phase != CallPhase::Slow) {
        let side = (20.0 * mind.text_scale()).round();
        let words = text(call.text.clone()).font(pet.font(400.0)).truncate().shrink();
        let pill = pet.raised(side / 2.0 + 3.0).child(
            row()
                .items_center()
                .gap(6.0)
                .py(2.0)
                .pl(2.0)
                .pr(10.0)
                .children(call.art.as_ref().map(|art| art.draw("idle", 0, side, false)))
                .child(words),
        );
        return Some(above(pet, 260.0, side + 6.0, "call", call_menu(pill)));
    }
    let transcript = mind.transcript.as_ref()?;
    let words = text(transcript.clone()).font(pet.font(400.0).italic());
    let words = words.color(pet.colors.text_muted).truncate().shrink();
    let fill = pet.colors.overlay.alpha(0.8);
    let pill = row().px(8.0).radius(pet.em()).fill(fill).child(words);
    Some(above(pet, 260.0, pet.em() * 1.4, "transcript", pill))
}

/// About how tall a bubble of these words is, to choose the side of the pet with room for it.
pub fn lines(pet: &Pet, words: &str, width: f32) -> f32 {
    let per_line = (width - 24.0) / 12.0 * 2.0;
    let rows = (words.chars().count() as f32 / per_line).ceil().clamp(1.0, 6.0);
    rows * pet.font(400.0).line_height + 18.0
}

/// Centres a bubble over the pet, or under it near the top, and keeps it on the display.
fn above(pet: &Pet, width: f32, height: f32, key: &str, bubble: El) -> El {
    let mind = &pet.mind;
    let (size, [x, _]) = (mind.size(), mind.anchor);
    let width = (width * mind.text_scale()).round();
    let left = mind.area.centred(x, width);
    let below = mind.area.bubble_below(mind.anchor, size, height, mind.text_scale());
    let gap = Some(size + BUBBLE_GAP);
    // Pushed in from an edge, a short bubble stays by the pet instead of in the middle.
    let pushed = left + width / 2.0 - x;
    let line = row().key(key.to_owned()).w(width).pin(
        Some(left - (x - size / 2.0)),
        gap.filter(|_| below),
        None,
        gap.filter(|_| !below),
    );
    let line = match pushed {
        ..-1.0 => line.justify_end(),
        1.0.. => line.justify_start(),
        _ => line.justify_center(),
    };
    let anchor = ((x - left) / width).clamp(0.0, 1.0);
    let motion = t3_ui::motion::popup(anchor, if below { 0.0 } else { 1.0 });
    line.child(bubble.max_w(width).shrink()).transition(motion)
}

fn bubble(pet: &Pet, showing: &Showing) -> El {
    let (mind, em) = (&pet.mind, pet.em());
    let fit = &showing.fit;
    let words = text(fit.text.clone()).font(pet.font(400.0)).wrap().max_lines(6);
    let more = fit.more.then(|| {
        text(pet.t("More"))
            .font(pet.font(500.0))
            .cursor(Cursor::Pointer)
            .role("button")
            .on_press(|pet: &mut Pet, tx: &mut Tx| pet.turn(tx, |mind, _| open_this(mind)))
    });
    let waiting = (!mind.queue.is_empty()).then(|| {
        let count = pet.words.t("{count} more", &[("count", (mind.queue.len() as i64).into())]);
        text(count).font(pet.font(400.0)).color(pet.colors.text_muted)
    });
    let foot = (more.is_some() || waiting.is_some())
        .then(|| row().gap(12.0).items_center().children(more).children(waiting));
    let brief = showing.bubble.kind == Kind::Brief;
    let corner = if brief {
        let side = (em * 1.6).round();
        let mark = icon(Icon::X, em * 0.9).color(pet.colors.text_muted);
        let close = pet.raised(side / 2.0).size(side, side).items_center().justify_center();
        Some(
            close
                .role("button")
                .label(pet.t("Dismiss"))
                .cursor(Cursor::Pointer)
                .hover_fill(pet.colors.row_highlight)
                .child(mark)
                .on_press(|pet: &mut Pet, tx: &mut Tx| pet.turn(tx, |mind, _| mind.next())),
        )
    } else {
        showing.bubble.from.as_ref().map(|from| {
            let side = pet.shoulder();
            pet.raised(side / 2.0).child(from.draw("idle", 0, side, false))
        })
    };
    let bubble = pet
        .raised(12.0)
        .cursor(Cursor::Pointer)
        .child(col().px(12.0).py(8.0).gap(4.0).shrink().child(words).children(foot))
        .children(corner.map(|corner| corner.pin(None, Some(-8.0), Some(-8.0), None)))
        .on_press(|pet: &mut Pet, tx: &mut Tx| {
            pet.turn(tx, |mind, _| {
                match mind.showing.as_ref().map(|showing| &showing.bubble.kind) {
                    Some(Kind::Relay(open)) => {
                        let open = open.clone();
                        mind.act(Action::Open(open));
                    }
                    Some(Kind::Brief) => open_this(mind),
                    _ => {}
                }
                mind.next();
            });
        });
    hovers(bubble)
}

/// Opens this bot's own chat in the app.
pub fn open_this(mind: &mut Mind) {
    let key = mind.shown.key.clone();
    mind.act(Action::Open(key));
}

const PIECES: usize = 10;

/// A burst from the middle of the pet that falls apart in under a second, once.
pub fn confetti(size: f32) -> Vec<Piece> {
    let time = Duration::from_millis(900);
    (0..PIECES)
        .map(|index| {
            let angle = index as f32 / PIECES as f32 * TAU + 0.3;
            let reach = 0.55 + (index % 3) as f32 * 0.12;
            let to = [angle.cos() * reach * size, (angle.sin() * reach - 0.15) * size];
            Piece {
                track: Tween::linear([0.0, 0.0], to, time),
                fade: Tween::linear(1.0, 0.0, time),
            }
        })
        .collect()
}

fn pieces(pet: &Pet) -> Option<El> {
    let pieces = pet.confetti.as_ref()?;
    let colors = &pet.colors;
    let palette = [colors.accent, colors.attention, colors.success, colors.link, colors.error];
    let size = pet.mind.size();
    let width = (size / 9.0 / 2.0).max(2.0);
    let height = width * 1.6;
    let bits = pieces.iter().enumerate().map(|(index, piece)| {
        el().key(index.to_string())
            .absolute((size - width) / 2.0, (size - height) / 2.0)
            .size(width, height)
            .rotate(index as f32 * 0.7)
            .fill(palette[index % palette.len()])
            .live_offset(&piece.track)
            .live_opacity(&piece.fade)
    });
    Some(el().key("confetti").absolute(0.0, 0.0).size(size, size).a11y_hidden().children(bits))
}
