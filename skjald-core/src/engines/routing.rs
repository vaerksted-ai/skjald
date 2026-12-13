//! Which speech engine reads which language.
//!
//! The app has up to three speech engines: Whisper (every language), hviske (Danish only; syv.ai's weights, licence
//! gated to the design partners) and Parakeet (opt-in, always auto-detects). Until this module the person chose ONE of
//! them for everything, and hviske forced every meeting to Danish. Now the meeting's language picks the engine.
//!
//! * [`route`] is the whole rule, pure and exhaustively tested.
//! * [`Router`] puts it in front of the engines that are registered: it is the one [`Transcriber`] the recording
//!   engine holds, decides per utterance (so a language change part-way swaps the engine for the *next* utterance and
//!   an utterance is never split or read twice), loads lazily and, on a small phone, frees the engine that went idle.
//! * [`RoutedImport`] is the same for audio import; the batch jobs ("transcribe again", "transcribe the rest") use
//!   [`route`] with [`SegmentEngine`].
//!
//! # The rule
//!
//! 1. Parakeet chosen (Settings) and its model on the device: Parakeet reads everything, language ignored. This is a
//!    global opt-in and overrides the rest. Chosen but missing: carry on below, with a note.
//! 2. The language is the one asked for (the meeting's menu); with *auto* it is the language Whisper has detected so far
//!    in this take (none at first). Callers with no menu (import, re-transcription) pass the language stored for the
//!    meeting, else the Settings spoken language, as the requested language.
//! 3. Danish, "Use hviske for Danish" on, hviske on the device and loadable: hviske.
//! 4. Anything else: Whisper, handed the explicit language or auto-detect. When hviske was the preferred engine and is
//!    missing the route says so ([`RouteNote::HviskeUnavailable`]); with only Whisper installed there is never a note and
//!    the app behaves as it did before this module existed.
//! 5. No Whisper but hviske: hviske keeps reading (it is all there is), with a note when the language is not Danish.
//!
//! In auto-detect Whisper reads the first utterances; the moment it reports Danish, the later ones go to hviske. hviske
//! reports Danish whatever it hears, so a take that starts Danish under auto stays on hviske; the menu is the way back.

use crate::importing::{ImportEngine, ProgressFn, TranscribeOutput, TranscribeRequest};
use crate::recording::save::SpeechRecord;
use crate::recording::transcribe::{TranscribedLine, Transcriber};
use std::sync::{Arc, Mutex, RwLock};

pub const WHISPER: &str = "localWhisper";
pub const HVISKE: &str = "hviske";
pub const PARAKEET: &str = "parakeet";

/// The key in the settings table for "Use hviske for Danish". Absent means on: the person installed it to use it.
pub const HVISKE_FOR_DANISH_KEY: &str = "hviske_for_danish";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Engine {
    Whisper,
    Hviske,
    Parakeet,
}

impl Engine {
    /// The provider key stored in `transcript_settings` and `meetings.transcription_engines`.
    pub fn provider(self) -> &'static str {
        match self {
            Engine::Whisper => WHISPER,
            Engine::Hviske => HVISKE,
            Engine::Parakeet => PARAKEET,
        }
    }

    /// How the person sees it ("Whisper", "hviske", "Parakeet").
    pub fn label(self) -> &'static str {
        match self {
            Engine::Whisper => "Whisper",
            Engine::Hviske => "hviske",
            Engine::Parakeet => "Parakeet",
        }
    }

    pub fn from_provider(provider: &str) -> Option<Engine> {
        match provider {
            WHISPER | "whisper" => Some(Engine::Whisper),
            HVISKE => Some(Engine::Hviske),
            PARAKEET => Some(Engine::Parakeet),
            _ => None,
        }
    }
}

/// Which engines can read right now: registered, and for the ONNX ones their files are on the device.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Available {
    pub whisper: bool,
    pub hviske: bool,
    pub parakeet: bool,
}

impl Available {
    pub fn has(&self, engine: Engine) -> bool {
        match engine {
            Engine::Whisper => self.whisper,
            Engine::Hviske => self.hviske,
            Engine::Parakeet => self.parakeet,
        }
    }
}

/// What the person asked for in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preferences {
    /// Parakeet is the chosen engine for everything.
    pub parakeet_chosen: bool,
    /// "Use hviske for Danish".
    pub hviske_for_danish: bool,
    /// The person has used hviske (it was the chosen engine, or it is switched on): a missing model is then worth a note.
    pub hviske_expected: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Preferences { parakeet_chosen: false, hviske_for_danish: true, hviske_expected: false }
    }
}

/// Why the engine is not the one that was wanted. The wording is the app's own (a sentence for a status line).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteNote {
    /// Danish should be read by hviske, which is not on this device (or would not load): Whisper reads it.
    HviskeUnavailable,
    /// Parakeet is chosen, but its model is not on this device: the language decides.
    ParakeetUnavailable,
    /// Whisper has no model on this device; hviske reads, and it reads Danish only.
    WhisperUnavailable,
    /// Nothing can read: no speech model on this device.
    NoEngine,
}

impl RouteNote {
    pub fn text(self) -> &'static str {
        match self {
            RouteNote::HviskeUnavailable => "hviske is not available, so Whisper reads Danish.",
            RouteNote::ParakeetUnavailable => "Parakeet is not on this device, so the meeting language picks the engine.",
            RouteNote::WhisperUnavailable => "There is no Whisper model on this device, so hviske reads everything as Danish.",
            RouteNote::NoEngine => "There is no speech model on this device.",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub engine: Engine,
    /// What the engine is handed: the language, or `None` for auto-detect. Parakeet and hviske ignore it.
    pub language: Option<String>,
    pub note: Option<RouteNote>,
}

pub struct RouteInput<'a> {
    /// The language asked for ("da", "en", "da-DK", "auto", ""): the meeting's menu, or the stored/Settings one.
    pub requested: Option<&'a str>,
    /// What Whisper has detected so far in this take; only used when `requested` is auto.
    pub detected: Option<&'a str>,
    pub available: Available,
    pub prefs: Preferences,
}

/// "da-DK" and "DA" are "da"; "auto", "" and whitespace are no language.
pub fn normalize_language(language: Option<&str>) -> Option<String> {
    let code = language?.trim().to_ascii_lowercase();
    let code = code.split(['-', '_']).next().unwrap_or("").to_string();
    (!code.is_empty() && code != "auto").then_some(code)
}

