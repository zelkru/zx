//! The file index: every name on the drives in two flat arrays, searched by brute force.
//!
//! Names live in one buffer and each entry points to its parent, so a million files cost
//! 16 bytes each plus their names. A parent always comes before its children.

use crate::pattern::{self, Kind, SEPARATOR, Word};
use crate::text::fold;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

const NO_PARENT: u32 = u32::MAX;
const DIR: u16 = 1;
/// Removed, but still in the arrays until the next full scan.
const DEAD: u16 = 2;
/// Inside a folder people rarely look in, so it ranks lower.
const NOISE: u16 = 4;
const NON_ASCII: u16 = 8;
/// The upper bits of the flags count the folders above an entry.
const DEPTH_SHIFT: u16 = 8;
const MOST_DEPTH: u16 = 20;

const MAGIC: &[u8; 8] = b"zxindex3";
const SCAN_THREADS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Entry {
    parent: u32,
    name: u32,
    /// The letters in the name. See `pattern::letters`.
    letters: u32,
    len: u16,
    flags: u16,
}

#[derive(Default, Debug, PartialEq)]
pub struct Index {
    entries: Vec<Entry>,
    names: Vec<u8>,
}

/// How one word matches the path of each folder, by entry id. Files keep zeros.
struct Folders {
    /// Letters matched in order, counting from the root.
    progress: Vec<u8>,
    /// Points of the best folder name along the path.
    points: Vec<u8>,
}

/// How well scattered letters have to line up to count, from 0 to 100.
const NAME_QUALITY: i32 = 60;
const PATH_QUALITY: i32 = 65;
/// More words than anyone types. They have to fit in a 64-bit set.
const MOST_WORDS: usize = 32;
/// Points for a piece of a path, like `src/main`. The most a word outside the name gets.
const ACROSS: i32 = 700;
/// The most a word can score with its letters scattered in the name.
const SCATTERED: i32 = 350;
/// A word found in a folder is worth this much less than in the name.
const FOLDER_SHARE: i32 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
}

/// Folders to skip, by full path or by bare name. Compared folded.
#[derive(Clone, Default, Debug)]
pub struct Exclude {
    paths: Vec<String>,
    names: Vec<String>,
}

impl Exclude {
    pub fn new(rules: &[String]) -> Self {
        let mut exclude = Self::default();
        for rule in rules {
            let rule = fold(rule.trim_end_matches(['\\', '/']));
            if rule.contains(['\\', '/']) {
                exclude.paths.push(rule);
            } else if !rule.is_empty() {
                exclude.names.push(rule);
            }
        }
        exclude
    }

    fn skips(&self, parent: &Path, name: &str) -> bool {
        let folded = fold(name);
        self.names.contains(&folded)
            || self
                .paths
                .iter()
                .any(|p| p.ends_with(&folded) && *p == fold(&parent.join(name).to_string_lossy()))
    }

    /// True when any folder along the path is excluded.
    pub fn covers(&self, path: &str) -> bool {
        let folded = fold(path);
        folded
            .split(['\\', '/'])
            .any(|part| self.names.iter().any(|n| n == part))
            || self.paths.iter().any(|p| {
                folded
                    .strip_prefix(p.as_str())
                    .is_some_and(|r| r.is_empty() || r.starts_with(['\\', '/']))
            })
    }
}

struct Listed {
    name: String,
    is_dir: bool,
}

/// Lists a folder without following links. `None` when it cannot be read.
fn list(dir: &Path, exclude: &Exclude) -> Option<Vec<Listed>> {
    let items = std::fs::read_dir(dir).ok()?;
    Some(
        items
            .flatten()
            .filter_map(|item| {
                let name = item.file_name().to_string_lossy().into_owned();
                let is_dir = item.file_type().is_ok_and(|t| t.is_dir());
                (!(is_dir && exclude.skips(dir, &name))).then_some(Listed { name, is_dir })
            })
            .collect(),
    )
}

