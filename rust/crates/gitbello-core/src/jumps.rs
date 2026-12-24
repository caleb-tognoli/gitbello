//! The places a repository tab was left from, for Back and Forward
//! (docs/UX.md, "Back and forward").
//!
//! A step is recorded with the place it leaves, as it is at that moment, so
//! Back returns to the commit, file and line reached just before it. What a
//! place shows (`state`) is the UI's: the list only carries it.

/// Steps kept; the oldest go first.
pub const MAX_STEPS: usize = 50;

/// What the UI shows at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place<S> {
    /// The worktree's folder, as its session names it.
    pub worktree: String,
    pub view: String,
    /// Tells places of one view apart (the file and line, the commit, …).
    pub key: String,
    /// All it takes to show the place again.
    pub state: S,
}

impl<S> Place<S> {
    fn is_at(&self, here: &Spot) -> bool {
        self.worktree == here.worktree && self.view == here.view && self.key == here.key
    }
}

/// A place without what it shows, to compare the others with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot<'a> {
    pub worktree: &'a str,
    pub view: &'a str,
    pub key: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Back,
    Forward,
}

/// The places behind and ahead of the one on screen, each nearest last.
#[derive(Debug)]
pub struct JumpList<S> {
    behind: Vec<Place<S>>,
    ahead: Vec<Place<S>>,
}

impl<S> Default for JumpList<S> {
    fn default() -> Self {
        Self {
            behind: Vec::new(),
            ahead: Vec::new(),
        }
    }
}

impl<S> JumpList<S> {
    /// A step left `from`. The places ahead are dropped, and the same place
    /// left twice in a row is one step, with its newer state.
    pub fn record(&mut self, from: Place<S>) {
        self.ahead.clear();
        push(&mut self.behind, from);
    }

    /// The place a move from `here` would show, or `None` with nowhere to go.
    /// Places equal to `here` are passed over: a step that was cancelled or
    /// led nowhere left them.
    pub fn next(&self, direction: Direction, here: Spot) -> Option<&Place<S>> {
        let places = match direction {
            Direction::Back => &self.behind,
            Direction::Forward => &self.ahead,
        };
        places.iter().rev().find(|place| !place.is_at(&here))
    }

    /// Moves from `here`, which goes to the other side, and returns the place
    /// to show ([`Self::next`]); without one nothing changes.
    pub fn go(&mut self, direction: Direction, here: Place<S>) -> Option<Place<S>> {
        let spot = Spot {
            worktree: &here.worktree,
            view: &here.view,
            key: &here.key,
        };
        self.next(direction, spot)?;
        let (from, to) = match direction {
            Direction::Back => (&mut self.behind, &mut self.ahead),
            Direction::Forward => (&mut self.ahead, &mut self.behind),
        };
        while from.pop_if(|place| place.is_at(&spot)).is_some() {}
        let target = from.pop();
        push(to, here);
        target
    }

    /// Drops the place [`Self::next`] names, which can't be shown any more.
    pub fn drop_next(&mut self, direction: Direction, here: Spot) {
        let places = match direction {
            Direction::Back => &mut self.behind,
            Direction::Forward => &mut self.ahead,
        };
        if let Some(at) = places.iter().rposition(|place| !place.is_at(&here)) {
            places.remove(at);
        }
    }
}

