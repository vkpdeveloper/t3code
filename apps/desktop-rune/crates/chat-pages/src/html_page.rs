//! What an agent's `html_render` left behind, and how tall its page is
//! (`packages/shared/src/htmlRender.ts`).

use std::time::{Duration, Instant};

use serde_json::Value;
use t3_store::{DynamicTool, Item, ItemBody, Status};

/// The width pages are written for, and what they are measured at first.
pub const COLUMN: f32 = 728.0;
const SHORTEST: f32 = 80.0;
const TALLEST: f32 = 2000.0;
/// Where a page that grows with its frame is stopped.
const TALLEST_FIT: f32 = 20_000.0;

#[derive(Clone, Debug, PartialEq)]
pub struct HtmlPage {
    pub attachment: String,
    pub title: String,
    height: f32,
    /// Width and height as the server measured them, narrowest first.
    heights: Vec<(f32, f32)>,
}

/// The page an item shows, once its tool has finished. None without a web view to show it in.
pub fn html_page(item: &Item) -> Option<HtmlPage> {
    if !t3_web_view::supported() {
        return None;
    }
    let ItemBody::DynamicTool(DynamicTool { output: Some(output), .. }) = &item.body else {
        return None;
    };
    if item.status != Status::Completed || output["isError"] == true {
        return None;
    }
    HtmlPage::read(&output["htmlRender"])
}

impl HtmlPage {
    fn read(value: &Value) -> Option<Self> {
        let attachment = value["attachmentId"].as_str()?;
        let title: String = value["title"].as_str()?.trim().chars().take(200).collect();
        let height = value["height"].as_f64()? as f32;
        if attachment.is_empty() || attachment.len() > 256 {
            return None;
        }
        Some(Self {
            attachment: attachment.to_owned(),
            title: if title.is_empty() { "HTML".to_owned() } else { title },
            height: whole(height),
            heights: measured(&value["heights"]).unwrap_or_default(),
        })
    }

    pub fn file_name(&self) -> String {
        let blank = |c: char| c.is_control() || "\\/:*?\"<>|".contains(c);
        let spaced: String = self.title.chars().map(|c| if blank(c) { ' ' } else { c }).collect();
        let name = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
        let name: String = name.chars().take(120).collect();
        let name = name.trim();
        format!("{}.html", if name.is_empty() { "Page" } else { name })
    }

    /// How tall the page is at `width`. `known` is what it said itself.
    pub fn height_at(&self, width: f32, known: Option<f32>) -> f32 {
        if let Some(known) = known {
            return fit(known);
        }
        let inside = match (self.heights.first(), self.heights.last()) {
            (Some(first), Some(last)) => (first.0..=last.0).contains(&width),
            _ => return self.height,
        };
        if !inside {
            return self.height_beyond(width);
        }
        let away = |sample: &&(f32, f32)| (sample.0 - width).abs();
        let nearest = self.heights.iter().min_by(|a, b| away(a).total_cmp(&away(b)));
        nearest.map_or(self.height, |sample| fit(sample.1))
    }

    fn height_beyond(&self, width: f32) -> f32 {
        let cap = if self.sample(COLUMN) > self.height { self.height } else { TALLEST };
        whole(self.sample(width).min(cap))
    }

    /// The taller of the two samples around a width, since a breakpoint can pick either.
    fn sample(&self, width: f32) -> f32 {
        let Some(above) = self.heights.iter().position(|sample| sample.0 >= width) else {
            return self.heights.last().map_or(self.height, |sample| sample.1);
        };
        let exact = self.heights[above].0 == width;
        let below = if exact { above } else { above.saturating_sub(1) };
        self.heights[below].1.max(self.heights[above].1)
    }
}

fn whole(height: f32) -> f32 {
    height.round().clamp(SHORTEST, TALLEST)
}

fn fit(height: f32) -> f32 {
    height.ceil().clamp(SHORTEST, TALLEST_FIT)
}

/// None unless every sample makes sense.
fn measured(value: &Value) -> Option<Vec<(f32, f32)>> {
    let samples = value.as_array().filter(|samples| (1..=24).contains(&samples.len()))?;
    let read = |sample: &Value| {
        let pair = sample.as_array().filter(|pair| pair.len() == 2)?;
        let width = pair[0].as_u64().filter(|width| (1..=10_000).contains(width))?;
        Some((width as f32, fit(pair[1].as_f64()?.round() as f32)))
    };
    let mut samples = samples.iter().map(read).collect::<Option<Vec<_>>>()?;
    samples.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(samples)
}

/// Follows the heights a page reports. One that sizes itself from its frame can chase the frame
/// for ever and shake the chat, so once its height has turned around four times within a second it
/// is held at the taller of the last two.
#[derive(Default)]
pub struct Follower {
    last: Option<f32>,
    grew: Option<bool>,
    turns: Vec<Instant>,
    held: Option<f32>,
}

impl Follower {
    pub fn follow(&mut self, reported: f32, now: Instant) -> f32 {
        if let Some(held) = self.held {
            return held;
        }
        let height = fit(reported);
        let last = self.last.replace(height).unwrap_or(height);
        if height != last {
            let grows = height > last;
            if self.grew.replace(grows).is_some_and(|grew| grew != grows) {
                self.turns.retain(|at| now.duration_since(*at) < Duration::from_secs(1));
                self.turns.push(now);
                if self.turns.len() >= 4 {
                    self.held = Some(height.max(last));
                }
            }
        }
        self.held.unwrap_or(height)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn page(value: Value) -> Option<HtmlPage> {
        HtmlPage::read(&value)
    }

    #[test]
    fn heights_come_from_the_nearest_sample() {
        let sampled = page(json!({ "attachmentId": "a", "title": " ", "height": 500,
            "heights": [[728, 400], [320, 900], [1000, 300]] }))
        .unwrap();
        assert_eq!(sampled.title, "HTML");
        assert_eq!(sampled.height_at(700.0, None), 400.0);
        assert_eq!(sampled.height_at(330.0, None), 900.0);
        // Outside what was measured, the taller neighbour counts, up to the page's own limit.
        assert_eq!(sampled.height_at(200.0, None), 900.0);
        assert_eq!(sampled.height_at(1400.0, None), 300.0);
        assert_eq!(sampled.height_at(728.0, Some(12.0)), 80.0);
        assert_eq!(sampled.height_at(728.0, Some(90_000.0)), 20_000.0);
        // One bad sample spoils them all.
        let plain = page(json!({ "attachmentId": "a", "title": "Trip", "height": 9000,
            "heights": [[728, 400], [0, 900]] }));
        assert_eq!(plain.unwrap().height_at(728.0, None), 2000.0);
        assert_eq!(page(json!({ "attachmentId": "", "title": "Trip", "height": 9 })), None);
    }

    #[test]
    fn a_page_that_chases_its_frame_is_held() {
        let (mut follower, start) = (Follower::default(), Instant::now());
        let mut at = 0;
        let mut say = |height: f32, step: u64| {
            at += step;
            follower.follow(height, start + Duration::from_millis(at))
        };
        assert_eq!(say(200.0, 0), 200.0);
        // Slow changes, such as a list being opened and closed, are followed for ever.
        for _ in 0..6 {
            assert_eq!(say(300.0, 700), 300.0);
            assert_eq!(say(200.0, 700), 200.0);
        }
        let shaken = [300.0, 200.0, 300.0, 200.0, 300.0].map(|height| say(height, 20));
        assert_eq!(shaken[4], 300.0);
        assert_eq!(say(200.0, 20), 300.0);
        assert_eq!(say(900.0, 5000), 300.0);
    }
}
