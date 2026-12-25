//! One open device: its picture, the fingers and keys on their way to it, and its controls.

use rune::{Cx, Drag, El, PhysicalInput, SurfaceFit, Tx, WheelEvent, col, el, row, text};
use t3_core::{App, ThreadRef, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonSize, font};

use crate::list::{self, Waiting};
use crate::live::{self, Live, Status};
use crate::model::{Device, Platform};
use crate::{rail, state, tools};

/// Room kept free for the controls beside the picture.
pub const RAIL: f32 = 56.0;
/// Panels at least this wide put the tools beside the device instead of over it.
const WIDE: f32 = 700.0;

pub fn view(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, device: &Device, width: f32) -> El {
    let key = format!("device-{}-{}-{}", thread.environment, device.host_id, device.id);
    let (started, ended, gone) = (thread.clone(), thread.clone(), device.key());
    let root = row()
        .key(key)
        .min_h(0.0)
        .on_mount(move |app: &mut App, _: &mut Tx| live::start(app, &started))
        .on_unmount(move |app: &mut App, _: &mut Tx| live::end(app, &ended, &gone));
    let Some(live) = live::live(app, thread).filter(|live| live.device.is(&device.key())) else {
        return root;
    };
    let problem = live.capture_error.as_ref();
    let problem = problem.or(live.controls_error.as_ref().filter(|_| !live.tools)).map(|error| {
        let line = text(error.clone()).font(font::SMALL).color(app.colors.error).wrap();
        el().key("device-problem")
            .w_full()
            .px(12.0)
            .py(8.0)
            .role("alert")
            .transition(motion::rise())
            .child(line)
    });
    let main = col()
        .grow(1.0)
        .w(0.0)
        .h_full()
        .min_h(0.0)
        .children(problem)
        .child(stage(app, cx, thread, live));
    let root = root.child(main);
    if !live.tools {
        return root;
    }
    let tools = tools::view(app, thread, live);
    if width >= WIDE {
        root.child(tools.transition(motion::rise()))
    } else {
        root.child(tools.pin(None, Some(0.0), Some(0.0), Some(0.0)).transition(motion::panel()))
    }
}

/// The largest box of the picture's shape in `room`.
fn fit(room: [f32; 2], aspect: f32) -> [f32; 2] {
    let width = room[0].min(room[1] * aspect).max(0.0);
    [width.round(), (width / aspect).round()]
}

fn stage(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, live: &Live) -> El {
    let c = &app.colors;
    let key = format!("device-stage-{}", thread.thread);
    let [width, height] = cx.layout_with(&key, |[_, _, w, h]| [w, h]).unwrap_or_default();
    let label = match live.device.platform {
        Platform::Ios => "iOS Simulator screen",
        Platform::Android => "Android Emulator screen",
    };
    let of = thread.clone();
    let mut stage = el()
        .key(key.clone())
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .shrink()
        .clip_rounded(0.0)
        .fill(c.canvas)
        .role("application")
        .label(t(app, label, &[]))
        .focusable(true)
        .focus_ring(2.0, -2.0, c.focus)
        .on_physical_input(move |app: &mut App, event: &PhysicalInput, tx| {
            live::key(app, &of, event, tx)
        });
    let silent = live.status == Status::Connecting && live.framed;
    let retained = silent && live.input && live.screen.is_some();
    if live.status == Status::Streaming || retained {
        stage = stage.child(picture(app, thread, live, &key, [width, height]));
    } else {
        stage = stage.child(waiting(app, thread, live));
    }
    let pill = match (&live.status, &live.input_detail) {
        (Status::Streaming, Some(detail)) if !live.input => {
            Some(t!(app, "Input disconnected ({detail}), reconnecting…", detail = detail.as_str()))
        }
        (Status::Streaming, None) if !live.input => {
            Some(t(app, "Input disconnected, reconnecting…", &[]))
        }
        _ if retained && live.waiting => Some(t(app, "Waiting for device video…", &[])),
        _ => None,
    };
    stage.children(pill.map(|line| say(app, line))).child(rail::view(app, thread, live, height))
}

