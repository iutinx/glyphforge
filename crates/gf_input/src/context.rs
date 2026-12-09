//! The stack of the contexts.
//!
//! The context on the top is the one that is in charge: it sees the
//! events first, and it can stop the ones below it from seeing them at
//! all (docs/architecture.md 12.1).

use crate::bindings::Context;

/// The stack of the contexts.
///
/// The context on the top is the one that is in charge, and the ones
/// below it are the ones that are still there under it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContextStack {
    /// The contexts, the bottom one first.
    contexts: Vec<Context>,
}

impl ContextStack {
    /// A stack with no contexts.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts a context on the top.
    pub fn push(&mut self, context: Context) {
        self.contexts.push(context);
    }

    /// Takes the context on the top off.
    pub fn pop(&mut self) -> Option<Context> {
        self.contexts.pop()
    }

    /// The context on the top.
    #[must_use]
    pub fn current(&self) -> Option<&Context> {
        self.contexts.last()
    }

    /// Whether a context is on the stack.
    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.contexts.iter().any(|context| context.name == name)
    }

    /// How many contexts are on the stack.
    #[must_use]
    pub fn len(&self) -> usize {
        self.contexts.len()
    }

    /// Whether there are no contexts.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.contexts.is_empty()
    }

    /// The contexts that see the events, the one in charge first.
    ///
    /// The context on the top takes the events for itself, unless it
    /// passes them through, in which case the ones below it see them
    /// too.
    #[must_use]
    pub fn visible(&self) -> Vec<&Context> {
        let Some(top) = self.contexts.last() else {
            return Vec::new();
        };
        if top.passes_through {
            self.contexts.iter().rev().collect()
        } else {
            vec![top]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(name: &str, passes_through: bool) -> Context {
        Context {
            name: name.to_owned(),
            bindings: Vec::new(),
            passes_through,
        }
    }

    #[test]
    fn the_context_on_the_top_is_the_one_in_charge() {
        let mut stack = ContextStack::new();
        assert!(stack.is_empty());
        assert!(stack.current().is_none());

        stack.push(context("gameplay", false));
        stack.push(context("battle", false));

        assert_eq!(
            stack.current().map(|context| context.name.as_str()),
            Some("battle")
        );
        assert_eq!(stack.len(), 2);
        assert!(stack.contains("gameplay"));
        assert!(!stack.contains("menu"));
    }

    #[test]
    fn a_context_that_takes_the_events_stops_the_ones_below() {
        let mut stack = ContextStack::new();
        stack.push(context("gameplay", false));
        stack.push(context("battle", false));

        let visible = stack.visible();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].name, "battle");
    }

    #[test]
    fn a_context_that_passes_the_events_lets_the_ones_below_see_them() {
        let mut stack = ContextStack::new();
        stack.push(context("gameplay", false));
        stack.push(context("battle", true));

        let visible = stack.visible();
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0].name, "battle", "the one in charge is first");
        assert_eq!(visible[1].name, "gameplay");
    }

    #[test]
    fn the_context_on_the_top_goes_off_again() {
        let mut stack = ContextStack::new();
        stack.push(context("gameplay", false));
        stack.push(context("battle", false));

        let gone = stack.pop().expect("there is one");
        assert_eq!(gone.name, "battle");
        assert_eq!(
            stack.current().map(|context| context.name.as_str()),
            Some("gameplay")
        );
        assert!(stack.pop().is_some());
        assert!(stack.pop().is_none());
    }
}
