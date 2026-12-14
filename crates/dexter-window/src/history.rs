//! Session history for the HTTPS reader. In memory only, at most 32
//! entries each way, and cleared when a local document opens.
use url::Url;

const DEPTH: usize = 32;

/// How a completed navigation moves through history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    New,
    Back,
    Forward,
    Reload,
}

#[derive(Default, Debug)]
pub struct History {
    pub current: Option<Url>,
    back: Vec<Url>,
    forward: Vec<Url>,
}

impl History {
    pub fn back_target(&self) -> Option<&Url> {
        self.back.last()
    }
    pub fn forward_target(&self) -> Option<&Url> {
        self.forward.last()
    }
    /// Record a finished navigation. The landed URL may differ from the
    /// requested one after redirects.
    pub fn commit(&mut self, step: Step, url: Url) {
        let old = self.current.take();
        match step {
            Step::New => {
                if let Some(old) = old.filter(|o| *o != url) {
                    push(&mut self.back, old);
                }
                self.forward.clear();
            }
            Step::Back => {
                self.back.pop();
                if let Some(old) = old {
                    push(&mut self.forward, old);
                }
            }
            Step::Forward => {
                self.forward.pop();
                if let Some(old) = old {
                    push(&mut self.back, old);
                }
            }
            Step::Reload => {}
        }
        self.current = Some(url);
    }
}

fn push(list: &mut Vec<Url>, url: Url) {
    if list.len() >= DEPTH {
        list.remove(0);
    }
    list.push(url);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn u(s: &str) -> Url {
        Url::parse(&format!("https://{s}.example/")).unwrap()
    }
    #[test]
    fn back_forward_and_branching() {
        let mut h = History::default();
        h.commit(Step::New, u("a"));
        h.commit(Step::New, u("b"));
        h.commit(Step::New, u("c"));
        assert_eq!(h.back_target(), Some(&u("b")));
        assert_eq!(h.forward_target(), None);
        h.commit(Step::Back, u("b"));
        h.commit(Step::Back, u("a"));
        assert_eq!(h.back_target(), None);
        assert_eq!(h.forward_target(), Some(&u("b")));
        h.commit(Step::Forward, u("b"));
        assert_eq!(h.forward_target(), Some(&u("c")));
        assert_eq!(h.back_target(), Some(&u("a")));
        h.commit(Step::Reload, u("b"));
        assert_eq!(h.forward_target(), Some(&u("c")));
        // A new navigation drops the forward branch.
        h.commit(Step::New, u("d"));
        assert_eq!(h.forward_target(), None);
        assert_eq!(h.back_target(), Some(&u("b")));
        // Navigating to the same page does not add an entry.
        h.commit(Step::New, u("d"));
        assert_eq!(h.back_target(), Some(&u("b")));
    }
    #[test]
    fn bounded() {
        let mut h = History::default();
        for i in 0..100 {
            h.commit(Step::New, u(&format!("p{i}")));
        }
        assert_eq!(h.back.len(), DEPTH);
        assert_eq!(h.back_target(), Some(&u("p98")));
    }
}
