//! User configuration, stored at `~/.config/zx/config.toml`.

use serde::Deserialize;
use std::path::PathBuf;

/// Written when the config is first opened, so every option is visible.
pub const TEMPLATE: &str = include_str!("../assets/config.toml");

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub hotkey: String,
    pub files_prefix: String,
    pub web_prefix: String,
    /// `{}` is replaced with the search text.
    pub search_url: String,
    pub font: String,
    pub font_size: f32,
    pub width: f32,
    pub rows: usize,
    /// Folders that are never indexed: full paths, or bare names to skip everywhere.
    pub exclude: Vec<String>,
    pub colors: Colors,
}

/// The Ash palette: https://github.com/zelkru/ash
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Colors {
    pub background: Color,
    pub raised: Color,
    pub selection: Color,
    pub text: Color,
    pub bright: Color,
    pub muted: Color,
    pub accent: Color,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: "win+s".into(),
            files_prefix: "!".into(),
            web_prefix: ".".into(),
            search_url: "https://www.google.com/search?q={}".into(),
            font: "IosevkaTerm Nerd Font Mono".into(),
            font_size: 18.0,
            width: 640.0,
            rows: 8,
            exclude: vec!["$Recycle.Bin".into(), "System Volume Information".into()],
            colors: Colors::default(),
        }
    }
}

impl Default for Colors {
    fn default() -> Self {
        Self {
            background: Color(0x000000),
            raised: Color(0x141414),
            selection: Color(0x303030),
            text: Color(0xd8d8d8),
            bright: Color(0xf8f8f8),
            muted: Color(0x7f7f7f),
            accent: Color(0x6a9fb5),
        }
    }
}

/// An RGB color, written as `"#rrggbb"`.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(try_from = "String")]
pub struct Color(pub u32);

impl TryFrom<String> for Color {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        text.strip_prefix('#')
            .filter(|hex| hex.len() == 6)
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .map(Color)
            .ok_or_else(|| format!("bad color {text:?}, use \"#rrggbb\""))
    }
}

impl Config {
    /// `ZX_CONFIG` overrides the location, for testing without touching the real one.
    pub fn path() -> Option<PathBuf> {
        if let Some(p) = std::env::var_os("ZX_CONFIG") {
            return Some(PathBuf::from(p));
        }
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
        Some(PathBuf::from(home).join(".config").join("zx").join("config.toml"))
    }

    /// Reads the file. A missing file means defaults, a broken one is an error to show.
    pub fn load() -> Result<Self, String> {
        match Self::path().map(std::fs::read_to_string) {
            Some(Ok(text)) => Self::parse(&text),
            _ => Ok(Self::default()),
        }
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut config: Self = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        Hotkey::parse(&config.hotkey)?;
        config.font_size = config.font_size.clamp(10.0, 40.0);
        config.width = config.width.clamp(320.0, 1600.0);
        config.rows = config.rows.clamp(1, 20);
        Ok(config)
    }

    /// Writes a new hotkey to the file and leaves the rest as it was.
    pub fn save_hotkey(hotkey: &str) -> Result<(), String> {
        let path = Self::path().ok_or("no home folder")?;
        let text = std::fs::read_to_string(&path).unwrap_or_else(|_| TEMPLATE.into());
        let _ = path.parent().map(std::fs::create_dir_all);
        std::fs::write(&path, replace_hotkey(&text, hotkey)).map_err(|e| e.to_string())
    }

    pub fn modified() -> Option<std::time::SystemTime> {
        std::fs::metadata(Self::path()?).ok()?.modified().ok()
    }
}

/// Changes the hotkey line of a config file, or adds one at the top.
fn replace_hotkey(text: &str, hotkey: &str) -> String {
    let setting = format!("hotkey = \"{hotkey}\"");
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let own = lines
        .iter()
        .take_while(|line| !line.trim_start().starts_with('['))
        .position(|line| line.split('=').next().is_some_and(|name| name.trim() == "hotkey"));
    match own {
        Some(at) => {
            let old = lines[at].trim_end_matches('\r');
            let end = &lines[at][old.len()..];
            lines[at] = match old.find('#') {
                Some(comment) => format!("{setting:<width$} {}{end}", &old[comment..], width = comment - 1),
                None => format!("{setting}{end}"),
            };
        }
        None => lines.insert(0, setting),
    }
    lines.join("\n")
}

/// A key with its modifiers. `key` is a Windows virtual key code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hotkey {
    pub win: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: u8,
}

/// Keys with a name of their own, besides letters, digits and F1 to F24.
const KEYS: [(&str, u8); 5] = [
    ("space", 0x20),
    ("tab", 0x09),
    ("enter", 0x0d),
    ("insert", 0x2d),
    ("pause", 0x13),
];

