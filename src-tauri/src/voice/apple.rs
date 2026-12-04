//! macOS's own dictation (Settings › Terminal › Sohbet › Sesli mesaj › macOS Dikte): a take written
//! down by the Speech framework's recognizer (`SFSpeechRecognizer`) on this Mac. Every request is
//! made with `requiresOnDeviceRecognition`, and a language this Mac can't write down by itself is
//! refused, never handed to Apple's servers: the take's samples stay in memory, go to the
//! recognizer and are dropped, as whisper's are. No model is fetched for it; the system keeps its
//! own.

use block2::RcBlock;
use objc2::rc::{autoreleasepool, Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{class, msg_send, sel};
use objc2_foundation::{NSArray, NSString};
use std::sync::mpsc;
use std::time::Duration;

#[link(name = "Speech", kind = "framework")]
extern "C" {}

/// `SFSpeechRecognizerAuthorizationStatus`: not asked yet, and allowed (1 and 2 are refusals).
const NOT_ASKED: isize = 0;
const ALLOWED: isize = 3;
/// `SFSpeechRecognitionTaskHint.dictation`.
const HINT_DICTATION: isize = 1;
/// `AVAudioCommonFormat.pcmFormatFloat32`.
const FLOAT32: usize = 1;
/// The code of the recognizer's error for a take that held no speech.
const NO_SPEECH: isize = 1110;
/// How long the recognizer may take beyond the take's own length.
const SLACK: Duration = Duration::from_secs(60);

/// Words the recognizer is told it may hear, beside the project's name: the ones a developer says
/// in any of the app's languages and a dictation model spells its own way unless told.
const TERMS: [&str; 32] = [
    "Claude", "Codex", "Pitwall", "commit", "push", "pull request", "branch", "merge", "rebase", "deploy", "build",
    "refactor", "component", "endpoint", "migration", "README", "API", "frontend", "backend", "bug", "issue", "test",
    "TypeScript", "JavaScript", "Vue", "React", "Rust", "Laravel", "npm", "JSON", "CSS", "localhost",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// This Mac can't write the language down by itself.
    Language,
    /// The recognizer couldn't be made or ran into an error.
    Failed,
}

/// Where the system stands on Pitwall's speech recognition: `allowed`, `denied` (refused or
/// restricted) or `notAsked`. Asking for it doesn't ask the user.
pub fn access() -> &'static str {
    match status() {
        ALLOWED => "allowed",
        NOT_ASKED => "notAsked",
        _ => "denied",
    }
}

fn status() -> isize {
    let Some(class) = AnyClass::get(c"SFSpeechRecognizer") else {
        return -1;
    };
    // SAFETY: a class method of the Speech framework, returning its NSInteger enum.
    unsafe { msg_send![class, authorizationStatus] }
}

/// Whether the system lets Pitwall use speech recognition, asking the user the first time (the
/// app's `NSSpeechRecognitionUsageDescription` is what macOS shows).
pub fn allowed() -> bool {
    match status() {
        ALLOWED => true,
        NOT_ASKED => {
            let Some(class) = AnyClass::get(c"SFSpeechRecognizer") else {
                return false;
            };
            let (tell, told) = mpsc::channel::<bool>();
            let block = RcBlock::new(move |answer: isize| {
                let _ = tell.send(answer == ALLOWED);
            });
            // SAFETY: the method takes a block of one NSInteger, which this one is.
            let _: () = unsafe { msg_send![class, requestAuthorization: &*block] };
            told.recv_timeout(Duration::from_secs(300)).unwrap_or(false)
        }
        _ => false,
    }
}

/// The take's text, or `None` when it held no speech. `samples` are mono at `rate`, `language` is
/// whisper's code of the language spoken (`auto`: the system's), `name` the project's.
pub fn transcribe(samples: &[f32], rate: u32, language: &str, name: &str) -> Result<Option<String>, Problem> {
    if samples.is_empty() || rate == 0 {
        return Ok(None);
    }
    autoreleasepool(|_| run(samples, rate, language, name))
}

