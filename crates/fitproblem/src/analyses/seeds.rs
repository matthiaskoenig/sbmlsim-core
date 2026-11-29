//! numpy's `SeedSequence`: the state of a sequence of integers of entropy, which sbmlsim spreads
//! the seed of a predictive check over the mappings, the sizes of the groups and the subjects
//! with (`variability._group_seed`), so every set of virtual groups draws from a stream of its
//! own.

/// The words of the pool of a sequence.
const POOL_SIZE: usize = 4;
const INIT_A: u32 = 0x43b0_d7e5;
const MULT_A: u32 = 0x931e_8875;
const INIT_B: u32 = 0x8b51_f9dd;
const MULT_B: u32 = 0x58f3_8ded;
const MIX_MULT_L: u32 = 0xca01_f9dd;
const MIX_MULT_R: u32 = 0x4973_f715;
const XSHIFT: u32 = 16;

/// The words of 32 bits of the integers of an entropy, numpy's `_coerce_to_uint32_array`: every
/// integer its words from the lowest, zero a word of its own.
fn words(entropy: &[u64]) -> Vec<u32> {
    let mut out = Vec::new();
    for &n in entropy {
        if n == 0 {
            out.push(0);
            continue;
        }
        let mut n = n;
        while n > 0 {
            out.push((n & 0xffff_ffff) as u32);
            n >>= 32;
        }
    }
    out
}

/// The first word of 64 bits of the state of `SeedSequence(entropy)`,
/// `generate_state(1, dtype=np.uint64)[0]`.
#[must_use]
pub fn seed_sequence_u64(entropy: &[u64]) -> u64 {
    let entropy = words(entropy);
    let mut hash_const = INIT_A;
    let mut hashmix = |value: u32| -> u32 {
        let mut value = value ^ hash_const;
        hash_const = hash_const.wrapping_mul(MULT_A);
        value = value.wrapping_mul(hash_const);
        value ^ (value >> XSHIFT)
    };
    let mix = |x: u32, y: u32| -> u32 {
        let result = MIX_MULT_L
            .wrapping_mul(x)
            .wrapping_sub(MIX_MULT_R.wrapping_mul(y));
        result ^ (result >> XSHIFT)
    };
    let mut pool = [0_u32; POOL_SIZE];
    for (i, word) in pool.iter_mut().enumerate() {
        *word = hashmix(entropy.get(i).copied().unwrap_or(0));
    }
    for source in 0..POOL_SIZE {
        for destination in 0..POOL_SIZE {
            if source != destination {
                let mixed = hashmix(pool[source]);
                pool[destination] = mix(pool[destination], mixed);
            }
        }
    }
    for &word in entropy.iter().skip(POOL_SIZE) {
        for slot in &mut pool {
            let mixed = hashmix(word);
            *slot = mix(*slot, mixed);
        }
    }
    let mut hash_const = INIT_B;
    let mut state = [0_u32; 2];
    for (i, word) in state.iter_mut().enumerate() {
        let mut value = pool[i % POOL_SIZE] ^ hash_const;
        hash_const = hash_const.wrapping_mul(MULT_B);
        value = value.wrapping_mul(hash_const);
        *word = value ^ (value >> XSHIFT);
    }
    (u64::from(state[1]) << 32) | u64::from(state[0])
}

#[cfg(test)]
mod tests {
    use super::seed_sequence_u64;

    /// `int(np.random.SeedSequence(entropy).generate_state(1, dtype=np.uint64)[0])` of numpy 2.
    #[test]
    fn the_state_is_the_one_of_numpy() {
        for (entropy, want) in [
            (vec![0], 15_793_235_383_387_715_774_u64),
            (vec![1234, 0, 1, 0], 5_863_258_255_831_227_426),
            (vec![1234, 3, 5, 17], 29_968_329_982_907_177),
            (vec![(1 << 63) + 5, 1, 2, 3], 7_010_005_353_783_960_593),
            (vec![7], 16_920_295_385_781_661_272),
        ] {
            assert_eq!(seed_sequence_u64(&entropy), want, "{entropy:?}");
        }
    }
}