fn is_noise(name: &str) -> bool {
    name.starts_with('.') || ["node_modules", "AppData", "ProgramData", "__pycache__"].contains(&name)
}

impl Index {
    /// Walks every root and builds a fresh index.
    pub fn scan(roots: &[String], exclude: &Exclude) -> Self {
        let mut index = Self::default();
        let queue = roots
            .iter()
            .filter_map(|root| {
                let id = index.push(NO_PARENT, root.trim_end_matches(['\\', '/']), true)?;
                Some((id, PathBuf::from(root)))
            })
            .collect();
        let mut index = index.walk(queue, exclude);
        index.entries.shrink_to_fit();
        index.share_names();
        index
    }

    /// Stores repeated names once. Windows alone has the same files many times over.
    fn share_names(&mut self) {
        let old = std::mem::take(&mut self.names);
        let mut seen: HashMap<&[u8], u32> = HashMap::with_capacity(self.entries.len() / 2);
        for entry in &mut self.entries {
            let name = &old[entry.name as usize..][..entry.len as usize];
            entry.name = *seen.entry(name).or_insert_with(|| {
                let offset = self.names.len() as u32;
                self.names.extend_from_slice(name);
                offset
            });
        }
        self.names.shrink_to_fit();
    }

    /// Adds everything below the queued folders, with a few threads sharing the work.
    fn walk(self, queue: Vec<(u32, PathBuf)>, exclude: &Exclude) -> Self {
        let pending = AtomicUsize::new(queue.len());
        let queue = Mutex::new(queue);
        let index = Mutex::new(self);
        std::thread::scope(|scope| {
            for _ in 0..SCAN_THREADS {
                scope.spawn(|| {
                    lower_priority();
                    while pending.load(Ordering::Acquire) > 0 {
                        let next = queue.lock().unwrap().pop();
                        let Some((id, dir)) = next else {
                            std::thread::sleep(std::time::Duration::from_millis(1));
                            continue;
                        };
                        let items = list(&dir, exclude).unwrap_or_default();
                        let mut found = Vec::new();
                        {
                            let mut index = index.lock().unwrap();
                            for item in &items {
                                let child = index.push(id, &item.name, item.is_dir);
                                if let (Some(child), true) = (child, item.is_dir) {
                                    found.push((child, dir.join(&item.name)));
                                }
                            }
                        }
                        pending.fetch_add(found.len(), Ordering::AcqRel);
                        queue.lock().unwrap().extend(found);
                        pending.fetch_sub(1, Ordering::AcqRel);
                    }
                });
            }
        });
        index.into_inner().unwrap()
    }

