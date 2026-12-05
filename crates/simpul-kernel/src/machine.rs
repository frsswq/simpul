//! Explicit state-machine primitives: monotonic fencing tokens and stack-inline
//! effect lists.
//!
//! Pure transitions take `&mut State` and an event and return [`Effects<E>`]
//! instead of performing I/O, timers, or UI mutations directly. Timed states
//! and async requests retain a non-zero [`Token`] issued by [`Seq`]; completions
//! carry that token back so stale responses are ignored structurally.

/// Non-zero monotonic fencing token for an async request, dialog, or timer.
///
/// Matches the `token > 0` invariant in `specs/EditorStateMachine.tla`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Token(u64);

impl Token {
    /// Raw non-zero numeric value of this token.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Monotonic issuer of non-zero [`Token`] values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seq(u64);

impl Seq {
    /// Issue the next non-zero fencing token, skipping `0` on wrap-around.
    #[must_use]
    pub fn issue(&mut self) -> Token {
        let next = self.0.wrapping_add(1);
        self.0 = if next == 0 { 1 } else { next };
        Token(self.0)
    }

    /// Last token issued, or `None` before the first [`Self::issue`] call.
    #[must_use]
    pub const fn current(self) -> Option<Token> {
        if self.0 == 0 {
            None
        } else {
            Some(Token(self.0))
        }
    }
}

/// Ordered effects requested by a state-machine transition.
///
/// Up to two effects stay inline on the stack with zero heap allocation;
/// three or more spill into a `Vec`.
#[must_use = "effects returned by state transitions must be handled"]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Effects<E> {
    #[default]
    None,
    One(E),
    Two(E, E),
    Many(Vec<E>),
}

impl<E> Effects<E> {
    /// Empty effect list.
    pub const fn none() -> Self {
        Self::None
    }

    /// Single inline effect.
    pub const fn one(effect: E) -> Self {
        Self::One(effect)
    }

    /// Two inline effects in execution order.
    pub const fn two(first: E, second: E) -> Self {
        Self::Two(first, second)
    }

    /// Whether no effects were requested.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        match self {
            Self::None => true,
            Self::Many(list) => list.is_empty(),
            Self::One(_) | Self::Two(..) => false,
        }
    }

    /// Append an effect to the end of the sequence.
    pub fn push(&mut self, effect: E) {
        *self = match std::mem::take(self) {
            Self::None => Self::One(effect),
            Self::One(first) => Self::Two(first, effect),
            Self::Two(first, second) => Self::Many(vec![first, second, effect]),
            Self::Many(mut list) => {
                list.push(effect);
                Self::Many(list)
            }
        };
    }
}

impl<E> Extend<E> for Effects<E> {
    fn extend<I: IntoIterator<Item = E>>(&mut self, iter: I) {
        for effect in iter {
            self.push(effect);
        }
    }
}

impl<E> IntoIterator for Effects<E> {
    type Item = E;
    type IntoIter = EffectsIter<E>;

    fn into_iter(self) -> Self::IntoIter {
        match self {
            Self::None => EffectsIter::Inline(None, None),
            Self::One(first) => EffectsIter::Inline(Some(first), None),
            Self::Two(first, second) => EffectsIter::Inline(Some(first), Some(second)),
            Self::Many(list) => EffectsIter::Many(list.into_iter()),
        }
    }
}

/// By-value iterator over [`Effects`].
pub enum EffectsIter<E> {
    Inline(Option<E>, Option<E>),
    Many(std::vec::IntoIter<E>),
}

impl<E> Iterator for EffectsIter<E> {
    type Item = E;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Inline(first, second) => first.take().or_else(|| second.take()),
            Self::Many(iter) => iter.next(),
        }
    }
}
