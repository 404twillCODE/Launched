//! The shared shuffle. Every app must get the same order from the same seed, so this has
//! its own small generator (SplitMix64): changing it means raising `protocol::VERSION`.

/// The order in which `len` games are offered: a permutation of `0..len`.
pub fn order(seed: u32, len: usize) -> Vec<usize> {
    let mut state = u64::from(seed);
    let mut next = move || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    let mut out: Vec<usize> = (0..len).collect();
    for i in (1..len).rev() {
        out.swap(i, (next() % (i as u64 + 1)) as usize);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_is_a_fixed_permutation() {
        assert_eq!(order(42, 9), order(42, 9));
        assert_ne!(order(42, 9), order(43, 9));
        let mut sorted = order(7, 50);
        sorted.sort_unstable();
        assert_eq!(sorted, (0..50).collect::<Vec<_>>());
        assert!(order(1, 0).is_empty());
        // pinned: every version of the app must agree
        assert_eq!(order(12345, 8), [2, 4, 1, 5, 7, 6, 3, 0]);
    }
}
