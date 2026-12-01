//! A small, fast, non-cryptographic hasher (the Fx hash used by rustc) for the crate's
//! internal maps. Keys here are document positions and short strings from trusted taxonomy
//! structure, hashed millions of times per large DTS; SipHash dominated the profile.

use std::hash::{BuildHasherDefault, Hasher};

#[derive(Default, Clone, Copy)]
pub(crate) struct FxHasher {
    hash: u64,
}

const SEED: u64 = 0x51_7c_c1_b7_27_22_0a_95;

impl FxHasher {
    #[inline]
    fn add(&mut self, w: u64) {
        self.hash = (self.hash.rotate_left(5) ^ w).wrapping_mul(SEED);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut b = bytes;
        while b.len() >= 8 {
            self.add(u64::from_le_bytes(b[..8].try_into().unwrap()));
            b = &b[8..];
        }
        if b.len() >= 4 {
            self.add(u32::from_le_bytes(b[..4].try_into().unwrap()) as u64);
            b = &b[4..];
        }
        for &x in b {
            self.add(x as u64);
        }
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.add(i as u64);
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.add(i as u64);
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }
}

pub(crate) type FxBuild = BuildHasherDefault<FxHasher>;
pub(crate) type FxHashMap<K, V> = std::collections::HashMap<K, V, FxBuild>;
pub(crate) type FxHashSet<K> = std::collections::HashSet<K, FxBuild>;
pub(crate) type FxIndexMap<K, V> = indexmap::IndexMap<K, V, FxBuild>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::BuildHasher;

    #[test]
    fn distinct_keys_hash_differently_and_maps_work() {
        let b = FxBuild::default();
        assert_ne!(
            b.hash_one("ifrs-full_Assets"),
            b.hash_one("ifrs-full_Asset")
        );
        assert_eq!(b.hash_one((1u32, 2u32)), b.hash_one((1u32, 2u32)));
        let mut m: FxHashMap<&str, u32> = FxHashMap::default();
        for (i, k) in ["a", "b", "abcdefghijk", ""].iter().enumerate() {
            m.insert(k, i as u32);
        }
        assert_eq!(m.get("abcdefghijk"), Some(&2));
        assert_eq!(m.get(""), Some(&3));
    }
}