    fn push(&mut self, parent: u32, name: &str, is_dir: bool) -> Option<u32> {
        let id = u32::try_from(self.entries.len()).ok().filter(|id| *id != NO_PARENT)?;
        let offset = u32::try_from(self.names.len()).ok()?;
        let len = u16::try_from(name.len()).ok()?;
        let inherited = self.entries.get(parent as usize).map_or(0, |p| p.flags & NOISE);
        let depth = self
            .entries
            .get(parent as usize)
            .map_or(0, |p| (p.flags >> DEPTH_SHIFT) + 1);
        let mut flags = inherited | depth.min(MOST_DEPTH) << DEPTH_SHIFT;
        if is_dir {
            flags |= DIR;
            let in_root = self.entries.get(parent as usize).is_some_and(|p| p.parent == NO_PARENT);
            if is_noise(name) || (in_root && name.eq_ignore_ascii_case("Windows")) {
                flags |= NOISE;
            }
        }
        if !name.is_ascii() {
            flags |= NON_ASCII;
        }
        let letters = pattern::letters(fold(name).as_bytes());
        grow(&mut self.names, name.len());
        grow(&mut self.entries, 1);
        self.names.extend_from_slice(name.as_bytes());
        self.entries.push(Entry {
            parent,
            name: offset,
            letters,
            len,
            flags,
        });
        Some(id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn name(&self, entry: &Entry) -> &[u8] {
        &self.names[entry.name as usize..][..entry.len as usize]
    }

    fn name_str(&self, id: u32) -> String {
        String::from_utf8_lossy(self.name(&self.entries[id as usize])).into_owned()
    }

    fn ancestors(&self, id: u32) -> impl Iterator<Item = u32> {
        std::iter::successors(Some(id), |&id| {
            Some(self.entries[id as usize].parent).filter(|p| *p != NO_PARENT)
        })
    }

    pub fn path(&self, id: u32) -> String {
        let mut parts: Vec<String> = self.ancestors(id).map(|id| self.name_str(id)).collect();
        parts.reverse();
        let path = parts.join(std::path::MAIN_SEPARATOR_STR);
        if parts.len() == 1 {
            path + std::path::MAIN_SEPARATOR_STR
        } else {
            path
        }
    }

    /// Finds the best entries for a query.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        let mut hits = Vec::new();
        self.search_in_steps(query, limit, &|| false, |found| hits = found);
        hits
    }

    /// Searches in two steps. Words written out in names and folders come first and are quick
    /// to find. When those do not fill the list, scattered letters are searched as well.
    /// `emit` gets the results so far, always ending with the complete ones, unless
    /// `cancelled` turns true along the way.
    pub fn search_in_steps(
        &self,
        query: &str,
        limit: usize,
        cancelled: &(dyn Fn() -> bool + Sync),
        mut emit: impl FnMut(Vec<Hit>),
    ) {
        let mut words = pattern::parse(query);
        words.truncate(MOST_WORDS);
        if words.iter().all(|w| w.exclude) || self.entries.is_empty() {
            return emit(Vec::new());
        }
        let mut folders: Vec<Folders> = in_parallel(&words, |w| Folders {
            points: self.folder_points(w),
            // Pieces of a path need this already, to rule out most paths quickly.
            progress: if w.has_separator() {
                self.folder_progress(w)
            } else {
                Vec::new()
            },
        });
        let best = self.top(limit, cancelled, |id, floor| {
            self.score(id, &words, &folders, false, floor)
        });
        if cancelled() {
            return;
        }
        if best.len() == limit || words.iter().all(|w| w.kind != Kind::Fuzzy) {
            return emit(self.hits(best));
        }
        if !best.is_empty() {
            emit(self.hits(best));
        }
        for (folders, progress) in folders.iter_mut().zip(in_parallel(&words, |w| self.folder_progress(w))) {
            folders.progress = progress;
        }
        let best = self.top(limit, cancelled, |id, floor| {
            self.score(id, &words, &folders, true, floor)
        });
        if !cancelled() {
            emit(self.hits(best));
        }
    }

    fn hits(&self, best: Vec<(i32, u32)>) -> Vec<Hit> {
        best.into_iter()
            .map(|(_, id)| Hit {
                path: self.path(id),
                name: self.name_str(id),
                is_dir: self.entries[id as usize].flags & DIR != 0,
            })
            .collect()
    }

    /// Scores every entry on a few threads and keeps the best. The scoring function also gets
    /// a floor: lower scores cannot make the list anymore, so it may give up on them.
    fn top(
        &self,
        limit: usize,
        cancelled: &(dyn Fn() -> bool + Sync),
        score: impl Fn(u32, i32) -> Option<i32> + Sync,
    ) -> Vec<(i32, u32)> {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(1, 8));
        let chunk = self.entries.len().div_ceil(threads);
        let floor = AtomicI32::new(i32::MIN);
        let mut best: Vec<(i32, u32)> = std::thread::scope(|scope| {
            let parts: Vec<_> = (0..self.entries.len())
                .step_by(chunk)
                .map(|start| {
                    let (score, floor) = (&score, &floor);
                    scope.spawn(move || {
                        let end = (start + chunk).min(self.entries.len());
                        let mut top = Vec::new();
                        for id in start as u32..end as u32 {
                            if id % 4096 == 0 && cancelled() {
                                break;
                            }
                            if let Some(score) = score(id, floor.load(Ordering::Relaxed)) {
                                top.push((score, id));
                                if top.len() >= limit * 2 {
                                    keep_best(&mut top, limit);
                                    floor.fetch_max(top[limit - 1].0, Ordering::Relaxed);
                                }
                            }
                        }
                        keep_best(&mut top, limit);
                        top
                    })
                })
                .collect();
            parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
        });
        keep_best(&mut best, limit);
        best
    }

