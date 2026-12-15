//! Achievements: what the title tells the console's online service about them, caught on the way
//! out (the layer is offline: nothing reaches the service), kept beside the settings, and shown as
//! a toast over the game (`larp_gpu::overlay::show_achievement`).
//!
//! The title reports an achievement's progress two ways, both seen here:
//! - the service's own call (`XblAchievementsUpdateAchievementAsync`): a POST to
//!   `https://achievements.xboxlive.com/users/xuid(..)/achievements/{scid}/update` whose body
//!   names each achievement's id and its percent complete. The online library linked into the
//!   title asks the runtime for a token and a signature for every request, with its method, its
//!   URL and its body (`modules::xuser`): the body is read there ([`service_call`]).
//! - a game event (`XGameEventWrite`, `modules::xgame`) whose fields name an achievement id and a
//!   percent complete ([`game_event`]).
//!
//! The files, beside `settings.ini` (the launcher's Achievements page reads and writes them):
//! - `achievements.log`: a line for each change, `time<TAB>id<TAB>percent<TAB>source`, the time
//!   in seconds since 1970 (UTC).
//! - `achievement-names.ini`: `id = name | description`, the names the player gave; the toast
//!   shows the name, or "Achievement {id}" without one.
//! - `achievement-calls.log`: the online calls and game events the title made, to check what it
//!   sends (started anew past 512 KB).
//! - `achievements.ini`: `popup = on` or `off`, and `style = steam` (the default), `playstation`
//!   or `xbox`: the toast's look, and `sound = on` or `off`: its chime.
//! - `achievement-test`: there at the start, a sample toast is shown a while into the run and the
//!   file is removed (the launcher's "Test the popup").

use std::collections::HashMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const LOG: &str = "achievements.log";
const NAMES: &str = "achievement-names.ini";
const CALLS: &str = "achievement-calls.log";
const OPTIONS: &str = "achievements.ini";
const TEST: &str = "achievement-test";
/// Past this the calls' log is started anew (the one before kept as `.old`).
const CALLS_CAP: u64 = 512 * 1024;
/// How long into the run the test toast shows (the title's logos and first load are past).
const TEST_AFTER: Duration = Duration::from_secs(40);

/// What is known: the folder of the files, each achievement's highest percent, and whether the
/// toast shows.
struct State {
    dir: PathBuf,
    percent: HashMap<String, u32>,
    popup: bool,
    style: String,
    sound: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

impl State {
    fn load() -> State {
        let dir = crate::runtime::title()
            .settings_file()
            .parent()
            .map(PathBuf::from)
            .unwrap_or_default();
        let mut percent = HashMap::new();
        if let Ok(text) = std::fs::read_to_string(dir.join(LOG)) {
            for (id, p) in text.lines().filter_map(log_line) {
                let at = percent.entry(id).or_insert(0);
                *at = (*at).max(p);
            }
        }
        let options = std::fs::read_to_string(dir.join(OPTIONS)).unwrap_or_default();
        let popup = ini_value(&options, "popup")
            .is_none_or(|v| !matches!(v.to_ascii_lowercase().as_str(), "off" | "0" | "false" | "no"));
        let style = ini_value(&options, "style").unwrap_or_else(|| "steam".into());
        let sound = ini_value(&options, "sound")
            .is_none_or(|v| !matches!(v.to_ascii_lowercase().as_str(), "off" | "0" | "false" | "no"));
        State { dir, percent, popup, style, sound }
    }
}

/// Runs `f` with the state, read from the files the first time.
fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut held = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(held.get_or_insert_with(State::load))
}

/// At the start, once the title's settings file is known: reads what is kept, and if the
/// launcher asked for a test toast, shows one a while into the run.
pub fn start() {
    let (test, style, sound) = with_state(|s| {
        let flag = s.dir.join(TEST);
        (flag.exists() && std::fs::remove_file(&flag).is_ok(), s.style.clone(), s.sound)
    });
    if test {
        let _ = std::thread::Builder::new().name("larp-achievement-test".into()).spawn(move || {
            std::thread::sleep(TEST_AFTER);
            let news = larp_core::i18n::text("achievement.unlocked").to_owned();
            let name = larp_core::i18n::text("achievement.test.name").to_owned();
            let detail = larp_core::i18n::text("achievement.test.detail").to_owned();
            larp_gpu::overlay::show_achievement(&style, sound, &news, &name, &detail);
        });
    }
}