pub fn route(input: &RouteInput<'_>) -> Route {
    let RouteInput { requested, detected, available, prefs } = input;
    let explicit = normalize_language(*requested);
    let mut note = None;

    // 1. Parakeet is a global opt-in.
    if prefs.parakeet_chosen {
        if available.parakeet {
            return Route { engine: Engine::Parakeet, language: None, note: None };
        }
        note = Some(RouteNote::ParakeetUnavailable);
    }

    // 2. The language that decides: the one asked for, else what Whisper has heard.
    let deciding = explicit.clone().or_else(|| normalize_language(*detected));
    let danish = deciding.as_deref() == Some("da");

    // 3. Danish goes to hviske.
    if danish && prefs.hviske_for_danish {
        if available.hviske {
            return Route { engine: Engine::Hviske, language: Some("da".to_string()), note: None };
        }
        if prefs.hviske_expected {
            note = Some(RouteNote::HviskeUnavailable);
        }
    }

    // 4. Everything else is Whisper's.
    if available.whisper {
        return Route { engine: Engine::Whisper, language: explicit, note };
    }

    // 5. No Whisper model: hviske is all there is.
    if available.hviske {
        let note = if danish || deciding.is_none() { None } else { Some(RouteNote::WhisperUnavailable) };
        return Route { engine: Engine::Hviske, language: Some("da".to_string()), note };
    }
    if available.parakeet {
        return Route { engine: Engine::Parakeet, language: None, note: None };
    }
    Route { engine: Engine::Whisper, language: explicit, note: Some(RouteNote::NoEngine) }
}

/// The small label on the recording screen: the language and who reads it ("DA · hviske", "AUTO · Whisper").
/// Parakeet always auto-detects, so it says AUTO whatever was asked.
pub fn route_label(requested: Option<&str>, detected: Option<&str>, route: &Route) -> String {
    let language = match route.engine {
        Engine::Parakeet => None,
        Engine::Hviske => Some("da".to_string()),
        Engine::Whisper => normalize_language(requested).or_else(|| normalize_language(detected)),
    };
    let code = language.map(|l| l.to_ascii_uppercase()).unwrap_or_else(|| "AUTO".to_string());
    format!("{code} · {}", route.engine.label())
}

// ---------------------------------------------------------------------------------------------------------------------
// Memory
// ---------------------------------------------------------------------------------------------------------------------

/// The least RAM (MiB as the device reports it) at which Whisper and hviske may both stay in memory. hviske is about
/// 740 MB on disk and loads to well over a gigabyte with its runtime; Whisper's recommended model is 547 MB plus its
/// encoder; an iPhone is killed at about 2 GB of footprint, and the on-device outcome model needs room too. Derived from
/// `onboarding::config` (a "6 GB" phone reports ~5.6 GiB, an 8 GB one ~7.5 GiB), not measured: only the 8 GB class keeps
/// both. Anything smaller, or unknown, keeps one resident and swaps.
pub const KEEP_BOTH_SPEECH_ENGINES_MIN_RAM_MIB: u64 = 7 * 1024;

pub fn keeps_both_resident(ram_mib: Option<u64>) -> bool {
    ram_mib.is_some_and(|r| r >= KEEP_BOTH_SPEECH_ENGINES_MIN_RAM_MIB)
}

/// After `now_reading` read an utterance: the engines to free. Empty where RAM allows both.
pub fn engines_to_free(ram_mib: Option<u64>, now_reading: Engine, loaded: &[Engine]) -> Vec<Engine> {
    if keeps_both_resident(ram_mib) {
        return Vec::new();
    }
    loaded.iter().copied().filter(|e| *e != now_reading).collect()
}

// ---------------------------------------------------------------------------------------------------------------------
// The engines behind the router
// ---------------------------------------------------------------------------------------------------------------------

/// One registered engine, as the router sees it.
pub trait SpeechEngine: Send + Sync {
    fn transcribe(&self, samples: &[f32], language: Option<&str>) -> Result<Vec<TranscribedLine>, String>;
    /// Frees the model's memory; it loads again on the next use. True when something was freed.
    fn unload(&self) -> bool;
    fn is_loaded(&self) -> bool;
    /// Loads the model now (blocking).
    fn load(&self) -> Result<(), String>;
}

#[derive(Default)]
struct Slots {
    whisper: Option<Arc<dyn SpeechEngine>>,
    hviske: Option<Arc<dyn SpeechEngine>>,
    parakeet: Option<Arc<dyn SpeechEngine>>,
    /// The same three, as the importer's engine (a file, not a live utterance).
    importers: [Option<Arc<dyn ImportEngine>>; 3],
    prefs: Preferences,
    ram_mib: Option<u64>,
    /// Settings > Language > Spoken in ("auto", "da", ...): what a job with no menu reads in when nothing else says.
    spoken: Option<String>,
}

fn index(engine: Engine) -> usize {
    match engine {
        Engine::Whisper => 0,
        Engine::Hviske => 1,
        Engine::Parakeet => 2,
    }
}

impl Slots {
    fn get(&self, engine: Engine) -> Option<&Arc<dyn SpeechEngine>> {
        match engine {
            Engine::Whisper => self.whisper.as_ref(),
            Engine::Hviske => self.hviske.as_ref(),
            Engine::Parakeet => self.parakeet.as_ref(),
        }
    }

    fn available(&self) -> Available {
        Available { whisper: self.whisper.is_some(), hviske: self.hviske.is_some(), parakeet: self.parakeet.is_some() }
    }
}

#[derive(Default)]
struct Take {
    /// The language Whisper last reported in auto-detect.
    detected: Option<String>,
    /// The engine that read the previous utterance.
    last: Option<Engine>,
    /// An engine that failed this take and is not asked again.
    failed: Vec<Engine>,
    note: Option<RouteNote>,
    /// Why an engine was given up on this take; it stays the note while the fallback reads.
    failure_note: Option<RouteNote>,
    /// Every time the engine changed: `(utterance index, engine)`, for the record and the tests.
    switches: Vec<(usize, Engine)>,
    utterances: usize,
}

/// The one [`Transcriber`] the recording engine holds, which hands each utterance to the engine the rule picks.
#[derive(Default)]
pub struct Router {
    slots: RwLock<Slots>,
    take: Mutex<Take>,
    /// The meeting's language as the recording engine last passed it (`None`: auto), so a preview can follow the menu.
    language: Mutex<Option<String>>,
}

impl Router {
    pub fn new() -> Arc<Router> {
        Arc::new(Router::default())
    }

    pub fn set_engine(&self, which: Engine, engine: Option<Arc<dyn SpeechEngine>>) {
        let mut slots = self.slots.write().unwrap_or_else(|e| e.into_inner());
        match which {
            Engine::Whisper => slots.whisper = engine,
            Engine::Hviske => slots.hviske = engine,
            Engine::Parakeet => slots.parakeet = engine,
        }
    }

    pub fn set_importer(&self, which: Engine, importer: Option<Arc<dyn ImportEngine>>) {
        self.slots.write().unwrap_or_else(|e| e.into_inner()).importers[index(which)] = importer;
    }

