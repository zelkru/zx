//! The text in the search box, with a caret and a selection.

#[derive(Default, Debug)]
pub struct Edit {
    chars: Vec<char>,
    caret: usize,
    anchor: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Char,
    Word,
    All,
}

impl Edit {
    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    /// The selected range, empty when nothing is selected.
    pub fn selection(&self) -> std::ops::Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    pub fn selected_text(&self) -> String {
        self.chars[self.selection()].iter().collect()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.chars.len();
    }

    pub fn insert(&mut self, text: &str) {
        let range = self.selection();
        let new: Vec<char> = text.chars().filter(|c| !c.is_control()).collect();
        self.caret = range.start + new.len();
        self.anchor = self.caret;
        self.chars.splice(range, new);
    }

    pub fn move_to(&mut self, caret: usize, select: bool) {
        self.caret = caret.min(self.chars.len());
        if !select {
            self.anchor = self.caret;
        }
    }

    pub fn left(&mut self, step: Step, select: bool) {
        let range = self.selection();
        let to = if !select && !range.is_empty() && step == Step::Char {
            range.start
        } else {
            self.before(step)
        };
        self.move_to(to, select);
    }

    pub fn right(&mut self, step: Step, select: bool) {
        let range = self.selection();
        let to = if !select && !range.is_empty() && step == Step::Char {
            range.end
        } else {
            self.after(step)
        };
        self.move_to(to, select);
    }

    pub fn backspace(&mut self, step: Step) {
        if self.selection().is_empty() {
            self.anchor = self.before(step);
        }
        self.insert("");
    }

    pub fn delete(&mut self, step: Step) {
        if self.selection().is_empty() {
            self.anchor = self.after(step);
        }
        self.insert("");
    }

    fn before(&self, step: Step) -> usize {
        match step {
            Step::Char => self.caret.saturating_sub(1),
            Step::All => 0,
            Step::Word => {
                let mut i = self.caret;
                while i > 0 && self.chars[i - 1].is_whitespace() {
                    i -= 1;
                }
                while i > 0 && !self.chars[i - 1].is_whitespace() {
                    i -= 1;
                }
                i
            }
        }
    }

    fn after(&self, step: Step) -> usize {
        let end = self.chars.len();
        match step {
            Step::Char => (self.caret + 1).min(end),
            Step::All => end,
            Step::Word => {
                let mut i = self.caret;
                while i < end && !self.chars[i].is_whitespace() {
                    i += 1;
                }
                while i < end && self.chars[i].is_whitespace() {
                    i += 1;
                }
                i
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_and_deleting() {
        let mut e = Edit::default();
        e.insert("hola año\n");
        assert_eq!(e.text(), "hola año");
        e.backspace(Step::Word);
        assert_eq!(e.text(), "hola ");
        e.backspace(Step::Char);
        e.move_to(0, false);
        e.delete(Step::Char);
        assert_eq!((e.text().as_str(), e.caret()), ("ola", 0));
        e.backspace(Step::Char);
        assert_eq!(e.text(), "ola");
    }

    #[test]
    fn selecting() {
        let mut e = Edit::default();
        e.insert("one two");
        e.left(Step::Word, true);
        assert_eq!(e.selected_text(), "two");
        e.left(Step::Char, false);
        assert_eq!((e.caret(), e.selection().len()), (4, 0));
        e.select_all();
        e.insert("x");
        assert_eq!(e.text(), "x");
    }
}