/// The title asked for a token for a request to the online service (`method` to `url`, with
/// `body`): noted in the calls' log, and an achievements update recorded.
pub(crate) fn service_call(method: &str, url: &str, body: &[u8]) {
    let body = String::from_utf8_lossy(body);
    let lower = url.to_ascii_lowercase();
    let update = lower.contains("/achievements/") && lower.ends_with("/update");
    if update {
        note_call(&format!("{method} {url} {}", one_line(&body)));
        for (id, percent) in updates(&body) {
            record(&id, percent, "service");
        }
    } else {
        note_call(&format!("{method} {url}"));
    }
}

/// The title wrote a game event `name` with its `dimensions` and `measurements` (JSON objects):
/// noted in the calls' log, and recorded if it names an achievement and its percent.
pub(crate) fn game_event(name: &str, dimensions: &str, measurements: &str) {
    note_call(&format!("event {name} {} {}", one_line(dimensions), one_line(measurements)));
    let fields = format!("{dimensions},{measurements}");
    let lower = fields.to_ascii_lowercase();
    let id = field(&fields, &lower, "achievementid", 0).map(|(v, _)| v.trim().to_owned());
    let percent = field(&fields, &lower, "percentcomplete", 0).and_then(|(v, _)| percent_of(v));
    if let (Some(id), Some(percent)) = (id, percent)
        && !id.is_empty()
    {
        record(&id, percent, "event");
    }
}

/// Records `percent` for achievement `id` if it is more than known, and shows the toast when it
/// reaches 100 for the first time.
fn record(id: &str, percent: u32, source: &str) {
    let (newly, dir, popup, (style, sound)) = with_state(|s| {
        let before = s.percent.get(id).copied().unwrap_or(0);
        if percent <= before && s.percent.contains_key(id) {
            return (None, s.dir.clone(), s.popup, (s.style.clone(), s.sound));
        }
        s.percent.insert(id.to_owned(), percent.max(before));
        let line = format!("{}\t{id}\t{percent}\t{source}\n", now());
        append(&s.dir.join(LOG), &line);
        ((percent >= 100 && before < 100).then_some(()), s.dir.clone(), s.popup, (s.style.clone(), s.sound))
    });
    tracing::info!(id, percent, source, "achievement: progress");
    if newly.is_some() && popup {
        let (name, detail) = name_of(&dir, id);
        let news = larp_core::i18n::text("achievement.unlocked").to_owned();
        let name = name.unwrap_or_else(|| larp_core::i18n::format("achievement.unnamed", &[&id]));
        larp_gpu::overlay::show_achievement(&style, sound, &news, &name, &detail);
    }
}

/// The launcher's "Test the popup": the sample toast in `style` (with its chime if `sound`) on the
/// desktop now, as the game shows it; returns once it has gone.
pub fn preview(style: &str, sound: bool) {
    let news = larp_core::i18n::text("achievement.unlocked").to_owned();
    let name = larp_core::i18n::text("achievement.test.name").to_owned();
    let detail = larp_core::i18n::text("achievement.test.detail").to_owned();
    larp_gpu::overlay::preview_achievement(style, sound, &news, &name, &detail);
}

/// The name and the description the player gave achievement `id`.
fn name_of(dir: &std::path::Path, id: &str) -> (Option<String>, String) {
    let Ok(text) = std::fs::read_to_string(dir.join(NAMES)) else {
        return (None, String::new());
    };
    match ini_value(&text, id) {
        Some(v) => {
            let (name, detail) = v.split_once('|').unwrap_or((v.as_str(), ""));
            let name = name.trim();
            ((!name.is_empty()).then(|| name.to_owned()), detail.trim().to_owned())
        }
        None => (None, String::new()),
    }
}

/// The value of `key` in an INI text (`key = value`, `;` and `#` lines skipped, any section).
fn ini_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.starts_with(';') || line.starts_with('#') || line.starts_with('[') {
            return None;
        }
        let (k, v) = line.split_once('=')?;
        k.trim().eq_ignore_ascii_case(key).then(|| v.trim().to_owned())
    })
}

/// A line of the log as (id, percent).
fn log_line(line: &str) -> Option<(String, u32)> {
    let mut parts = line.split('\t');
    let _time = parts.next()?;
    let id = parts.next()?.trim();
    let percent = parts.next()?.trim().parse().ok()?;
    (!id.is_empty()).then(|| (id.to_owned(), percent))
}

