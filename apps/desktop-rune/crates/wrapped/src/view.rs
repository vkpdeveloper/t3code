use super::*;
use cards::ranking;
use report::*;
use rune::{Color, Cx, El, Shape, TextStyle, el, row, text};
use t3_prefs::{t, tr};
use t3_ui::{motion, rgb};
mod art;
mod cover;
mod share;

struct Canvas {
    w: f32,
    h: f32,
    pad: f32,
    small: bool,
    ink: Color,
    accent: Color,
    bg: Color,
    shape: Shape,
    items: Vec<El>,
    time: f32,
}
fn style(size: f32) -> TextStyle {
    TextStyle::new(size, if size > 30. { 750. } else { 600. })
        .lh(size * 1.12)
        .tracking(-size * if size > 30. { 0.046 } else { 0.018 })
}
fn width(s: &str, size: f32) -> f32 {
    rune::text::measure(s, &[], style(size), None).0
}
fn fit(s: &str, size: f32, max: f32) -> f32 {
    size * (max.max(1.) / width(s, size)).min(1.)
}
impl Canvas {
    fn new(w: f32, h: f32, card: Card, time: f32) -> Self {
        let (_, bg, ink, accent) = card.look();
        Self {
            w,
            h,
            pad: (w * 0.05).clamp(22., 90.),
            small: w < 700.,
            ink: rgb(ink),
            bg: rgb(bg),
            accent: rgb(accent),
            shape: Shape::new(),
            items: vec![],
            time,
        }
    }
    fn finish(self) -> El {
        let mut root = el().size(self.w, self.h).fill(self.bg).shape(self.shape);
        for item in self.items {
            root = root.child(item)
        }
        root
    }
    fn add(&mut self, e: El) {
        self.items.push(e)
    }
    fn line(&mut self, s: impl Into<String>, x: f32, y: f32, size: f32, color: Color) {
        self.add(text(s.into()).font(style(size)).color(color).absolute(x, y))
    }
    fn center(&mut self, s: &str, x: f32, y: f32, size: f32, color: Color) {
        self.line(s, x - width(s, size) * 0.5, y, size, color)
    }
    fn rect(&mut self, rect: [f32; 4], r: f32, color: Color) {
        if rect[2] > 0. && rect[3] > 0. {
            self.shape = std::mem::take(&mut self.shape).rounded_rect(rect, r, color)
        }
    }
    fn poly(&mut self, points: impl Into<Vec<[f32; 2]>>, color: Color) {
        self.shape = std::mem::take(&mut self.shape).fill(points, color);
    }
    fn stroke(&mut self, points: impl Into<Vec<[f32; 2]>>, size: f32, color: Color) {
        self.shape = std::mem::take(&mut self.shape).stroke(points, size, color);
    }
    fn spring(&self, delay: f32) -> f32 {
        if self.time > delay + 0.85 {
            return 1.;
        }
        motion::LAYOUT.sample(0., 0., 1., (self.time - delay).max(0.)).0
    }
    fn dim(&self) -> Color {
        self.ink.alpha(0.76)
    }
    fn span(&self) -> f32 {
        self.w - 2. * self.pad
    }
    fn button(
        &mut self,
        app: &App,
        icon: &str,
        label: &str,
        bounds: [f32; 4],
        strong: bool,
        press: impl Fn(&mut App, &mut Tx) + 'static,
    ) {
        let [x, y, w, h] = bounds;
        let fg = if strong { self.bg } else { self.ink };
        let bg = if strong { self.ink } else { self.bg.mix(self.ink, 0.1) };
        let title = t(app, label, &[]);
        let mut e = row()
            .key(format!("wrapped-{icon}-{label}"))
            .size(w, h)
            .absolute(x, y)
            .radius(h * 0.5)
            .fill(bg)
            .hover_fill(bg.mix(fg, 0.13))
            .center()
            .gap(7.)
            .focusable(true)
            .label(title.clone())
            .on_press(press);
        if let Some(glyph) = t3_ui::lucide(icon) {
            e = e.child(rune::icon(glyph, 18.).color(fg))
        }
        if w > h + 10. {
            e = e.child(text(title.clone()).color(fg).font(style(fit(
                &title,
                if h > 48. { 20. } else { 15. },
                w - 36.,
            ))))
        }
        self.add(e)
    }
    fn wordmark(&mut self, x: f32, y: f32, w: f32, col: Color) {
        let scale = w / 94.3941;
        let logo =
            Shape::new().fill_svg(include_str!("view/wordmark.svgpath"), col).view_box(110., 94.);
        self.add(
            el().size(110. * scale, 94. * scale)
                .absolute(x - 15.5309 * scale, y - 37. * scale)
                .shape(logo),
        );
    }
    fn paragraph(
        &mut self,
        s: &str,
        y: f32,
        max_size: f32,
        max_height: f32,
        headline: bool,
    ) -> f32 {
        let color = if headline { self.ink } else { self.dim() };
        let mut size = max_size;
        let mut lines = Vec::<String>::new();
        loop {
            lines.clear();
            let mut line = String::new();
            for word in s.split(' ') {
                let next = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
                if !line.is_empty() && width(&next, size) > self.span() {
                    lines.push(line);
                    line = word.to_owned()
                } else {
                    line = next
                }
            }
            lines.push(line);
            if size <= 12.
                || (lines.len() as f32 * size * 1.04 <= max_height
                    && lines.iter().all(|l| width(l, size) <= self.span()))
            {
                break;
            }
            size *= 0.94;
        }
        for i in (1..lines.len()).rev() {
            while let Some((left, word)) = lines[i - 1].rsplit_once(' ') {
                let right = format!("{word} {}", lines[i]);
                if width(&right, size) >= width(&lines[i - 1], size) {
                    break;
                }
                lines[i - 1] = left.to_string();
                lines[i] = right;
            }
        }
        let mut top = y;
        for (i, line) in lines.into_iter().enumerate() {
            let p = self.spring(i as f32 * 0.06);
            let mut spans = vec![];
            if headline {
                let mut at = 0;
                for word in line.split(' ') {
                    if !word.starts_with("T3")
                        && (word.chars().any(|c| c.is_ascii_digit()) || word.contains('\u{a0}'))
                    {
                        spans.push(rune::Span::new(at, at + word.len()).color(self.accent));
                    }
                    at += word.len() + 1;
                }
            }
            self.add(
                text(line)
                    .font(style(size))
                    .color(color)
                    .spans(spans)
                    .opacity(p.clamp(0., 1.))
                    .absolute(self.pad, top + (1. - p) * size * 0.58),
            );
            top += size * 1.04;
        }
        top
    }
}
fn advance(s: &Story, cx: &Cx<App>) -> Clock {
    let mut c = s.clock.get();
    let now = cx.unix_ms();
    c.reduced = cx.is_reduced_motion();
    if c.index + 1 < s.cards.len() && cx.window_focused() && !c.paused && !c.held {
        let delta = c.last.map_or(0, |prev| (now - prev).clamp(0, 125));
        c.elapsed += delta;
        c.last = Some(now);
        if c.elapsed >= s.cards[c.index].look().0 {
            c.index += 1;
            c.elapsed = 0;
        }
        if c.index + 1 < s.cards.len() {
            cx.wake_at_unix(now + 16)
        }
    } else {
        c.last = None
    }
    s.clock.set(c);
    c
}