fn say(app: &App, line: String) -> El {
    let c = &app.colors;
    let line = text(line).font(font::SMALL).color(c.text_muted).wrap().shrink();
    let pill = row()
        .px(8.0)
        .py(4.0)
        .radius(6.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .shrink()
        .child(line);
    row()
        .key("device-pill")
        .pin(Some(0.0), None, Some(RAIL), Some(8.0))
        .px(8.0)
        .justify_center()
        .inert()
        .role("status")
        .transition(motion::rise())
        .child(pill)
}

fn waiting(app: &App, thread: &ThreadRef, live: &Live) -> El {
    let service = state::environment(app, &thread.environment).map(|it| &it.state);
    let host = service.map(|state| list::host_label(app, state, &live.device.host_id));
    let (message, failed) = match &live.status {
        Status::Failed(why) => (why.clone(), true),
        _ => (t(app, "Connecting video…", &[]), false),
    };
    let of = thread.clone();
    let reconnect = failed.then(|| {
        Button::new(t(app, "Reconnect", &[]))
            .key("reconnect-device")
            .size(ButtonSize::Sm)
            .on_press(move |app, _| live::connect(app, &of))
    });
    let waiting = Waiting {
        name: live.device.name.clone(),
        about: host.map(|host| format!("{host} · {}", live.device.version)),
        message,
        video: true,
        failed,
        action: reconnect,
    };
    waiting.view(app).absolute(0.0, 0.0)
}

fn picture(app: &App, thread: &ThreadRef, live: &Live, stage: &str, room: [f32; 2]) -> El {
    let usual = if live.device.platform == Platform::Ios { 9.0 / 19.5 } else { 9.0 / 20.0 };
    let aspect = live.screen.map_or(usual, |screen| screen.aspect());
    let free = [room[0] - RAIL, room[1]];
    let size = fit(free, aspect);
    let degrees = live.screen.map_or(0.0, |screen| screen.degrees());
    // A device on its side still sends an upright picture, so it is drawn upright and turned.
    let [w, h] = if degrees.abs() == 90.0 { [size[1], size[0]] } else { size };
    let video = el()
        .key("device-video")
        .absolute((size[0] - w) / 2.0, (size[1] - h) / 2.0)
        .size(w, h)
        .rotate(degrees.to_radians())
        .rotate_motion(motion::LAYOUT)
        .pixels_fit(&live.pixels, SurfaceFit::Fit);
    let (pressed, scrolled, stage) = (thread.clone(), thread.clone(), stage.to_owned());
    el().key("device-picture")
        .absolute(((free[0] - size[0]) / 2.0).round(), ((free[1] - size[1]) / 2.0).round())
        .size(size[0], size[1])
        .on_drag(move |app: &mut App, drag: &mut Drag, tx| {
            tx.live_only();
            if drag.phase == rune::Phase::Down {
                tx.focus(stage.clone(), false);
            }
            live::drag(app, &pressed, drag);
        })
        .on_wheel(move |app: &mut App, event: WheelEvent, tx| {
            tx.live_only();
            live::wheel(app, &scrolled, size, &event);
            true
        })
        .child(video)
        .children(elements(app, live, size))
}

/// The outlines and names of what the device's accessibility tree holds.
fn elements(app: &App, live: &Live, size: [f32; 2]) -> Option<El> {
    let c = &app.colors;
    let outline = |element: &crate::model::Element| {
        let [x, y, w, h] = element.rect;
        let name = (!element.label.is_empty()).then(|| {
            let line = text(element.label.clone()).font(font::MICRO).color(c.canvas).truncate();
            row()
                .absolute(0.0, -14.0)
                .max_w((w * size[0]).max(24.0))
                .h(14.0)
                .px(4.0)
                .items_center()
                .radius(2.0)
                .fill(c.link)
                .child(line.shrink())
        });
        el().absolute(x * size[0], y * size[1])
            .size(w * size[0], h * size[1])
            .border(1.0, c.link.alpha(0.8))
            .fill(c.link.alpha(0.1))
            .children(name)
    };
    (!live.elements.is_empty()).then(|| {
        el().key("device-elements")
            .absolute(0.0, 0.0)
            .size(size[0], size[1])
            .inert()
            .a11y_hidden()
            .children(live.elements.iter().map(outline))
    })
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn the_picture_takes_the_room_its_shape_allows() {
        assert_eq!(fit([400.0, 800.0], 0.5), [400.0, 800.0]);
        assert_eq!(fit([1000.0, 800.0], 0.5), [400.0, 800.0]);
        assert_eq!(fit([400.0, 800.0], 2.0), [400.0, 200.0]);
        assert_eq!(fit([-56.0, 0.0], 0.5), [0.0, 0.0]);
    }
}
