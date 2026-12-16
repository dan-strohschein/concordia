//! Decoding never panics on any input (M22 22.1b): seeded random bytes through every decoder.

use concordia_core::rng::SimRng;
use concordia_net_wire::delta::{self, Baseline, PropertyIndex, PropertyValues};
use concordia_net_wire::{BitReader, Quantize, codec, handshake};

fn random_bytes(rng: &mut SimRng, max_len: u32) -> Vec<u8> {
    let len = rng.next_u32() % (max_len + 1);
    (0..len).map(|_| rng.next_u32() as u8).collect()
}

const RULES: [Quantize; 4] = [
    Quantize::Exact,
    Quantize::Range {
        min: -10.0,
        max: 10.0,
        bits: 13,
    },
    Quantize::Unit { bits: 7 },
    Quantize::Rotation { bits: 11 },
];

#[test]
fn decode_never_panics_on_random_bytes() {
    let mut rng = SimRng::new(0x22_1b);
    let base = Baseline::at(3, PropertyValues::from([(PropertyIndex(0), "a".into())]));
    for round in 0..5_000 {
        let bytes = random_bytes(&mut rng, 96);
        let rule = RULES[round % RULES.len()];
        let _ = codec::decode_value(&mut BitReader::new(&bytes), rule);
        let _ = codec::decode_checked(
            &mut BitReader::new(&bytes),
            rule,
            <concordia_core::math::Vec3 as concordia_reflect::Reflect>::type_info(),
        );
        let _ = handshake::decode_hello(&bytes);
        let mixed = |i: PropertyIndex| RULES[usize::from(i.0) % RULES.len()];
        let _ = delta::read_delta(&mut BitReader::new(&bytes), &Baseline::empty(), mixed);
        let _ = delta::read_delta(&mut BitReader::new(&bytes), &base, mixed);
        let mut r = BitReader::new(&bytes);
        while r.read_varint().is_ok() {}
    }
}

#[test]
fn hellos_with_random_tails_never_panic() {
    let mut rng = SimRng::new(7);
    for _ in 0..2_000 {
        let mut bytes = handshake::HELLO_MAGIC.to_vec();
        bytes.extend(random_bytes(&mut rng, 200));
        let _ = handshake::decode_hello(&bytes);
    }
}