    /// Points of the best folder name along every folder path. A parent comes before its
    /// children, so one pass covers all paths without building any.
    fn folder_points(&self, word: &Word) -> Vec<u8> {
        let mut points = vec![0; self.entries.len()];
        for (id, entry) in self.entries.iter().enumerate().filter(|(_, e)| e.flags & DIR != 0) {
            let above = points.get(entry.parent as usize).copied().unwrap_or(0);
            let own = if word.letters & !entry.letters == 0 {
                word.points(&self.folded_name(entry))
            } else {
                None
            };
            points[id] = own.map_or(0, |p| (p / FOLDER_SHARE) as u8).max(above);
        }
        points
    }

    /// How many letters of a word match along every folder path, in order from the root.
    fn folder_progress(&self, word: &Word) -> Vec<u8> {
        let letters = word.text.as_bytes();
        let mut progress = vec![0; self.entries.len()];
        if word.kind != Kind::Fuzzy || letters.len() > usize::from(u8::MAX) {
            return progress;
        }
        for (id, entry) in self.entries.iter().enumerate().filter(|(_, e)| e.flags & DIR != 0) {
            let before = progress
                .get(entry.parent as usize)
                .map_or(0, |&p| pattern::advance(letters, p, &[SEPARATOR]));
            progress[id] = pattern::advance(letters, before, &self.folded_name(entry));
        }
        progress
    }

    /// Points for a word written out in a name.
    fn points(&self, word: &Word, entry: &Entry, name: &[u8]) -> Option<i32> {
        if word.letters & !entry.letters != 0 {
            return None;
        }
        word.points(name)
    }

    /// Scores an entry. At least one word has to match in the name itself, or every file in
    /// a matching folder would show up. `fuzzy` turns on scattered matching.
    fn score(&self, id: u32, words: &[Word], folders: &[Folders], fuzzy: bool, floor: i32) -> Option<i32> {
        let entry = &self.entries[id as usize];
        if entry.flags & DEAD != 0 || entry.parent == NO_PARENT {
            return None;
        }
        let parent = entry.parent as usize;
        let name = self.folded_name(entry);
        // First the words written out in the name, which is quick. The rest wait.
        let (mut total, mut count, mut pending) = (0, 0, 0u64);
        for (i, word) in words.iter().enumerate() {
            let found = self.points(word, entry, &name);
            if word.exclude {
                if found.is_some() || folders[i].points[parent] > 0 {
                    return None;
                }
                continue;
            }
            count += 1;
            match found {
                Some(points) => total += points,
                None if matches!(word.kind, Kind::Start | Kind::End) => return None,
                None => pending |= 1 << i,
            }
        }
        let mut touched = total > 0;
        let base = self.base_score(entry);
        if pending == 0 {
            return Some(total / count + base);
        }

        // The most the waiting words can add.
        let cap = |word: &Word| if word.has_separator() { ACROSS } else { SCATTERED };
        let waiting = |i: &usize| pending & (1 << i) != 0;
        let mut left: i32 = (0..words.len()).filter(waiting).map(|i| cap(&words[i])).sum();
        let mut path = None;
        for (i, word) in words.iter().enumerate().filter(|(i, _)| waiting(i)) {
            left -= cap(word);
            // Whether the entry cannot make the list even if this word gets `points`.
            let hopeless = |points: i32| (total + points + left) / count + base < floor;
            let letters = word.text.as_bytes();
            let above = i32::from(folders[i].points[parent]);
            let before = folders[i].progress.get(parent).copied().unwrap_or(0);
            let fuzzy = fuzzy && word.kind == Kind::Fuzzy;
            if fuzzy || (word.has_separator() && word.kind == Kind::Fuzzy) {
                // Cheap test first: do the letters appear in order at all?
                let before = pattern::advance(letters, before, &[SEPARATOR]);
                if (pattern::advance(letters, before, &name) as usize) < letters.len() {
                    return None;
                }
            }
            if fuzzy
                && word.letters & !entry.letters == 0
                && pattern::advance(letters, 0, &name) as usize == letters.len()
            {
                if hopeless(SCATTERED) {
                    return None;
                }
                if let Some(quality) = pattern::scattered(letters, &name).filter(|q| *q >= NAME_QUALITY) {
                    total += quality * SCATTERED / 100;
                    touched = true;
                    continue;
                }
            }
            if above > 0 {
                total += above;
                continue;
            }
            if hopeless(cap(word)) {
                return None;
            }
            if word.has_separator() {
                let (path, start) = path.get_or_insert_with(|| self.folded_path(entry, &name));
                if let Some(at) = find_last(path, letters) {
                    touched |= at + letters.len() > *start;
                    total += ACROSS;
                    continue;
                }
            }
            if !fuzzy || hopeless(100) {
                return None;
            }
            let (path, _) = path.get_or_insert_with(|| self.folded_path(entry, &name));
            total += pattern::scattered(letters, path).filter(|q| *q >= PATH_QUALITY)?;
            // When the folders match by themselves, the name adds nothing.
            touched |= (before as usize) < letters.len();
        }
        touched.then_some(total / count + base)
    }

