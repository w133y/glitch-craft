//! Shared copy-on-write pixels: a copy of a document, a history step or a render request
//! does not duplicate images and masks until someone changes them.
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

#[derive(Default, PartialEq, Eq)]
pub struct Shared<T>(Arc<T>);

impl<T> Shared<T> {
    pub fn new(v: T) -> Self {
        Self(Arc::new(v))
    }

    /// The same data as an `Arc` (without copying).
    pub fn arc(&self) -> Arc<T> {
        self.0.clone()
    }

    /// Whether two values share the same data.
    pub fn ptr_eq(a: &Self, b: &Self) -> bool {
        Arc::ptr_eq(&a.0, &b.0)
    }
}

impl<T: Clone> Shared<T> {
    /// Owned data (a copy only if someone else still holds it).
    pub fn into_inner(self) -> T {
        Arc::unwrap_or_clone(self.0)
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Deref for Shared<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

/// Writing copies the data if someone else shares it.
impl<T: Clone> DerefMut for Shared<T> {
    fn deref_mut(&mut self) -> &mut T {
        Arc::make_mut(&mut self.0)
    }
}

impl<T> From<T> for Shared<T> {
    fn from(v: T) -> Self {
        Self::new(v)
    }
}

impl<T> From<Arc<T>> for Shared<T> {
    fn from(v: Arc<T>) -> Self {
        Self(v)
    }
}

impl<T> FromIterator<T> for Shared<Vec<T>> {
    fn from_iter<I: IntoIterator<Item = T>>(it: I) -> Self {
        Self::new(it.into_iter().collect())
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clone_shares_until_write() {
        let a = Shared::new(vec![1u8, 2, 3]);
        let mut b = a.clone();
        assert!(Shared::ptr_eq(&a, &b));
        b[0] = 9;
        assert!(!Shared::ptr_eq(&a, &b));
        assert_eq!((a[0], b[0]), (1, 9));
    }
}
