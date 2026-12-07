use image::GrayImage;

#[path = "wechat_code/layout.rs"]
mod layout;

const ANGLES: usize = 72;
const ALPHANUMERIC: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";

pub(super) fn decode(
    image: &GrayImage,
    (x, y): (f64, f64),
    finder_distance: f64,
    rotation: f64,
) -> Option<String> {
    // The three finder centers lie 22.5 radial modules from the center.
    let nominal_pitch = finder_distance / 22.5;
    for threshold in [128, 160] {
        for phase in [0., -0.01, 0.01, -0.02, 0.02, -0.03, 0.03, -0.04, 0.04] {
            let directions: [(f64, f64); ANGLES] = std::array::from_fn(|row| {
                (rotation + phase + (row + 36) as f64 * std::f64::consts::TAU / ANGLES as f64)
                    .sin_cos()
            });
            for scale in [
                1., 0.98, 1.02, 0.96, 1.04, 0.94, 1.06, 0.92, 1.08, 0.90, 1.10, 0.88, 1.12,
            ] {
                let pitch = nominal_pitch * scale;
                for inner in 82..=134 {
                    let inner = f64::from(inner) / 10.;
                    let cell = |row: usize, ring: usize| {
                        let (sin, cos) = directions[row];
                        let radius = (inner + ring as f64) * pitch;
                        let px = (x + cos * radius).round();
                        let py = (y + sin * radius).round();
                        px >= 0.
                            && py >= 0.
                            && image
                                .get_pixel_checked(px as u32, py as u32)
                                .is_some_and(|pixel| pixel[0] < threshold)
                    };
                    if (1..ANGLES).step_by(2).filter(|&row| cell(row, 3)).count() < 26 {
                        continue;
                    }
                    let format = (1..ANGLES)
                        .step_by(2)
                        .fold(0u64, |bits, row| (bits << 1) | u64::from(cell(row, 6)));
                    for (index, &word) in layout::FORMAT.iter().enumerate() {
                        let word = u64::from(word);
                        let repeated = (word << 18) | word;
                        if (format ^ repeated).count_ones() > 3 {
                            continue;
                        }
                        if let Some(text) = decode_cells(index, &cell) {
                            return Some(text);
                        }
                    }
                }
            }
        }
    }
    None
}

fn decode_cells(format: usize, cell: &impl Fn(usize, usize) -> bool) -> Option<String> {
    // Each tuple holds the number of blocks, data bytes per block and parity bytes per block.
    // The format word encodes levels in M, L, H, Q order.
    const BLOCKS: [[(usize, usize, usize); 4]; 4] = [
        [(1, 25, 13), (1, 28, 10), (1, 14, 24), (1, 20, 18)],
        [(1, 35, 17), (1, 38, 14), (2, 10, 16), (2, 13, 13)],
        [(1, 43, 23), (1, 46, 20), (2, 12, 21), (2, 17, 16)],
        [(1, 35, 17), (1, 38, 14), (2, 10, 16), (2, 13, 13)],
    ];
    let version = format / 128;
    let mask = format % 32;
    let (blocks, data, parity) = BLOCKS[version][(format / 32) % 4];
    let mut words = vec![0u8; blocks * (data + parity)];
    let mut offset = 0;
    for (row, (&placement, &mask_bits)) in layout::PLACEMENT[version]
        .iter()
        .zip(&layout::MASK[mask])
        .enumerate()
    {
        for ring in 0..16 {
            if placement & (1 << ring) != 0 && offset < words.len() * 8 {
                let bit = cell(row, ring) ^ (mask_bits & (1 << ring) != 0);
                words[offset / 8] |= u8::from(bit) << (7 - offset % 8);
                offset += 1;
            }
        }
    }
    if offset != words.len() * 8 {
        return None;
    }
    let mut payload = Vec::with_capacity(blocks * data);
    for block in 0..blocks {
        let stream: Vec<_> = words.iter().skip(block).step_by(blocks).copied().collect();
        if !valid_parity(&stream, parity) {
            return None;
        }
        payload.extend_from_slice(&stream[..data]);
    }
    read_payload(&payload)
}

fn valid_parity(words: &[u8], parity: usize) -> bool {
    let mut root = 1;
    (0..parity).all(|_| {
        let remainder = words
            .iter()
            .fold(0, |value, byte| gf_multiply(value, root) ^ byte);
        root = gf_multiply(root, 2);
        remainder == 0
    })
}

fn gf_multiply(mut left: u8, mut right: u8) -> u8 {
    let mut product = 0;
    while right != 0 {
        if right & 1 != 0 {
            product ^= left;
        }
        left = (left << 1) ^ if left & 128 != 0 { 0x1d } else { 0 };
        right >>= 1;
    }
    product
}

fn read_payload(words: &[u8]) -> Option<String> {
    let mut position = 0;
    let mut read = |width: usize| {
        let mut value = 0;
        for _ in 0..width {
            let bit = words.get(position / 8)? >> (7 - position % 8) & 1;
            value = (value << 1) | usize::from(bit);
            position += 1;
        }
        Some(value)
    };
    let mode = read(4)?;
    let mut output = Vec::new();
    match mode {
        1 => {
            let count = read(10)?;
            for offset in (0..count).step_by(3) {
                let digits = (count - offset).min(3);
                let value = read([0, 4, 7, 10][digits])?;
                if value >= 10usize.pow(digits as u32) {
                    return None;
                }
                output.extend(format!("{value:0digits$}").bytes());
            }
        }
        2 => {
            let count = read(9)?;
            for _ in 0..count / 2 {
                let pair = read(11)?;
                output.push(*ALPHANUMERIC.get(pair / 45)?);
                output.push(*ALPHANUMERIC.get(pair % 45)?);
            }
            if count % 2 == 1 {
                output.push(*ALPHANUMERIC.get(read(6)?)?);
            }
        }
        4 => {
            let count = read(8)?;
            for _ in 0..count {
                output.push(read(8)? as u8);
            }
        }
        _ => return None,
    }
    (!output.is_empty())
        .then(|| String::from_utf8(output).ok())
        .flatten()
}
