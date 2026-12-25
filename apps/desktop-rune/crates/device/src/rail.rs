//! The device's buttons, beside its picture.

use rune::{El, ScrollSpec, Side, Tx, col, el};
use serde_json::json;
use t3_core::{App, ThreadRef};
use t3_prefs::{t, t_in};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, MenuItem, Placement, menu};

use crate::live::{self, Live, Recording, Status};
use crate::model::{HostKind, Platform};
use crate::protocol::HardwareButton;
use crate::state;
use crate::tools::TEXT_SIZES;
use crate::workspace::RAIL;

pub fn view(app: &App, thread: &ThreadRef, live: &Live, height: f32) -> El {
    let rail = Rail { app, thread, live };
    let column = col()
        .w_full()
        .min_h(height)
        .py(12.0)
        .gap(8.0)
        .items_center()
        .justify_center()
        .child(rail.buttons())
        .children(rail.fold());
    col()
        .key("device-rail")
        .pin(None, Some(0.0), Some(0.0), Some(0.0))
        .w(RAIL)
        .scroll(ScrollSpec::default())
        .role("group")
        .label(t(app, "Device controls", &[]))
        .child(column)
}

struct Rail<'a> {
    app: &'a App,
    thread: &'a ThreadRef,
    live: &'a Live,
}