    /// Ranks entries that match equally well: short names near the root first.
    fn base_score(&self, entry: &Entry) -> i32 {
        let mut score = -i32::from(entry.len).min(100);
        score -= 4 * i32::from(entry.flags >> DEPTH_SHIFT);
        if entry.flags & NOISE != 0 {
            score -= 300;
        }
        if entry.flags & DIR != 0 {
            score += 20;
        }
        score
    }

    /// The name ready to compare: ASCII as it is, anything else folded.
    fn folded_name(&self, entry: &Entry) -> Cow<'_, [u8]> {
        let name = self.name(entry);
        if entry.flags & NON_ASCII == 0 {
            return Cow::Borrowed(name);
        }
        Cow::Owned(fold(&String::from_utf8_lossy(name)).into_bytes())
    }

    /// The whole path ready to compare, and where the name starts in it.
    fn folded_path(&self, entry: &Entry, name: &[u8]) -> (Vec<u8>, usize) {
        let mut ids = [0; 64];
        let mut depth = 0;
        for id in self.ancestors(entry.parent).take(ids.len()) {
            ids[depth] = id;
            depth += 1;
        }
        let mut path = Vec::with_capacity(160);
        for &id in ids[..depth].iter().rev() {
            path.extend_from_slice(&self.folded_name(&self.entries[id as usize]));
            path.push(SEPARATOR);
        }
        let start = path.len();
        path.extend_from_slice(name);
        (path, start)
    }

    /// Brings the listed folders up to date. Returns true when something changed.
    pub fn refresh(&mut self, dirty: &HashSet<String>, exclude: &Exclude) -> bool {
        let known = self.resolve(dirty);
        let mut children: HashMap<u32, HashMap<(String, bool), u32>> =
            known.iter().map(|(id, _)| (*id, HashMap::new())).collect();
        for (child, entry) in self.entries.iter().enumerate() {
            if entry.flags & DEAD == 0
                && let Some(siblings) = children.get_mut(&entry.parent)
            {
                siblings.insert((self.name_str(child as u32), entry.flags & DIR != 0), child as u32);
            }
        }
        let mut changed = false;
        let mut removed_dir = false;
        let mut queue = Vec::new();
        for (id, path) in known {
            let path = PathBuf::from(path);
            let Some(items) = list(&path, exclude) else {
                continue;
            };
            let mut old = children.remove(&id).unwrap_or_default();
            for item in items {
                let key = (item.name, item.is_dir);
                if old.remove(&key).is_some() {
                    continue;
                }
                changed = true;
                if let (Some(child), true) = (self.push(id, &key.0, key.1), key.1) {
                    queue.push((child, path.join(&key.0)));
                }
            }
            for ((_, is_dir), child) in old {
                self.entries[child as usize].flags |= DEAD;
                changed = true;
                removed_dir |= is_dir;
            }
        }
        if removed_dir {
            for i in 0..self.entries.len() {
                let parent = self.entries[i].parent;
                if parent != NO_PARENT && self.entries[parent as usize].flags & DEAD != 0 {
                    self.entries[i].flags |= DEAD;
                }
            }
        }
        if !queue.is_empty() {
            *self = std::mem::take(self).walk(queue, exclude);
        }
        changed
    }

    /// Finds the ids of folders by path, in one pass over the index.
    fn resolve(&self, paths: &HashSet<String>) -> Vec<(u32, String)> {
        // Every prefix of every wanted path, folded.
        let mut prefixes: HashMap<String, Option<&String>> = HashMap::new();
        for path in paths {
            let folded = fold(path.trim_end_matches(['\\', '/']));
            for (i, _) in folded.match_indices(['\\', '/']) {
                prefixes.entry(folded[..i].to_owned()).or_default();
            }
            prefixes.insert(folded, Some(path));
        }
        let mut open: HashMap<u32, String> = HashMap::new();
        let mut found = Vec::new();
        for (id, entry) in self.entries.iter().enumerate() {
            if entry.flags & (DIR | DEAD) != DIR {
                continue;
            }
            let path = if entry.parent == NO_PARENT {
                fold(&self.name_str(id as u32))
            } else {
                let Some(parent) = open.get(&entry.parent) else {
                    continue;
                };
                format!(
                    "{parent}{}{}",
                    std::path::MAIN_SEPARATOR,
                    fold(&self.name_str(id as u32))
                )
            };
            if let Some(wanted) = prefixes.get(&path) {
                if wanted.is_some() {
                    found.push((id as u32, self.path(id as u32)));
                }
                open.insert(id as u32, path);
            }
        }
        found
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temp = path.with_extension("tmp");
        let mut out = io::BufWriter::new(std::fs::File::create(&temp)?);
        out.write_all(MAGIC)?;
        out.write_all(&(self.entries.len() as u32).to_le_bytes())?;
        for e in &self.entries {
            out.write_all(&e.parent.to_le_bytes())?;
            out.write_all(&e.name.to_le_bytes())?;
            out.write_all(&e.letters.to_le_bytes())?;
            out.write_all(&e.len.to_le_bytes())?;
            out.write_all(&e.flags.to_le_bytes())?;
        }
        out.write_all(&self.names)?;
        out.into_inner()?.sync_all()?;
        std::fs::rename(temp, path)
    }

    /// Loads a saved index. Damaged files are rejected, so a scan replaces them.
    pub fn load(path: &Path) -> Option<Self> {
        let mut file = io::BufReader::new(std::fs::File::open(path).ok()?);
        let mut header = [0; 12];
        file.read_exact(&mut header).ok()?;
        if header[..8] != *MAGIC {
            return None;
        }
        let count = u32::from_le_bytes(header[8..].try_into().ok()?);
        let mut entries = Vec::new();
        for _ in 0..count {
            let mut b = [0; 16];
            file.read_exact(&mut b).ok()?;
            entries.push(Entry {
                parent: u32::from_le_bytes(b[..4].try_into().ok()?),
                name: u32::from_le_bytes(b[4..8].try_into().ok()?),
                letters: u32::from_le_bytes(b[8..12].try_into().ok()?),
                len: u16::from_le_bytes(b[12..14].try_into().ok()?),
                flags: u16::from_le_bytes(b[14..].try_into().ok()?),
            });
        }
        let mut names = Vec::new();
        file.read_to_end(&mut names).ok()?;
        names.shrink_to_fit();
        entries.shrink_to_fit();
        let valid = entries.iter().enumerate().all(|(i, e)| {
            (e.parent == NO_PARENT || (e.parent as usize) < i) && e.name as usize + e.len as usize <= names.len()
        });
        valid.then_some(Self { entries, names })
    }
}

