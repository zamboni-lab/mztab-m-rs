//! Iterative OBO ancestor search with an inline worklist and a lazy visited bitset.

use alloc::vec::Vec;

use crate::EXTERNAL_PARENT;

const INLINE_STACK_CAP: usize = 32;
const LAZY_VISITED_THRESHOLD: usize = 64;

struct Worklist {
    inline: [u32; INLINE_STACK_CAP],
    inline_len: usize,
    spill: Vec<u32>,
}

impl Worklist {
    fn new(start: u32) -> Self {
        let mut inline = [0_u32; INLINE_STACK_CAP];
        inline
            .first_mut()
            .into_iter()
            .for_each(|slot| *slot = start);
        Self {
            inline,
            inline_len: 1,
            spill: Vec::new(),
        }
    }

    fn push(&mut self, value: u32) {
        if let Some(slot) = self.inline.get_mut(self.inline_len) {
            *slot = value;
            self.inline_len += 1;
        } else {
            self.spill.push(value);
        }
    }

    fn pop(&mut self) -> Option<u32> {
        if let Some(value) = self.spill.pop() {
            return Some(value);
        }
        let next = self.inline_len.checked_sub(1)?;
        self.inline_len = next;
        self.inline.get(next).copied()
    }
}

fn bit_is_set(bits: &[u64], idx: usize) -> bool {
    bits.get(idx / 64)
        .is_some_and(|word| word & (1_u64 << (idx % 64)) != 0)
}

fn bit_set(bits: &mut [u64], idx: usize) -> bool {
    let mut was_unset = false;
    bits.get_mut(idx / 64).into_iter().for_each(|word| {
        let mask = 1_u64 << (idx % 64);
        was_unset = *word & mask == 0;
        *word |= mask;
    });
    was_unset
}

/// Returns whether `ancestor` is reachable from `start_idx` along `parents_at` edges.
pub(crate) fn dfs_descendant<'a, I>(
    start_idx: usize,
    term_count: usize,
    ancestor: &str,
    parents_at: impl Fn(usize) -> I,
) -> bool
where
    I: Iterator<Item = (&'a str, u32)>,
{
    let start = u32::try_from(start_idx).unwrap_or(u32::MAX);
    let mut stack = Worklist::new(start);
    let mut visited: Vec<u64> = Vec::new();
    let threshold = term_count.min(LAZY_VISITED_THRESHOLD);
    let mut steps = 0_usize;
    while let Some(idx) = stack.pop() {
        let i = usize::try_from(idx).unwrap_or(usize::MAX);
        if !visited.is_empty() && !bit_set(&mut visited, i) {
            continue;
        }
        steps = steps.saturating_add(1);
        if visited.is_empty() && steps > threshold {
            visited.resize(term_count.div_ceil(64).max(1), 0);
            bit_set(&mut visited, start_idx);
            bit_set(&mut visited, i);
        }
        for (parent_id, parent_idx) in parents_at(i) {
            if parent_id == ancestor {
                return true;
            }
            if parent_idx == EXTERNAL_PARENT {
                continue;
            }
            if !visited.is_empty()
                && bit_is_set(&visited, usize::try_from(parent_idx).unwrap_or(usize::MAX))
            {
                continue;
            }
            stack.push(parent_idx);
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use super::{Worklist, bit_is_set, bit_set};

    #[test]
    fn bitset_and_worklist_boundaries() {
        let mut bits = vec![0_u64; 2];
        for idx in [0_usize, 1, 63, 64, 65, 127] {
            assert!(!bit_is_set(&bits, idx));
            assert!(bit_set(&mut bits, idx));
            assert!(bit_is_set(&bits, idx));
            assert!(!bit_set(&mut bits, idx));
        }
        assert!(!bit_is_set(&bits, 128));
        assert!(!bit_set(&mut bits, 128));

        let mut list = Worklist::new(0);
        for v in 1..40_u32 {
            list.push(v);
        }
        let mut popped = Vec::new();
        while let Some(v) = list.pop() {
            popped.push(v);
        }
        assert_eq!(popped, (0..40_u32).rev().collect::<Vec<_>>());
    }
}
