//! Case and accent folding, and the fuzzy matcher used for apps.

/// Lowercases a character and strips Latin accents. Always one character in, one out,
/// so positions in the folded text are also positions in the original.
pub fn fold_char(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    let lower = c.to_lowercase().next().unwrap_or(c);
    match lower {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' => 'i',
        'ł' | 'ĺ' | 'ļ' | 'ľ' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'ţ' | 'ť' => 't',
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        other => other,
    }
}

pub fn fold(text: &str) -> String {
    text.chars().map(fold_char).collect()
}

/// Scores from here up contain the searched text or its initials. Lower ones only have
/// the letters scattered around.
pub const CLEAR_MATCH: i32 = 350;

/// A match: how good it is, and which characters of the name matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    pub score: i32,
    pub positions: Vec<usize>,
}

/// Matches a query against a name. Every word of the query has to match on its own,
/// in this order of preference: start of the name, start of a word, initials,
/// anywhere, and scattered letters.
pub fn fuzzy(query: &str, name: &str) -> Option<Match> {
    let original: Vec<char> = name.chars().collect();
    let folded: Vec<char> = original.iter().copied().map(fold_char).collect();
    let starts = word_starts(&original);

    let whole: Vec<char> = query.trim().chars().map(fold_char).collect();
    if whole.is_empty() {
        return None;
    }
    let mut result = match_word(&whole, &folded, &starts).or_else(|| {
        let words: Vec<&[char]> = whole.split(|c| c.is_whitespace()).filter(|w| !w.is_empty()).collect();
        if words.len() < 2 {
            return None;
        }
        let mut total = Match {
            score: 0,
            positions: Vec::new(),
        };
        for word in &words {
            let m = match_word(word, &folded, &starts)?;
            total.score += m.score;
            total.positions.extend(m.positions);
        }
        total.score /= words.len() as i32;
        Some(total)
    })?;
    if whole.len() == folded.len() && result.score >= 1000 {
        result.score += 200;
    }
    // Between equal matches, the shorter name is the closer one.
    result.score -= (folded.len() as i32).min(60);
    result.positions.sort_unstable();
    result.positions.dedup();
    Some(result)
}

/// Marks where words begin: after a separator, at a capital, or where digits begin.
fn word_starts(name: &[char]) -> Vec<bool> {
    (0..name.len())
        .map(|i| {
            let c = name[i];
            if !c.is_alphanumeric() {
                return false;
            }
            let Some(prev) = i.checked_sub(1).map(|p| name[p]) else {
                return true;
            };
            !prev.is_alphanumeric()
                || (c.is_uppercase() && prev.is_lowercase())
                || (c.is_ascii_digit() && !prev.is_ascii_digit())
        })
        .collect()
}

fn match_word(word: &[char], name: &[char], starts: &[bool]) -> Option<Match> {
    let mut anywhere = None;
    for i in 0..(name.len() + 1).saturating_sub(word.len()) {
        if name[i..i + word.len()] == *word {
            let positions = (i..i + word.len()).collect();
            if i == 0 {
                return Some(Match { score: 1000, positions });
            }
            if starts[i] {
                return Some(Match {
                    score: 800 - i.min(50) as i32,
                    positions,
                });
            }
            anywhere.get_or_insert(Match {
                score: 500 - i.min(50) as i32,
                positions,
            });
        }
    }

    let initials: Vec<usize> = (0..name.len()).filter(|&i| starts[i]).collect();
    if word.len() >= 2 && word.len() <= initials.len() && word.iter().zip(&initials).all(|(c, &i)| *c == name[i]) {
        return Some(Match {
            score: 700,
            positions: initials[..word.len()].to_vec(),
        });
    }
    if anywhere.is_some() {
        return anywhere;
    }
    scattered(word, name, starts)
}

/// The characters of a file name that match the words of a file search.
pub fn highlight(words: &[&str], name: &str) -> Vec<usize> {
    let original: Vec<char> = name.chars().collect();
    let folded: Vec<char> = original.iter().copied().map(fold_char).collect();
    let starts = word_starts(&original);
    let mut positions: Vec<usize> = words
        .iter()
        .filter_map(|word| match_word(&word.chars().collect::<Vec<_>>(), &folded, &starts))
        .flat_map(|m| m.positions)
        .collect();
    positions.sort_unstable();
    positions.dedup();
    positions
}

/// Letters in order with gaps. The first has to start a word, which keeps noise out.
fn scattered(word: &[char], name: &[char], starts: &[bool]) -> Option<Match> {
    if word.len() < 2 {
        return None;
    }
    let mut best: Option<Match> = None;
    for first in (0..name.len()).filter(|&i| starts[i] && name[i] == word[0]) {
        let mut positions = vec![first];
        let mut at = first + 1;
        for c in &word[1..] {
            let Some(next) = (at..name.len()).find(|&i| name[i] == *c) else {
                break;
            };
            positions.push(next);
            at = next + 1;
        }
        if positions.len() != word.len() {
            continue;
        }
        let gaps = (positions[positions.len() - 1] - first + 1 - word.len()) as i32;
        let score = 300 - gaps * 12;
        if score > 100 && best.as_ref().is_none_or(|b| score > b.score) {
            best = Some(Match { score, positions });
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn best<'a>(query: &str, names: &[&'a str]) -> &'a str {
        names
            .iter()
            .filter_map(|n| fuzzy(query, n).map(|m| (m.score, *n)))
            .max_by_key(|(s, _)| *s)
            .unwrap()
            .1
    }

    #[test]
    fn folding_ignores_case_and_accents() {
        assert_eq!(fold("Configuración ÑANDÚ"), "configuracion nandu");
        assert_eq!(fold("Ł").chars().count(), 1);
    }

    #[test]
    fn prefers_prefix_then_word_then_middle() {
        assert_eq!(
            best("code", &["Barcode", "Visual Studio Code", "Code Runner"]),
            "Code Runner"
        );
        assert_eq!(best("code", &["Barcode", "Visual Studio Code"]), "Visual Studio Code");
        assert_eq!(best("steam", &["Steam Support Center", "Steam"]), "Steam");
    }

    #[test]
    fn matches_initials() {
        let m = fuzzy("vsc", "Visual Studio Code").unwrap();
        assert_eq!(m.positions, [0, 7, 14]);
        assert!(fuzzy("pt", "PowerToys").is_some());
    }

    #[test]
    fn matches_scattered_letters_and_separate_words() {
        assert!(fuzzy("frfx", "Firefox").unwrap().score < CLEAR_MATCH);
        assert!(fuzzy("fox", "Firefox").unwrap().score >= CLEAR_MATCH);
        assert!(fuzzy("studio vis", "Visual Studio").is_some());
        assert!(fuzzy("studio nope", "Visual Studio").is_none());
    }

    #[test]
    fn highlights_every_word() {
        assert_eq!(highlight(&["md", "read"], "README.md"), [0, 1, 2, 3, 7, 8]);
        assert_eq!(highlight(&["rdme", "zzz"], "README.md"), [0, 3, 4, 5]);
    }

    #[test]
    fn rejects_noise() {
        assert!(fuzzy("xyz", "Firefox").is_none());
        assert!(fuzzy("", "Firefox").is_none());
        assert!(fuzzy("firefoxes", "Firefox").is_none());
    }
}