fn run(samples: &[f32], rate: u32, language: &str, name: &str) -> Result<Option<String>, Problem> {
    let recognizer = recognizer_for(language).ok_or(Problem::Language)?;
    let request_class = AnyClass::get(c"SFSpeechAudioBufferRecognitionRequest").ok_or(Problem::Failed)?;
    let format_class = AnyClass::get(c"AVAudioFormat").ok_or(Problem::Failed)?;
    let buffer_class = AnyClass::get(c"AVAudioPCMBuffer").ok_or(Problem::Failed)?;

    // SAFETY: the Speech framework's and Foundation's own classes, each message with the types
    // the SDK declares for it.
    unsafe {
        // Its answer comes on a queue of its own, not the main thread's.
        let queue: Retained<AnyObject> = msg_send![class!(NSOperationQueue), new];
        let _: () = msg_send![&*recognizer, setQueue: &*queue];

        let request: Retained<AnyObject> = msg_send![request_class, new];
        let _: () = msg_send![&*request, setRequiresOnDeviceRecognition: Bool::YES];
        // Read back: a request that would go to Apple's servers is never started.
        let here: Bool = msg_send![&*request, requiresOnDeviceRecognition];
        if !here.as_bool() {
            return Err(Problem::Failed);
        }
        let _: () = msg_send![&*request, setShouldReportPartialResults: Bool::NO];
        let _: () = msg_send![&*request, setTaskHint: HINT_DICTATION];
        let punctuates: Bool = msg_send![&*request, respondsToSelector: sel!(setAddsPunctuation:)];
        if punctuates.as_bool() {
            let _: () = msg_send![&*request, setAddsPunctuation: Bool::YES];
        }
        let words: Vec<Retained<NSString>> = hints(name).iter().map(|word| NSString::from_str(word)).collect();
        let words = NSArray::from_retained_slice(&words);
        let _: () = msg_send![&*request, setContextualStrings: &*words];

        let format: Allocated<AnyObject> = msg_send![format_class, alloc];
        let format: Option<Retained<AnyObject>> =
            msg_send![format, initWithCommonFormat: FLOAT32, sampleRate: f64::from(rate), channels: 1u32, interleaved: Bool::NO];
        let format = format.ok_or(Problem::Failed)?;

        let (tell, told) = mpsc::channel::<Result<Option<String>, Problem>>();
        let handler = RcBlock::new(move |result: *mut AnyObject, error: *mut AnyObject| {
            if let Some(answer) = heard(result, error) {
                let _ = tell.send(answer);
            }
        });
        let task: Option<Retained<AnyObject>> = msg_send![&*recognizer, recognitionTaskWithRequest: &*request, resultHandler: &*handler];
        let task = task.ok_or(Problem::Failed)?;

        // A second of samples to a buffer.
        for chunk in samples.chunks(rate as usize) {
            let frames = chunk.len() as u32;
            let buffer: Allocated<AnyObject> = msg_send![buffer_class, alloc];
            let buffer: Option<Retained<AnyObject>> = msg_send![buffer, initWithPCMFormat: &*format, frameCapacity: frames];
            let Some(buffer) = buffer else {
                let _: () = msg_send![&*task, cancel];
                return Err(Problem::Failed);
            };
            let channels: *const *mut f32 = msg_send![&*buffer, floatChannelData];
            if channels.is_null() || (*channels).is_null() {
                let _: () = msg_send![&*task, cancel];
                return Err(Problem::Failed);
            }
            std::ptr::copy_nonoverlapping(chunk.as_ptr(), *channels, chunk.len());
            let _: () = msg_send![&*buffer, setFrameLength: frames];
            let _: () = msg_send![&*request, appendAudioPCMBuffer: &*buffer];
        }
        let _: () = msg_send![&*request, endAudio];

        let length = Duration::from_secs_f64(samples.len() as f64 / f64::from(rate));
        match told.recv_timeout(length + SLACK) {
            Ok(answer) => answer,
            Err(_) => {
                let _: () = msg_send![&*task, cancel];
                Err(Problem::Failed)
            }
        }
    }
}

