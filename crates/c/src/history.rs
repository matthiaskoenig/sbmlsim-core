//! Per-instance storage lent to a native callback for the duration of one call.
use sbmlsim_abi::history as h;
use sbmlsim_engine::EngineError;

#[repr(C)]
pub(super) struct View {
    bytes: *mut u8,
    len: usize,
    frames: *mut f64,
    frame_len: usize,
    invalid: u32,
}

#[derive(Default)]
pub(super) struct Mirror {
    words: Vec<f64>,
    len: usize,
    scratch: std::ops::Range<usize>,
    invalid: bool,
}

fn invalid() -> EngineError {
    EngineError::Internal("invalid native delay history".into())
}

impl Mirror {
    fn bytes(&self) -> &[u8] {
        // The aligned backing also holds f64 scratch frames. All f64 bit patterns
        // are valid and this slice never outlives the borrow of the backing.
        unsafe { std::slice::from_raw_parts(self.words.as_ptr().cast(), self.len) }
    }
    pub fn update(
        &mut self,
        data: &[u8],
        updates: &[(usize, usize)],
        width: usize,
    ) -> Result<u32, EngineError> {
        let header = h::HEADER_BYTES as usize;
        if data.len() < header
            || data.len() > h::MAX_BYTES
            || updates
                .iter()
                .any(|&(i, n)| i.checked_add(n).is_none_or(|end| end > data.len()))
        {
            return Err(invalid());
        }
        let at = h::CAPACITY as usize;
        let capacity = u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        let words = width.checked_mul(capacity).ok_or_else(invalid)?;
        // The serialized table reserves the same scratch depth and width. A corrupt
        // header must never turn a short input into an unbounded allocation.
        if capacity > h::MAX_FRAMES || words > data.len() / 8 {
            return Err(invalid());
        }
        let at = h::SCRATCH as usize;
        let scratch = u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        let end = scratch
            .checked_add(words.checked_mul(8).ok_or_else(invalid)?)
            .ok_or_else(invalid)?;
        if !scratch.is_multiple_of(8) || scratch < header || end > data.len() {
            return Err(invalid());
        }
        let count = data.len().div_ceil(8);
        self.words
            .try_reserve(count.saturating_sub(self.words.len()))
            .map_err(|_| invalid())?;
        self.words.resize(count, 0.);
        self.len = data.len();
        self.scratch = scratch / 8..end / 8;
        // The vector is initialized and spans at least len bytes. No other
        // reference is used until this mutable byte view goes out of scope.
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(self.words.as_mut_ptr().cast::<u8>(), self.len)
        };
        bytes[..header].copy_from_slice(&data[..header]);
        for &(i, n) in updates {
            bytes[i..i + n].copy_from_slice(&data[i..i + n]);
        }
        self.invalid = false;
        Ok(1) // A presence marker, never a native address.
    }
    pub fn call<T>(&mut self, f: impl FnOnce(*mut View) -> T) -> T {
        let base = self.words.as_mut_ptr();
        let mut view = View {
            bytes: base.cast(),
            len: self.len,
            frames: base.wrapping_add(self.scratch.start),
            frame_len: self.scratch.len(),
            invalid: 0,
        };
        let result = f(&mut view);
        self.invalid |= view.invalid != 0;
        result
    }
    pub fn check(&self) -> Result<(), EngineError> {
        if self.invalid { Err(invalid()) } else { Ok(()) }
    }
    pub fn status(&self, data: &mut [u8]) -> Result<bool, EngineError> {
        if self.invalid
            || data.len() < h::HEADER_BYTES as usize
            || self.len < h::HEADER_BYTES as usize
        {
            return Err(invalid());
        }
        for (at, n) in [(h::STATUS, 4), (h::MAX_QUERY, 8), (h::MIN_LAG, 8)] {
            let at = at as usize;
            data[at..at + n].copy_from_slice(&self.bytes()[at..at + n]);
        }
        Ok(true)
    }
    pub fn queries(&self, at: usize, out: &mut [f64]) -> Result<bool, EngineError> {
        let n = std::mem::size_of_val(out);
        let source = self
            .bytes()
            .get(at..at.checked_add(n).ok_or_else(invalid)?)
            .ok_or_else(invalid)?;
        for (v, b) in out.iter_mut().zip(source.as_chunks::<8>().0) {
            *v = f64::from_le_bytes(*b);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_overflowing_and_misaligned_history_ranges_are_refused() {
        let mut hist = Mirror::default();
        let mut data = vec![0; h::HEADER_BYTES as usize + 32];
        assert!(hist.update(&data[..8], &[], 3).is_err());
        assert!(hist.update(&data, &[(usize::MAX, 8)], 3).is_err());
        let scratch = h::SCRATCH as usize;
        let capacity = h::CAPACITY as usize;
        data[scratch..scratch + 4].copy_from_slice(&h::HEADER_BYTES.to_le_bytes());
        data[capacity..capacity + 4].copy_from_slice(&1u32.to_le_bytes());
        assert!(hist.update(&data, &[], 3).is_ok());
        assert!(hist.status(&mut [0; 2]).is_err());
        assert!(hist.queries(usize::MAX, &mut [0.]).is_err());
        data[scratch..scratch + 4].copy_from_slice(&(h::HEADER_BYTES + 1).to_le_bytes());
        assert!(hist.update(&data, &[], 3).is_err());
        data[scratch..scratch + 4].copy_from_slice(&h::HEADER_BYTES.to_le_bytes());
        data[capacity..capacity + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(hist.update(&data, &[], 3).is_err());
    }
}
