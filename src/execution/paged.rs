//! An array of one value but where it was written, kept by page.

use std::ops::{Index, IndexMut};

const BITS: usize = 8;
const PAGE: usize = 1 << BITS;

/// `len` values, each the default until written. Only the pages written take room, so what
/// making, reading out and dropping one costs is by what was written, not by `len`.
pub(crate) struct Paged<T> {
    at: Box<[u32]>,
    cells: Vec<T>,
}

impl<T: Copy + Default> Paged<T> {
    pub(crate) fn new(len: usize) -> Self {
        Paged {
            at: vec![0; len.div_ceil(PAGE)].into(),
            cells: vec![T::default(); PAGE],
        }
    }

    /// Each value of a page written with its index, ascending.
    pub(crate) fn written(&self) -> impl Iterator<Item = (usize, T)> + '_ {
        let pages = self.at.iter().enumerate().filter(|p| *p.1 != 0);
        pages.flat_map(|(p, &c)| {
            let cells = &self.cells[c as usize..c as usize + PAGE];
            cells
                .iter()
                .enumerate()
                .map(move |(k, &v)| (p << BITS | k, v))
        })
    }

    #[cold]
    fn open(&mut self, page: usize) -> usize {
        let c = self.cells.len();
        self.cells.resize(c + PAGE, T::default());
        self.at[page] = c as u32;
        c
    }
}

impl<T> Index<usize> for Paged<T> {
    type Output = T;

    #[inline(always)]
    fn index(&self, i: usize) -> &T {
        &self.cells[self.at[i >> BITS] as usize | i & (PAGE - 1)]
    }
}

impl<T: Copy + Default> IndexMut<usize> for Paged<T> {
    #[inline(always)]
    fn index_mut(&mut self, i: usize) -> &mut T {
        let c = match self.at[i >> BITS] as usize {
            0 => self.open(i >> BITS),
            c => c,
        };
        &mut self.cells[c | i & (PAGE - 1)]
    }
}

#[cfg(test)]
mod tests {
    use super::Paged;

    #[test]
    fn values_are_the_default_until_written_and_read_out_in_order() {
        let mut p = Paged::<u32>::new(0x10010);
        assert_eq!((p[0], p[0x1000F], p.written().count()), (0, 0, 0));
        for (i, v) in [(0x1000F, 7), (3, 5), (0x4100, 9), (0x41FF, 2)] {
            p[i] = v;
        }
        let set: Vec<_> = p.written().filter(|e| e.1 != 0).collect();
        assert_eq!(set, [(3, 5), (0x4100, 9), (0x41FF, 2), (0x1000F, 7)]);
        assert_eq!((p[2], p[0x40FF], p[0x4200]), (0, 0, 0));
    }
}