impl Hotkey {
    /// The text `parse` reads back, or nothing if this cannot be a hotkey.
    pub fn name(self) -> Option<String> {
        let key = match self.key {
            key if key.is_ascii_digit() || key.is_ascii_uppercase() => char::from(key).to_ascii_lowercase().to_string(),
            key @ 0x70..=0x87 => format!("f{}", key - 0x6f),
            key => KEYS.iter().find(|(_, code)| *code == key)?.0.to_owned(),
        };
        let modifiers = [
            (self.win, "win"),
            (self.ctrl, "ctrl"),
            (self.alt, "alt"),
            (self.shift, "shift"),
        ];
        let parts: Vec<&str> = modifiers
            .iter()
            .filter(|m| m.0)
            .map(|m| m.1)
            .chain(Some(key.as_str()))
            .collect();
        Some(parts.join("+")).filter(|name| Self::parse(name) == Ok(self))
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut hotkey = Self::default();
        let bad = || format!("bad hotkey {text:?}");
        for part in text.to_ascii_lowercase().split('+').map(str::trim) {
            let key = match part {
                "win" => {
                    hotkey.win = true;
                    continue;
                }
                "ctrl" => {
                    hotkey.ctrl = true;
                    continue;
                }
                "alt" => {
                    hotkey.alt = true;
                    continue;
                }
                "shift" => {
                    hotkey.shift = true;
                    continue;
                }
                _ if let Some((_, code)) = KEYS.iter().find(|(name, _)| *name == part) => *code,
                _ => match part.as_bytes() {
                    [c] if c.is_ascii_alphanumeric() => c.to_ascii_uppercase(),
                    [b'f', digits @ ..] => match std::str::from_utf8(digits).ok().and_then(|d| d.parse::<u8>().ok()) {
                        Some(n @ 1..=24) => 0x6f + n,
                        _ => return Err(bad()),
                    },
                    _ => return Err(bad()),
                },
            };
            if hotkey.key != 0 {
                return Err(bad());
            }
            hotkey.key = key;
        }
        let modified = hotkey.win || hotkey.ctrl || hotkey.alt;
        let special = hotkey.key >= 0x70 || hotkey.key == 0x13;
        // A plain letter would make that letter impossible to type anywhere.
        if hotkey.key != 0 && (modified || special) {
            Ok(hotkey)
        } else {
            Err(bad())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_matches_the_defaults() {
        assert_eq!(Config::parse(TEMPLATE).unwrap(), Config::default());
        assert_eq!(Config::parse("").unwrap(), Config::default());
    }

    #[test]
    fn partial_files_keep_other_defaults() {
        let c = Config::parse("rows = 5\n[colors]\naccent = \"#ff0000\"").unwrap();
        assert_eq!((c.rows, c.colors.accent), (5, Color(0xff0000)));
        assert_eq!(c.colors.text, Colors::default().text);
    }

    #[test]
    fn mistakes_are_reported() {
        for text in ["rows = ", "rowz = 3", "hotkey = \"s\"", "[colors]\ntext = \"red\""] {
            assert!(Config::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn values_are_clamped() {
        assert_eq!(Config::parse("rows = 500").unwrap().rows, 20);
    }

    #[test]
    fn hotkeys() {
        let k = Hotkey::parse("Win+S").unwrap();
        assert!(k.win && !k.ctrl && k.key == b'S');
        assert_eq!(Hotkey::parse("ctrl + alt + space").unwrap().key, 0x20);
        assert_eq!(Hotkey::parse("f12").unwrap().key, 0x7b);
        for bad in ["", "win", "s", "shift+a", "win+a+b", "win+nope", "f25"] {
            assert!(Hotkey::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn hotkey_names_read_back() {
        for name in ["win+s", "ctrl+alt+space", "win+ctrl+alt+shift+f24", "pause", "alt+1"] {
            assert_eq!(Hotkey::parse(name).unwrap().name().as_deref(), Some(name));
        }
        let plain = Hotkey {
            key: b'S',
            ..Hotkey::default()
        };
        let unknown = Hotkey {
            win: true,
            key: 0xba,
            ..Hotkey::default()
        };
        assert_eq!((plain.name(), unknown.name()), (None, None));
    }

    #[test]
    fn saving_a_hotkey_keeps_the_rest() {
        let changed = replace_hotkey(TEMPLATE, "alt+space");
        assert_eq!(
            Config::parse(&changed).unwrap(),
            Config {
                hotkey: "alt+space".into(),
                ..Config::default()
            }
        );
        assert_eq!(changed.lines().count(), TEMPLATE.lines().count());
        assert!(changed.contains("# win, ctrl, alt, shift + a letter"));
        assert_eq!(replace_hotkey(&changed, "win+s"), TEMPLATE);
        assert_eq!(
            replace_hotkey("rows = 5\r\nhotkey=\"f9\"\r\n", "f8"),
            "rows = 5\r\nhotkey = \"f8\"\r\n"
        );
        assert_eq!(
            replace_hotkey("rows = 5\n[colors]\n", "f8"),
            "hotkey = \"f8\"\nrows = 5\n[colors]\n"
        );
    }
}
