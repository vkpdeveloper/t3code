//! Puts together what the person said from pieces that are transcribed at once and answered in any
//! order, and hands utterances over in the order they were said.

use std::collections::VecDeque;

use super::segmenter::is_empty_utterance;

#[derive(Default)]
struct Utterance {
    /// Each piece, and its text once that is known.
    pieces: Vec<(u64, Option<String>)>,
    samples: usize,
    ended: bool,
}

#[derive(Default)]
pub struct Listener {
    utterances: VecDeque<Utterance>,
    next: u64,
}

fn join<'a>(texts: impl Iterator<Item = &'a String>) -> String {
    texts.filter(|text| !text.is_empty()).map(String::as_str).collect::<Vec<_>>().join(" ")
}

impl Listener {
    pub fn start(&mut self) {
        self.utterances.push_back(Utterance::default());
    }

    /// One more piece of the open utterance. Its text comes back by the number returned.
    pub fn piece(&mut self, samples: usize) -> u64 {
        self.next += 1;
        if let Some(open) = self.utterances.back_mut() {
            open.samples += samples;
            open.pieces.push((self.next, None));
        }
        self.next
    }

    pub fn end(&mut self) {
        if let Some(open) = self.utterances.back_mut() {
            open.ended = true;
        }
    }

    /// A piece that could not be transcribed is empty.
    pub fn text(&mut self, piece: u64, text: &str) {
        let mut pieces = self.utterances.iter_mut().flat_map(|it| &mut it.pieces);
        if let Some((_, known)) = pieces.find(|(id, _)| *id == piece) {
            *known = Some(text.trim().to_owned());
        }
    }

    /// The start of the newest utterance, as far as it is known.
    pub fn partial(&self) -> Option<String> {
        let known = self.utterances.back()?.pieces.iter().map_while(|(_, text)| text.as_ref());
        Some(join(known)).filter(|text| !text.is_empty())
    }

    /// Whole utterances worth sending, the oldest first.
    pub fn finished(&mut self) -> Vec<String> {
        let mut said = Vec::new();
        let whole = |it: &Utterance| it.ended && it.pieces.iter().all(|(_, text)| text.is_some());
        while let Some(utterance) = self.utterances.pop_front_if(|it| whole(it)) {
            let text = join(utterance.pieces.iter().filter_map(|(_, text)| text.as_ref()));
            if !is_empty_utterance(&text, utterance.samples / 16) {
                said.push(text);
            }
        }
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utterances_arrive_in_the_order_they_were_said() {
        let mut heard = Listener::default();
        heard.start();
        let (open, chrome) = (heard.piece(16_000), heard.piece(16_000));
        heard.text(chrome, "in Chrome ");
        assert_eq!(heard.partial(), None);
        heard.text(open, " open my mail");
        assert_eq!(heard.partial().as_deref(), Some("open my mail in Chrome"));
        let late = heard.piece(16_000);
        heard.end();
        heard.start();
        let next = heard.piece(32_000);
        heard.end();
        heard.text(next, "and read it");
        assert!(heard.finished().is_empty());
        heard.text(late, "");
        assert_eq!(heard.finished(), ["open my mail in Chrome", "and read it"]);
        assert_eq!(heard.partial(), None);
    }
}
