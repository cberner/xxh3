#![no_main]

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;

#[derive(Arbitrary, Debug)]
pub struct Config {
    hash128: bool,
    data: Vec<u8>,
    // None is the functions that don't take a seed
    seed: Option<u64>,
}

fuzz_target!(|config: Config| {
    let reference_seed = config.seed.unwrap_or(0);
    if config.hash128 {
        let hash = match config.seed {
            Some(seed) => xxh3::hash128_with_seed(&config.data, seed),
            None => xxh3::hash128(&config.data),
        };
        assert_eq!(hash, xxhash_reference::xxh3_128(&config.data, reference_seed));
    } else {
        let hash = match config.seed {
            Some(seed) => xxh3::hash64_with_seed(&config.data, seed),
            None => xxh3::hash64(&config.data),
        };
        assert_eq!(hash, xxhash_reference::xxh3_64(&config.data, reference_seed));
    }
});
