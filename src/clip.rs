//! One copy, what kind it is, and how it's shown on a line.

use crate::win::Searched;
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

/// The program something was copied from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    pub name: String,
    pub path: String,
}

impl Source {
    /// Its file's name in small letters, such as `notepad.exe`.
    pub fn exe(&self) -> String {
        self.path.rsplit(['\\', '/']).next().unwrap_or_default().to_lowercase()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Body {
    Text(String),
    Link(String),
    Colour(String),
    Files(Vec<String>),
    /// The picture itself is in a file of its own, sealed like everything else.
    Picture { wide: u32, high: u32, bytes: u64, hash: String },
}

impl Body {
    /// Text is a link or a colour if there's nothing else in it.
    pub fn of_text(text: String) -> Self {
        if is_link(&text) {
            Self::Link(text)
        } else if is_colour(&text) {
            Self::Colour(text)
        } else {
            Self::Text(text)
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) | Self::Link(text) | Self::Colour(text) => Some(text),
            _ => None,
        }
    }

    /// How much room it takes in the list's own file.
    pub fn weight(&self) -> usize {
        match self {
            Self::Files(paths) => paths.iter().map(String::len).sum(),
            other => other.text().map_or(0, str::len),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    /// Made here, and the name of a picture's file.
    pub id: String,
    /// When it was last copied, in seconds.
    pub at: u64,
    /// What its age counts from: the same, or when it was unpinned.
    pub fresh: u64,
    pub source: Source,
    pub pinned: bool,
    pub body: Body,
    /// How many bytes say what its text looks like. They're in a file of their own, like a picture. Nought if there are none.
    #[serde(default, skip_serializing_if = "is_nought")]
    pub styled: u64,
}

fn is_nought(number: &u64) -> bool {
    *number == 0
}

/// Wiped when it's no longer needed.
impl Drop for Clip {
    fn drop(&mut self) {
        match &mut self.body {
            Body::Text(text) | Body::Link(text) | Body::Colour(text) => text.zeroize(),
            Body::Files(paths) => paths.zeroize(),
            Body::Picture { .. } => {}
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    /// Colours count as text.
    Text,
    Links,
    Images,
    Files,
}

impl Filter {
    pub const ALL: [Self; 5] = [Self::All, Self::Text, Self::Links, Self::Images, Self::Files];

    pub fn name(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Text => "Text",
            Self::Links => "Links",
            Self::Images => "Images",
            Self::Files => "Files",
        }
    }

    pub fn fits(self, body: &Body) -> bool {
        match self {
            Self::All => true,
            Self::Text => matches!(body, Body::Text(_) | Body::Colour(_)),
            Self::Links => matches!(body, Body::Link(_)),
            Self::Images => matches!(body, Body::Picture { .. }),
            Self::Files => matches!(body, Body::Files(_)),
        }
    }
}

impl Clip {
    /// Whether there's more of it than what's on the list.
    pub fn has_file(&self) -> bool {
        self.styled > 0 || matches!(self.body, Body::Picture { .. })
    }

    /// Whether all of these words, in small letters without accents, are somewhere in it or in the name of the program it's from.
    pub fn has(&self, words: &[String]) -> bool {
        if words.is_empty() {
            return true;
        }
        // Words have no spaces in them, so none goes from one path into the next.
        let inside: Vec<Searched> = match &self.body {
            Body::Files(paths) => paths.iter().map(|path| Searched::new(path)).collect(),
            Body::Picture { .. } => vec![Searched::new("image picture")],
            other => vec![Searched::new(other.text().unwrap_or_default())],
        };
        let source = Searched::new(&self.source.name);
        words.iter().all(|word| inside.iter().any(|text| text.has(word)) || source.has(word))
    }

    /// One line in two parts: what's said in white, and in grey after it.
    pub fn line(&self) -> (String, String) {
        match &self.body {
            Body::Link(text) => site(text),
            Body::Files(paths) => {
                let first = paths.first().map_or("", |path| path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(path));
                (first.to_owned(), if paths.len() > 1 { format!("  and {} more", paths.len() - 1) } else { String::new() })
            }
            Body::Picture { wide, high, .. } => (format!("Image, {wide} x {high}"), String::new()),
            other => (first_line(other.text().unwrap_or_default()), String::new()),
        }
    }
}

/// A copy's words for its own page, in white and in grey, and whether that's all of it.
pub struct Whole {
    pub parts: Vec<(String, bool)>,
    pub all: bool,
}

/// Wiped as well.
impl Drop for Whole {
    fn drop(&mut self) {
        self.parts.iter_mut().for_each(|(words, _)| words.zeroize());
    }
}

/// More letters than this take too long to lay out, and nobody reads that far in a popup.
pub const MOST_LETTERS: usize = 20_000;

impl Clip {
    /// All that's in it, as far as that can be written. Nothing for a picture.
    pub fn whole(&self) -> Whole {
        let mut parts = match &self.body {
            Body::Link(text) => {
                let (host, _) = site(text);
                let rest = text.trim().split_once("://").map_or(text.trim(), |(_, rest)| rest);
                let path = rest.find(['/', '?', '#']).map_or("", |at| &rest[at..]);
                vec![(host, false), (if path == "/" { String::new() } else { path.to_owned() }, true)]
            }
            Body::Files(paths) => {
                let line = |(at, path): (usize, &String)| {
                    let path = path.trim_end_matches(['\\', '/']);
                    let (folder, name) = path.rsplit_once(['\\', '/']).unwrap_or(("", path));
                    let start = if at > 0 { "\n" } else { "" };
                    [(format!("{start}{name}"), false), (if folder.is_empty() { String::new() } else { format!("\n{folder}") }, true)]
                };
                paths.iter().enumerate().flat_map(line).collect()
            }
            Body::Picture { .. } => Vec::new(),
            other => vec![(other.text().unwrap_or_default().trim_matches(['\r', '\n']).to_owned(), false)],
        };
        let (mut left, mut all) = (MOST_LETTERS, true);
        for (words, _) in &mut parts {
            if let Some((end, _)) = words.char_indices().nth(left) {
                words.truncate(end);
                all = false;
            }
            left -= words.chars().count().min(left);
        }
        parts.retain(|(words, _)| !words.is_empty());
        Whole { parts, all }
    }

    /// Where a link goes, as a browser wants it.
    pub fn address(&self) -> Option<String> {
        let Body::Link(text) = &self.body else { return None };
        let link = text.trim();
        Some(if link.get(..4).is_some_and(|start| start.eq_ignore_ascii_case("www.")) { format!("https://{link}") } else { link.to_owned() })
    }

    /// How much room it takes, with what's in files of its own.
    pub fn bytes(&self) -> u64 {
        self.body.weight() as u64 + self.styled + if let Body::Picture { bytes, .. } = self.body { bytes } else { 0 }
    }

    /// What it is, in a word.
    pub fn kind(&self) -> &'static str {
        match self.body {
            Body::Text(_) => "Text",
            Body::Link(_) => "Link",
            Body::Colour(_) => "Colour",
            Body::Files(_) => "Files",
            Body::Picture { .. } => "Image",
        }
    }
}

/// The first line with something on it, and no more of it than could ever be in view.
fn first_line(text: &str) -> String {
    let line = text.lines().find(|line| !line.trim().is_empty()).unwrap_or_default();
    let line = line.trim_start();
    let start = &line[..line.char_indices().nth(200).map_or(line.len(), |(end, _)| end)];
    let mut out = String::with_capacity(start.len());
    for word in start.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// A link's site, and what comes after it. A name and password in front of the site are left out.
fn site(link: &str) -> (String, String) {
    let link = link.trim();
    let rest = link.split_once("://").map_or(link, |(_, rest)| rest);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(end);
    let host = host.rsplit('@').next().unwrap_or(host);
    let bare = host.get(..4).filter(|start| start.eq_ignore_ascii_case("www.")).map_or(host, |_| &host[4..]);
    (bare.to_owned(), if path == "/" { String::new() } else { path.chars().take(200).collect() })
}

pub fn is_link(text: &str) -> bool {
    let text = text.trim();
    if text.len() > 8192 || text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let starts = |with: &str| text.get(..with.len()).is_some_and(|start| start.eq_ignore_ascii_case(with));
    let known = starts("https://") || starts("http://");
    if !known && !starts("www.") {
        return false;
    }
    let (host, _) = site(text);
    let name = host.split(':').next().unwrap_or_default();
    let dotted = name.split('.').count() > 1 && name.split('.').all(|part| !part.is_empty());
    dotted || (known && (name.eq_ignore_ascii_case("localhost") || host.starts_with('[')))
}

/// `#1af`, `#11aaff`, both with how solid it is, and what style sheets write as `rgb(…)` and `hsl(…)`.
pub fn is_colour(text: &str) -> bool {
    let text = text.trim();
    if let Some(digits) = text.strip_prefix('#') {
        return matches!(digits.len(), 3 | 4 | 6 | 8) && digits.bytes().all(|b| b.is_ascii_hexdigit());
    }
    if text.len() > 64 {
        return false;
    }
    let small = text.to_lowercase();
    let Some(inside) = ["rgba(", "rgb(", "hsla(", "hsl("].iter().find_map(|start| small.strip_prefix(start)).and_then(|rest| rest.strip_suffix(')')) else { return false };
    let parts: Vec<&str> = inside.split([',', ' ', '/']).filter(|part| !part.is_empty()).collect();
    matches!(parts.len(), 3 | 4) && parts.iter().all(|part| part.trim_end_matches('%').trim_end_matches("deg").parse::<f32>().is_ok_and(f32::is_finite))
}

/// The colour that's written there: red, green, blue and how solid it is. None if it isn't one.
pub fn rgb(text: &str) -> Option<[u8; 4]> {
    let text = text.trim();
    if !is_colour(text) {
        return None;
    }
    if let Some(digits) = text.strip_prefix('#') {
        let one = |at: usize| u8::from_str_radix(&digits[at..at + 1], 16).ok().map(|digit| digit * 17);
        let two = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
        return Some(match digits.len() {
            3 => [one(0)?, one(1)?, one(2)?, 255],
            4 => [one(0)?, one(1)?, one(2)?, one(3)?],
            6 => [two(0)?, two(2)?, two(4)?, 255],
            _ => [two(0)?, two(2)?, two(4)?, two(6)?],
        });
    }
    let small = text.to_lowercase();
    let (name, inside) = small.strip_suffix(')')?.split_once('(')?;
    let parts: Vec<&str> = inside.split([',', ' ', '/']).filter(|part| !part.is_empty()).collect();
    let number = |part: &str| part.trim_end_matches('%').trim_end_matches("deg").parse::<f32>().ok();
    // As a part of the whole, which is `most` without a percent sign.
    let part = |at: usize, most: f32| number(parts[at]).map(|value| (value / if parts[at].ends_with('%') { 100.0 } else { most }).clamp(0.0, 1.0));
    let solid = if parts.len() > 3 { part(3, 1.0)? } else { 1.0 };
    let byte = |value: f32| (value * 255.0).round() as u8;
    if name.starts_with("rgb") {
        return Some([byte(part(0, 255.0)?), byte(part(1, 255.0)?), byte(part(2, 255.0)?), byte(solid)]);
    }
    let (hue, full, light) = (number(parts[0])?.rem_euclid(360.0) / 30.0, part(1, 100.0)?, part(2, 100.0)?);
    let far = full * light.min(1.0 - light);
    let one = |start: f32| {
        let at = (start + hue) % 12.0;
        byte(light - far * (at - 3.0).min(9.0 - at).clamp(-1.0, 1.0))
    };
    Some([one(0.0), one(8.0), one(4.0), byte(solid)])
}

/// The same colour as a style sheet's `hsl` has it: degrees, and two percentages.
pub fn hsl([r, g, b]: [u8; 3]) -> (u16, u8, u8) {
    let [r, g, b] = [r, g, b].map(|part| f32::from(part) / 255.0);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let (light, far) = ((most + least) / 2.0, most - least);
    let percent = |part: f32| (part * 100.0).round() as u8;
    if far == 0.0 {
        return (0, 0, percent(light));
    }
    let hue = if most == r { (g - b) / far } else if most == g { (b - r) / far + 2.0 } else { (r - g) / far + 4.0 };
    ((hue * 60.0).rem_euclid(360.0).round() as u16 % 360, percent(far / (1.0 - (2.0 * light - 1.0).abs())), percent(light))
}

/// How long ago, in words.
pub fn ago_in_words(at: u64, now: u64) -> String {
    let some = |many: u64, of: &str| format!("{many} {of}{} ago", if many == 1 { "" } else { "s" });
    match now.saturating_sub(at) {
        0..60 => "Just now".into(),
        gone @ 60..3600 => some(gone / 60, "minute"),
        gone @ 3600..86400 => some(gone / 3600, "hour"),
        gone => some(gone / 86400, "day"),
    }
}

/// How long ago, as short as it gets.
pub fn ago(at: u64, now: u64) -> String {
    match now.saturating_sub(at) {
        0..60 => "now".into(),
        gone @ 60..3600 => format!("{}m", gone / 60),
        gone @ 3600..86400 => format!("{}h", gone / 3600),
        gone => format!("{}d", gone / 86400),
    }
}
