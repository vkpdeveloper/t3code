//! Pets and motions Codex is drawing. Follows `botPetJobs.ts` and `petCopy.ts`.

use rune::{El, Tx, col, row, text};
use serde_json::json;
use t3_core::{App, EnvironmentId, RpcError};
use t3_prefs::{Arg, t, t_in};
use t3_store::Id;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, icon, motion};

use crate::copy;
use crate::data::{BotRef, bots, state};
use crate::model::PetJob;
use crate::pets::STATES;

const LISTED: i64 = 60 * 60_000;

/// What each of a pet's own motions is called, in sheet order.
const NAMES: [&str; 13] = [
    "Resting",
    "Sleeping",
    "Waving",
    "Thinking",
    "Working",
    "Searching",
    "Talking",
    "Happy",
    "Needs you",
    "Oops",
    "Calling",
    "Answering",
    "Walking",
];

impl PetJob {
    pub fn is_active(&self) -> bool {
        !matches!(&*self.status, "ready" | "failed")
    }

    pub fn is_new_pet(&self) -> bool {
        &*self.kind == "create-pet"
    }

    fn can_cancel(&self) -> bool {
        matches!(&*self.status, "queued" | "generating")
    }
}

/// The drawings a bot with this pet shows, newest first.
pub fn of_pet<'a>(app: &'a App, environment: &str, pet: &str) -> Vec<&'a PetJob> {
    let since = t3_prefs::now_ms() - LISTED;
    let bots = bots(app);
    let jobs = bots.machines.get(environment).map_or(&[][..], |machine| &machine.jobs);
    jobs.iter()
        .filter(|job| job.is_new_pet() || &*job.pet_id == pet)
        .filter(|job| job.is_active() || job.updated_at.0 >= since)
        .filter(|job| !bots.dismissed.contains(&job.id))
        .collect()
}

fn can_retry(app: &App, environment: &str, job: &PetJob) -> bool {
    let worth_it = matches!(
        job.failure.as_deref(),
        Some("image-generation-failed" | "invalid-art" | "storage" | "interrupted")
    );
    let partial = || {
        let machine = bots(app).machines.get(environment);
        let pet = machine.and_then(|it| it.pets.custom.iter().find(|pet| pet.id == job.pet_id));
        pet.is_some_and(|pet| !pet.missing.is_empty())
    };
    &*job.status == "failed" && worth_it && (!job.is_new_pet() || partial())
}

pub fn summary(app: &App, job: &PetJob) -> String {
    let words = match (job.is_new_pet(), &*job.status) {
        (true, "queued") => "Waiting to draw {name}",
        (true, "ready") => "{name} is ready",
        (true, "failed") => "Could not draw {name}",
        (true, _) => "Drawing {name}",
        (false, "queued") => "Waiting to learn {name}",
        (false, "ready") => "Learned {name}",
        (false, "failed") => "Could not learn {name}",
        (false, _) => "Learning {name}",
    };
    // The motion's placeholder has its own name in the catalogue.
    let words = if job.is_new_pet() { words.into() } else { words.replace("name", "motion") };
    let label = Arg::from(&*job.label);
    t(app, &words, &[(if job.is_new_pet() { "name" } else { "motion" }, label)])
}

pub fn failure(app: &App, job: &PetJob) -> String {
    let words = match job.draw_failure.as_deref() {
        Some("timeout") => {
            let minutes = [("minutes", Arg::from(6i64))];
            return t(app, "Codex took over {minutes} minutes on one image.", &minutes);
        }
        Some("no-image") => "Codex finished without drawing an image.",
        Some("usage-limit") => "Codex hit its usage limit. Try again later.",
        Some("signed-out") => "Codex is signed out on this machine. Sign in and try again.",
        Some("image-generation-off") => "Image generation is off in Codex.",
        Some("model-unsupported") => "The Codex model on this machine can't draw images.",
        Some("network") => "Codex couldn't reach its servers. Check the connection and try again.",
        Some("codex-unavailable") => "Codex couldn't start on this machine.",
        Some("codex-error") => "Codex reported an error.",
        _ => return reason(app, job.failure.as_deref().unwrap_or("")),
    };
    t(app, words, &[])
}

pub fn reason(app: &App, failure: &str) -> String {
    let words = match failure {
        "image-generation-unavailable" => "Custom pets need Codex with image generation turned on.",
        "image-generation-failed" => "Codex could not draw the pet. Try again.",
        "invalid-art" => "The drawing came out uneven. Try again.",
        "learned-state-limit" => {
            let count = [("count", Arg::from(crate::pets::MOST_LEARNED as i64))];
            let words = "A pet can learn at most {count} motions. Remove one to teach another.";
            return t(app, words, &count);
        }
        "pet-not-found" => "This pet is no longer here.",
        "storage" => "The pet files could not be saved.",
        "interrupted" => "The server stopped before the drawing was finished.",
        _ => "Something went wrong. Try again.",
    };
    t(app, words, &[])
}

