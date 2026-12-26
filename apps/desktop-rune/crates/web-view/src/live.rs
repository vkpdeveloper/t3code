//! Every page is a process of its own, so only so many run at once.

/// Which pages run, longest unused first. It holds keys only: whoever keeps the pages drops the
/// one it names.
pub struct Live {
    most: usize,
    running: Vec<Running>,
}

struct Running {
    key: String,
    on_screen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Room {
    Free,
    /// Free once this page is dropped.
    InPlaceOf(String),
    /// All the running ones are on screen.
    None,
}

impl Live {
    pub fn new(most: usize) -> Self {
        Self { most, running: Vec::new() }
    }

    /// Takes a place for a page that is about to show. `insists` takes it even from a page on
    /// screen.
    pub fn enter(&mut self, key: &str, insists: bool) -> Room {
        if let Some(at) = self.running.iter().position(|page| page.key == key) {
            let mut page = self.running.remove(at);
            page.on_screen = true;
            self.running.push(page);
            return Room::Free;
        }
        let mut room = Room::Free;
        if self.running.len() >= self.most {
            let hidden = self.running.iter().position(|page| !page.on_screen);
            let Some(at) = hidden.or(insists.then_some(0)) else { return Room::None };
            room = Room::InPlaceOf(self.running.remove(at).key);
        }
        self.running.push(Running { key: key.to_owned(), on_screen: true });
        room
    }

    /// The page scrolled away or its thread closed. It keeps running until its place is needed.
    pub fn leave(&mut self, key: &str) {
        if let Some(page) = self.running.iter_mut().find(|page| page.key == key) {
            page.on_screen = false;
        }
    }

    pub fn end(&mut self, key: &str) {
        self.running.retain(|page| page.key != key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_page_takes_the_place_of_the_longest_hidden_one() {
        let mut live = Live::new(2);
        assert_eq!(live.enter("a", false), Room::Free);
        assert_eq!(live.enter("b", false), Room::Free);
        assert_eq!(live.enter("c", false), Room::None);
        live.leave("b");
        live.leave("a");
        assert_eq!(live.enter("a", false), Room::Free);
        live.leave("a");
        assert_eq!(live.enter("c", false), Room::InPlaceOf("b".into()));
        assert_eq!(live.enter("d", false), Room::InPlaceOf("a".into()));
        assert_eq!(live.enter("e", false), Room::None);
        assert_eq!(live.enter("e", true), Room::InPlaceOf("c".into()));
    }
}
