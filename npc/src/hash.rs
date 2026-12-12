//! A hash that stays the same from one build to the next (FNV-1a), for what must be replayable or
//! comparable: a seeded draw, a fingerprint, an alias. Not meant as cryptography.

/// FNV-1a over `parts`, each followed by a 0 byte (so `["ab", "c"]` and `["a", "bc"]` differ).
pub fn stable_hash(parts: &[&str]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for b in p.bytes().chain([0u8]) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_are_kept_apart_and_the_value_never_moves() {
        assert_ne!(stable_hash(&["ab", "c"]), stable_hash(&["a", "bc"]));
        // A seeded draw replays the same: this value must never change.
        assert_eq!(stable_hash(&[]), 0xcbf2_9ce4_8422_2325);
        assert_eq!(stable_hash(&["a"]), stable_hash(&["a"]));
    }
}