/// What a refused request about a pet says.
pub fn refusal(app: &App, error: &RpcError) -> String {
    let RpcError::Failed(detail) = error else { return error.to_string() };
    match detail["_tag"].as_str() {
        Some("BotPetPhotoNotFoundError") => {
            t(app, "The photo upload expired. Choose it again.", &[])
        }
        Some("BotPetInUseError") => {
            let names = detail["botNames"].as_array().into_iter().flatten();
            let names = names.filter_map(|name| name.as_str()).collect::<Vec<_>>().join(", ");
            let words = "{names} still use this pet. Give them another pet first.";
            t(app, words, &[("names", Arg::from(names))])
        }
        _ => reason(app, detail["reason"].as_str().unwrap_or("")),
    }
}

/// The motion being drawn now, for a new pet.
fn drawing(app: &App, job: &PetJob) -> Option<String> {
    let index = job.progress.done as usize;
    let state = match &job.states {
        Some(states) => &**states.get(index)?,
        None => STATES.get(index)?,
    };
    let at = STATES.iter().position(|it| *it == state)?;
    job.is_new_pet().then(|| t_in(app, "a pet's motion", NAMES[at], &[]))
}

fn lines(app: &App, environment: &str, job: &PetJob) -> Vec<String> {
    let drawn = |words: &str| {
        let progress = &job.progress;
        let args = [
            ("done", Arg::from(progress.done as i64)),
            ("total", Arg::from(progress.total as i64)),
        ];
        t(app, words, &args)
    };
    match &*job.status {
        "queued" => {
            let jobs = bots(app).machines.get(environment).map_or(&[][..], |it| &it.jobs);
            let behind = jobs.iter().skip_while(|other| other.id != job.id).skip(1);
            let ahead = behind.filter(|other| other.is_active()).count();
            let count = [("count", Arg::from(ahead as i64))];
            vec![match ahead {
                0 | 1 => t(app, "Next in line", &[]),
                _ => t(app, "{count} drawings ahead in line", &count),
            }]
        }
        "generating" => {
            let again = job.current_image.as_ref().is_some_and(|it| it.attempt > 1);
            let motion = drawing(app, job);
            let motion = motion.as_ref().map(|motion| ("motion", Arg::from(&**motion)));
            let mut now = match (motion, again) {
                (None, false) => t(app, "Drawing", &[]),
                (None, true) => t(app, "Drawing again after an uneven try", &[]),
                (Some(motion), false) => t(app, "Drawing {motion}", &[motion]),
                (Some(motion), true) => {
                    t(app, "Drawing {motion} again after an uneven try", &[motion])
                }
            };
            let since = job.current_image.as_ref().map(|it| it.started_at.0);
            if let Some(minutes) = copy::minutes(app, since) {
                now = format!("{now} · {minutes}");
            }
            let count = job.is_new_pet().then(|| drawn("{done} of {total} motions drawn"));
            count.into_iter().chain([now]).collect()
        }
        "processing" => vec![t(app, "Putting the frames together and saving", &[])],
        "ready" => {
            let Some(started) = job.started_at else { return Vec::new() };
            let minutes = (job.updated_at.0 - started.0) / 60_000;
            vec![match minutes {
                ..1 => t(app, "Done in under a minute", &[]),
                _ => t(app, "Done in {minutes}m", &[("minutes", Arg::from(minutes))]),
            }]
        }
        _ if job.is_new_pet() => vec![drawn("Stopped at {done} of {total} motions drawn")],
        _ => Vec::new(),
    }
}