    pub fn set_spoken_language(&self, spoken: Option<String>) {
        self.slots.write().unwrap_or_else(|e| e.into_inner()).spoken = spoken;
    }

    pub fn spoken_language(&self) -> Option<String> {
        self.slots.read().unwrap_or_else(|e| e.into_inner()).spoken.clone()
    }

    pub fn engine(&self, which: Engine) -> Option<Arc<dyn SpeechEngine>> {
        self.slots.read().unwrap_or_else(|e| e.into_inner()).get(which).cloned()
    }

    pub fn set_preferences(&self, prefs: Preferences) {
        self.slots.write().unwrap_or_else(|e| e.into_inner()).prefs = prefs;
    }

    pub fn preferences(&self) -> Preferences {
        self.slots.read().unwrap_or_else(|e| e.into_inner()).prefs
    }

    pub fn set_device_ram_mib(&self, ram_mib: Option<u64>) {
        self.slots.write().unwrap_or_else(|e| e.into_inner()).ram_mib = ram_mib;
    }

    pub fn available(&self) -> Available {
        self.slots.read().unwrap_or_else(|e| e.into_inner()).available()
    }

    /// What would read a meeting in `requested` now (the take's detection included).
    pub fn preview(&self, requested: Option<&str>) -> Route {
        let (available, prefs, detected) = {
            let slots = self.slots.read().unwrap_or_else(|e| e.into_inner());
            let take = self.take.lock().unwrap_or_else(|e| e.into_inner());
            let mut available = slots.available();
            for failed in &take.failed {
                match failed {
                    Engine::Whisper => available.whisper = false,
                    Engine::Hviske => available.hviske = false,
                    Engine::Parakeet => available.parakeet = false,
                }
            }
            (available, slots.prefs, take.detected.clone())
        };
        route(&RouteInput { requested, detected: detected.as_deref(), available, prefs })
    }

    /// The engines that read this take so far, in order of first use.
    pub fn engines_used(&self) -> Vec<Engine> {
        let take = self.take.lock().unwrap_or_else(|e| e.into_inner());
        let mut out: Vec<Engine> = Vec::new();
        for (_, e) in &take.switches {
            if !out.contains(e) {
                out.push(*e);
            }
        }
        out
    }

    /// The reason the last utterance was not read by the preferred engine, if there was one.
    pub fn note(&self) -> Option<RouteNote> {
        self.take.lock().unwrap_or_else(|e| e.into_inner()).note
    }

    /// Loads the engine that will read `requested` now, and frees the idle one where RAM is tight. Blocking.
    /// Returns the route, so the caller can show it.
    pub fn prepare(&self, requested: Option<&str>) -> Route {
        let route = self.preview(requested);
        if let Some(engine) = self.engine(route.engine) {
            if let Err(e) = engine.load() {
                crate::diag::note("engine", &format!("{} could not be loaded ahead of the take: {e}", route.engine.label()));
            }
        }
        self.free_idle(route.engine);
        route
    }

    fn free_idle(&self, reading: Engine) {
        let (slots_loaded, ram): (Vec<Engine>, Option<u64>) = {
            let slots = self.slots.read().unwrap_or_else(|e| e.into_inner());
            let loaded = [Engine::Whisper, Engine::Hviske, Engine::Parakeet]
                .into_iter()
                .filter(|e| slots.get(*e).is_some_and(|s| s.is_loaded()))
                .collect();
            (loaded, slots.ram_mib)
        };
        for idle in engines_to_free(ram, reading, &slots_loaded) {
            if let Some(engine) = self.engine(idle) {
                if engine.unload() {
                    crate::diag::note("engine", &format!("{} freed: {} is reading now", idle.label(), reading.label()));
                }
            }
        }
    }
}

impl Transcriber for Router {
    fn begin_take(&self) {
        *self.take.lock().unwrap_or_else(|e| e.into_inner()) = Take::default();
    }

    fn merges_queued_speech(&self) -> bool {
        // Only Whisper pays for a whole window per call: the engine the next utterance would go to decides.
        let language = self.language.lock().unwrap_or_else(|e| e.into_inner()).clone();
        self.preview(language.as_deref()).engine == Engine::Whisper
    }