pub(super) fn page(app: &App, cx: &mut Cx<App>) -> El {
    let s = app.get::<Story>();
    let c = advance(s, cx);
    let card = s.cards.get(c.index).copied().unwrap_or(Card::Finale);
    let (w, h) = (cx.window_width(), cx.window_height());
    let time = if c.reduced || c.paused && c.elapsed == 0 { 10. } else { c.elapsed as f32 / 1000. };
    let mut v = Canvas::new(w, h, card, time);
    if !s.playing() {
        cover::intro(&mut v, app, s, cx);
    } else if card == Card::Finale {
        share::finale(&mut v, app, s);
    } else {
        let report = s.report.as_ref().unwrap();
        let (headline, caption) = art::copy(app, report, card, &s.machines);
        let size = if v.small { w * 0.122 } else { (w * 0.068).min(h * 0.124) };
        let mut headline = headline.replace("T3 Code", "T3\u{a0}Code");
        let mut keep = |name: &str| {
            if width(name, size) <= v.span() {
                headline = headline.replace(name, &name.replace(' ', "\u{a0}"));
            }
        };
        match card {
            Card::Handoffs => {
                keep(&report.handoffs[0].from.name);
                keep(&report.handoffs[0].to.name);
            }
            Card::Launches => keep(&report.launches[0].model.name),
            Card::MainModel => keep(&report.models.as_ref().unwrap().ranking[0].0.name),
            Card::Title => keep(&t(app, report.title, &[])),
            _ => {}
        }
        let y = v.paragraph(&headline, if v.small { 55. } else { h * 0.07 }, size, h * 0.284, true);
        let bottom = if caption.is_empty() {
            y
        } else {
            v.paragraph(&caption, y + 16., (w * 0.022).clamp(19., 32.), h * 0.094, false)
        };
        let top = (bottom + 38.).max(h * 0.39).min(h - 150.);
        let grow = v.spring(0.);
        let frame = el()
            .size(w, h)
            .absolute(0., 0.)
            .key("wrapped-hold")
            .on_press(|_: &mut App, _: &mut Tx| {})
            .on_pressing_change(|app: &mut App, down, _: &mut Tx| {
                let s = app.get::<Story>();
                let mut c = s.clock.get();
                c.held = down;
                c.last = None;
                s.clock.set(c)
            })
            .on_pointer_move_local(|app: &mut App, at: rune::PointerEvent, _: &mut Tx| {
                app.get_mut::<Story>().hover = Some([at.x, at.y])
            });
        v.add(frame);
        art::draw(&mut v, app, s, report, card, top, h - 102.);
        let n = s.cards.len() as f32 - 1.;
        let gap = 4.;
        let slot = (v.span() + gap - if v.small { 32. } else { 0. }) / n;
        for i in 0..s.cards.len() - 1 {
            let x = v.pad + i as f32 * slot;
            v.rect([x, 21., slot - gap, 3.], 1.5, v.ink.alpha(0.19));
            let fill = if i < c.index {
                1.
            } else if i == c.index {
                c.elapsed as f32 / card.look().0 as f32
            } else {
                0.
            };
            v.rect([x, 21., (slot - gap) * fill, 3.], 1.5, v.ink);
        }
        let y = h - 72.;
        let x = v.pad;
        v.button(app, "x", "Close", [x, y, 46., 46.], false, App::close_modal);
        let center = w * 0.5;
        if c.index > 0 {
            v.button(app, "arrow-left", "Back", [center - 81., y, 46., 46.], false, |a, tx| {
                step(a, tx, -1)
            })
        }
        let (icon, label) = if c.paused || c.held { ("play", "Play") } else { ("pause", "Pause") };
        v.button(app, icon, label, [center - 23., y, 46., 46.], true, pause);
        v.button(app, "arrow-right", "Next", [center + 35., y, 46., 46.], false, |a, tx| {
            step(a, tx, 1)
        });
        let num = format!("{} / {}", c.index + 1, n as usize);
        v.line(&num, w - x - width(&num, 15.), y + 14., 15., v.dim());
        if c.index > 0 && grow < 1. {
            let prev = rgb(s.cards[c.index - 1].look().1);
            v.bg = prev.mix(v.bg, grow);
        }
    }
    let content = v.finish().absolute(0., 0.);
    let content = if c.reduced && s.playing() {
        content.key(format!("card-{}", c.index)).transition(
            rune::Transition::opacity()
                .springs(rune::SpringPair::new(motion::CONTROL, rune::Spring::NONE)),
        )
    } else {
        content
    };
    el().absolute(0., 0.).size(w, h).focusable(true).key("wrapped").child(content)
}