/// Cancel while it waits or draws, try a failed one again, put a finished one away.
fn actions(app: &App, environment: &EnvironmentId, job: &PetJob) -> El {
    let button =
        |button: Button| button.kind(ButtonKind::GhostMuted).size(ButtonSize::Xs).build(app);
    let cancel = job.can_cancel().then(|| {
        let (at, id) = (environment.clone(), job.id.clone());
        let label = t_in(app, "stop a pet drawing", "Cancel", &[]);
        button(Button::new(label).key("cancel").on_press(move |app: &mut App, _: &mut Tx| {
            app.call(&at, "botPets.cancelJob", json!({ "jobId": id }), |app, tx, done| {
                if let Err(error) = done {
                    copy::say_failed(app, tx, "Could not cancel the drawing", &error);
                }
            });
        }))
    });
    let retry = can_retry(app, environment, job).then(|| {
        let (at, job) = (environment.clone(), job.clone());
        button(
            Button::icon(Icon::RotateCcw, t(app, "Try again", &[]))
                .key("retry")
                .on_press(move |app: &mut App, tx: &mut Tx| try_again(app, tx, &at, &job)),
        )
    });
    let dismiss = (!job.is_active()).then(|| {
        let id = job.id.clone();
        button(Button::icon(Icon::X, t(app, "Dismiss", &[])).key("dismiss").on_press(
            move |app: &mut App, tx: &mut Tx| {
                state(app).dismissed.insert(id.clone());
                tx.animated();
            },
        ))
    });
    row().items_center().children(cancel).children(retry).children(dismiss)
}

fn try_again(app: &mut App, _: &mut Tx, environment: &EnvironmentId, job: &PetJob) {
    let (method, payload) = if job.is_new_pet() {
        ("botPets.drawMissing", json!({ "petId": job.pet_id }))
    } else {
        ("botPets.learnMotion", json!({ "petId": job.pet_id, "motion": job.label }))
    };
    let id: Id = job.id.clone();
    app.call(environment, method, payload, move |app, tx, done| match done {
        Ok(_) => {
            state(app).dismissed.insert(id);
            tx.animated();
        }
        Err(error) => {
            let why = refusal(app, &error);
            let title = t(app, "Could not draw it again", &[]);
            t3_ui::toast(app, tx, t3_ui::Toast::error(title).description(why));
        }
    });
}

/// One line for the header, while the bot's pet has a drawing.
pub fn line(app: &App, at: &BotRef, pet: &str) -> Option<El> {
    let c = &app.colors;
    let jobs = of_pet(app, &at.environment, pet);
    let order = |job: &&&PetJob| match &*job.status {
        "generating" | "processing" => 0,
        "queued" => 1,
        "failed" => 2,
        _ => 3,
    };
    let lead = *jobs.iter().min_by_key(order)?;
    let failed = &*lead.status == "failed";
    let tint = if failed { c.error } else { c.text_muted };
    let words = summary(app, lead);
    let more = jobs.len() - 1;
    let line = row()
        .key("line")
        .min_w(0.0)
        .shrink()
        .items_center()
        .gap(4.0)
        .px(4.0)
        .radius(4.0)
        .hover_fill(c.hover())
        .role("button")
        .label(words.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .on_press(|app: &mut App, tx: &mut Tx| crate::details::set_open(app, tx, true))
        .child(icon(Icon::PawPrint, 12.0).color(tint))
        .child(text(words).font(font::SMALL).color(tint).truncate().shrink())
        .children((more > 0).then(|| {
            let count = [("count", Arg::from(more as i64))];
            let words = t_in(app, "more pet drawings besides the one shown", "+{count}", &count);
            text(words).font(font::SMALL).color(tint)
        }));
    let line = if failed { line.help(failure(app, lead)) } else { line };
    Some(
        row()
            .key("pet-job")
            .min_w(0.0)
            .shrink()
            .items_center()
            .transition(motion::rise())
            .child(line)
            .child(actions(app, &at.environment, lead)),
    )
}

/// One drawing in full.
pub fn item(app: &App, environment: &EnvironmentId, job: &PetJob) -> El {
    let c = &app.colors;
    let failed = &*job.status == "failed";
    let tint = if failed { c.error } else { c.text_muted };
    let small = |words: String| text(words).font(font::SMALL).color(c.text_muted).wrap().ml(22.0);
    let done = job.progress.done as f32 / job.progress.total.max(1) as f32;
    let bar = (job.is_new_pet() && job.is_active())
        .then(|| t3_ui::progress(app, summary(app, job), done));
    let detail = job.failure_detail.as_ref().filter(|_| failed).map(|detail| {
        text(detail.clone()).font(font::MONO).color(c.text_muted).wrap_anywhere().max_lines(3)
    });
    col()
        .key(format!("job-{}", job.id))
        .w_full()
        .gap(4.0)
        .py(4.0)
        .transition(motion::rise())
        .child(
            row()
                .w_full()
                .min_h(24.0)
                .items_center()
                .gap(8.0)
                .child(icon(Icon::PawPrint, 14.0).color(tint))
                .child(
                    text(summary(app, job))
                        .font(font::ROW)
                        .color(c.text)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                )
                .child(actions(app, environment, job)),
        )
        .children(bar)
        .children(failed.then(|| small(failure(app, job)).color(c.error)))
        .children(lines(app, environment, job).into_iter().map(small))
        .children(detail)
}
