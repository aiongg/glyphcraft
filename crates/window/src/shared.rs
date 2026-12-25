//! A part of the state that is copied by its address ([`Shared`]).

use std::ops::Deref;
use std::sync::Arc;

/// A value that several states have together. Two are equal when they are one in memory, without a look inside, or else when
/// their values are: comparing a state with the one after it costs as much as what changed.
#[derive(Debug, Default)]
pub struct Shared<T>(Arc<T>);

impl<T> Shared<T> {
    pub fn new(value: T) -> Shared<T> {
        Shared(Arc::new(value))
    }

    /// Whether both are one in memory.
    pub fn ptr_eq(a: &Shared<T>, b: &Shared<T>) -> bool {
        Arc::ptr_eq(&a.0, &b.0)
    }

    pub(crate) fn as_ptr(this: &Shared<T>) -> *const T {
        Arc::as_ptr(&this.0)
    }
}

impl<T: Clone> Shared<T> {
    /// The value to change: a copy of its own, where another state has it too.
    pub(crate) fn make_mut(this: &mut Shared<T>) -> &mut T {
        Arc::make_mut(&mut this.0)
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Shared(Arc::clone(&self.0))
    }
}

impl<T: PartialEq> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        Shared::ptr_eq(self, other) || self.0 == other.0
    }
}

impl<T> Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}