fn push<S>(places: &mut Vec<Place<S>>, place: Place<S>) {
    let spot = Spot {
        worktree: &place.worktree,
        view: &place.view,
        key: &place.key,
    };
    places.pop_if(|last| last.is_at(&spot));
    if places.len() >= MAX_STEPS {
        places.remove(0);
    }
    places.push(place);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(key: &str) -> Place<u32> {
        in_worktree("/repo", key, 0)
    }

    fn in_worktree(worktree: &str, key: &str, state: u32) -> Place<u32> {
        Place {
            worktree: worktree.to_owned(),
            view: "files".to_owned(),
            key: key.to_owned(),
            state,
        }
    }

    fn spot(key: &str) -> Spot<'_> {
        Spot {
            worktree: "/repo",
            view: "files",
            key,
        }
    }

    fn key(place: Option<Place<u32>>) -> String {
        place.map_or_else(String::new, |p| p.key)
    }

    /// a → b → c, then at c.
    fn walked() -> JumpList<u32> {
        let mut list = JumpList::default();
        list.record(place("a"));
        list.record(place("b"));
        list
    }

    #[test]
    fn back_and_forward_walk_the_same_places() {
        let mut list = walked();
        assert_eq!(key(list.go(Direction::Back, place("c"))), "b");
        assert_eq!(key(list.go(Direction::Back, place("b"))), "a");
        assert!(list.go(Direction::Back, place("a")).is_none());
        assert_eq!(key(list.go(Direction::Forward, place("a"))), "b");
        assert_eq!(key(list.go(Direction::Forward, place("b"))), "c");
        assert!(list.go(Direction::Forward, place("c")).is_none());
        assert_eq!(key(list.go(Direction::Back, place("c"))), "b");
    }

    #[test]
    fn forward_returns_to_the_row_reached_before_back() {
        let mut list = walked();
        list.go(Direction::Back, place("c, further down"));
        let next = list.next(Direction::Forward, spot("b"));
        assert_eq!(next.map(|p| p.key.as_str()), Some("c, further down"));
    }

    #[test]
    fn a_new_step_drops_what_is_ahead() {
        let mut list = walked();
        list.go(Direction::Back, place("c"));
        list.record(place("b"));
        assert!(list.next(Direction::Forward, spot("d")).is_none());
        assert_eq!(key(list.go(Direction::Back, place("d"))), "b");
        assert_eq!(key(list.go(Direction::Back, place("b"))), "a");
    }

    #[test]
    fn the_same_place_twice_in_a_row_is_one_step_with_its_newer_state() {
        let mut list = JumpList::default();
        list.record(in_worktree("/repo", "a", 1));
        list.record(in_worktree("/repo", "a", 2));
        let back = list.go(Direction::Back, place("b"));
        assert_eq!(back.map(|p| p.state), Some(2));
        assert!(list.next(Direction::Back, spot("a")).is_none());
    }

    #[test]
    fn a_step_that_led_nowhere_is_passed_over() {
        // The step out of b was cancelled: still at b.
        let mut list = walked();
        assert_eq!(key(list.go(Direction::Back, place("b"))), "a");
        // With nothing but the place on screen there is nowhere to go.
        let mut only = JumpList::default();
        only.record(place("a"));
        assert!(only.next(Direction::Back, spot("a")).is_none());
        assert!(only.go(Direction::Back, place("a")).is_none());
        assert_eq!(
            only.next(Direction::Back, spot("b")).map(|p| &*p.key),
            Some("a")
        );
    }

    #[test]
    fn looking_ahead_changes_nothing() {
        let list = walked();
        for _ in 0..2 {
            assert_eq!(
                list.next(Direction::Back, spot("c")).map(|p| &*p.key),
                Some("b")
            );
        }
    }

    #[test]
    fn a_place_that_is_gone_is_dropped() {
        // As in another worktree: its places are told apart by it.
        let mut list = JumpList::default();
        list.record(in_worktree("/linked", "a", 0));
        assert!(list.next(Direction::Back, spot("a")).is_some());
        list.drop_next(Direction::Back, spot("a"));
        assert!(list.next(Direction::Back, spot("a")).is_none());
        let mut list = walked();
        list.drop_next(Direction::Back, spot("c"));
        assert_eq!(key(list.go(Direction::Back, place("c"))), "a");
        // Beside the place on screen, the one after it goes.
        let mut list = walked();
        list.drop_next(Direction::Back, spot("b"));
        assert!(list.next(Direction::Back, spot("b")).is_none());
    }

    #[test]
    fn the_oldest_steps_go_past_the_cap() {
        let mut list = JumpList::default();
        for at in 0..MAX_STEPS + 3 {
            list.record(place(&at.to_string()));
        }
        let mut here = place("end");
        let mut steps = 0;
        while let Some(back) = list.go(Direction::Back, here.clone()) {
            here = back;
            steps += 1;
        }
        assert_eq!((steps, here.key.as_str()), (MAX_STEPS, "3"));
    }
}
