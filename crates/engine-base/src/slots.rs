//! Typed state that command areas keep on the session and on each document, without the core
//! knowing its type.
//!
//! - Session slots ([`Session::slot`], [`Session::slot_mut`]) hold one value per type for the
//!   whole session: caches and settings of an area. They are not part of a command's rollback
//!   snapshot, so an area keeps only what stays correct if the command fails afterwards (caches
//!   keyed by document id and revision: a rollback puts a document's revision back, and a later
//!   change gets a number never used before, so a key never names two fonts) or changes its
//!   slot only once it has succeeded.
//! - Document extensions ([`DocState::ext`], [`DocState::set_ext`]) hold one shared value per type
//!   for one document. They are cloned with the document, so a failing command rolls them back
//!   with it, and closing the document drops them.
//!
//! An area reaches its state through an extension trait on [`Session`] or [`DocState`]
//! (`glyphcraft_engine::prelude`) rather than through these calls directly.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use crate::{DocState, Session};

/// The session's slots, one per type.
pub struct SessionSlots(HashMap<TypeId, Box<dyn Any + Send + Sync>>);

/// A new session starts with the installed slots ([`crate::cmd::registry::SlotInit`]).
impl Default for SessionSlots {
    fn default() -> Self {
        let slots = crate::cmd::registry::slot_inits().iter().map(|init| {
            let value = init.create();
            ((*value).type_id(), value)
        });
        SessionSlots(slots.collect())
    }
}

/// A document's extensions, one per type. Few areas keep one, so a list is enough.
#[derive(Clone, Default)]
pub struct DocExts(Vec<(TypeId, Arc<dyn Any + Send + Sync>)>);

impl fmt::Debug for DocExts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DocExts({})", self.0.len())
    }
}

impl DocExts {
    /// Sets and removes what differs in `after` from `before`, two states of a copy of this document.
    pub(crate) fn take_changes(&mut self, before: &DocExts, after: &DocExts) {
        let find = |exts: &DocExts, id: &TypeId| exts.0.iter().find(|(own, _)| own == id).map(|(_, value)| Arc::clone(value));
        for (id, value) in &after.0 {
            if find(before, id).is_some_and(|old| Arc::ptr_eq(&old, value)) {
                continue;
            }
            match self.0.iter_mut().find(|(own, _)| own == id) {
                Some((_, own)) => *own = Arc::clone(value),
                None => self.0.push((*id, Arc::clone(value))),
            }
        }
        self.0.retain(|(id, _)| find(before, id).is_none() || find(after, id).is_some());
    }

    /// Gives the extension of type `T` back as it is in `from`, also when there is none.
    pub(crate) fn take_back<T: Any>(&mut self, from: &DocExts) {
        let id = TypeId::of::<T>();
        self.0.retain(|(own, _)| *own != id);
        self.0.extend(from.0.iter().filter(|(own, _)| *own == id).cloned());
    }
}

impl Session {
    /// The session's slot of type `T`, if something has created it.
    pub fn slot<T: Any + Send + Sync>(&self) -> Option<&T> {
        self.slots.0.get(&TypeId::of::<T>()).and_then(|b| b.downcast_ref::<T>())
    }

    /// The session's slot of type `T`, created with its default value on first use.
    pub fn slot_mut<T: Any + Send + Sync + Default>(&mut self) -> &mut T {
        let slot = self.slots.0.entry(TypeId::of::<T>()).or_insert_with(|| Box::new(T::default()));
        if !slot.is::<T>() {
            *slot = Box::new(T::default());
        }
        // The map is keyed by the value's type, so the downcast cannot fail; the fallback only
        // keeps this function total.
        slot.downcast_mut::<T>().unwrap_or_else(|| Box::leak(Box::default()))
    }
}

impl DocState {
    /// The document's extension of type `T`, if it has one.
    pub fn ext<T: Any + Send + Sync>(&self) -> Option<&T> {
        self.exts.0.iter().find(|(id, _)| *id == TypeId::of::<T>()).and_then(|(_, v)| v.downcast_ref::<T>())
    }

    /// [`DocState::ext`] as a shared pointer, to keep after the session changes.
    pub fn ext_arc<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        let (_, v) = self.exts.0.iter().find(|(id, _)| *id == TypeId::of::<T>())?;
        v.clone().downcast::<T>().ok()
    }

    /// Sets the document's extension of type `T`, replacing the one before.
    pub fn set_ext<T: Any + Send + Sync>(&mut self, value: T) {
        let value: Arc<dyn Any + Send + Sync> = Arc::new(value);
        match self.exts.0.iter_mut().find(|(id, _)| *id == TypeId::of::<T>()) {
            Some((_, v)) => *v = value,
            None => self.exts.0.push((TypeId::of::<T>(), value)),
        }
    }

    /// Removes the document's extension of type `T`; returns it if there was one.
    pub fn remove_ext<T: Any + Send + Sync>(&mut self) -> Option<Arc<T>> {
        let i = self.exts.0.iter().position(|(id, _)| *id == TypeId::of::<T>())?;
        let (_, v) = self.exts.0.remove(i);
        v.downcast::<T>().ok()
    }
}