/// Makes room in small steps. Doubling, the default, would waste as much memory as the whole
/// index the first time a file is added to it.
fn grow<T>(list: &mut Vec<T>, extra: usize) {
    if list.capacity() - list.len() < extra {
        list.reserve_exact(extra + 4096 + list.len() / 16);
    }
}

fn keep_best(top: &mut Vec<(i32, u32)>, limit: usize) {
    top.sort_unstable_by_key(|&(score, id)| (std::cmp::Reverse(score), id));
    top.truncate(limit);
}

/// Runs a job for each word on its own thread.
fn in_parallel<T: Send>(words: &[Word], job: impl Fn(&Word) -> T + Sync) -> Vec<T> {
    std::thread::scope(|scope| {
        let job = &job;
        let parts: Vec<_> = words.iter().map(|w| scope.spawn(move || job(w))).collect();
        parts.into_iter().map(|p| p.join().unwrap()).collect()
    })
}

fn find_last(text: &[u8], word: &[u8]) -> Option<usize> {
    text.windows(word.len()).rposition(|w| w.eq_ignore_ascii_case(word))
}

/// Indexing yields to everything else, on disk too.
fn lower_priority() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("zx-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, path: &str) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }

        fn scan(&self, exclude: &Exclude) -> Index {
            Index::scan(&[self.0.to_string_lossy().into_owned()], exclude)
        }

        fn path(&self, path: &str) -> String {
            let path = self.0.join(path).to_string_lossy().into_owned();
            path.replace('/', std::path::MAIN_SEPARATOR_STR)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn names(index: &Index, query: &str) -> Vec<String> {
        index.search(query, 10).into_iter().map(|h| h.name).collect()
    }

    #[test]
    fn finds_ranks_and_builds_paths() {
        let t = Temp::new("rank");
        for f in [
            "docs/Report.pdf",
            "docs/my report.txt",
            "docs/unreported.md",
            "node_modules/report.js",
            "docs/Año Nuevo.txt",
        ] {
            t.file(f);
        }
        let index = t.scan(&Exclude::default());
        assert_eq!(
            names(&index, "report"),
            ["Report.pdf", "report.js", "my report.txt", "unreported.md"]
        );
        assert_eq!(index.search("report", 1)[0].path, t.path("docs/Report.pdf"));
        assert_eq!(names(&index, "ANO nuevo"), ["Año Nuevo.txt"]);
        assert_eq!(names(&index, "docs"), ["docs"]);
        assert!(names(&index, "zzz").is_empty());
        assert!(names(&index, " ").is_empty());
    }

    #[test]
    fn words_can_match_the_folder() {
        let t = Temp::new("words");
        t.file("2024/invoice.pdf");
        t.file("2025/invoice.pdf");
        let hits = t.scan(&Exclude::default()).search("invoice 2024", 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, t.path("2024/invoice.pdf"));
    }

    #[test]
    fn fuzzy_search() {
        let t = Temp::new("fuzzy");
        for f in [
            "jot/src/main.rs",
            "jot/README.md",
            "zx/src/main.rs",
            "zx/README.md",
            "zx/docs/user manual.pdf",
        ] {
            t.file(f);
        }
        let index = t.scan(&Exclude::default());
        let first = |q: &str| index.search(q, 10).first().map(|h| h.path.clone());
        let jot_main = Some(t.path("jot/src/main.rs"));
        assert_eq!(
            first("rdme jot"),
            Some(t.path("jot/README.md")),
            "scattered letters and a folder"
        );
        assert_eq!(first("jot main"), jot_main, "words in any order");
        assert_eq!(first("jotmain"), jot_main, "one word across the path");
        assert_eq!(first("jot/src/ma"), jot_main, "a piece of a path");
        assert_eq!(first("usrmnl"), Some(t.path("zx/docs/user manual.pdf")));
        assert_eq!(names(&index, "*.pdf"), ["user manual.pdf"]);
        assert_eq!(names(&index, ".md$ !jot").len(), 1);
        assert_eq!(names(&index, "^main").len(), 2);
        assert!(names(&index, "'rdme").is_empty(), "exact words do not scatter");
        assert!(names(&index, "!jot").is_empty());
        assert!(names(&index, "qqqq").is_empty());
    }

    #[test]
    fn steps_end_with_the_complete_results() {
        let t = Temp::new("steps");
        t.file("report.txt");
        t.file("re port.txt");
        let index = t.scan(&Exclude::default());
        let mut steps = Vec::new();
        index.search_in_steps("report", 10, &|| false, |hits| steps.push(hits.len()));
        assert_eq!(steps, [1, 2], "exact first, then scattered");
        index.search_in_steps("report", 10, &|| true, |_| panic!("cancelled searches stay quiet"));
    }

    #[test]
    fn excluded_folders_are_skipped() {
        let t = Temp::new("exclude");
        t.file("keep/a.txt");
        t.file("skip/b.txt");
        t.file("deep/cache/c.txt");
        let exclude = Exclude::new(&[t.path("skip"), "Cache".into()]);
        let index = t.scan(&exclude);
        assert_eq!(names(&index, "txt"), ["a.txt"]);
        assert!(exclude.covers(&t.path("skip/sub")));
        assert!(!exclude.covers(&t.path("skipped")));
        assert!(exclude.covers(&t.path("x/cache/y")));
    }

    #[test]
    fn refresh_follows_changes() {
        let t = Temp::new("refresh");
        t.file("a/old.txt");
        t.file("b/sub/inner.txt");
        let mut index = t.scan(&Exclude::default());
        fs::remove_file(t.0.join("a/old.txt")).unwrap();
        t.file("a/fresh/deep/new.txt");
        fs::rename(t.0.join("b/sub"), t.0.join("b/moved")).unwrap();
        let dirty = HashSet::from([t.path("a"), t.path("b"), t.path("missing/folder")]);
        assert!(index.refresh(&dirty, &Exclude::default()));
        assert!(names(&index, "old").is_empty());
        assert_eq!(index.search("new", 5)[0].path, t.path("a/fresh/deep/new.txt"));
        let inner: Vec<String> = index.search("inner", 5).into_iter().map(|h| h.path).collect();
        assert_eq!(inner, [t.path("b/moved/inner.txt")]);
        assert!(!index.refresh(&dirty, &Exclude::default()));
    }

    #[test]
    fn repeated_names_are_stored_once() {
        let t = Temp::new("share");
        for f in ["a/same.txt", "b/same.txt", "c/same.txt"] {
            t.file(f);
        }
        let index = t.scan(&Exclude::default());
        let text = String::from_utf8_lossy(&index.names).into_owned();
        assert_eq!(text.matches("same.txt").count(), 1);
        assert_eq!(index.search("same", 9).len(), 3);
    }

    #[test]
    fn save_and_load() {
        let t = Temp::new("save");
        t.file("one/two.txt");
        let index = t.scan(&Exclude::default());
        let file = t.0.join("index.bin");
        index.save(&file).unwrap();
        assert_eq!(Index::load(&file).unwrap(), index);
        let bytes = fs::read(&file).unwrap();
        fs::write(&file, &bytes[..bytes.len() - 4]).unwrap();
        assert!(Index::load(&file).is_none());
        fs::write(&file, b"nonsense").unwrap();
        assert!(Index::load(&file).is_none());
    }
}
