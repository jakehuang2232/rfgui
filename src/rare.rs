//! Storage for state few owners ever change: until one does, it reads one
//! shared initial value and pays for a pointer.

use std::ops::Deref;

pub(crate) trait Initial: Sized + 'static {
    const INITIAL: &'static Self;

    fn initial() -> Self;
}

/// Implements [`Initial`] from one constant expression.
macro_rules! initial_value {
    ($type:ty, $value:expr) => {
        impl crate::rare::Initial for $type {
            const INITIAL: &'static Self = &$value;

            fn initial() -> Self {
                $value
            }
        }
    };
}
pub(crate) use initial_value;

pub(crate) struct Rare<T>(Option<Box<T>>);

impl<T: Initial> Rare<T> {
    /// The owner's value, allocated if it has none yet. To write a field,
    /// prefer [`set_rare`], which leaves an equal value alone.
    pub(crate) fn make_mut(&mut self) -> &mut T {
        self.0.get_or_insert_with(|| Box::new(T::initial()))
    }

    /// The owner's value, unless it still is the initial one.
    pub(crate) fn get_mut(&mut self) -> Option<&mut T> {
        self.0.as_deref_mut()
    }
}

/// Writes one field, allocating only for a value that differs.
macro_rules! set_rare {
    ($rare:expr, $field:ident, $value:expr) => {{
        let value = $value;
        if $rare.$field != value {
            $rare.make_mut().$field = value;
        }
    }};
}
pub(crate) use set_rare;

impl<T> Default for Rare<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Initial> Deref for Rare<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0.as_deref().unwrap_or(T::INITIAL)
    }
}

impl<T: Initial + PartialEq> From<T> for Rare<T> {
    fn from(value: T) -> Self {
        Self((value != *T::INITIAL).then(|| Box::new(value)))
    }
}

impl<T: Clone> Clone for Rare<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: Initial + PartialEq> PartialEq for Rare<T> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<T: Initial + Eq> Eq for Rare<T> {}

impl<T: Initial + std::fmt::Debug> std::fmt::Debug for Rare<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}
