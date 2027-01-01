//! How a state is written down: numbers and byte strings one after the
//! other, each string behind its length. What is written may hold keys, so
//! it lies in memory that is overwritten, and never in two places because
//! it grew.

use zeroize::Zeroizing;

pub(crate) struct Writer(Zeroizing<Vec<u8>>);

impl Writer {
    pub fn new() -> Self {
        Self(Zeroizing::new(Vec::new()))
    }

    fn push(&mut self, bytes: &[u8]) {
        let need = self.0.len().saturating_add(bytes.len());
        if need > self.0.capacity() {
            let mut larger = Zeroizing::new(Vec::with_capacity(need.saturating_mul(2)));
            larger.extend_from_slice(&self.0);
            self.0 = larger;
        }
        self.0.extend_from_slice(bytes);
    }

    pub fn num(&mut self, n: u64) {
        self.push(&n.to_be_bytes());
    }

    pub fn count(&mut self, n: usize) {
        self.num(n as u64);
    }

    pub fn bytes(&mut self, bytes: &[u8]) {
        self.count(bytes.len());
        self.push(bytes);
    }

    pub fn done(self) -> Zeroizing<Vec<u8>> {
        self.0
    }
}

pub(crate) struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn num(&mut self) -> Option<u64> {
        let (n, rest) = self.0.split_first_chunk::<8>()?;
        self.0 = rest;
        Some(u64::from_be_bytes(*n))
    }

    pub fn int<T: TryFrom<u64>>(&mut self) -> Option<T> {
        T::try_from(self.num()?).ok()
    }

    /// A number of things that follow: no more than there are bytes left,
    /// each taking one at least.
    pub fn count(&mut self) -> Option<usize> {
        self.int::<usize>().filter(|n| *n <= self.0.len())
    }

    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let len = self.int()?;
        let (bytes, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(bytes)
    }

    pub fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.bytes()?.try_into().ok()
    }

    pub fn text(&mut self) -> Option<&'a str> {
        std::str::from_utf8(self.bytes()?).ok()
    }

    pub fn end(&self) -> Option<()> {
        self.0.is_empty().then_some(())
    }
}
