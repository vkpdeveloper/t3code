//! The drawer that changes the device's settings, apps, place and permissions.

use rune::{El, ScrollSpec, TextEdit, Tx, col, el, row, text};
use serde_json::{Value, json};
use t3_core::{App, ThreadRef};
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, FieldSize, Icon, Segmented, Select, Toggle, busy_mark, font,
    input,
};

use crate::live::{self, Live};
use crate::model::Platform;
use crate::state::{self, Fields};

const WIDTH: f32 = 288.0;

type Choices = [(&'static str, &'static str)];

pub const TEXT_SIZES: [(&str, &str); 4] = [
    ("small", "Small"),
    ("default", "Default"),
    ("large", "Large"),
    ("extra-large", "Extra large"),
];

const COLOR_FILTERS: [(&str, &str); 5] = [
    ("none", "None"),
    ("grayscale", "Grayscale"),
    ("red-green", "Red / green (protanopia)"),
    ("green-red", "Green / red (deuteranopia)"),
    ("blue-yellow", "Blue / yellow (tritanopia)"),
];

const ORIENTATIONS: [(&str, &str); 4] = [
    ("portrait", "Portrait"),
    ("landscape_left", "Landscape left"),
    ("portrait_upside_down", "Upside down"),
    ("landscape_right", "Landscape right"),
];

const IOS_PERMISSIONS: [(&str, &str); 11] = [
    ("camera", "Camera"),
    ("microphone", "Microphone"),
    ("photos", "Photos"),
    ("contacts", "Contacts"),
    ("calendar", "Calendar"),
    ("reminders", "Reminders"),
    ("location", "Location"),
    ("notifications", "Notifications"),
    ("motion", "Motion"),
    ("media-library", "Media library"),
    ("faceid", "Face ID"),
];

const ANDROID_PERMISSIONS: [(&str, &str); 8] = [
    ("camera", "Camera"),
    ("microphone", "Microphone"),
    ("photos", "Photos"),
    ("contacts", "Contacts"),
    ("calendar", "Calendar"),
    ("location", "Location"),
    ("notifications", "Notifications"),
    ("motion", "Physical activity"),
];

const PLACES: [(&str, f64, f64); 5] = [
    ("San Francisco", 37.7749, -122.4194),
    ("New York", 40.7128, -74.006),
    ("London", 51.5074, -0.1278),
    ("Stockholm", 59.3293, 18.0686),
    ("Tokyo", 35.6762, 139.6503),
];

pub fn view(app: &App, thread: &ThreadRef, live: &Live) -> El {
    let fields = &state::thread(app, thread).expect("its device is live").fields;
    Tools { app, thread, live, fields }.view()
}

struct Tools<'a> {
    app: &'a App,
    thread: &'a ThreadRef,
    live: &'a Live,
    fields: &'a Fields,
}

/// Reads a typed latitude and longitude.
fn place(latitude: &str, longitude: &str) -> Option<(f64, f64)> {
    let read =
        |text: &str, most: f64| text.trim().parse::<f64>().ok().filter(|value| value.abs() <= most);
    Some((read(latitude, 90.0)?, read(longitude, 180.0)?))
}

fn set_place(app: &mut App, thread: &ThreadRef, latitude: f64, longitude: f64) {
    let action = json!({ "type": "setLocation", "latitude": latitude, "longitude": longitude });
    live::act(app, thread, action, |_| {});
}

