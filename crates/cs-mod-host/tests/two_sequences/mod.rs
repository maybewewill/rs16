//! A small model, shared with the tests of plugins in other languages.

/// A model with two sequences, `idle` and `walk`, and one controller that turns by 45 degrees.
pub fn model() -> Vec<u8> {
    let mut data = vec![0u8; 244 + 112 + 24 + 2 * 176];
    let mut put = |at: usize, bytes: &[u8]| data[at..at + bytes.len()].copy_from_slice(bytes);
    let (bones, controllers, sequences) = (244, 356, 380);
    put(0, b"IDST");
    put(4, &10i32.to_le_bytes());
    for (at, value) in [(88, -16.0f32), (92, -16.0), (96, -36.0)] {
        put(at, &value.to_le_bytes());
    }
    for (at, value) in [(100, 16.0f32), (104, 16.0), (108, 72.0)] {
        put(at, &value.to_le_bytes());
    }
    let tables = [
        (140, 1, bones),
        (148, 1, controllers),
        (156, 0, 0),
        (164, 2, sequences),
        (172, 0, 0),
    ];
    for (at, count, from) in tables {
        put(at, &i32::to_le_bytes(count));
        put(at + 4, &i32::to_le_bytes(from as i32));
    }
    put(bones, b"root");
    for at in (bones + 32..bones + 64).step_by(4) {
        put(at, &(-1i32).to_le_bytes());
    }
    // `STUDIO_YR`, from -45 to 45.
    put(controllers + 4, &0x10i32.to_le_bytes());
    put(controllers + 8, &(-45.0f32).to_le_bytes());
    put(controllers + 12, &45.0f32.to_le_bytes());
    let walk: [(&[u8], i32, f32, f32); 2] = [(b"idle", 0, 0.0, 10.0), (b"walk", 1, 5.0, 20.0)];
    for (i, (label, looping, moves, half)) in walk.into_iter().enumerate() {
        let at = sequences + i * 176;
        put(at, label);
        put(at + 32, &30.0f32.to_le_bytes());
        put(at + 36, &looping.to_le_bytes());
        put(at + 56, &11i32.to_le_bytes());
        put(at + 76, &moves.to_le_bytes());
        put(at + 120, &1i32.to_le_bytes());
        for axis in 0..3 {
            put(at + 96 + axis * 4, &(-half - 1.0).to_le_bytes());
            put(at + 108 + axis * 4, &(half + 6.0).to_le_bytes());
        }
    }
    data
}
