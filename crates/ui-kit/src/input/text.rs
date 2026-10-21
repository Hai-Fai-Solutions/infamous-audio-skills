//! The editing model of a one-line text field.

/// What a one-line text field holds while it is edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextDraft {
    initial: String,
    text: String,
    max_chars: usize,
}

impl TextDraft {
    /// A draft starting at `initial`, at most `max_chars` characters long.
    pub fn new(initial: &str, max_chars: usize) -> Self {
        let initial: String = initial.chars().take(max_chars).collect();
        Self {
            text: initial.clone(),
            initial,
            max_chars,
        }
    }

    /// The text was edited; at most `max_chars` characters are kept.
    pub fn edit(&mut self, text: &str) {
        self.text = text.chars().take(self.max_chars).collect();
    }

    /// The text to commit, when it changed and is not blank; the draft then starts from it.
    pub fn commit(&mut self) -> Option<String> {
        if self.text.trim().is_empty() || self.text == self.initial {
            return None;
        }
        self.initial = self.text.clone();
        Some(self.text.clone())
    }

    /// Throws the edit away and returns the text the draft started with.
    pub fn cancel(&mut self) -> String {
        self.text = self.initial.clone();
        self.initial.clone()
    }

    /// The text as it stands.
    pub fn text(&self) -> &str {
        &self.text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_name_is_committed_once() {
        let mut d = TextDraft::new("Verse", 64);
        d.edit("Chorus");
        assert_eq!(d.commit(), Some("Chorus".to_owned()));
        assert_eq!(d.commit(), None, "nothing changed since");
    }

    #[test]
    fn an_unchanged_or_blank_text_commits_nothing() {
        let mut d = TextDraft::new("Verse", 64);
        assert_eq!(d.commit(), None);
        d.edit("   ");
        assert_eq!(d.commit(), None);
    }

    #[test]
    fn cancel_goes_back_to_the_start() {
        let mut d = TextDraft::new("Verse", 64);
        d.edit("Chor");
        assert_eq!(d.cancel(), "Verse");
        assert_eq!(d.text(), "Verse");
    }

    #[test]
    fn the_length_is_counted_in_characters() {
        let mut d = TextDraft::new("", 3);
        d.edit("äöüß");
        assert_eq!(d.text(), "äöü");
    }
}
