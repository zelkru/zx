//! File search patterns, in the style of fzf.
//!
//! Words match in any order, on the name or anywhere in the path. `'word` matches exactly,
//! `^word` at the start of the name, `word$` or `*word` at the end, and `!word` leaves out.

use crate::text::fold;

pub const SEPARATOR: u8 = std::path::MAIN_SEPARATOR as u8;
/// Longest text the scattered matcher looks at. Longer paths keep their end.
const WINDOW: usize = 320;
const NOTHING: i32 = i32::MIN / 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Fuzzy,
    Exact,
    Start,
    End,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    /// Folded, with the separator of the system.
    pub text: String,
    pub kind: Kind,
    pub exclude: bool,
    /// The letters a name needs for this word to be written out in it.
    pub letters: u32,
}

pub fn parse(query: &str) -> Vec<Word> {
    query.split_whitespace().filter_map(word).collect()
}

fn word(raw: &str) -> Option<Word> {
    let (exclude, raw) = raw.strip_prefix('!').map_or((false, raw), |rest| (true, rest));
    let (kind, raw) = if let Some(rest) = raw.strip_prefix('\'') {
        (Kind::Exact, rest)
    } else if let Some(rest) = raw.strip_prefix('^') {
        (Kind::Start, rest)
    } else if let Some(rest) = raw.strip_prefix('*') {
        (Kind::End, rest)
    } else if let Some(rest) = raw.strip_suffix('$').filter(|rest| !rest.is_empty()) {
        (Kind::End, rest)
    } else {
        (if exclude { Kind::Exact } else { Kind::Fuzzy }, raw)
    };
    let text = fold(raw).replace(['/', '\\'], std::path::MAIN_SEPARATOR_STR);
    let letters = letters(text.as_bytes());
    (!text.is_empty()).then_some(Word {
        text,
        kind,
        exclude,
        letters,
    })
}

impl Word {
    pub fn has_separator(&self) -> bool {
        self.text.as_bytes().contains(&SEPARATOR)
    }

    /// Points for the word written out in a name, by where it appears.
    pub fn points(&self, name: &[u8]) -> Option<i32> {
        let word = self.text.as_bytes();
        match self.kind {
            Kind::Start => name.get(..word.len())?.eq_ignore_ascii_case(word).then_some(800),
            Kind::End => {
                let start = name.len().checked_sub(word.len())?;
                name[start..].eq_ignore_ascii_case(word).then_some(600)
            }
            _ => points(name, word),
        }
    }
}

/// Which letters appear in a folded text, one bit each. Comparing two of these rules out
/// most names without reading them.
pub fn letters(text: &[u8]) -> u32 {
    text.iter().fold(0, |bits, byte| {
        bits | match byte.to_ascii_lowercase() {
            c @ b'a'..=b'z' => 1 << (c - b'a'),
            b'0'..=b'4' => 1 << 26,
            b'5'..=b'9' => 1 << 27,
            b'.' => 1 << 28,
            b'_' | b'-' => 1 << 29,
            0x80.. => 1 << 30,
            _ => 1 << 31,
        }
    })
}

/// Whole name, with or without extension, then start, start of a word, and anywhere.
fn points(name: &[u8], word: &[u8]) -> Option<i32> {
    let first = *word.first()?;
    let last = name.len().checked_sub(word.len())?;
    let mut middle = false;
    for i in 0..=last {
        if name[i].to_ascii_lowercase() != first || !name[i..i + word.len()].eq_ignore_ascii_case(word) {
            continue;
        }
        if i == 0 {
            let rest = &name[word.len()..];
            let whole = rest.is_empty() || (rest[0] == b'.' && !rest[1..].contains(&b'.'));
            return Some(if whole { 1000 } else { 800 });
        }
        if boundary(name, i) > 0 {
            return Some(600);
        }
        middle = true;
    }
    middle.then_some(400)
}

/// Continues matching `word` through `text`, letter by letter. `done` letters were matched
/// before. Returns how many are matched after.
pub fn advance(word: &[u8], mut done: u8, text: &[u8]) -> u8 {
    for byte in text {
        if done as usize == word.len() {
            break;
        }
        done += u8::from(byte.to_ascii_lowercase() == word[done as usize]);
    }
    done
}

