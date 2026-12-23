use std::sync::{Arc, OnceLock};

/// A request to stop a fetch or a lay-out, shared by every clone; it is checked before each read, every 1 MiB and between files.
#[derive(Debug, Clone, Default)]
pub struct Stop {
    requested: Arc<OnceLock<()>>,
}

impl Stop {
    /// A stop nobody has requested yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks every holder of a clone to stop at its next check.
    pub fn request(&self) {
        let _ = self.requested.set(());
    }

    pub(crate) fn check(&self) -> Result<(), crate::FetchError> {
        match self.requested.get() {
            Some(()) => Err(crate::FetchError::Stopped),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_reaches_every_clone() {
        let stop = Stop::new();
        let held = stop.clone();
        assert!(held.check().is_ok());
        stop.request();
        stop.request();
        assert!(matches!(held.check(), Err(crate::FetchError::Stopped)));
    }
}
