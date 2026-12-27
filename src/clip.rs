//! One copy, what kind it is, and how it's shown on a line.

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
    /// Whether all of these words, in small letters, are somewhere in it or in the name of the program it's from.
    pub fn has(&self, words: &[String]) -> bool {
        if words.is_empty() {
            return true;
        }
        let source = self.source.name.to_lowercase();
        let mut inside = match &self.body {
            Body::Files(paths) => paths.join("\n").to_lowercase(),
            Body::Picture { .. } => "image picture".into(),
            other => other.text().unwrap_or_default().to_lowercase(),
        };
        let all = words.iter().all(|word| inside.contains(word) || source.contains(word));
        inside.zeroize();
        all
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

/// The first line with something on it, and no more of it than could ever be in view.
fn first_line(text: &str) -> String {
    let line = text.lines().find(|line| !line.trim().is_empty()).unwrap_or_default();
    let start: String = line.trim_start().chars().take(200).collect();
    start.split_whitespace().collect::<Vec<_>>().join(" ")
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
    let small = text.get(..8.min(text.len())).map(str::to_lowercase).unwrap_or_default();
    let known = small.starts_with("https://") || small.starts_with("http://");
    if !known && !small.starts_with("www.") {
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

/// How long ago, as short as it gets.
pub fn ago(at: u64, now: u64) -> String {
    match now.saturating_sub(at) {
        0..60 => "now".into(),
        gone @ 60..3600 => format!("{}m", gone / 60),
        gone @ 3600..86400 => format!("{}h", gone / 3600),
        gone => format!("{}d", gone / 86400),
    }
}