/// How well the letters of `word` line up in `text`, from 0 to 100. Letters that start
/// words or follow each other count more, and gaps count against. This is the scoring
/// idea of fzf: the best alignment wins, not the first one.
pub fn scattered(word: &[u8], text: &[u8]) -> Option<i32> {
    let text = &text[text.len().saturating_sub(WINDOW)..];
    if word.len() < 2 || word.len() > text.len() {
        return None;
    }
    // For each position: the best score with the current letter exactly here, and the
    // best score with it here or earlier, minus the gap since.
    let mut here = [NOTHING; WINDOW + 1];
    let mut carried = [NOTHING; WINDOW + 1];
    let mut best = NOTHING;
    for (i, letter) in word.iter().enumerate() {
        let (mut diagonal_here, mut diagonal_carried) = (NOTHING, NOTHING);
        best = NOTHING;
        for (j, byte) in text.iter().enumerate() {
            let mut score = NOTHING;
            if byte.to_ascii_lowercase() == *letter {
                let bonus = boundary(text, j);
                score = if i == 0 {
                    16 + bonus * 2
                } else {
                    (diagonal_here + 8).max(diagonal_carried) + 16 + bonus
                };
            }
            diagonal_here = std::mem::replace(&mut here[j + 1], score);
            let gap = (score - 3).max(carried[j] - 1);
            diagonal_carried = std::mem::replace(&mut carried[j + 1], gap);
            best = best.max(score);
        }
    }
    // A run from the start of a word scores the most this shape can reach.
    let perfect = 24 * word.len() as i32 + 8;
    (best > 0).then(|| (best * 100 / perfect).min(100))
}

/// Extra weight for a letter that starts a word.
fn boundary(text: &[u8], at: usize) -> i32 {
    let Some(before) = at.checked_sub(1).map(|i| text[i]) else {
        return 8;
    };
    let byte = text[at];
    if before.is_ascii() && !before.is_ascii_alphanumeric() {
        if byte.is_ascii_alphanumeric() || !byte.is_ascii() {
            8
        } else {
            0
        }
    } else if before.is_ascii_lowercase() && byte.is_ascii_uppercase() {
        7
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing() {
        let kinds: Vec<_> = parse("a 'b ^c d$ *.pdf !e !^f ! $")
            .into_iter()
            .map(|w| (w.text, w.kind, w.exclude))
            .collect();
        let expected = [
            ("a", Kind::Fuzzy, false),
            ("b", Kind::Exact, false),
            ("c", Kind::Start, false),
            ("d", Kind::End, false),
            (".pdf", Kind::End, false),
            ("e", Kind::Exact, true),
            ("f", Kind::Start, true),
            ("$", Kind::Fuzzy, false),
        ]
        .map(|(t, k, e)| (t.to_owned(), k, e));
        assert_eq!(kinds, expected);
    }

    #[test]
    fn exact_points() {
        let points = |word: &str, name: &str| parse(word)[0].points(name.as_bytes());
        assert_eq!(points("report", "Report.pdf"), Some(1000));
        assert_eq!(points("report", "reports.old.pdf"), Some(800));
        assert_eq!(points("report", "myReport.pdf"), Some(600));
        assert_eq!(points("port", "report.pdf"), Some(400));
        assert_eq!(points("^port", "report.pdf"), None);
        assert_eq!(points(".pdf$", "report.PDF"), Some(600));
        assert_eq!(points("longer", "long"), None);
    }

    #[test]
    fn scattered_prefers_tight_matches_and_word_starts() {
        let score = |word: &str, text: &str| scattered(word.as_bytes(), text.as_bytes());
        assert_eq!(score("read", "readme.md"), Some(100));
        assert!(score("rdme", "README.md") > score("rdme", "road map edited.md"));
        assert!(score("vsc", "Visual Studio Code") > score("vsc", "invoscope.c"));
        assert_eq!(score("xyz", "readme.md"), None);
        assert_eq!(score("ab", "ba"), None);
        // The best alignment is found even when an earlier, worse one exists.
        assert_eq!(score("foo", "f_o_x/foo"), Some(100));
        assert!(score("main", &format!("{}/main.rs", "x".repeat(2000))).is_some());
    }

    #[test]
    fn advancing_across_parts() {
        let done = advance(b"jotmain", 0, b"code");
        let done = advance(b"jotmain", done, b"Jot");
        assert_eq!(done, 3);
        assert_eq!(advance(b"jotmain", done, b"main.rs"), 7);
    }
}
