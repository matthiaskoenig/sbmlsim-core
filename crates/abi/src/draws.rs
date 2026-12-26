//! The seeds of the draws of the SBML package distrib.
//!
//! A draw of an event assignment is one hidden parameter, `distrib__u__<id>` with the id
//! `<event>__<variable>__<n>` (`<event>` the id of the event, `event<k>` of the event `k` of
//! the document without one), which the engine sets to the next number of the stream of the
//! draw ([`draw_stream`]) before every evaluation of the assignments of the event; its value
//! is computed where the assignment reads it.
//!
//! A draw of an initial assignment (`uniform(0, 1)` of distrib) is compiled to two hidden
//! parameters: `distrib__u__<id>`, a uniform number of the open interval (0, 1) which the
//! engine sets before the initialization, and `distrib__x__<id>`, which an initial assignment
//! sets to the inverse distribution function of that number. `<id>` is `<target>__<n>`, the
//! symbol of the initial assignment and the place of the draw among the draws of its math in
//! pre-order from 0.
//!
//! The number of a draw is [`draw_unit`] of the seed of the request and the id: it depends on
//! nothing else, not on the order the draws are made in nor on the other draws of the model.
//! A request which runs many simulations (the points of a scan, the resets of a stepper, the
//! conditions of a fit) gives simulation `i` the seed [`child_seed`] of its seed and `i`.

pub use sbmlsim_sensitivity::random::Stream;

/// The prefix of the hidden parameter of the uniform number of a draw.
pub const DRAW_U_PREFIX: &str = "distrib__u__";

/// The prefix of the hidden parameter of the value of a draw.
pub const DRAW_X_PREFIX: &str = "distrib__x__";

/// The finalizer of SplitMix64: a bijection of the 64 bits which mixes every input bit into
/// every output bit.
const fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The 64-bit FNV-1a hash of the bytes of `id`.
fn fnv1a(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The error of a model with draws of distrib which is initialized without a seed: the
/// engine, a stepper and the initial values of a model as loaded refuse it alike.
pub fn no_seed(desc: &crate::ModelDescription) -> crate::EngineError {
    let ids: Vec<&str> = desc
        .draws
        .iter()
        .chain(desc.events.iter().flat_map(|event| &event.draws))
        .map(String::as_str)
        .collect();
    let places = match (desc.draws.is_empty(), draws_at_events(desc)) {
        (false, true) => "initial assignments and event assignments",
        (true, true) => "event assignments",
        _ => "initial assignments",
    };
    crate::EngineError::Request(format!(
        "model {} draws {} of distrib in its {places}: give a seed, from which the draws are \
         drawn",
        desc.id,
        ids.join(", ")
    ))
}

/// Whether a model draws in an event assignment: such a simulation needs a seed as one with
/// draws of the initial assignments does, and has no forward sensitivities.
#[must_use]
pub fn draws_at_events(desc: &crate::ModelDescription) -> bool {
    desc.events.iter().any(|event| !event.draws.is_empty())
}

/// The stream of the uniform numbers of the draw `id` of `seed`: xoshiro256++, seeded through
/// SplitMix64 from the seed and the mixed FNV-1a hash of the id. A draw of an initial
/// assignment takes its first number ([`draw_unit`]); a draw of an event assignment takes the
/// next one at every evaluation of the assignments of its event ([`next_unit`]).
#[must_use]
pub fn draw_stream(seed: u64, id: &str) -> Stream {
    Stream::new(seed ^ mix(fnv1a(id)))
}

/// The next uniform number of a stream of [`draw_stream`], of the open interval (0, 1): the
/// upper 52 bits `k` of its next output as `(k + 0.5) 2^-52`, so the number lies between
/// `2^-53` and `1 - 2^-53`, both of which are doubles.
pub fn next_unit(stream: &mut Stream) -> f64 {
    unit(stream.next_u64())
}

/// The uniform number of the draw `id` of `seed`, of the open interval (0, 1): the first one
/// of its stream ([`draw_stream`]).
#[must_use]
pub fn draw_unit(seed: u64, id: &str) -> f64 {
    next_unit(&mut draw_stream(seed, id))
}

/// The number of the upper 52 bits of a draw of 64, `(k + 0.5) 2^-52`. (Of 53 bits, the
/// largest would round to 1.)
fn unit(draw: u64) -> f64 {
    ((draw >> 12) as f64 + 0.5) * (1.0 / (1u64 << 52) as f64)
}

/// The seed of the simulation `index` of a request of the seed `seed` which runs many: the
/// seed itself for the simulation 0, otherwise the SplitMix64 finalizer of the seed plus the
/// SplitMix64 output of the index.
#[must_use]
pub const fn child_seed(seed: u64, index: u64) -> u64 {
    if index == 0 {
        seed
    } else {
        mix(seed.wrapping_add(mix(index.wrapping_mul(0x9e37_79b9_7f4a_7c15))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draw_unit_is_in_the_open_unit_interval() {
        for seed in [0, 1, u64::MAX] {
            for k in 0..100_000 {
                let u = draw_unit(seed, &format!("p__{k}"));
                assert!(u > 0.0 && u < 1.0, "{u} of {seed} and p__{k}");
            }
        }
    }

    #[test]
    fn the_extreme_draws_are_inside_the_unit_interval() {
        assert_eq!(unit(0), 2f64.powi(-53));
        assert_eq!(unit(u64::MAX), 1.0 - 2f64.powi(-53));
        assert!(unit(u64::MAX) < 1.0);
    }

    #[test]
    fn draw_bits_are_pinned() {
        assert_eq!(draw_unit(1, "x__0").to_bits(), 4_605_251_749_865_090_833);
        assert_eq!(child_seed(1, 1), 16_899_028_431_761_561_291);
    }

    #[test]
    fn draw_unit_depends_only_on_seed_and_id() {
        assert_eq!(
            draw_unit(7, "p__0").to_bits(),
            draw_unit(7, "p__0").to_bits()
        );
        assert_ne!(draw_unit(7, "p__0"), draw_unit(7, "p__1"));
        assert_ne!(draw_unit(7, "p__0"), draw_unit(8, "p__0"));
    }

    #[test]
    fn child_seed_zero_is_the_seed() {
        for seed in [0, 1, 7, u64::MAX] {
            assert_eq!(child_seed(seed, 0), seed);
        }
    }

    #[test]
    fn child_seeds_differ() {
        let seed = 7;
        let mut seen = std::collections::HashSet::new();
        for i in 1..1000 {
            let child = child_seed(seed, i);
            assert_ne!(child, seed);
            assert!(seen.insert(child), "child {i} repeats");
        }
    }

    #[test]
    fn draw_unit_has_a_uniform_mean() {
        let n = 100_000;
        let mean = (0..n)
            .map(|k| draw_unit(3, &format!("x__{k}")))
            .sum::<f64>()
            / f64::from(n);
        assert!((mean - 0.5).abs() < 0.005, "{mean}");
    }
}