    fn transcribe(&self, samples: &[f32], language: Option<&str>) -> Result<Vec<TranscribedLine>, String> {
        *self.language.lock().unwrap_or_else(|e| e.into_inner()) = normalize_language(language);
        loop {
            let route = self.preview(language);
            let Some(engine) = self.engine(route.engine) else {
                let note = route.note.unwrap_or(RouteNote::NoEngine);
                self.take.lock().unwrap_or_else(|e| e.into_inner()).note = Some(note);
                return Err(note.text().to_string());
            };
            // A change of engine happens here, between two utterances: this one is read whole by exactly one engine.
            let changed = {
                let mut take = self.take.lock().unwrap_or_else(|e| e.into_inner());
                take.note = route.note.or(take.failure_note);
                let changed = take.last != Some(route.engine);
                if changed {
                    take.last = Some(route.engine);
                    let index = take.utterances;
                    take.switches.push((index, route.engine));
                }
                changed
            };
            if changed {
                self.free_idle(route.engine);
            }
            match engine.transcribe(samples, route.language.as_deref()) {
                Ok(mut lines) => {
                    let mut take = self.take.lock().unwrap_or_else(|e| e.into_inner());
                    take.utterances += 1;
                    for line in &mut lines {
                        line.engine = Some(route.engine.provider().to_string());
                    }
                    // Whisper in auto-detect is the detector; hviske and Parakeet say what they were told.
                    if route.engine == Engine::Whisper && route.language.is_none() {
                        if let Some(code) = lines.iter().find_map(|l| normalize_language(l.language.as_deref())) {
                            take.detected = Some(code);
                        }
                    }
                    return Ok(lines);
                }
                Err(e) => {
                    // The engine could not read (an ONNX model that would not load). Another one may: try this same
                    // utterance there, so nothing is dropped, and do not ask the failed one again this take.
                    // But only when another one exists. With nothing to fall back on, giving up on the engine would
                    // end transcription for the whole meeting after one transient failure (a Whisper decode error
                    // under memory pressure silenced a 57 minute take): this utterance is lost, the next is tried.
                    // Never hold the take's lock while asking for the slots: `preview` takes them in the other order.
                    let (failed, remaining) = {
                        let mut failed = {
                            let take = self.take.lock().unwrap_or_else(|e| e.into_inner());
                            if take.failed.contains(&route.engine) {
                                return Err(e);
                            }
                            take.failed.clone()
                        };
                        failed.push(route.engine);
                        let slots = self.slots.read().unwrap_or_else(|e| e.into_inner());
                        let mut a = slots.available();
                        for f in &failed {
                            match f {
                                Engine::Whisper => a.whisper = false,
                                Engine::Hviske => a.hviske = false,
                                Engine::Parakeet => a.parakeet = false,
                            }
                        }
                        (failed, a)
                    };
                    crate::diag::note("engine", &format!("{} failed ({e}); trying the next engine", route.engine.label()));
                    if remaining == Available::default() {
                        return Err(e);
                    }
                    self.take.lock().unwrap_or_else(|e| e.into_inner()).failed = failed;
                    let mut take = self.take.lock().unwrap_or_else(|e| e.into_inner());
                    take.failure_note = Some(match route.engine {
                        Engine::Hviske => RouteNote::HviskeUnavailable,
                        Engine::Parakeet => RouteNote::ParakeetUnavailable,
                        Engine::Whisper => RouteNote::WhisperUnavailable,
                    });
                    take.note = take.failure_note;
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Batch: import, "transcribe again", "transcribe the rest"
// ---------------------------------------------------------------------------------------------------------------------

/// What the person is read in, for the jobs with no menu: the language asked for, else the one stored on the meeting
/// (when exactly one was used), else the Settings spoken language.
pub fn batch_language(requested: Option<&str>, stored: Option<&str>, spoken: Option<&str>) -> Option<String> {
    if let Some(l) = normalize_language(requested) {
        return Some(l);
    }
    if let Some(stored) = stored {
        let codes: Vec<String> = stored.split(',').filter_map(|c| normalize_language(Some(c))).collect();
        if codes.len() == 1 {
            return codes.into_iter().next();
        }
        if codes.len() > 1 {
            // Several languages were heard: auto-detect again rather than force one.
            return None;
        }
    }
    normalize_language(spoken)
}

/// One cut of speech, for the engines that read segments one at a time.
#[derive(Debug, Clone)]
pub struct Segment {
    pub samples: Vec<f32>,
    pub start_ms: f64,
    pub end_ms: f64,
}

#[derive(Debug, Clone)]
pub struct SegmentLine {
    pub text: String,
    pub start_ms: f64,
    pub end_ms: f64,
    pub confidence: Option<f32>,
    pub uncertain_word: Option<String>,
    pub uncertain_start: Option<u32>,
    pub uncertain_end: Option<u32>,
}

/// An engine that can read a file's segments for a batch job (hviske; Whisper has its own, richer path).
pub trait SegmentEngine: Send + Sync {
    fn read_segments(
        &self,
        segments: &[Segment],
        language: Option<&str>,
        progress: &mut dyn FnMut(usize, usize, f64) -> bool,
    ) -> Result<Vec<SegmentLine>, String>;
    fn unload(&self) -> bool;
}

/// What a batch job needs to pick its engine and say afterwards which one read.
#[derive(Clone)]
pub struct BatchRouting {
    pub router: Arc<Router>,
    pub hviske: Option<Arc<dyn SegmentEngine>>,
}

impl BatchRouting {
    /// The engine for a job with no menu: `requested`, else the language stored on the meeting, else Settings.
    pub fn decide_for(&self, requested: Option<&str>, stored: Option<&str>) -> Route {
        let language = batch_language(requested, stored, self.router.spoken_language().as_deref());
        self.decide(language.as_deref())
    }

    pub fn decide(&self, language: Option<&str>) -> Route {
        // A batch has no take: detection does not carry over from a live one.
        let (available, prefs) = {
            let slots = self.router.slots.read().unwrap_or_else(|e| e.into_inner());
            let mut available = slots.available();
            available.hviske = available.hviske && self.hviske.is_some();
            (available, slots.prefs)
        };
        route(&RouteInput { requested: language, detected: None, available, prefs })
    }
}

/// Audio import through the router: the file's language (as asked, else Settings' spoken one) picks the engine, and
/// the engine that read it is what [`ImportEngine::speech_record`] reports for the meeting.
pub struct RoutedImport {
    router: Arc<Router>,
    last: Mutex<(Option<Engine>, SpeechRecord)>,
}

impl RoutedImport {
    pub fn new(router: Arc<Router>) -> Arc<RoutedImport> {
        Arc::new(RoutedImport { router, last: Mutex::new((None, SpeechRecord::default())) })
    }

    fn importer(&self, engine: Engine) -> Option<Arc<dyn ImportEngine>> {
        self.router.slots.read().unwrap_or_else(|e| e.into_inner()).importers[index(engine)].clone()
    }

    fn decide(&self, language: Option<&str>) -> Route {
        let (prefs, spoken) = {
            let slots = self.router.slots.read().unwrap_or_else(|e| e.into_inner());
            (slots.prefs, slots.spoken.clone())
        };
        // A file is read by an importer, so that is what has to be there (the live slots are the same engines, but a
        // build may register one without the other).
        let available = Available {
            whisper: self.importer(Engine::Whisper).is_some(),
            hviske: self.importer(Engine::Hviske).is_some(),
            parakeet: self.importer(Engine::Parakeet).is_some(),
        };
        let language = batch_language(language, None, spoken.as_deref());
        route(&RouteInput { requested: language.as_deref(), detected: None, available, prefs })
    }
}

impl ImportEngine for RoutedImport {
    fn transcribe(&self, audio: &std::path::Path, request: &TranscribeRequest, progress: ProgressFn<'_>) -> anyhow::Result<TranscribeOutput> {
        let route = self.decide(request.language.as_deref());
        let importer = self.importer(route.engine).ok_or_else(|| anyhow::anyhow!(route.note.unwrap_or(RouteNote::NoEngine).text()))?;
        // Whisper is handed exactly what the caller asked for, as before routing existed (Settings' spoken language
        // only decides *which* engine reads, it does not newly pin Whisper's language); hviske is told Danish.
        let language = if route.engine == Engine::Whisper { normalize_language(request.language.as_deref()) } else { route.language.clone() };
        let routed = TranscribeRequest {
            language: language.clone(),
            model: request.model.clone(),
            provider: request.provider.clone(),
        };
        let output = importer.transcribe(audio, &routed, progress)?;
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = (
            Some(route.engine),
            SpeechRecord { engines: vec![route.engine.provider().to_string()], language },
        );
        Ok(output)
    }

    fn speech_record(&self) -> SpeechRecord {
        self.last.lock().unwrap_or_else(|e| e.into_inner()).1.clone()
    }

    fn after_saved<'a>(&'a self, meeting_id: &'a str) -> crate::importing::BoxFuture<'a, ()> {
        let engine = self.last.lock().unwrap_or_else(|e| e.into_inner()).0;
        match engine.and_then(|e| self.importer(e)) {
            Some(importer) => Box::pin(async move { importer.after_saved(meeting_id).await }),
            None => Box::pin(async {}),
        }
    }

    fn after_batch<'a>(&'a self, request: &'a TranscribeRequest) -> crate::importing::BoxFuture<'a, ()> {
        let importers: Vec<Arc<dyn ImportEngine>> = [Engine::Whisper, Engine::Hviske, Engine::Parakeet].into_iter().filter_map(|e| self.importer(e)).collect();
        Box::pin(async move {
            for importer in importers {
                importer.after_batch(request).await;
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    const LANGS: [Option<&str>; 8] = [None, Some("auto"), Some("da"), Some("da-DK"), Some("DA"), Some("en"), Some("de"), Some("sv")];
    const DETECTED: [Option<&str>; 3] = [None, Some("da"), Some("en")];

    fn all_available() -> Vec<Available> {
        (0..8).map(|b| Available { whisper: b & 1 != 0, hviske: b & 2 != 0, parakeet: b & 4 != 0 }).collect()
    }

    fn all_prefs() -> Vec<Preferences> {
        (0..8)
            .map(|b| Preferences { parakeet_chosen: b & 1 != 0, hviske_for_danish: b & 2 != 0, hviske_expected: b & 4 != 0 })
            .collect()
    }

    fn r(requested: Option<&str>, detected: Option<&str>, available: Available, prefs: Preferences) -> Route {
        route(&RouteInput { requested, detected, available, prefs })
    }

    #[test]
    fn languages_are_normalised() {
        assert_eq!(normalize_language(Some("da-DK")).as_deref(), Some("da"));
        assert_eq!(normalize_language(Some(" DA ")).as_deref(), Some("da"));
        assert_eq!(normalize_language(Some("en_US")).as_deref(), Some("en"));
        assert_eq!(normalize_language(Some("auto")), None);
        assert_eq!(normalize_language(Some("")), None);
        assert_eq!(normalize_language(None), None);
    }

    #[test]
    fn only_whisper_installed_behaves_as_before_for_every_language_and_preference() {
        let only_whisper = Available { whisper: true, hviske: false, parakeet: false };
        for requested in LANGS {
            for detected in DETECTED {
                for prefs in all_prefs() {
                    let prefs = Preferences { parakeet_chosen: false, ..prefs };
                    let route = r(requested, detected, only_whisper, prefs);
                    assert_eq!(route.engine, Engine::Whisper, "{requested:?} {detected:?}");
                    assert_eq!(route.language, normalize_language(requested), "the language passes through as it always did");
                    // A note is only for a person who expected hviske and Danish was wanted; never otherwise.
                    if let Some(note) = route.note {
                        assert_eq!(note, RouteNote::HviskeUnavailable);
                        assert!(prefs.hviske_expected && prefs.hviske_for_danish);
                    }
                }
            }
        }
        // And with the defaults (nothing expected) there is never a note.
        for requested in LANGS {
            assert_eq!(r(requested, Some("da"), only_whisper, Preferences::default()).note, None);
        }
    }

    #[test]
    fn danish_goes_to_hviske_and_the_rest_to_whisper_when_both_are_installed() {
        let both = Available { whisper: true, hviske: true, parakeet: false };
        let prefs = Preferences::default();
        for danish in [Some("da"), Some("da-DK"), Some("DA")] {
            let route = r(danish, None, both, prefs);
            assert_eq!((route.engine, route.language.as_deref(), route.note), (Engine::Hviske, Some("da"), None));
        }
        for other in [Some("en"), Some("de"), Some("sv")] {
            let route = r(other, Some("da"), both, prefs);
            assert_eq!(route.engine, Engine::Whisper, "an explicit language is not overruled by detection");
            assert_eq!(route.language, normalize_language(other));
        }
    }

    #[test]
    fn auto_is_whisper_with_detection_until_whisper_hears_danish() {
        let both = Available { whisper: true, hviske: true, parakeet: false };
        for requested in [None, Some("auto"), Some("")] {
            let first = r(requested, None, both, Preferences::default());
            assert_eq!((first.engine, first.language), (Engine::Whisper, None));
            let english = r(requested, Some("en"), both, Preferences::default());
            assert_eq!((english.engine, english.language), (Engine::Whisper, None));
            let danish = r(requested, Some("da"), both, Preferences::default());
            assert_eq!((danish.engine, danish.language.as_deref()), (Engine::Hviske, Some("da")));
        }
    }

    #[test]
    fn hviske_off_sends_danish_to_whisper_without_a_note() {
        let both = Available { whisper: true, hviske: true, parakeet: false };
        let off = Preferences { hviske_for_danish: false, ..Preferences::default() };
        let route = r(Some("da"), None, both, off);
        assert_eq!((route.engine, route.language.as_deref(), route.note), (Engine::Whisper, Some("da"), None));
        assert_eq!(r(None, Some("da"), both, off).engine, Engine::Whisper);
    }

    #[test]
    fn a_missing_hviske_falls_back_to_whisper_with_a_note_for_whoever_expected_it() {
        let whisper = Available { whisper: true, ..Available::default() };
        let expected = Preferences { hviske_expected: true, ..Preferences::default() };
        let route = r(Some("da"), None, whisper, expected);
        assert_eq!((route.engine, route.note), (Engine::Whisper, Some(RouteNote::HviskeUnavailable)));
        assert_eq!(r(Some("en"), None, whisper, expected).note, None, "English never needed it");
        assert_eq!(r(Some("da"), None, whisper, Preferences::default()).note, None);
    }

    #[test]
    fn parakeet_chosen_overrides_the_language_and_is_always_auto() {
        let all = Available { whisper: true, hviske: true, parakeet: true };
        let prefs = Preferences { parakeet_chosen: true, ..Preferences::default() };
        for requested in LANGS {
            for detected in DETECTED {
                let route = r(requested, detected, all, prefs);
                assert_eq!((route.engine, route.language, route.note), (Engine::Parakeet, None, None));
            }
        }
        // Chosen but missing: the language decides, with a note.
        let no_parakeet = Available { parakeet: false, ..all };
        let da = r(Some("da"), None, no_parakeet, prefs);
        assert_eq!(da.engine, Engine::Hviske);
        let en = r(Some("en"), None, no_parakeet, prefs);
        assert_eq!((en.engine, en.note), (Engine::Whisper, Some(RouteNote::ParakeetUnavailable)));
    }

    #[test]
    fn without_a_whisper_model_hviske_keeps_reading_and_says_so_for_other_languages() {
        let hviske = Available { hviske: true, ..Available::default() };
        let prefs = Preferences::default();
        assert_eq!(r(Some("da"), None, hviske, prefs).note, None);
        assert_eq!(r(None, None, hviske, prefs).note, None, "auto on a Danish-only install is just Danish");
        let en = r(Some("en"), None, hviske, prefs);
        assert_eq!((en.engine, en.language.as_deref(), en.note), (Engine::Hviske, Some("da"), Some(RouteNote::WhisperUnavailable)));
        // hviske switched off and no Whisper: nothing else can read, it is still the only engine.
        let off = Preferences { hviske_for_danish: false, ..prefs };
        assert_eq!(r(Some("en"), None, hviske, off).engine, Engine::Hviske);
    }

    #[test]
    fn nothing_installed_names_the_problem() {
        let route = r(Some("en"), None, Available::default(), Preferences::default());
        assert_eq!((route.engine, route.note), (Engine::Whisper, Some(RouteNote::NoEngine)));
    }

    #[test]
    fn the_matrix_never_picks_an_engine_that_is_not_there_and_hviske_only_reads_danish_by_choice() {
        for requested in LANGS {
            for detected in DETECTED {
                for available in all_available() {
                    for prefs in all_prefs() {
                        let route = r(requested, detected, available, prefs);
                        let anything = available.whisper || available.hviske || available.parakeet;
                        if anything {
                            assert!(available.has(route.engine), "{requested:?} {detected:?} {available:?} {prefs:?} -> {route:?}");
                            assert_ne!(route.note, Some(RouteNote::NoEngine));
                        } else {
                            assert_eq!(route.note, Some(RouteNote::NoEngine));
                        }
                        let explicit = normalize_language(requested);
                        let deciding = explicit.clone().or_else(|| normalize_language(detected));
                        if route.engine == Engine::Hviske && available.whisper && !prefs.parakeet_chosen {
                            assert_eq!(deciding.as_deref(), Some("da"));
                            assert!(prefs.hviske_for_danish);
                        }
                        if route.engine == Engine::Parakeet {
                            assert_eq!(route.language, None);
                        }
                        if route.engine == Engine::Whisper {
                            assert_eq!(route.language, explicit, "Whisper is handed exactly the language that was asked for");
                        }
                        // Parakeet chosen and there: always Parakeet.
                        if prefs.parakeet_chosen && available.parakeet {
                            assert_eq!(route.engine, Engine::Parakeet);
                        }
                        // Danish with everything installed and no override: hviske.
                        if available.whisper && available.hviske && !prefs.parakeet_chosen && prefs.hviske_for_danish && deciding.as_deref() == Some("da") {
                            assert_eq!(route.engine, Engine::Hviske);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn labels_name_the_language_and_the_engine() {
        let both = Available { whisper: true, hviske: true, parakeet: true };
        let p = Preferences::default();
        let label = |requested, detected| route_label(requested, detected, &r(requested, detected, both, p));
        assert_eq!(label(Some("da"), None), "DA · hviske");
        assert_eq!(label(Some("en"), None), "EN · Whisper");
        assert_eq!(label(Some("de"), None), "DE · Whisper");
        assert_eq!(label(None, None), "AUTO · Whisper");
        assert_eq!(label(None, Some("da")), "DA · hviske");
        assert_eq!(label(None, Some("en")), "EN · Whisper");
        let parakeet = Preferences { parakeet_chosen: true, ..p };
        assert_eq!(route_label(Some("da"), None, &r(Some("da"), None, both, parakeet)), "AUTO · Parakeet");
    }

    #[test]
    fn ram_decides_whether_both_engines_stay_resident() {
        let loaded = [Engine::Whisper, Engine::Hviske];
        assert_eq!(engines_to_free(Some(3800), Engine::Hviske, &loaded), vec![Engine::Whisper]);
        assert_eq!(engines_to_free(Some(5700), Engine::Whisper, &loaded), vec![Engine::Hviske]);
        assert_eq!(engines_to_free(None, Engine::Whisper, &loaded), vec![Engine::Hviske], "unknown RAM is treated as small");
        assert!(engines_to_free(Some(7800), Engine::Whisper, &loaded).is_empty());
        assert!(engines_to_free(Some(7 * 1024), Engine::Hviske, &loaded).is_empty());
        assert_eq!(engines_to_free(Some(7 * 1024 - 1), Engine::Hviske, &loaded), vec![Engine::Whisper]);
        // The threshold is above everything the speech recommendations assume to be a normal phone.
        assert!(KEEP_BOTH_SPEECH_ENGINES_MIN_RAM_MIB > 5 * 1024);
    }

    #[test]
    fn a_batch_picks_the_stored_language_and_falls_back_to_the_spoken_one() {
        assert_eq!(batch_language(Some("en"), Some("da"), Some("da")).as_deref(), Some("en"));
        assert_eq!(batch_language(None, Some("da"), Some("en")).as_deref(), Some("da"));
        assert_eq!(batch_language(None, Some("da,en"), Some("da")), None, "two languages heard: detect again");
        assert_eq!(batch_language(None, None, Some("da")).as_deref(), Some("da"));
        assert_eq!(batch_language(Some("auto"), None, Some("auto")), None);
        assert_eq!(batch_language(None, Some(""), Some("de-DE")).as_deref(), Some("de"));
    }

    // ---- the router with fake engines -------------------------------------------------------------------------

    struct Fake {
        provider: &'static str,
        detects: Option<&'static str>,
        loaded: AtomicBool,
        fail: AtomicBool,
        calls: Mutex<Vec<(usize, Option<String>)>>,
        unloads: AtomicUsize,
    }

    impl Fake {
        fn new(provider: &'static str, detects: Option<&'static str>) -> Arc<Fake> {
            Arc::new(Fake {
                provider,
                detects,
                loaded: AtomicBool::new(false),
                fail: AtomicBool::new(false),
                calls: Mutex::new(Vec::new()),
                unloads: AtomicUsize::new(0),
            })
        }
    }

    impl SpeechEngine for Fake {
        fn transcribe(&self, samples: &[f32], language: Option<&str>) -> Result<Vec<TranscribedLine>, String> {
            if self.fail.load(Ordering::SeqCst) {
                return Err(format!("{} would not load", self.provider));
            }
            self.loaded.store(true, Ordering::SeqCst);
            // Utterances are marked by their first sample: it is how the tests see which audio reached whom.
            self.calls.lock().unwrap().push((samples.len(), language.map(str::to_string)));
            Ok(vec![TranscribedLine {
                text: format!("{}:{}", self.provider, samples[0] as i64),
                language: language.map(str::to_string).or(self.detects.map(str::to_string)),
                ..Default::default()
            }])
        }
        fn unload(&self) -> bool {
            self.unloads.fetch_add(1, Ordering::SeqCst);
            self.loaded.swap(false, Ordering::SeqCst)
        }
        fn is_loaded(&self) -> bool {
            self.loaded.load(Ordering::SeqCst)
        }
        fn load(&self) -> Result<(), String> {
            self.loaded.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    fn router_with(whisper: &Arc<Fake>, hviske: &Arc<Fake>, ram: Option<u64>) -> Arc<Router> {
        let router = Router::new();
        router.set_engine(Engine::Whisper, Some(whisper.clone() as Arc<dyn SpeechEngine>));
        router.set_engine(Engine::Hviske, Some(hviske.clone() as Arc<dyn SpeechEngine>));
        router.set_device_ram_mib(ram);
        router
    }

    fn utterance(marker: f32, len: usize) -> Vec<f32> {
        let mut v = vec![0.1; len];
        v[0] = marker;
        v
    }

    #[test]
    fn changing_the_language_part_way_swaps_the_engine_with_no_audio_lost_or_read_twice() {
        let (whisper, hviske) = (Fake::new(WHISPER, Some("en")), Fake::new(HVISKE, Some("da")));
        let router = router_with(&whisper, &hviske, Some(3800));
        router.begin_take();
        // Seven utterances of different lengths; the language changes between the 3rd and 4th, and back before the 6th.
        let plan: [(Option<&str>, usize); 7] =
            [(Some("en"), 16_000), (Some("en"), 24_000), (Some("en"), 8_000), (Some("da"), 32_000), (Some("da"), 16_000), (Some("en"), 20_000), (Some("en"), 12_000)];
        let mut texts = Vec::new();
        for (i, (language, len)) in plan.iter().enumerate() {
            let lines = router.transcribe(&utterance(i as f32 + 1.0, *len), *language).unwrap();
            assert_eq!(lines.len(), 1);
            texts.push(lines[0].text.clone());
            let expected = if *language == Some("da") { Engine::Hviske } else { Engine::Whisper };
            assert_eq!(lines[0].engine.as_deref(), Some(expected.provider()), "utterance {i}");
        }
        // Every utterance reached exactly one engine, whole and in order.
        assert_eq!(texts, vec!["localWhisper:1", "localWhisper:2", "localWhisper:3", "hviske:4", "hviske:5", "localWhisper:6", "localWhisper:7"]);
        let w: Vec<usize> = whisper.calls.lock().unwrap().iter().map(|c| c.0).collect();
        let h: Vec<usize> = hviske.calls.lock().unwrap().iter().map(|c| c.0).collect();
        assert_eq!(w, vec![16_000, 24_000, 8_000, 20_000, 12_000]);
        assert_eq!(h, vec![32_000, 16_000]);
        assert_eq!(w.iter().sum::<usize>() + h.iter().sum::<usize>(), plan.iter().map(|p| p.1).sum::<usize>(), "same total audio in as out");
        // hviske was told Danish; Whisper was told English.
        assert!(hviske.calls.lock().unwrap().iter().all(|c| c.1.as_deref() == Some("da")));
        assert!(whisper.calls.lock().unwrap().iter().all(|c| c.1.as_deref() == Some("en")));
        // Three switches, in order, and the record of who read.
        let engines: Vec<Engine> = router.take.lock().unwrap().switches.iter().map(|s| s.1).collect();
        assert_eq!(engines, vec![Engine::Whisper, Engine::Hviske, Engine::Whisper]);
        assert_eq!(router.engines_used(), vec![Engine::Whisper, Engine::Hviske]);
        // On a small phone the idle one was freed at each swap, so only one is resident.
        assert!(whisper.is_loaded() && !hviske.is_loaded());
        assert_eq!((whisper.unloads.load(Ordering::SeqCst), hviske.unloads.load(Ordering::SeqCst)), (1, 1), "each was freed once, when the other took over");
    }

    #[test]
    fn on_a_big_phone_both_stay_loaded() {
        let (whisper, hviske) = (Fake::new(WHISPER, None), Fake::new(HVISKE, None));
        let router = router_with(&whisper, &hviske, Some(7800));
        router.begin_take();
        router.transcribe(&utterance(1.0, 100), Some("en")).unwrap();
        router.transcribe(&utterance(2.0, 100), Some("da")).unwrap();
        assert!(whisper.is_loaded() && hviske.is_loaded());
        assert_eq!(whisper.unloads.load(Ordering::SeqCst) + hviske.unloads.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn auto_detect_hands_over_to_hviske_after_whisper_hears_danish_and_a_new_take_starts_over() {
        let (whisper, hviske) = (Fake::new(WHISPER, Some("da")), Fake::new(HVISKE, Some("da")));
        let router = router_with(&whisper, &hviske, Some(3800));
        router.begin_take();
        let first = router.transcribe(&utterance(1.0, 100), None).unwrap();
        assert_eq!(first[0].engine.as_deref(), Some(WHISPER));
        assert_eq!(whisper.calls.lock().unwrap()[0].1, None, "Whisper was asked to detect");
        let second = router.transcribe(&utterance(2.0, 100), None).unwrap();
        assert_eq!(second[0].engine.as_deref(), Some(HVISKE), "later chunks go to hviske");
        assert_eq!(router.preview(None).engine, Engine::Hviske);
        // A new take forgets the detection.
        router.begin_take();
        assert_eq!(router.preview(None).engine, Engine::Whisper);
    }

    #[test]
    fn a_hviske_that_will_not_load_hands_the_same_utterance_to_whisper_and_says_so() {
        let (whisper, hviske) = (Fake::new(WHISPER, None), Fake::new(HVISKE, None));
        hviske.fail.store(true, Ordering::SeqCst);
        let router = router_with(&whisper, &hviske, Some(3800));
        router.begin_take();
        let lines = router.transcribe(&utterance(9.0, 500), Some("da")).unwrap();
        assert_eq!(lines[0].text, "localWhisper:9", "the utterance was not dropped");
        assert_eq!(router.note(), Some(RouteNote::HviskeUnavailable));
        assert_eq!(whisper.calls.lock().unwrap()[0].0, 500);
        // Not asked again this take.
        router.transcribe(&utterance(10.0, 500), Some("da")).unwrap();
        assert!(hviske.calls.lock().unwrap().is_empty());
        // Both failing is an error, not silence.
        whisper.fail.store(true, Ordering::SeqCst);
        assert!(router.transcribe(&utterance(11.0, 500), Some("da")).is_err());
    }

    #[test]
    fn a_lone_engine_that_fails_once_is_asked_again_for_the_next_utterance() {
        let whisper = Fake::new(WHISPER, None);
        let router = Router::new();
        router.set_engine(Engine::Whisper, Some(whisper.clone() as Arc<dyn SpeechEngine>));
        router.begin_take();
        whisper.fail.store(true, Ordering::SeqCst);
        assert!(router.transcribe(&utterance(1.0, 100), None).is_err());
        whisper.fail.store(false, Ordering::SeqCst);
        let lines = router.transcribe(&utterance(2.0, 100), None).unwrap();
        assert_eq!(lines[0].text, "localWhisper:2", "one failure must not end the take");
    }

    #[test]
    fn with_only_whisper_registered_the_router_is_a_pass_through() {
        let whisper = Fake::new(WHISPER, Some("en"));
        let router = Router::new();
        router.set_engine(Engine::Whisper, Some(whisper.clone() as Arc<dyn SpeechEngine>));
        router.begin_take();
        for (i, language) in [None, Some("da"), Some("de")].into_iter().enumerate() {
            let lines = router.transcribe(&utterance(i as f32, 64), language).unwrap();
            assert_eq!(lines[0].engine.as_deref(), Some(WHISPER));
        }
        let seen: Vec<Option<String>> = whisper.calls.lock().unwrap().iter().map(|c| c.1.clone()).collect();
        assert_eq!(seen, vec![None, Some("da".to_string()), Some("de".to_string())]);
        assert_eq!(whisper.unloads.load(Ordering::SeqCst), 0);
        assert_eq!(router.note(), None);
    }

    #[test]
    fn prepare_loads_the_engine_that_will_read_and_frees_the_other_on_a_small_phone() {
        let (whisper, hviske) = (Fake::new(WHISPER, None), Fake::new(HVISKE, None));
        let router = router_with(&whisper, &hviske, Some(3800));
        whisper.load().unwrap();
        let route = router.prepare(Some("da"));
        assert_eq!(route.engine, Engine::Hviske);
        assert!(hviske.is_loaded() && !whisper.is_loaded());
        let route = router.prepare(Some("en"));
        assert_eq!(route.engine, Engine::Whisper);
        assert!(whisper.is_loaded() && !hviske.is_loaded());
    }

    #[test]
    fn batch_routing_ignores_a_hviske_that_cannot_read_segments() {
        let (whisper, hviske) = (Fake::new(WHISPER, None), Fake::new(HVISKE, None));
        let router = router_with(&whisper, &hviske, None);
        let without = BatchRouting { router: router.clone(), hviske: None };
        assert_eq!(without.decide(Some("da")).engine, Engine::Whisper);
        struct Seg;
        impl SegmentEngine for Seg {
            fn read_segments(&self, _: &[Segment], _: Option<&str>, _: &mut dyn FnMut(usize, usize, f64) -> bool) -> Result<Vec<SegmentLine>, String> {
                Ok(vec![])
            }
            fn unload(&self) -> bool {
                false
            }
        }
        let with = BatchRouting { router, hviske: Some(Arc::new(Seg)) };
        assert_eq!(with.decide(Some("da")).engine, Engine::Hviske);
        assert_eq!(with.decide(Some("en")).engine, Engine::Whisper);
    }

    // ---- import -------------------------------------------------------------------------------------------------

    struct FakeImport {
        asked: Mutex<Vec<Option<String>>>,
        batches: AtomicUsize,
    }

    impl FakeImport {
        fn new() -> Arc<FakeImport> {
            Arc::new(FakeImport { asked: Mutex::new(Vec::new()), batches: AtomicUsize::new(0) })
        }
    }

    impl ImportEngine for FakeImport {
        fn transcribe(&self, _audio: &std::path::Path, request: &TranscribeRequest, _progress: ProgressFn<'_>) -> anyhow::Result<TranscribeOutput> {
            self.asked.lock().unwrap().push(request.language.clone());
            Ok(TranscribeOutput::default())
        }
        fn after_batch<'a>(&'a self, _request: &'a TranscribeRequest) -> crate::importing::BoxFuture<'a, ()> {
            self.batches.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {})
        }
    }

    fn import_with(spoken: Option<&str>, with_hviske: bool) -> (Arc<RoutedImport>, Arc<FakeImport>, Arc<FakeImport>) {
        let (whisper, hviske) = (FakeImport::new(), FakeImport::new());
        let router = Router::new();
        router.set_importer(Engine::Whisper, Some(whisper.clone() as Arc<dyn ImportEngine>));
        if with_hviske {
            router.set_importer(Engine::Hviske, Some(hviske.clone() as Arc<dyn ImportEngine>));
        }
        router.set_spoken_language(spoken.map(str::to_string));
        (RoutedImport::new(router), whisper, hviske)
    }

    fn import(routed: &RoutedImport, language: Option<&str>) -> SpeechRecord {
        let request = TranscribeRequest { language: language.map(str::to_string), model: None, provider: None };
        routed.transcribe(std::path::Path::new("a.m4a"), &request, &|_, _, _| true).unwrap();
        routed.speech_record()
    }

    #[test]
    fn an_import_with_only_whisper_is_handed_what_it_asked_for_and_nothing_more() {
        // Settings say Danish, but without hviske nothing about the import changes: Whisper still auto-detects.
        let (routed, whisper, _) = import_with(Some("da"), false);
        let record = import(&routed, None);
        assert_eq!(whisper.asked.lock().unwrap().clone(), vec![None]);
        assert_eq!(record, SpeechRecord { engines: vec![WHISPER.to_string()], language: None });
        import(&routed, Some("de-DE"));
        assert_eq!(whisper.asked.lock().unwrap()[1].as_deref(), Some("de"));
    }

    #[test]
    fn an_import_reads_danish_with_hviske_when_asked_or_when_settings_say_danish() {
        let (routed, whisper, hviske) = import_with(Some("da"), true);
        let record = import(&routed, None);
        assert_eq!(hviske.asked.lock().unwrap().clone(), vec![Some("da".to_string())]);
        assert!(whisper.asked.lock().unwrap().is_empty());
        assert_eq!(record, SpeechRecord { engines: vec![HVISKE.to_string()], language: Some("da".to_string()) });
        // An explicit other language beats Settings.
        let record = import(&routed, Some("en"));
        assert_eq!(whisper.asked.lock().unwrap().clone(), vec![Some("en".to_string())]);
        assert_eq!(record, SpeechRecord { engines: vec![WHISPER.to_string()], language: Some("en".to_string()) });
        // Settings on auto: Whisper detects.
        let (routed, whisper, hviske) = import_with(Some("auto"), true);
        import(&routed, None);
        assert_eq!((whisper.asked.lock().unwrap().len(), hviske.asked.lock().unwrap().len()), (1, 0));
        // hviske switched off: Danish goes to Whisper, asked for Danish only if the caller asked.
        routed.router.set_preferences(Preferences { hviske_for_danish: false, ..Preferences::default() });
        routed.router.set_spoken_language(Some("da".to_string()));
        import(&routed, None);
        assert_eq!(whisper.asked.lock().unwrap().last().cloned(), Some(None));
    }

    #[tokio::test]
    async fn the_batch_end_reaches_every_engine_so_each_frees_its_memory() {
        let (routed, whisper, hviske) = import_with(Some("auto"), true);
        let request = TranscribeRequest::default();
        routed.after_batch(&request).await;
        assert_eq!((whisper.batches.load(Ordering::SeqCst), hviske.batches.load(Ordering::SeqCst)), (1, 1));
    }
}