/// Each achievement of an update's body: its id and percent complete, in the body's order.
/// The body is the service's JSON:
/// `{"action":"progressUpdate",..,"achievements":[{"id":"1","percentComplete":100}]}`.
pub(crate) fn updates(body: &str) -> Vec<(String, u32)> {
    let lower = body.to_ascii_lowercase();
    let Some(list) = lower.find("\"achievements\"") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut at = list;
    while let Some((id, end)) = field(body, &lower, "id", at) {
        let Some((percent, next)) = field(body, &lower, "percentcomplete", end) else {
            break;
        };
        if let Some(p) = percent_of(percent)
            && !id.trim().is_empty()
        {
            out.push((id.trim().to_owned(), p));
        }
        at = next;
    }
    out
}

/// A percent from a JSON value (a number or a number in quotes), 0 to 100.
fn percent_of(value: &str) -> Option<u32> {
    value.trim().parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 100.0).round() as u32)
}

/// The value of the first `"key":` (`key` in lower case) at or after byte `from` of `text`, read
/// from `text` and found in `lower` (its ASCII lower case, the same bytes apart), as raw text with
/// a string's quotes taken off, and the byte after it.
fn field<'a>(text: &'a str, lower: &str, key: &str, from: usize) -> Option<(&'a str, usize)> {
    let quoted = format!("\"{key}\"");
    let mut at = from;
    loop {
        let found = lower.get(at..)?.find(&quoted)? + at;
        let after = found + quoted.len();
        let rest = &text[after..];
        let trimmed = rest.trim_start();
        if let Some(value) = trimmed.strip_prefix(':') {
            let value = value.trim_start();
            let start = text.len() - value.len();
            return if let Some(inner) = value.strip_prefix('"') {
                let end = inner.find('"')?;
                Some((&inner[..end], start + 1 + end + 1))
            } else {
                let end = value
                    .find(|c: char| c == ',' || c == '}' || c == ']' || c.is_whitespace())
                    .unwrap_or(value.len());
                Some((&value[..end], start + end))
            };
        }
        at = after;
    }
}

/// `text` on one line, cut at 2000 characters.
fn one_line(text: &str) -> String {
    let flat: String = text.chars().map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c }).collect();
    flat.chars().take(2000).collect()
}

/// Seconds since 1970 (UTC).
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Adds `line` to the calls' log, starting it anew past [`CALLS_CAP`].
fn note_call(line: &str) {
    let dir = with_state(|s| s.dir.clone());
    let path = dir.join(CALLS);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > CALLS_CAP) {
        let _ = std::fs::rename(&path, path.with_extension("log.old"));
    }
    append(&path, &format!("{}\t{line}\n", now()));
}

fn append(path: &std::path::Path, line: &str) {
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| f.write_all(line.as_bytes()));
    if let Err(e) = written {
        tracing::debug!(path = %path.display(), %e, "achievement: not written");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_body_gives_each_achievement_and_its_percent() {
        let body = r#"{"action":"progressUpdate","serviceConfigId":"00000000-0000-0000-0000-000071a2b3c4","titleId":123456,"userId":"2814000000000000","achievements":[{"id":"12","percentComplete":100},{"id":"3","percentComplete":45}]}"#;
        assert_eq!(updates(body), vec![("12".to_owned(), 100), ("3".to_owned(), 45)]);
    }

    #[test]
    fn spaces_numbers_and_case_are_read() {
        let body = "{ \"Achievements\" : [ { \"Id\" : 7 , \"PercentComplete\" : \"100\" } ] }";
        assert_eq!(updates(body), vec![("7".to_owned(), 100)]);
    }

    #[test]
    fn the_title_id_is_not_taken_for_an_achievement_id() {
        let body = r#"{"titleId":"99","achievements":[]}"#;
        assert!(updates(body).is_empty());
        assert!(updates(r#"{"titleId":"1","percentComplete":100}"#).is_empty());
    }

    #[test]
    fn percents_are_held_between_0_and_100() {
        assert_eq!(percent_of("150"), Some(100));
        assert_eq!(percent_of("-3"), Some(0));
        assert_eq!(percent_of("33.4"), Some(33));
        assert_eq!(percent_of("x"), None);
    }

    #[test]
    fn log_lines_and_names_are_read() {
        assert_eq!(log_line("1734280000\t12\t100\tservice"), Some(("12".to_owned(), 100)));
        assert_eq!(log_line("garbage"), None);
        let names = "; names\n12 = Bem-vindo a Leonida | Termine o prólogo\n3=Sem descrição\n";
        assert_eq!(ini_value(names, "12").as_deref(), Some("Bem-vindo a Leonida | Termine o prólogo"));
        assert_eq!(ini_value(names, "3").as_deref(), Some("Sem descrição"));
        assert_eq!(ini_value(names, "4"), None);
    }
}
