//! Turns what was typed into what to search, and web text into URLs.

use crate::config::Config;

#[derive(Debug, PartialEq, Eq)]
pub enum Query<'a> {
    Empty,
    /// Apps and math.
    Main(&'a str),
    Files(&'a str),
    Web(&'a str),
    Help,
}

/// A prefix only counts when a space follows it, so `.net` still searches for apps.
pub fn parse<'a>(input: &'a str, config: &Config) -> Query<'a> {
    let input = input.trim_start();
    if let Some(rest) = after_prefix(input, &config.files_prefix) {
        return Query::Files(rest);
    }
    if let Some(rest) = after_prefix(input, &config.web_prefix) {
        return Query::Web(rest);
    }
    match input.trim_end() {
        "" => Query::Empty,
        "?" => Query::Help,
        text => Query::Main(text),
    }
}

fn after_prefix<'a>(input: &'a str, prefix: &str) -> Option<&'a str> {
    if prefix.is_empty() {
        return None;
    }
    input.strip_prefix(prefix)?.strip_prefix(' ').map(str::trim)
}

/// The address to open: the text itself when it is one, or a search for it.
pub fn web_url(text: &str, search_url: &str) -> String {
    if is_address(text) {
        return if text.contains("://") {
            text.to_owned()
        } else {
            format!("https://{text}")
        };
    }
    search_url.replace("{}", &encode(text))
}

pub fn is_address(text: &str) -> bool {
    if text.contains(char::is_whitespace) {
        return false;
    }
    if let Some(rest) = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")) {
        return !rest.is_empty();
    }
    let host = text.split(['/', '?', '#']).next().unwrap_or_default();
    let (name, port) = host.split_once(':').unwrap_or((host, "0"));
    if port.parse::<u16>().is_err() {
        return false;
    }
    let labels: Vec<&str> = name.split('.').collect();
    let valid = labels
        .iter()
        .all(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-'));
    let top = labels.last().copied().unwrap_or_default();
    valid && labels.len() > 1 && top.len() > 1 && top.chars().all(char::is_alphabetic)
}

fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// One line of the help: what to type or press, and what it does.
pub struct Tip {
    pub keys: String,
    pub meaning: &'static str,
    pub choose: Choose,
}

/// What choosing a line of the help does.
pub enum Choose {
    Nothing,
    /// Puts an example in the search box.
    Try(String),
    ChangeHotkey,
}

/// The help, with the prefixes and the hotkey as configured.
pub fn help(config: &Config) -> Vec<Tip> {
    let mut tips = vec![
        typed("name".into(), "open an app", String::new()),
        typed("12*(3+4)".into(), "do math, Enter copies it", "12*(3+4)".into()),
    ];
    let web = &config.web_prefix;
    if !web.is_empty() {
        tips.push(typed(
            format!("{web} text"),
            "search the web or open an address",
            format!("{web} "),
        ));
    }
    let files = &config.files_prefix;
    if !files.is_empty() {
        for (text, meaning, example) in [
            ("name", "find files and folders", ""),
            ("folder name", "words in any order, folders count", ""),
            ("*.pdf", "ends with", "*.pdf"),
            ("^name", "starts with", "^"),
            ("'name", "exactly this, no fuzzy matching", "'"),
            ("name !old", "leave out", ""),
        ] {
            tips.push(typed(format!("{files} {text}"), meaning, format!("{files} {example}")));
        }
    }
    for (keys, meaning) in [
        ("Enter", "open"),
        ("Ctrl+Enter", "show in its folder"),
        ("Ctrl+Shift+Enter", "run as administrator"),
        ("Up, Down, Tab", "move"),
        ("Esc", "close"),
    ] {
        tips.push(Tip {
            keys: keys.to_owned(),
            meaning,
            choose: Choose::Nothing,
        });
    }
    tips.push(Tip {
        keys: shown(&config.hotkey),
        meaning: "open zx, Enter here to change it",
        choose: Choose::ChangeHotkey,
    });
    tips
}

/// A hotkey as people write it: `Win+S`.
pub fn shown(hotkey: &str) -> String {
    let keys: Vec<String> = hotkey.split('+').map(|key| capitalized(key.trim())).collect();
    keys.join("+")
}

fn capitalized(key: &str) -> String {
    let mut letters = key.chars();
    letters.next().map_or(String::new(), |first| {
        first
            .to_uppercase()
            .chain(letters.flat_map(char::to_lowercase))
            .collect()
    })
}

fn typed(keys: String, meaning: &'static str, example: String) -> Tip {
    Tip {
        keys,
        meaning,
        choose: Choose::Try(example),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_need_a_space() {
        let c = Config::default();
        assert_eq!(parse("! report", &c), Query::Files("report"));
        assert_eq!(parse(". weather", &c), Query::Web("weather"));
        assert_eq!(parse(".net", &c), Query::Main(".net"));
        assert_eq!(parse("!", &c), Query::Main("!"));
        assert_eq!(parse("  ", &c), Query::Empty);
        assert_eq!(parse("! ", &c), Query::Files(""));
        assert_eq!(parse("?", &c), Query::Help);
        assert_eq!(parse("?a", &c), Query::Main("?a"));
    }

    #[test]
    fn prefixes_can_change() {
        let c = Config {
            files_prefix: "f".into(),
            web_prefix: String::new(),
            ..Config::default()
        };
        assert_eq!(parse("f report", &c), Query::Files("report"));
        assert_eq!(parse("firefox", &c), Query::Main("firefox"));
        assert_eq!(parse(" x", &c), Query::Main("x"));
    }

    #[test]
    fn addresses_open_and_text_searches() {
        let s = "https://example.com/?q={}";
        assert_eq!(web_url("github.com/zelkru", s), "https://github.com/zelkru");
        assert_eq!(web_url("http://localhost:3000", s), "http://localhost:3000");
        assert_eq!(
            web_url("c++ & más", s),
            "https://example.com/?q=c%2B%2B%20%26%20m%C3%A1s"
        );
        assert_eq!(web_url("3.14", s), "https://example.com/?q=3.14");
        assert_eq!(
            web_url("file:///c:/x", s),
            "https://example.com/?q=file%3A%2F%2F%2Fc%3A%2Fx"
        );
    }

    #[test]
    fn help_follows_the_config() {
        let c = Config {
            files_prefix: "f".into(),
            web_prefix: String::new(),
            hotkey: "alt+space".into(),
            ..Config::default()
        };
        let keys: Vec<String> = help(&c).into_iter().map(|t| t.keys).collect();
        assert!(keys.contains(&"f *.pdf".to_owned()));
        assert!(keys.contains(&"Alt+Space".to_owned()));
        assert!(!keys.iter().any(|k| k.ends_with(" text")));
    }

    #[test]
    fn help_survives_a_bad_hotkey() {
        for hotkey in ["", "+", "win+", "win+ñ"] {
            help(&Config {
                hotkey: hotkey.into(),
                ..Config::default()
            });
        }
    }
}
