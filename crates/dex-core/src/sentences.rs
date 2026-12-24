//! Cuts streamed text into sentences, so speech can start before the reply is complete.

/// Sentences shorter than this are joined to the next one: "Dr." is not a sentence.
const MIN_CHARS: usize = 12;

/// Collects text and releases it one sentence at a time.
#[derive(Debug, Default)]
pub struct Sentences {
    pending: String,
}

impl Sentences {
    /// Adds text and returns the sentences it completed.
    pub fn push(&mut self, delta: &str) -> Vec<String> {
        self.pending.push_str(delta);
        let mut complete = Vec::new();
        while let Some(end) = sentence_end(&self.pending) {
            let rest = self.pending.split_off(end);
            let sentence = std::mem::replace(&mut self.pending, rest);
            complete.push(sentence.trim().to_owned());
        }
        complete
    }

    /// Returns whatever is left at the end of a reply.
    pub fn finish(&mut self) -> Option<String> {
        let rest = std::mem::take(&mut self.pending);
        let rest = rest.trim();
        (!rest.is_empty()).then(|| rest.to_owned())
    }
}

/// Finds the end of the first sentence. Punctuation only counts once whitespace follows,
/// because "3.5" and "example.com" may still be arriving.
fn sentence_end(text: &str) -> Option<usize> {
    let mut characters = text.char_indices().peekable();
    let mut count = 0;
    while let Some((at, character)) = characters.next() {
        count += 1;
        let next_is_space = characters.peek().is_some_and(|(_, next)| next.is_whitespace());
        let ends =
            character == '\n' || (matches!(character, '.' | '!' | '?' | ':') && next_is_space);
        if ends && count >= MIN_CHARS {
            return Some(at + character.len_utf8());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn releases_sentences_as_soon_as_they_are_complete() {
        let mut sentences = Sentences::default();
        assert_eq!(sentences.push("Open version 3."), Vec::<String>::new());
        assert_eq!(sentences.push("5 of the file"), Vec::<String>::new());
        assert_eq!(sentences.push(". Then save"), ["Open version 3.5 of the file."]);
        assert_eq!(sentences.finish().as_deref(), Some("Then save"));
        assert_eq!(sentences.finish(), None);
    }

    proptest! {
        #[test]
        fn no_word_is_lost_or_repeated(parts in prop::collection::vec("[a-zé .!?\n]{0,12}", 0..20)) {
            let mut sentences = Sentences::default();
            let mut spoken: Vec<String> = parts.iter().flat_map(|part| sentences.push(part)).collect();
            spoken.extend(sentences.finish());
            let words = |text: &str| text.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
            prop_assert_eq!(words(&spoken.join(" ")), words(&parts.concat()));
        }
    }
}