/// What the recognizer's handler was told, once it is the end: the final result's text, no speech,
/// or an error. A partial result (none is asked for) is nothing yet.
fn heard(result: *mut AnyObject, error: *mut AnyObject) -> Option<Result<Option<String>, Problem>> {
    // SAFETY: the handler's arguments are an `SFSpeechRecognitionResult` and an `NSError`, each
    // nil or alive for the call.
    unsafe {
        if let Some(result) = result.as_ref() {
            let last: Bool = msg_send![result, isFinal];
            if !last.as_bool() {
                return None;
            }
            let best: Option<Retained<AnyObject>> = msg_send![result, bestTranscription];
            let Some(best) = best else {
                return Some(Ok(None));
            };
            let text: Option<Retained<NSString>> = msg_send![&*best, formattedString];
            return Some(Ok(text.and_then(|text| tidy(&text.to_string()))));
        }
        let error = error.as_ref()?;
        let code: isize = msg_send![error, code];
        Some(if code == NO_SPEECH { Ok(None) } else { Err(Problem::Failed) })
    }
}

/// The recognizer for the language that this Mac runs by itself: the user's own region first when
/// it is of that language (`en-GB`, `es-MX`), then the language's usual one.
fn recognizer_for(language: &str) -> Option<Retained<AnyObject>> {
    let class = AnyClass::get(c"SFSpeechRecognizer")?;
    for id in locales(language, current_locale().as_deref()) {
        // SAFETY: Foundation's and the Speech framework's own classes, each message with the types
        // the SDK declares for it.
        unsafe {
            let locale: Option<Retained<AnyObject>> = msg_send![class!(NSLocale), localeWithLocaleIdentifier: &*NSString::from_str(&id)];
            let Some(locale) = locale else { continue };
            let made: Allocated<AnyObject> = msg_send![class, alloc];
            let recognizer: Option<Retained<AnyObject>> = msg_send![made, initWithLocale: &*locale];
            let Some(recognizer) = recognizer else { continue };
            let here: Bool = msg_send![&*recognizer, supportsOnDeviceRecognition];
            if here.as_bool() {
                return Some(recognizer);
            }
        }
    }
    None
}

/// The system's locale, its `@…` keywords left out (`en_GB`).
fn current_locale() -> Option<String> {
    // SAFETY: Foundation's own class and property.
    let id: Option<Retained<NSString>> = unsafe {
        let locale: Option<Retained<AnyObject>> = msg_send![class!(NSLocale), currentLocale];
        match locale {
            Some(locale) => msg_send![&*locale, localeIdentifier],
            None => None,
        }
    };
    let id = id?.to_string();
    let id = id.split('@').next().unwrap_or("").to_string();
    (!id.is_empty()).then_some(id)
}

/// The locales tried for whisper's language code, in order: the system's when it is of that
/// language (or the code is `auto`), then the language's usual one.
fn locales(language: &str, current: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(current) = current {
        let base = current.split(['_', '-']).next().unwrap_or("");
        if language == "auto" || base.eq_ignore_ascii_case(language) {
            out.push(current.to_string());
        }
    }
    let usual = match language {
        "en" => "en-US",
        "tr" => "tr-TR",
        "de" => "de-DE",
        "es" => "es-ES",
        "ru" => "ru-RU",
        "ja" => "ja-JP",
        "zh" => "zh-CN",
        _ => "",
    };
    if !usual.is_empty() && !out.iter().any(|each| each.replace('_', "-").eq_ignore_ascii_case(usual)) {
        out.push(usual.to_string());
    }
    out
}

/// The words the recognizer is told of: the project's name, then the developer's terms.
fn hints(name: &str) -> Vec<String> {
    let name: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).take(120).collect();
    let name = name.trim();
    let mut out: Vec<String> = Vec::with_capacity(TERMS.len() + 1);
    if !name.is_empty() {
        out.push(name.to_string());
    }
    out.extend(TERMS.iter().map(|term| term.to_string()));
    out
}

/// The recognizer's text made a message: spaces made single; nothing alphanumeric is no text.
fn tidy(text: &str) -> Option<String> {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().any(char::is_alphanumeric).then_some(joined)
}
