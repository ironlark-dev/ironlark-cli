use std::sync::{Mutex, MutexGuard};

use crate::FetchError;

/// A mutex shared by the fetching threads; one poisoned by a panic ends the fetch as a fault.
pub trait Held<T> {
    fn held(&self) -> Result<MutexGuard<'_, T>, FetchError>;
}

impl<T> Held<T> for Mutex<T> {
    fn held(&self) -> Result<MutexGuard<'_, T>, FetchError> {
        self.lock().map_err(|_| FetchError::poisoned())
    }
}