impl Rail<'_> {
    fn pill(&self) -> El {
        let c = &self.app.colors;
        col()
            .padding(6.0)
            .gap(4.0)
            .items_center()
            .radius(20.0)
            .fill(c.overlay)
            .border(1.0, c.overlay_border)
    }

    fn button(&self, key: &str, mark: Icon, label: String) -> Button {
        Button::icon(mark, label)
            .key(format!("device-{key}"))
            .size(ButtonSize::Sm)
            .tooltip_side(Side::Left)
    }

    /// Runs `press` with the thread the device belongs to.
    fn on(
        &self,
        press: impl Fn(&mut App, &mut Tx, &ThreadRef) + 'static,
    ) -> impl Fn(&mut App, &mut Tx) + 'static {
        let thread = self.thread.clone();
        move |app, tx| {
            press(app, tx, &thread);
            tx.animated();
        }
    }

    fn hardware(&self, key: &str, mark: Icon, label: String, button: HardwareButton) -> El {
        self.button(key, mark, label)
            .disabled(!self.live.input)
            .on_press(self.on(move |app, _, thread| live::press(app, thread, button)))
            .build(self.app)
    }

    fn divider(&self) -> El {
        el().w(20.0).h(1.0).my(4.0).fill(self.app.colors.border)
    }

    fn buttons(&self) -> El {
        let (app, live) = (self.app, self.live);
        let home = t_in(app, "device home button", "Home", &[]);
        let mut pill = self.pill().key("device-buttons");
        pill = pill.child(self.hardware("home", Icon::Home, home, HardwareButton::Home));
        let commands = live.kind.runs_commands();
        match live.device.platform {
            Platform::Android => {
                let back = t_in(app, "device back button", "Back", &[]);
                let recents = t_in(app, "Android recent apps button", "Recents", &[]);
                pill = pill
                    .child(self.hardware("back", Icon::ChevronLeft, back, HardwareButton::Back))
                    .child(self.hardware("recents", Icon::Square, recents, HardwareButton::Recents))
                    .children(commands.then(|| self.orientations()));
            }
            Platform::Ios if live.kind != HostKind::Simlock => {
                pill = pill.child(
                    self.button("rotate", Icon::RotateCcw, t(app, "Rotate device", &[]))
                        .disabled(!live.input)
                        .on_press(self.on(|app, _, thread| live::rotate(app, thread)))
                        .build(app),
                );
            }
            Platform::Ios => {}
        }
        if commands {
            pill = pill
                .child(self.divider())
                .child(self.appearance())
                .child(self.text_size())
                .child(self.tools());
        }
        let streaming = live.status == Status::Streaming;
        if live.kind != HostKind::Simlock {
            let label = if live.capturing { "Capturing screenshot" } else { "Save screenshot" };
            pill = pill.child(
                self.button("screenshot", Icon::Camera, t(app, label, &[]))
                    .disabled(!streaming || live.capturing)
                    .on_press(self.on(|app, _, thread| live::screenshot(app, thread)))
                    .build(app),
            );
        }
        let recording = live.recording != Recording::Off;
        let (mark, label) = if recording {
            (Icon::CircleStop, "Stop recording")
        } else {
            (Icon::Film, "Record screen")
        };
        pill.child(
            self.button("record", mark, t(app, label, &[]))
                .pressed(recording)
                .disabled(live.recording == Recording::Ending || !(streaming || recording))
                .on_press(self.on(live::record))
                .build(app),
        )
        .child(self.more())
    }

    fn orientations(&self) -> El {
        let app = self.app;
        let trigger = self
            .button("rotate", Icon::RotateCcw, t(app, "Rotate device", &[]))
            .disabled(self.live.controls_off())
            .build(app);
        let turn = |label: &str, to: &'static str| {
            MenuItem::new(t(app, label, &[])).on_select(self.on(move |app, _, thread| {
                let action = json!({ "type": "setOrientation", "value": to });
                live::act(app, thread, action, |_| {});
            }))
        };
        menu(app, "device-rotate-menu", trigger, |menu| {
            menu.placement(Placement::LeftStart)
                .item(turn("Portrait", "portrait"))
                .item(turn("Landscape", "landscape_left"))
        })
    }

    fn appearance(&self) -> El {
        let now = self.live.detail.as_ref().and_then(|it| it.settings.appearance.as_deref());
        let (mark, label, next) = if now == Some("dark") {
            (Icon::Sun, "Switch device to light mode", "light")
        } else {
            (Icon::Moon, "Switch device to dark mode", "dark")
        };
        self.button("appearance", mark, t(self.app, label, &[]))
            .disabled(self.live.controls_off() || now.is_none())
            .on_press(self.on(move |app, _, thread| {
                let action = json!({ "type": "setAppearance", "value": next });
                live::act(app, thread, action, |_| {});
            }))
            .build(self.app)
    }

    fn text_size(&self) -> El {
        let app = self.app;
        let now = self.live.detail.as_ref().and_then(|it| it.settings.text_size.as_deref());
        let trigger = self
            .button("text-size", Icon::Type, t(app, "Device text size", &[]))
            .disabled(self.live.controls_off() || now.is_none())
            .build(app);
        menu(app, "device-text-size-menu", trigger, |menu| {
            let sizes = TEXT_SIZES.iter().map(|&(size, label)| {
                let pick = self.on(move |app, _, thread| {
                    let action = json!({ "type": "setTextSize", "value": size });
                    live::act(app, thread, action, |_| {});
                });
                MenuItem::new(t(app, label, &[])).radio(now == Some(size)).on_select(pick)
            });
            menu.placement(Placement::LeftStart).min_width(160.0).items(sizes)
        })
    }

    fn tools(&self) -> El {
        self.button("tools", Icon::SlidersHorizontal, t(self.app, "Device tools", &[]))
            .pressed(self.live.tools)
            .on_press(self.on(|app, _, thread| {
                if let Some(live) = live::live_mut(app, thread) {
                    live.tools = !live.tools;
                }
            }))
            .build(self.app)
    }

    fn more(&self) -> El {
        let app = self.app;
        let more = t(app, "More device actions", &[]);
        let trigger = self.button("more", Icon::MoreHorizontal, more).build(app);
        let off = if self.live.kind == HostKind::Simlock {
            "Return device to the pool"
        } else {
            "Power off device"
        };
        menu(app, "device-more-menu", trigger, |menu| {
            menu.placement(Placement::LeftEnd)
                .item(
                    MenuItem::new(t(app, "Close device panel", &[]))
                        .icon(Icon::X)
                        .on_select(self.on(|app, _, thread| state::close(app, thread))),
                )
                .separator()
                .item(
                    MenuItem::new(t(app, off, &[]))
                        .icon(Icon::Power)
                        .danger()
                        .on_select(self.on(|app, _, thread| state::power_off(app, thread))),
                )
        })
    }

    /// For emulators that fold.
    fn fold(&self) -> Option<El> {
        let folded = self.live.folded?;
        let off = self.live.folding || self.live.status != Status::Streaming;
        let button = |key: &str, mark: Icon, label: &str, close: bool| {
            let pressed = folded == close;
            self.button(key, mark, t(self.app, label, &[]))
                .kind(if pressed { ButtonKind::Secondary } else { ButtonKind::Ghost })
                .pressed(pressed)
                .disabled(off)
                .on_press(self.on(move |app, _, thread| live::fold(app, thread, close)))
                .build(self.app)
        };
        let pill = self
            .pill()
            .key("device-fold")
            .label(t(self.app, "Android fold controls", &[]))
            .child(button("fold", Icon::FoldVertical, "Fold device", true))
            .child(button("unfold", Icon::UnfoldVertical, "Unfold device", false));
        Some(pill)
    }
}
