//! Back and Forward's places for GDScript. Conversion and forwarding only;
//! the list is `gitbello_core::jumps::JumpList`.

use gitbello_core::jumps::{Direction, JumpList, Place, Spot};
use godot::prelude::*;

use crate::convert::gstr;

/// The places a repository tab was left from (`Jumps.new()`, one per tab).
/// A place is a worktree's folder, a view, a key that tells the places of
/// that view apart, and a `state` dictionary only the UI reads.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct Jumps {
    list: JumpList<VarDictionary>,
}

#[godot_api]
impl Jumps {
    /// A step left this place: Back returns to it. The places ahead go.
    #[func]
    fn record(&mut self, worktree: GString, view: GString, key: GString, state: VarDictionary) {
        self.list.record(place(&worktree, &view, &key, state));
    }

    /// The place Back (`forward` false) or Forward shows from this one:
    /// `{worktree, view, key, state}`, or empty with nowhere to go.
    #[func]
    fn next(&self, forward: bool, worktree: GString, view: GString, key: GString) -> VarDictionary {
        let (worktree, view, key) = (worktree.to_string(), view.to_string(), key.to_string());
        self.list
            .next(direction(forward), spot(&worktree, &view, &key))
            .map(place_dict)
            .unwrap_or_default()
    }

    /// Moves from this place, as it is now (`state`), and returns the one to
    /// show, as `next` names it.
    #[func]
    fn go(
        &mut self,
        forward: bool,
        worktree: GString,
        view: GString,
        key: GString,
        state: VarDictionary,
    ) -> VarDictionary {
        self.list
            .go(direction(forward), place(&worktree, &view, &key, state))
            .as_ref()
            .map(place_dict)
            .unwrap_or_default()
    }

    /// Drops the place `next` names: it can't be shown any more.
    #[func]
    fn drop_next(&mut self, forward: bool, worktree: GString, view: GString, key: GString) {
        let (worktree, view, key) = (worktree.to_string(), view.to_string(), key.to_string());
        self.list
            .drop_next(direction(forward), spot(&worktree, &view, &key));
    }
}

fn direction(forward: bool) -> Direction {
    if forward {
        Direction::Forward
    } else {
        Direction::Back
    }
}

fn spot<'a>(worktree: &'a str, view: &'a str, key: &'a str) -> Spot<'a> {
    Spot {
        worktree,
        view,
        key,
    }
}

fn place(
    worktree: &GString,
    view: &GString,
    key: &GString,
    state: VarDictionary,
) -> Place<VarDictionary> {
    Place {
        worktree: worktree.to_string(),
        view: view.to_string(),
        key: key.to_string(),
        state,
    }
}

fn place_dict(place: &Place<VarDictionary>) -> VarDictionary {
    vdict! {
        "worktree" => &gstr(&place.worktree),
        "view" => &gstr(&place.view),
        "key" => &gstr(&place.key),
        "state" => &place.state,
    }
}