impl Tools<'_> {
    fn view(self) -> El {
        let (app, live) = (self.app, self.live);
        let c = &app.colors;
        let close = Button::icon(Icon::X, t(app, "Close tools", &[]))
            .key("close-device-tools")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .on_press(self.on(|app, tx, thread| {
                if let Some(live) = live::live_mut(app, thread) {
                    live.tools = false;
                }
                tx.animated();
            }));
        let title = text(t(app, "Tools", &[])).font(font::BODY_MEDIUM).color(c.text_strong);
        let header = row()
            .w_full()
            .h(36.0)
            .px(12.0)
            .gap(8.0)
            .items_center()
            .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
            .child(title)
            .children(live.acting.then(|| busy_mark(app, 14.0)))
            .child(el().grow(1.0))
            .child(close.build(app));
        let ios = live.device.platform == Platform::Ios;
        let mut body = col().w_full();
        if let Some(error) = &live.controls_error {
            let line = text(error.clone()).font(font::SMALL).color(c.error).wrap();
            let strip = el().w_full().px(12.0).py(8.0).fill(c.error.alpha(0.1)).role("alert");
            body = body.child(strip.child(line));
        } else if live.detail.is_none() {
            body = body.child(
                el().padding(12.0).child(t3_ui::busy(app, t(app, "Reading device settings…", &[]))),
            );
        }
        body = body
            .children(self.diagnostics())
            .child(self.app_section(ios))
            .child(self.settings(ios))
            .child(self.accessibility())
            .child(self.location(ios))
            .child(self.permissions(ios));
        if ios {
            body = body.child(self.push()).child(self.log());
        }
        let scroller = col()
            .key("device-tools-body")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .shrink()
            .scroll(ScrollSpec::default())
            .child(body);
        col()
            .key("device-tools")
            .w(WIDTH)
            .h_full()
            .min_h(0.0)
            .fill(c.canvas)
            .border_sides([0.0, 0.0, 0.0, 1.0], c.hairline)
            .hit()
            .child(header)
            .child(scroller)
    }

    fn on(
        &self,
        run: impl Fn(&mut App, &mut Tx, &ThreadRef) + 'static,
    ) -> impl Fn(&mut App, &mut Tx) + 'static {
        let thread = self.thread.clone();
        move |app, tx| run(app, tx, &thread)
    }

    fn act(&self, action: Value) -> impl Fn(&mut App, &mut Tx) + 'static {
        self.on(move |app, _, thread| live::act(app, thread, action.clone(), |_| {}))
    }

    fn section(&self, title: &str) -> El {
        let c = &self.app.colors;
        col()
            .w_full()
            .px(12.0)
            .py(10.0)
            .gap(8.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
            .child(text(title).font(font::SMALL_MEDIUM).color(c.text_muted))
    }

    fn row(&self, label: &str, control: El) -> El {
        let label = text(label).font(font::SMALL).color(self.app.colors.text_muted);
        row()
            .w_full()
            .min_h(28.0)
            .gap(12.0)
            .items_center()
            .child(label)
            .child(el().grow(1.0))
            .child(control)
    }

    fn small(&self, line: &str) -> El {
        text(line).font(font::SMALL).color(self.app.colors.text_muted).wrap()
    }

    fn button(&self, key: &str, label: String) -> Button {
        Button::new(label).key(format!("tools-{key}")).size(ButtonSize::Xs)
    }

    fn diagnostics(&self) -> Option<El> {
        let state = &state::environment(self.app, &self.thread.environment)?.state;
        let found = state.diagnostics();
        let found = found.iter().find(|it| it.host_id == self.live.device.host_id)?;
        let title = t(self.app, "Host diagnostics", &[]);
        Some(self.section(&title).child(self.small(&found.detail)))
    }

    /// `field` finds the text to edit.
    fn field(
        &self,
        key: &str,
        label: &str,
        field: fn(&mut Fields) -> &mut TextEdit,
        edit: &TextEdit,
        submit: impl Fn(&mut App, &mut Tx) + 'static,
    ) -> El {
        let thread = self.thread.clone();
        let input = input(edit, label, FieldSize::Compact)
            .placeholder(label)
            .disabled(self.live.controls_off())
            .on_edit(move |app: &mut App| field(&mut state::thread_mut(app, &thread).fields))
            .on_submit(submit);
        el().key(format!("tools-{key}")).grow(1.0).w(0.0).child(input.build(&self.app.kit).w_full())
    }

    /// A field with a button. What was typed goes away once the device has taken it.
    fn submit(
        &self,
        key: &str,
        labels: [&str; 2],
        field: fn(&mut Fields) -> &mut TextEdit,
        edit: &TextEdit,
        off: bool,
        action: impl Fn(&str) -> Value + Clone + 'static,
    ) -> El {
        let [label, verb] = labels;
        let typed = edit.text.trim().to_owned();
        let blank = typed.is_empty();
        let send = move |app: &mut App, _: &mut Tx, thread: &ThreadRef| {
            if !typed.is_empty() && !off {
                let of = thread.clone();
                live::act(app, thread, action(&typed), move |app| {
                    *field(&mut state::thread_mut(app, &of).fields) = TextEdit::default();
                });
            }
        };
        let button = self
            .button(&format!("{key}-send"), verb.to_owned())
            .disabled(self.live.controls_off() || off || blank)
            .on_press(self.on(send.clone()));
        row()
            .w_full()
            .gap(6.0)
            .items_center()
            .child(self.field(key, label, field, edit, self.on(send)))
            .child(button.build(self.app))
    }

    fn app_section(&self, ios: bool) -> El {
        let app = self.app;
        let title = t_in(app, "section heading for the foreground app", "App", &[]);
        let label = t_in(app, "the app currently in the foreground", "Foreground", &[]);
        let front = self.live.foreground();
        let id = front.map_or("-", |front| front.id.as_str());
        let id = text(id).font(font::MONO).color(app.colors.text).truncate().shrink();
        let mut section = self.section(&title).child(
            row()
                .w_full()
                .min_h(28.0)
                .gap(12.0)
                .items_center()
                .child(self.small(&label))
                .child(el().grow(1.0))
                .child(id),
        );
        if let Some(front) = front {
            let button = |key: &str, label: &str, action: &str| {
                self.button(key, t(app, label, &[]))
                    .disabled(self.live.controls_off())
                    .on_press(self.act(json!({ "type": action, "appId": front.id })))
                    .build(app)
            };
            section = section.child(
                row()
                    .gap(6.0)
                    .child(button("terminate", "Terminate", "terminateApp"))
                    .child(button("relaunch", "Relaunch", "launchApp")),
            );
        }
        let url = t(app, "https://… or myapp://", &[]);
        let open = t_in(app, "verb, opens a URL", "Open", &[]);
        let launch = if ios { "Bundle ID to launch" } else { "Package name to launch" };
        let launch = [t(app, launch, &[]), t_in(app, "verb, launches an app", "Launch", &[])];
        section
            .child(self.submit(
                "url",
                [&url, &open],
                |it| &mut it.url,
                &self.fields.url,
                false,
                |url| json!({ "type": "openUrl", "url": url }),
            ))
            .child(self.submit(
                "launch",
                [&launch[0], &launch[1]],
                |it| &mut it.launch,
                &self.fields.launch,
                false,
                |id| json!({ "type": "launchApp", "appId": id }),
            ))
    }

    fn segmented(
        &self,
        key: &str,
        now: Option<&str>,
        choices: &Choices,
        action: &'static str,
    ) -> El {
        let labels: Vec<String> = choices
            .iter()
            .map(|(value, label)| {
                let context = if matches!(*value, "light" | "dark") {
                    "appearance mode"
                } else {
                    "Liquid Glass style"
                };
                t_in(self.app, context, label, &[])
            })
            .collect();
        let at = choices.iter().position(|(value, _)| Some(*value) == now);
        let values: Vec<&'static str> = choices.iter().map(|(value, _)| *value).collect();
        let thread = self.thread.clone();
        Segmented::new(format!("tools-{key}"), &labels, at.unwrap_or(usize::MAX))
            .disabled(self.live.controls_off() || now.is_none())
            .on_change(move |app, index, _| {
                let action = json!({ "type": action, "value": values[index] });
                live::act(app, &thread, action, |_| {});
            })
            .build(self.app)
    }

    fn select(
        &self,
        key: &str,
        label: String,
        now: Option<&str>,
        choices: &Choices,
        placeholder: &str,
        change: impl Fn(&mut App, &ThreadRef, &str) + 'static,
    ) -> El {
        let thread = self.thread.clone();
        let mut select = Select::new(format!("tools-{key}"), label)
            .placeholder(t(self.app, placeholder, &[]))
            .size(FieldSize::Compact)
            .width(160.0)
            .disabled(self.live.controls_off())
            .on_change(move |app, value, _| change(app, &thread, value));
        for (value, label) in choices {
            select = select.option(*value, t(self.app, label, &[]));
        }
        if let Some(now) = now {
            select = select.current(now);
        }
        select.build(self.app)
    }

    /// A select whose choice is an action's `value`.
    fn choose(
        &self,
        key: &str,
        label: &str,
        now: Option<&str>,
        choices: &Choices,
        placeholder: &str,
        action: &'static str,
    ) -> El {
        let label = t(self.app, label, &[]);
        let control = self.select(key, label.clone(), now, choices, placeholder, {
            move |app, thread, value| {
                let action = json!({ "type": action, "value": value });
                live::act(app, thread, action, |_| {});
            }
        });
        self.row(&label, control)
    }

    fn toggle(&self, label: &str, setting: &'static str, now: Option<bool>) -> El {
        let thread = self.thread.clone();
        let toggle = Toggle::new(format!("tools-{setting}"), label, now.unwrap_or_default())
            .hide_label()
            .disabled(self.live.controls_off() || now.is_none())
            .on_change(move |app, on, _| {
                let action = json!({ "type": "setToggle", "setting": setting, "value": on });
                live::act(app, &thread, action, |_| {});
            });
        self.row(label, toggle.switch(self.app))
    }

    fn settings(&self, ios: bool) -> El {
        let app = self.app;
        let unknown = Default::default();
        let now = self.live.detail.as_ref().map_or(&unknown, |detail| &detail.settings);
        let (appearance, size) = (now.appearance.as_deref(), now.text_size.as_deref());
        let modes = [("light", "Light"), ("dark", "Dark")];
        let section = self
            .section(&t(app, if ios { "Simulator" } else { "Emulator" }, &[]))
            .child(self.row(
                &t(app, "Appearance", &[]),
                self.segmented("appearance", appearance, &modes, "setAppearance"),
            ))
            .child(self.choose(
                "text-size",
                "Text size",
                size,
                &TEXT_SIZES,
                "Unknown",
                "setTextSize",
            ));
        let motion = self.toggle(&t(app, "Reduce Motion", &[]), "reduceMotion", now.reduce_motion);
        if !ios {
            let turn = self.choose(
                "turn",
                "Orientation",
                None,
                &ORIENTATIONS,
                "Rotate to…",
                "setOrientation",
            );
            let network = t(app, "Network", &[]);
            return section.child(turn).child(motion).child(self.toggle(
                &network,
                "networkEnabled",
                now.network_enabled,
            ));
        }
        let glass = [("clear", "Clear"), ("tinted", "Tinted")];
        let glass = self.segmented("glass", now.liquid_glass.as_deref(), &glass, "setLiquidGlass");
        let filter = now.color_filter.as_deref();
        let switch = |label: &str, setting, now| self.toggle(&t(app, label, &[]), setting, now);
        section
            .child(self.row("Liquid Glass", glass))
            .child(self.choose(
                "filter",
                "Color filter",
                filter,
                &COLOR_FILTERS,
                "Unknown",
                "setColorFilter",
            ))
            .child(motion)
            .child(switch("Increase Contrast", "increaseContrast", now.increase_contrast))
            .child(switch("Reduce Transparency", "reduceTransparency", now.reduce_transparency))
            .child(switch("Show Borders", "showBorders", now.show_borders))
            .child(self.toggle("VoiceOver", "voiceOver", now.voice_over))
    }

    fn accessibility(&self) -> El {
        let label = t(self.app, "Overlay element frames", &[]);
        let thread = self.thread.clone();
        let toggle = Toggle::new("tools-elements", label.clone(), self.live.shows_elements())
            .hide_label()
            .on_change(move |app, on, _| live::show_elements(app, &thread, on));
        self.section(&t(self.app, "Accessibility", &[]))
            .child(self.row(&label, toggle.switch(self.app)))
    }

    fn location(&self, ios: bool) -> El {
        let (app, off) = (self.app, self.live.controls_off());
        let (latitude, longitude) = (&self.fields.latitude, &self.fields.longitude);
        let typed = place(&latitude.text, &longitude.text);
        let set = move |app: &mut App, _: &mut Tx, thread: &ThreadRef| {
            if let Some((latitude, longitude)) = typed {
                set_place(app, thread, latitude, longitude);
            }
        };
        let names = [t(app, "Latitude", &[]), t(app, "Longitude", &[])];
        let fields = row()
            .w_full()
            .gap(6.0)
            .child(self.field("latitude", &names[0], |it| &mut it.latitude, latitude, self.on(set)))
            .child(self.field(
                "longitude",
                &names[1],
                |it| &mut it.longitude,
                longitude,
                self.on(set),
            ));
        let thread = self.thread.clone();
        let mut preset = Select::new("tools-place", t(app, "Location preset", &[]))
            .placeholder(t(app, "Preset…", &[]))
            .size(FieldSize::Compact)
            .width(128.0)
            .disabled(off)
            .on_change(move |app, name, _| {
                let Some((_, latitude, longitude)) = PLACES.iter().find(|it| it.0 == name) else {
                    return;
                };
                let fields = &mut state::thread_mut(app, &thread).fields;
                fields.latitude = TextEdit::new(latitude.to_string());
                fields.longitude = TextEdit::new(longitude.to_string());
                set_place(app, &thread, *latitude, *longitude);
            });
        for (name, ..) in PLACES {
            preset = preset.option(name, t_in(app, "city name", name, &[]));
        }
        let apply = self
            .button("place-set", t_in(app, "verb, applies the location", "Set", &[]))
            .disabled(off || typed.is_none())
            .on_press(self.on(set));
        let clear = ios.then(|| {
            self.button("place-clear", t_in(app, "verb, clears the location", "Clear", &[]))
                .ghost()
                .disabled(off)
                .on_press(self.on(|app, _, thread| {
                    let fields = &mut state::thread_mut(app, thread).fields;
                    fields.latitude = TextEdit::default();
                    fields.longitude = TextEdit::default();
                    live::act(app, thread, json!({ "type": "clearLocation" }), |_| {});
                }))
                .build(app)
        });
        let controls = row().w_full().gap(6.0).items_center().child(preset.build(app));
        self.section(&t(app, "Location", &[]))
            .child(fields)
            .child(controls.child(apply.build(app)).children(clear))
    }

    fn permissions(&self, ios: bool) -> El {
        let app = self.app;
        let front = self.live.foreground().map(|front| front.id.clone());
        let typed = self.fields.app.text.trim();
        let id =
            if typed.is_empty() { front.clone().unwrap_or_default() } else { typed.to_owned() };
        let choices: &Choices = if ios { &IOS_PERMISSIONS } else { &ANDROID_PERMISSIONS };
        let permission = self.fields.permission.unwrap_or("camera");
        let label = t(app, "Permission", &[]);
        let pick = self.select(
            "permission",
            label,
            Some(permission),
            choices,
            "Unknown",
            |app, thread, to| {
                let known = IOS_PERMISSIONS.iter().find(|(value, _)| *value == to);
                state::thread_mut(app, thread).fields.permission = known.map(|(value, _)| *value);
            },
        );
        let decide = |label: String, decision: &str| {
            let action = json!({
                "type": "setPermission", "appId": id, "permission": permission, "decision": decision,
            });
            self.button(decision, label)
                .disabled(self.live.controls_off() || id.is_empty())
                .on_press(self.act(action))
        };
        let reset = t_in(app, "verb, resets the permission", "Reset", &[]);
        let decisions = row()
            .gap(6.0)
            .child(decide(t(app, "Grant", &[]), "grant").build(app))
            .child(decide(t(app, "Revoke", &[]), "revoke").build(app))
            .children(ios.then(|| decide(reset, "reset").ghost().build(app)));
        let label = front.unwrap_or_else(|| t(app, "App ID", &[]));
        let field = self.field("app", &label, |it| &mut it.app, &self.fields.app, |_, _| {});
        self.section(&t(app, "Permissions", &[]))
            .child(row().w_full().child(field))
            .child(pick)
            .child(decisions)
    }

    fn push(&self) -> El {
        let app = self.app;
        let front = self.live.foreground().map(|front| front.id.clone());
        let labels =
            [t(app, "Alert text", &[]), t_in(app, "verb, sends a push notification", "Send", &[])];
        let off = front.is_none();
        let id = front.unwrap_or_default();
        let hint = off.then(|| self.small(&t(app, "Open an app first.", &[])));
        self.section(&t(app, "Push notification", &[]))
            .child(self.submit(
                "push",
                [&labels[0], &labels[1]],
                |it| &mut it.push,
                &self.fields.push,
                off,
                move |alert| json!({ "type": "sendPush", "appId": id, "payload": alert }),
            ))
            .children(hint)
    }

    fn log(&self) -> El {
        let app = self.app;
        let c = &app.colors;
        let open = self.live.follows_log();
        let line = |entry: &crate::model::LogEntry| {
            row()
                .key(entry.id.clone())
                .w_full()
                .gap(8.0)
                .items_start()
                .child(text(entry.time.clone()).font(font::MONO).color(c.text_faint))
                .child(
                    text(entry.summary.clone())
                        .font(font::MONO)
                        .color(c.text_muted)
                        .truncate()
                        .grow(1.0)
                        .w(0.0),
                )
        };
        let entries = col().w_full().px(8.0).py(4.0).gap(4.0);
        let entries = if self.live.log.is_empty() {
            entries.child(self.small(&t(app, "No events yet.", &[])))
        } else {
            entries.children(self.live.log.iter().map(line))
        };
        let list = col()
            .key("device-log-entries")
            .w_full()
            .max_h(256.0)
            .scroll(ScrollSpec::default())
            .child(entries);
        let toggle = self.on(move |app, tx, thread| {
            live::show_log(app, thread, !open);
            tx.animated();
        });
        let label = t(app, "Event log", &[]);
        el().w_full().padding(4.0).child(t3_ui::collapsible(
            app,
            "device-log",
            &label,
            open,
            None,
            list,
            toggle,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::place;

    #[test]
    fn a_place_needs_both_numbers_in_range() {
        assert_eq!(place(" 59.3 ", "18"), Some((59.3, 18.0)));
        assert_eq!(place("91", "18"), None);
        assert_eq!(place("59.3", "-181"), None);
        assert_eq!(place("", "18"), None);
        assert_eq!(place("NaN", "18"), None);
    }
}
