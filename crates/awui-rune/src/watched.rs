//! A value that counts its own changes, so what is worked out from it can tell "nothing changed" without reading it again.
//!
//! Every mutable access counts, whoever makes it and whether or not it ends up writing: a caller cannot forget to say so,
//! and the worst a needless count costs is one more read.

use std::ops::{Deref, DerefMut};

#[derive(Default)]
pub(crate) struct Watched<T> {
    value: T,
    revision: u64,
}

impl<T> Watched<T> {
    pub(crate) fn revision(&self) -> u64 { self.revision }
}

impl<T> Deref for Watched<T> {
    type Target = T;
    fn deref(&self) -> &T { &self.value }
}

impl<T> DerefMut for Watched<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.revision += 1;
        &mut self.value
    }
}
