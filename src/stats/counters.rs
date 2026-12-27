//! The performance counters of Windows (PDH), the ones the Task Manager shows.

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW, PDH_FMT, PDH_FMT_COUNTERVALUE_ITEM_W,
    PDH_FMT_DOUBLE,
};

/// `PDH_FMT_NOCAP100`: a processor can be faster than its base clock.
const ABOVE_100: u32 = 0x8000;

/// Counters that are read together.
pub(super) struct Query(isize);

/// Of the [`Query`] it was added to.
#[derive(Clone, Copy)]
pub(super) struct Counter(isize);

impl Query {
    pub(super) fn new() -> Option<Self> {
        let mut query = 0;
        // SAFETY: the out-pointer outlives the call.
        (unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } == 0).then_some(Self(query))
    }

    /// By its English name, which works in every language.
    pub(super) fn add(&self, path: &str) -> Option<Counter> {
        let mut counter = 0;
        // SAFETY: the text and the out-pointer outlive the call.
        (unsafe { PdhAddEnglishCounterW(self.0, &HSTRING::from(path), 0, &mut counter) } == 0).then_some(Counter(counter))
    }

    /// Loads and speeds are those since the last time. False if there is
    /// nothing new.
    pub(super) fn collect(&self) -> bool {
        // SAFETY: the query is open for as long as `self`.
        unsafe { PdhCollectQueryData(self.0) == 0 }
    }

    /// Every value of a counter with its name, in small letters.
    pub(super) fn values(&self, counter: Counter) -> Option<Vec<(String, f64)>> {
        let format = PDH_FMT(PDH_FMT_DOUBLE.0 | ABOVE_100);
        let (mut bytes, mut count) = (0, 0);
        // SAFETY: the first call only tells the size. The buffer is as large
        // and aligned for the items; their names point into it while it lives.
        unsafe {
            PdhGetFormattedCounterArrayW(counter.0, format, &mut bytes, &mut count, None);
            if bytes == 0 {
                return None;
            }
            let mut buffer = vec![0u64; (bytes as usize).div_ceil(8)];
            let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(counter.0, format, &mut bytes, &mut count, Some(items)) != 0 {
                return None;
            }
            let items = std::slice::from_raw_parts(items, count as usize);
            // Status 0 and 1: valid, and valid with new data.
            let valid = items.iter().filter(|item| item.FmtValue.CStatus <= 1);
            Some(valid.map(|item| (item.szName.to_string().unwrap_or_default().to_lowercase(), item.FmtValue.Anonymous.doubleValue)).collect())
        }
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: opened by `new`, closed once. Its counters go with it.
        unsafe { PdhCloseQuery(self.0) };
    }
}
