//! What the speech routes speak: status, models, options, and the vocabulary sent with audio.
//! Port of `packages/shared/src/speech.ts`.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use t3_prefs::client::ClientSettings;
use t3_prefs::types::SpeechWord;

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Gpu {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SpeechStatus {
    pub supported: bool,
    /// Why speech is not supported.
    pub reason: String,
    /// `missing-model`, `ready` or `transcribing`.
    pub state: String,
    pub model_id: String,
    pub model: String,
    pub size: u64,
    pub supports_streaming: bool,
    pub supports_buffered_streaming: bool,
    pub supports_model_linking: bool,
    pub supports_stream_pcm16: bool,
    pub supports_translation: bool,
    pub languages: Vec<String>,
    pub supports_language_detection: bool,
    /// `auto`, `cpu` or `gpu:<id>`.
    pub acceleration: String,
    pub benchmark_tier: Option<String>,
    pub model_unload_timeout: String,
    pub model_load_state: Option<String>,
    pub gpu_devices: Vec<Gpu>,
}

impl SpeechStatus {
    pub fn missing_model(&self) -> bool {
        self.state == "missing-model"
    }

    pub fn tier(&self) -> &str {
        let cpu = self.acceleration == "cpu"
            || (self.acceleration == "auto" && self.gpu_devices.is_empty());
        self.benchmark_tier.as_deref().unwrap_or(if cpu { "cpu" } else { "accelerated" })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Accuracy {
    pub grade: String,
    pub error_percent: f64,
}

/// Older servers send one number, measured with acceleration.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Seconds {
    Accelerated(Option<f64>),
    Tiers { cpu: Option<f64>, accelerated: Option<f64> },
}

impl Default for Seconds {
    fn default() -> Self {
        Self::Accelerated(None)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Benchmark {
    pub accuracy: HashMap<String, Accuracy>,
    pub seconds_per30s: Seconds,
    pub cpu_seconds_per30s: Option<f64>,
}

impl Benchmark {
    pub fn seconds(&self, tier: &str) -> Option<f64> {
        let (cpu, accelerated) = match self.seconds_per30s {
            Seconds::Accelerated(seconds) => (self.cpu_seconds_per30s, seconds),
            Seconds::Tiers { cpu, accelerated } => (cpu.or(self.cpu_seconds_per30s), accelerated),
        };
        if tier == "cpu" { cpu } else { accelerated }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SpeechModel {
    pub id: String,
    pub name: String,
    pub description: String,
    pub size: u64,
    pub languages: Vec<String>,
    pub benchmark: Option<Benchmark>,
    pub recommended: bool,
    pub supports_streaming: bool,
    pub supports_language_detection: bool,
    pub supports_translation: bool,
    pub active: bool,
    /// `downloadable`, `downloading`, `verifying` or `installed`.
    pub state: String,
    pub downloaded: Option<u64>,
    pub linked_from: Option<String>,
}

impl SpeechModel {
    pub fn installed(&self) -> bool {
        self.state == "installed"
    }

    pub fn working(&self) -> bool {
        matches!(self.state.as_str(), "downloading" | "verifying")
    }

    /// Held at 99: the last byte count can arrive before the file is on disk.
    pub fn percent(&self) -> u64 {
        (self.downloaded.unwrap_or(0) * 100 / self.size.max(1)).min(99)
    }
}

/// Sent ahead of the audio.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    pub speech_language: String,
    pub speech_translate_to_english: bool,
    pub speech_custom_words: Vec<SpeechWord>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub speech_hints: Vec<String>,
    pub speech_remove_filler_words: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speech_correction_word: Option<String>,
    pub speech_silence_filtering: bool,
}

impl Options {
    /// `cue` is the spoken correction word, only used while clean-up is on.
    pub fn new(
        settings: &ClientSettings,
        project_words: &[SpeechWord],
        project_name: &str,
        cue: Option<String>,
    ) -> Self {
        let hints = [cue.as_deref().unwrap_or_default(), project_name];
        let (words, hints) = vocabulary(&settings.speech_custom_words, project_words, &hints);
        Self {
            speech_language: settings.speech_language.clone(),
            speech_translate_to_english: settings.speech_translate_to_english,
            speech_custom_words: words,
            speech_hints: hints,
            speech_remove_filler_words: settings.speech_remove_filler_words,
            speech_correction_word: cue,
            speech_silence_filtering: settings.speech_silence_filtering,
        }
    }
}

fn key(word: &str) -> String {
    word.trim().to_lowercase()
}

/// Project spellings win over personal ones. Hints only steer recognition, so they travel apart
/// from the dictionary.
pub fn vocabulary(
    personal: &[SpeechWord],
    project: &[SpeechWord],
    hints: &[&str],
) -> (Vec<SpeechWord>, Vec<String>) {
    let mut seen = HashSet::new();
    let mut words = Vec::new();
    for word in project.iter().chain(personal) {
        if !seen.insert(key(&word.term)) {
            continue;
        }
        let mut word = word.clone();
        word.aliases.retain(|alias| seen.insert(key(alias)));
        words.push(word);
    }
    words.truncate(100);
    let mut known: HashSet<String> = words
        .iter()
        .flat_map(|word| std::iter::once(&word.term).chain(&word.aliases))
        .map(|word| key(word))
        .collect();
    let hints = hints
        .iter()
        .map(|hint| hint.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|hint| !hint.is_empty() && hint.encode_utf16().count() <= 50)
        .filter(|hint| known.insert(key(hint)))
        .collect();
    (words, hints)
}

const CLOUD_LANGUAGES: &str = "ar bg ca cs da de el en es fa fi fr hi hr hu id it ja ko mk ms nl pl pt ro ru sk sv th tr uk ur vi zh";

/// Languages every cloud service takes as a hint.
pub fn cloud_languages() -> Vec<String> {
    CLOUD_LANGUAGES.split(' ').map(str::to_owned).collect()
}

/// The language a model will really use for the one asked for.
pub fn effective_language<'a>(languages: &'a [String], detects: bool, asked: &'a str) -> &'a str {
    if let [only] = languages {
        return only;
    }
    if asked != "auto" && languages.iter().any(|language| language == asked) {
        return asked;
    }
    if detects {
        return "auto";
    }
    let english = languages.iter().find(|language| *language == "en");
    english.or(languages.first()).map_or("auto", String::as_str)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Recommended,
    Faster,
    Accurate,
}

struct Scored<'a> {
    id: &'a str,
    error: f64,
    worst: f64,
    wait: f64,
    cost: f64,
}

/// Picks by measured accuracy and speed. The numbers are `speechRecommendationPolicy.json`.
pub fn recommend(models: &[SpeechModel], languages: &[&str], tier: &str) -> HashMap<String, Role> {
    let scored: Vec<Scored> =
        models.iter().filter_map(|model| score(model, languages, tier)).collect();
    let useful: Vec<&Scored> = scored.iter().filter(|model| model.worst < 20.0).collect();
    let any_useful = !useful.is_empty();
    let pool = if any_useful { useful } else { scored.iter().collect() };
    let lowest = |keep: &dyn Fn(&Scored) -> bool, by: &dyn Fn(&Scored) -> f64| {
        let kept = pool.iter().copied().filter(|model| keep(model));
        kept.min_by(|a, b| by(a).total_cmp(&by(b)))
    };
    let quickest = |model: &Scored| model.wait + model.error / 1000.0;
    let best = if any_useful {
        lowest(&|model| model.wait <= 5.0, &|model| model.cost)
            .or_else(|| lowest(&|model| model.wait <= 10.0, &|model| model.cost))
            .or_else(|| lowest(&|_| true, &quickest))
    } else {
        lowest(&|_| true, &|model| model.worst + model.error / 1000.0)
    };
    let Some(best) = best else {
        return HashMap::new();
    };
    let mut roles = HashMap::from([(best.id.to_owned(), Role::Recommended)]);
    if any_useful {
        let faster =
            lowest(&|model| model.wait < best.wait && model.wait <= 4.0, &|model| model.error)
                .or_else(|| lowest(&|model| model.wait < best.wait, &quickest));
        let accurate =
            lowest(&|model| model.error < best.error && model.wait <= 10.0, &|model| model.error);
        for (model, role) in [(faster, Role::Faster), (accurate, Role::Accurate)] {
            if let Some(model) = model {
                roles.entry(model.id.to_owned()).or_insert(role);
            }
        }
    }
    roles
}

fn score<'a>(model: &'a SpeechModel, languages: &[&str], tier: &str) -> Option<Scored<'a>> {
    let benchmark = model.benchmark.as_ref()?;
    let wait = benchmark.seconds(tier).filter(|wait| wait.is_finite() && *wait >= 0.0)?;
    let errors: Option<Vec<f64>> = languages
        .iter()
        .map(|language| {
            let speaks = model.languages.iter().any(|known| known == language);
            let error = benchmark.accuracy.get(*language)?.error_percent;
            (speaks && error.is_finite() && error >= 0.0).then_some(error)
        })
        .collect();
    let errors = errors.filter(|errors| !errors.is_empty())?;
    let mean = errors.iter().map(|error| error.ln()).sum::<f64>() / errors.len() as f64;
    let error = mean.exp();
    let worst = errors.iter().copied().fold(0.0, f64::max);
    // A model three times as fast may make a fifth more errors.
    let blended = 0.5 * error + 0.5 * worst;
    let accuracy = if model.supports_streaming { blended * 0.95 } else { blended };
    let speed_weight = 1.25_f64.ln() / 3.0_f64.ln();
    let cost = (accuracy + 3.0).ln() + speed_weight * wait.max(1.5).ln();
    Some(Scored { id: &model.id, error, worst, wait, cost })
}

pub struct SetupChoice {
    pub model: SpeechModel,
    pub language: Option<String>,
    pub recommended: bool,
}

/// The model first-run setup offers: the selected one, else the measured pick, else any that
/// would really transcribe the person's language.
pub fn setup_model(
    models: &[SpeechModel],
    selected: &str,
    asked: &str,
    preferred: &[String],
    tier: &str,
) -> Option<SetupChoice> {
    if asked == "auto" && preferred.is_empty() {
        let model = models.iter().find(|model| model.id == selected)?.clone();
        return Some(SetupChoice { model, language: None, recommended: false });
    }
    let asked_only = [asked.to_owned()];
    let languages = if asked == "auto" { preferred } else { &asked_only };
    languages.iter().find_map(|language| {
        let capable: Vec<SpeechModel> = models
            .iter()
            .filter(|model| {
                let detects = model.supports_language_detection;
                let effective = effective_language(&model.languages, detects, asked);
                effective == language || (effective == "auto" && model.languages.contains(language))
            })
            .cloned()
            .collect();
        let roles = recommend(&capable, &[language], tier);
        let is_pick = |model: &SpeechModel| roles.get(&model.id) == Some(&Role::Recommended);
        let model = capable
            .iter()
            .find(|model| model.id == selected)
            .or_else(|| capable.iter().find(|model| is_pick(model)))
            .or(capable.first())?;
        let recommended = is_pick(model);
        Some(SetupChoice { model: model.clone(), language: Some(language.clone()), recommended })
    })
}

pub fn pcm16(samples: &[f32]) -> Vec<u8> {
    let convert = |sample: &f32| {
        let sample = sample.clamp(-1.0, 1.0);
        let scale = if sample < 0.0 { 32_768.0 } else { 32_767.0 };
        ((sample * scale).round() as i16).to_le_bytes()
    };
    samples.iter().flat_map(convert).collect()
}

/// A 16 kHz mono recording as a WAV file.
pub fn wav(samples: &[f32]) -> Vec<u8> {
    let pcm = pcm16(samples);
    let mut file = Vec::with_capacity(44 + pcm.len());
    file.extend(b"RIFF");
    file.extend((36 + pcm.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    file.extend(1_u16.to_le_bytes());
    file.extend(1_u16.to_le_bytes());
    file.extend(16_000_u32.to_le_bytes());
    file.extend(32_000_u32.to_le_bytes());
    file.extend(2_u16.to_le_bytes());
    file.extend(16_u16.to_le_bytes());
    file.extend(b"data");
    file.extend((pcm.len() as u32).to_le_bytes());
    file.extend(pcm);
    file
}

/// Options, then samples. The top bit of the length marks 16-bit samples, which newer servers
/// take at half the size.
pub fn upload(samples: &[f32], options: &Options, half: bool) -> Vec<u8> {
    let options = serde_json::to_vec(options).unwrap_or_default();
    let flag = if half { 0x8000_0000 } else { 0 };
    let mut body = (options.len() as u32 | flag).to_le_bytes().to_vec();
    body.extend(options);
    if half {
        body.extend(pcm16(samples));
    } else {
        body.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(term: &str, aliases: &[&str]) -> SpeechWord {
        SpeechWord {
            term: term.into(),
            aliases: aliases.iter().map(|alias| (*alias).into()).collect(),
        }
    }

    fn model(id: &str, error: f64, seconds: f64) -> SpeechModel {
        let accuracy = HashMap::from([(
            "en".to_owned(),
            Accuracy { grade: "A".into(), error_percent: error },
        )]);
        SpeechModel {
            id: id.into(),
            languages: vec!["en".into(), "de".into()],
            supports_language_detection: true,
            benchmark: Some(Benchmark {
                accuracy,
                seconds_per30s: Seconds::Accelerated(Some(seconds)),
                cpu_seconds_per30s: None,
            }),
            ..SpeechModel::default()
        }
    }

    #[test]
    fn project_words_win_and_hints_never_repeat_them() {
        let personal = [word("t3 code", &["tee three"]), word("Rune", &["ruin"])];
        let project = [word("T3 Code", &["Ruin"])];
        let (words, hints) =
            vocabulary(&personal, &project, &["scratch  that", "rune", "", "Scratch that"]);
        assert_eq!(words, [word("T3 Code", &["Ruin"]), word("Rune", &[])]);
        assert_eq!(hints, ["scratch that"]);
    }

    #[test]
    fn recommends_a_balance_and_names_the_extremes() {
        let models = [model("tiny", 14.0, 0.5), model("mid", 6.0, 2.0), model("big", 4.5, 9.0)];
        let roles = recommend(&models, &["en"], "accelerated");
        assert_eq!(roles["mid"], Role::Recommended);
        assert_eq!(roles["tiny"], Role::Faster);
        assert_eq!(roles["big"], Role::Accurate);
        assert!(recommend(&models, &["en"], "cpu").is_empty());
        assert!(recommend(&models, &["de"], "accelerated").is_empty());
    }

    #[test]
    fn setup_prefers_the_selected_model_then_the_measured_one() {
        let models = [model("tiny", 14.0, 0.5), model("mid", 6.0, 2.0)];
        let english = ["en".to_owned()];
        let pick = |selected| setup_model(&models, selected, "auto", &english, "accelerated");
        assert_eq!(pick("tiny").unwrap().model.id, "tiny");
        assert!(!pick("tiny").unwrap().recommended);
        assert_eq!(pick("gone").unwrap().model.id, "mid");
        assert!(pick("gone").unwrap().recommended);
        assert!(setup_model(&models, "gone", "ja", &english, "accelerated").is_none());
    }

    #[test]
    fn frames_audio_the_way_the_server_splits_it() {
        let options = Options { speech_language: "en".into(), ..Options::default() };
        let half = upload(&[0.0, 1.0, -1.0], &options, true);
        let header = u32::from_le_bytes(half[..4].try_into().unwrap());
        assert_eq!(header >> 31, 1);
        let length = (header & 0x7fff_ffff) as usize;
        let sent: serde_json::Value = serde_json::from_slice(&half[4..4 + length]).unwrap();
        assert_eq!(sent["speechLanguage"], "en");
        assert!(sent.get("speechHints").is_none());
        assert_eq!(half[4 + length..], [0, 0, 0xff, 0x7f, 0, 0x80]);
        assert_eq!(upload(&[0.0; 3], &options, false).len(), 4 + length + 12);
        assert_eq!(wav(&[0.0; 10]).len(), 64);
    }

    #[test]
    fn reads_both_shapes_of_measured_speed() {
        let one: Benchmark =
            serde_json::from_str(r#"{"secondsPer30s": 2.5, "cpuSecondsPer30s": 9}"#).unwrap();
        assert_eq!((one.seconds("cpu"), one.seconds("accelerated")), (Some(9.0), Some(2.5)));
        let two: Benchmark =
            serde_json::from_str(r#"{"secondsPer30s": {"cpu": 4, "accelerated": null}}"#).unwrap();
        assert_eq!((two.seconds("cpu"), two.seconds("accelerated")), (Some(4.0), None));
    }
}
