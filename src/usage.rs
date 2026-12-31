//! Remembers what gets opened, so frequent and recent apps rise to the top.

use std::collections::HashMap;
use std::path::Path;

const DAY: u64 = 24 * 60 * 60;

#[derive(Default, Debug, PartialEq)]
pub struct Usage {
    items: HashMap<String, (u32, u64)>,
}

impl Usage {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .map(|t| Self::parse(&t))
            .unwrap_or_default()
    }

    /// One line per app: count, last use in Unix seconds, and id, separated by tabs.
    fn parse(text: &str) -> Self {
        let line = |l: &str| {
            let mut parts = l.splitn(3, '\t');
            let count = parts.next()?.parse().ok()?;
            let last = parts.next()?.parse().ok()?;
            Some((parts.next()?.to_owned(), (count, last)))
        };
        Self {
            items: text.lines().filter_map(line).collect(),
        }
    }

    fn to_text(&self) -> String {
        self.items
            .iter()
            .map(|(id, (count, last))| format!("{count}\t{last}\t{id}\n"))
            .collect()
    }

    pub fn save(&self, path: &Path) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, self.to_text());
    }

    pub fn record(&mut self, id: &str, now: u64) {
        let item = self.items.entry(id.to_owned()).or_default();
        item.0 = item.0.saturating_add(1);
        item.1 = now;
    }

    /// Up to 250 points: enough to reorder similar matches, not to beat a far better one.
    pub fn bonus(&self, id: &str, now: u64) -> i32 {
        let Some(&(count, last)) = self.items.get(id) else {
            return 0;
        };
        let often = (f64::from(count) + 1.0).log2() * 30.0;
        let recent = match now.saturating_sub(last) {
            age if age < DAY => 100.0,
            age if age < 7 * DAY => 60.0,
            age if age < 30 * DAY => 25.0,
            _ => 0.0,
        };
        (often.min(150.0) + recent) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn use_raises_the_bonus_and_time_lowers_it() {
        let mut u = Usage::default();
        assert_eq!(u.bonus("a", 0), 0);
        u.record("a", 1000);
        let once = u.bonus("a", 1000);
        u.record("a", 1000);
        assert!(u.bonus("a", 1000) > once);
        assert!(u.bonus("a", 1000 + 60 * DAY) < once);
    }

    #[test]
    fn roundtrip_and_bad_lines() {
        let mut u = Usage::default();
        u.record("some\\app id!x", 5);
        assert_eq!(Usage::parse(&u.to_text()), u);
        assert_eq!(Usage::parse("garbage\n1\t2\n"), Usage::default());
    }
}
