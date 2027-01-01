//! Texts for numbers people set themselves.

use std::sync::OnceLock;

/// One place per possible number, made on first use. Labels are asked for on
/// every frame: this way memory is bounded, and no thread ever waits for a lock
/// once a text exists.
pub(super) struct LabelCache<const PLACES: usize>([OnceLock<String>; PLACES]);

impl<const PLACES: usize> LabelCache<PLACES> {
    pub(super) const fn new() -> Self {
        Self([const { OnceLock::new() }; PLACES])
    }

    /// `number` is less than `PLACES`.
    pub(super) fn get(&'static self, number: u32, make: fn(u32) -> String) -> &'static str {
        self.0[number as usize].get_or_init(|| make(number))
    }
}
