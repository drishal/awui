//! A dependency-free QR encoder for mesh invite codes (`src/shared/qr.ts`). Byte mode, UTF-8, ECC level M by
//! default, versions 1-15 chosen by data length, and the mask the standard's four-rule penalty likes best.
//! The result is a boolean matrix (true = dark) that native clients can render without a DOM or package.
//! Versions beyond 15 are deliberately out of scope: level M still holds a 412-byte payload.

use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// QR error correction level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QrEcc { L, M, Q, H }
impl QrEcc {
    fn index(self) -> usize { match self { Self::L => 0, Self::M => 1, Self::Q => 2, Self::H => 3 } }
    fn bits(self) -> u32 { match self { Self::L => 1, Self::M => 0, Self::Q => 3, Self::H => 2 } }
    fn name(self) -> &'static str { match self { Self::L => "L", Self::M => "M", Self::Q => "Q", Self::H => "H" } }
}
// Per version: [EC per block, first group blocks, first group data, second group blocks, second group data].
const BLOCKS: [[[usize; 5]; 4]; 15] = [
    [[7,1,19,0,0],[10,1,16,0,0],[13,1,13,0,0],[17,1,9,0,0]],
    [[10,1,34,0,0],[16,1,28,0,0],[22,1,22,0,0],[28,1,16,0,0]],
    [[15,1,55,0,0],[26,1,44,0,0],[18,2,17,0,0],[22,2,13,0,0]],
    [[20,1,80,0,0],[18,2,32,0,0],[26,2,24,0,0],[16,4,9,0,0]],
    [[26,1,108,0,0],[24,2,43,0,0],[18,2,15,2,16],[22,2,11,2,12]],
    [[18,2,68,0,0],[16,4,27,0,0],[24,4,19,0,0],[28,4,15,0,0]],
    [[20,2,78,0,0],[18,4,31,0,0],[18,2,14,4,15],[26,4,13,1,14]],
    [[24,2,97,0,0],[22,2,38,2,39],[22,4,18,2,19],[26,4,14,2,15]],
    [[30,2,116,0,0],[22,3,36,2,37],[20,4,16,4,17],[24,4,12,4,13]],
    [[18,2,68,2,69],[26,4,43,1,44],[24,6,19,2,20],[28,6,15,2,16]],
    [[20,4,81,0,0],[30,1,50,4,51],[28,4,22,4,23],[24,3,12,8,13]],
    [[24,2,92,2,93],[22,6,36,2,37],[26,4,20,6,21],[28,7,14,4,15]],
    [[26,4,107,0,0],[22,8,37,1,38],[24,8,20,4,21],[22,12,11,4,12]],
    [[30,3,115,1,116],[24,4,40,5,41],[20,11,16,5,17],[24,11,12,5,13]],
    [[22,5,87,1,88],[24,5,41,5,42],[30,5,24,7,25],[24,11,12,7,13]],
];
const ALIGNMENT: [&[usize]; 15] = [
    &[], &[6,18], &[6,22], &[6,26], &[6,30], &[6,34], &[6,22,38], &[6,24,42], &[6,26,46], &[6,28,50], &[6,30,54], &[6,32,58], &[6,34,62], &[6,26,46,66], &[6,26,48,70],
];
const MAX_VERSION: usize = 15;
struct Gf { exp: [u8; 512], log: [u8; 256] }
static GF: LazyLock<Gf> = LazyLock::new(|| {
    let mut gf = Gf { exp: [0; 512], log: [0; 256] };
    let mut x = 1usize;
    for i in 0..255 {
        gf.exp[i] = x as u8;
        gf.log[x] = i as u8;
        x <<= 1;
        if x & 0x100 != 0 { x ^= 0x11d; }
    }
    for i in 255..512 { gf.exp[i] = gf.exp[i - 255]; }
    gf
});
fn gf_mul(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 { return 0; }
    GF.exp[GF.log[a as usize] as usize + GF.log[b as usize] as usize]
}
fn generator_poly(degree: usize) -> Vec<u8> {
    let mut poly = vec![1u8];
    for i in 0..degree {
        let factor = GF.exp[i];
        let mut next = vec![0; poly.len() + 1];
        next[0] = poly[0];
        for j in 1..poly.len() { next[j] = poly[j] ^ gf_mul(poly[j - 1], factor); }
        next[poly.len()] = gf_mul(*poly.last().unwrap(), factor);
        poly = next;
    }
    poly
}
/// The Reed-Solomon codewords for one block: `data` divided by the generator polynomial for `ec_count` codewords.
pub fn reed_solomon(data: &[u8], ec_count: usize) -> Vec<u8> {
    if ec_count == 0 { return Vec::new(); }
    let generator = generator_poly(ec_count);
    let mut rem = vec![0; ec_count];
    for &value in data {
        let factor = value ^ rem[0];
        rem.rotate_left(1);
        *rem.last_mut().unwrap() = 0;
        if factor != 0 { for i in 0..ec_count { rem[i] ^= gf_mul(generator[i + 1], factor); } }
    }
    rem
}
/// The 15-bit format information for a level and mask (ISO/IEC 18004 annex C).
pub fn format_bits(ecc: QrEcc, mask: u32) -> u32 {
    let data = (ecc.bits() << 3) | mask;
    let mut rem = data << 10;
    for i in (10..=14).rev() { if (rem >> i) & 1 != 0 { rem ^= 0x537 << (i - 10); } }
    ((data << 10) | rem) ^ 0x5412
}
/// The 18-bit version information for versions 7 and up (annex D).
pub fn version_bits(version: u32) -> u32 {
    let mut rem = version << 12;
    for i in (12..=17).rev() { if (rem >> i) & 1 != 0 { rem ^= 0x1f25 << (i - 12); } }
    (version << 12) | rem
}
fn spec(version: usize, ecc: QrEcc) -> [usize; 5] { BLOCKS[version - 1][ecc.index()] }
fn data_codewords(version: usize, ecc: QrEcc) -> usize { let [_, b1, d1, b2, d2] = spec(version, ecc); b1 * d1 + b2 * d2 }
fn byte_capacity(version: usize, ecc: QrEcc) -> usize { (data_codewords(version, ecc) * 8 - 4 - if version <= 9 { 8 } else { 16 }) / 8 }
fn pick_version(bytes: usize, ecc: QrEcc) -> Result<usize, String> {
    if let Some(version) = (1..=MAX_VERSION).find(|&version| bytes <= byte_capacity(version, ecc)) { return Ok(version); }
    Err(format!("QR code too long: {bytes} bytes do not fit version 15 level {} ({} bytes max)", ecc.name(), byte_capacity(MAX_VERSION, ecc)))
}
fn data_bytes(bytes: &[u8], version: usize, ecc: QrEcc) -> Vec<u8> {
    let total = data_codewords(version, ecc);
    let count_bits = if version <= 9 { 8 } else { 16 };
    let mut bits = Vec::new();
    let mut push = |value: usize, length: usize| { for i in (0..length).rev() { bits.push((value >> i) & 1); } };
    push(0b0100, 4);
    push(bytes.len(), count_bits);
    for &byte in bytes { push(byte as usize, 8); }
    let remaining = total * 8 - bits.len();
    for _ in 0..usize::min(4, remaining) { bits.push(0); }
    while bits.len() % 8 != 0 { bits.push(0); }
    let mut out = Vec::new();
    for chunk in bits.chunks_exact(8) { out.push(chunk.iter().fold(0, |byte, bit| (byte << 1) | *bit as u8)); }
    for i in 0..total - out.len() { out.push(if i % 2 == 0 { 0xec } else { 0x11 }); }
    out
}
fn interleave(data: &[u8], version: usize, ecc: QrEcc) -> Vec<u8> {
    let [ec_len, blocks1, data1, blocks2, data2] = spec(version, ecc);
    let mut blocks = Vec::new();
    let mut offset = 0;
    for (count, size) in [(blocks1, data1), (blocks2, data2)] {
        for _ in 0..count {
            let chunk = &data[offset..offset + size];
            offset += size;
            blocks.push((chunk.to_vec(), reed_solomon(chunk, ec_len)));
        }
    }
    let mut out = Vec::new();
    for i in 0..usize::max(data1, data2) { for (data, _) in &blocks { if let Some(&byte) = data.get(i) { out.push(byte); } } }
    for i in 0..ec_len { for (_, ec) in &blocks { out.push(ec[i]); } }
    out
}
struct Canvas { size: usize, dark: Vec<Vec<bool>>, reserved: Vec<Vec<bool>> }
fn blank_canvas(version: usize) -> Canvas {
    let size = version * 4 + 17;
    Canvas { size, dark: vec![vec![false; size]; size], reserved: vec![vec![false; size]; size] }
}
fn set_function(canvas: &mut Canvas, x: usize, y: usize, dark: bool) { canvas.dark[y][x] = dark; canvas.reserved[y][x] = true; }
fn draw_function_patterns(canvas: &mut Canvas, version: usize, ecc: QrEcc) {
    for i in 0..canvas.size { set_function(canvas, 6, i, i % 2 == 0); set_function(canvas, i, 6, i % 2 == 0); }
    let finders = [(0, 0), (canvas.size - 7, 0), (0, canvas.size - 7)];
    for (left, top) in finders {
        for dy in -1..=7isize { for dx in -1..=7isize {
            let (x, y) = (left as isize + dx, top as isize + dy);
            if x < 0 || y < 0 || x >= canvas.size as isize || y >= canvas.size as isize { continue; }
            let inside = (0..=6).contains(&dx) && (0..=6).contains(&dy);
            let dark = inside && (dx == 0 || dx == 6 || dy == 0 || dy == 6 || ((2..=4).contains(&dx) && (2..=4).contains(&dy)));
            set_function(canvas, x as usize, y as usize, dark);
        }}
    }
    let centres = ALIGNMENT[version - 1];
    let last = centres.len().wrapping_sub(1);
    for (i, &cx) in centres.iter().enumerate() { for (j, &cy) in centres.iter().enumerate() {
        if (i == 0 && j == 0) || (i == 0 && j == last) || (i == last && j == 0) { continue; }
        for dy in -2..=2isize { for dx in -2..=2isize { set_function(canvas, (cx as isize + dx).try_into().unwrap(), (cy as isize + dy).try_into().unwrap(), dx.abs() == 2 || dy.abs() == 2 || (dx == 0 && dy == 0)); }}
    }}
    if version >= 7 {
        let bits = version_bits(version as u32);
        for i in 0..18 {
            let (a, b) = (canvas.size - 11 + i % 3, i / 3);
            let dark = (bits >> i) & 1 != 0;
            set_function(canvas, a, b, dark);
            set_function(canvas, b, a, dark);
        }
    }
    draw_format(canvas, ecc, 0);
}
fn draw_format(canvas: &mut Canvas, ecc: QrEcc, mask: u32) {
    let bits = format_bits(ecc, mask);
    let bit = |i| (bits >> i) & 1 != 0;
    let size = canvas.size;
    for i in 0..=5 { set_function(canvas, 8, i, bit(i)); }
    set_function(canvas, 8, 7, bit(6));
    set_function(canvas, 8, 8, bit(7));
    set_function(canvas, 7, 8, bit(8));
    for i in 9..15 { set_function(canvas, 14 - i, 8, bit(i)); }
    for i in 0..8 { set_function(canvas, size - 1 - i, 8, bit(i)); }
    for i in 8..15 { set_function(canvas, 8, size - 15 + i, bit(i)); }
    set_function(canvas, 8, size - 8, true);
}
fn place_data(canvas: &mut Canvas, codewords: &[u8]) -> Result<(), String> {
    let size = canvas.size;
    let mut bit_index = 0;
    let mut right = size as isize - 1;
    while right >= 1 {
        if right == 6 { right = 5; }
        let upward = ((right + 1) & 2) == 0;
        for vert in 0..size {
            let y = if upward { size - 1 - vert } else { vert };
            for j in 0..2 {
                let x = right - j;
                if canvas.reserved[y][x as usize] { continue; }
                canvas.dark[y][x as usize] = bit_index < codewords.len() * 8 && ((codewords[bit_index >> 3] >> (7 - (bit_index & 7))) & 1) != 0;
                bit_index += 1;
            }
        }
        right -= 2;
    }
    let remainder = bit_index as isize - codewords.len() as isize * 8;
    if !(0..=7).contains(&remainder) { return Err(format!("QR data placement mismatch: {bit_index} modules for {} codewords", codewords.len())); }
    Ok(())
}
fn mask_bit(mask: usize, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y) % 2 == 0,
        1 => y % 2 == 0,
        2 => x % 3 == 0,
        3 => (x + y) % 3 == 0,
        4 => (x / 3 + y / 2) % 2 == 0,
        5 => (x * y) % 2 + (x * y) % 3 == 0,
        6 => ((x * y) % 2 + (x * y) % 3) % 2 == 0,
        _ => ((x + y) % 2 + (x * y) % 3) % 2 == 0,
    }
}
fn apply_mask(canvas: &mut Canvas, mask: usize) {
    for y in 0..canvas.size { for x in 0..canvas.size { if !canvas.reserved[y][x] && mask_bit(mask, x, y) { canvas.dark[y][x] = !canvas.dark[y][x]; } } }
}
fn line_penalty(line: &[bool], score: &mut usize) {
    let mut run = 1;
    for i in 1..line.len() {
        if line[i] == line[i - 1] { run += 1; }
        else { if run >= 5 { *score += 3 + run - 5; } run = 1; }
    }
    if run >= 5 { *score += 3 + run - 5; }
}
fn finder_penalty(line: &[bool], score: &mut usize) {
    const PATTERNS: [[bool; 11]; 2] = [[true,false,true,true,true,false,true,false,false,false,false], [false,false,false,false,true,false,true,true,true,false,true]];
    for window in line.windows(11) { for pattern in PATTERNS { if window == pattern { *score += 40; } } }
}
/// ISO/IEC 18004's four penalty rules, in units (lower is better).
fn penalty_score(dark: &[Vec<bool>]) -> usize {
    let size = dark.len();
    let mut score = 0;
    for row in dark { line_penalty(row, &mut score); }
    for x in 0..size { line_penalty(&dark.iter().map(|row| row[x]).collect::<Vec<_>>(), &mut score); }
    for y in 0..size - 1 { for x in 0..size - 1 {
        let colour = dark[y][x];
        if colour == dark[y][x + 1] && colour == dark[y + 1][x] && colour == dark[y + 1][x + 1] { score += 3; }
    }}
    for y in 0..size {
        let line = std::iter::repeat_n(false, 4).chain(dark[y].iter().copied()).chain(std::iter::repeat_n(false, 4)).collect::<Vec<_>>();
        finder_penalty(&line, &mut score);
    }
    for x in 0..size {
        let line = std::iter::repeat_n(false, 4).chain(dark.iter().map(|row| row[x])).chain(std::iter::repeat_n(false, 4)).collect::<Vec<_>>();
        finder_penalty(&line, &mut score);
    }
    let count = dark.iter().flatten().filter(|dark| **dark).count();
    let total = size * size;
    score + (count * 20).abs_diff(total * 10) / total * 10
}

/// Encode `text` as a QR matrix: `matrix[y][x]` is true for a dark module. `ecc: None` defaults to M.
pub fn encode_qr(text: &str, ecc: Option<QrEcc>) -> Result<Vec<Vec<bool>>, String> {
    let ecc = ecc.unwrap_or(QrEcc::M);
    let version = pick_version(text.len(), ecc)?;
    let codewords = interleave(&data_bytes(text.as_bytes(), version, ecc), version, ecc);
    let mut best = None;
    for mask in 0..8 {
        let mut canvas = blank_canvas(version);
        draw_function_patterns(&mut canvas, version, ecc);
        place_data(&mut canvas, &codewords)?;
        apply_mask(&mut canvas, mask);
        draw_format(&mut canvas, ecc, mask as u32);
        let score = penalty_score(&canvas.dark);
        if best.as_ref().is_none_or(|(_, best_score): &(Vec<Vec<bool>>, usize)| score < *best_score) { best = Some((canvas.dark, score)); }
    }
    Ok(best.unwrap().0)
}
fn is_dark(matrix: &[Vec<bool>], x: isize, y: isize) -> bool {
    if x < 0 || y < 0 { return false; }
    matrix.get(y as usize).is_some_and(|row| row.get(x as usize) == Some(&true))
}
/// Draw the matrix in a terminal with half blocks: two rows per text line, dark modules as foreground.
/// `quiet: None` is the source's two-module quiet zone.
pub fn qr_to_terminal(matrix: &[Vec<bool>], quiet: Option<usize>) -> String {
    let quiet = quiet.unwrap_or(2) as isize;
    let dimension = matrix.len() as isize + quiet * 2;
    let mut lines = Vec::new();
    for y in (0..dimension).step_by(2) {
        let mut line = String::new();
        for x in 0..dimension {
            let top = is_dark(matrix, x - quiet, y - quiet);
            let bottom = is_dark(matrix, x - quiet, y + 1 - quiet);
            line.push(if top && bottom { '█' } else if top { '▀' } else if bottom { '▄' } else { ' ' });
        }
        lines.push(line);
    }
    lines.join("\n")
}
/// Draw the matrix as an SVG: one run-length path over a white square, no scripts or styles.
/// Omitted scale and quiet zone default to 4, exactly as in TypeScript.
pub fn qr_to_svg(matrix: &[Vec<bool>], scale: Option<usize>, quiet: Option<usize>) -> String {
    let scale = scale.unwrap_or(4);
    let quiet = quiet.unwrap_or(4);
    let size = matrix.len();
    let dimension = size + quiet * 2;
    let mut runs = String::new();
    for y in 0..size {
        let mut x = 0;
        while x < size {
            if !is_dark(matrix, x as isize, y as isize) { x += 1; continue; }
            let start = x;
            while x < size && is_dark(matrix, x as isize, y as isize) { x += 1; }
            let width = x - start;
            runs.push_str(&format!("M{} {}h{width}v1h-{width}z", start + quiet, y + quiet));
        }
    }
    format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {dimension} {dimension}\" width=\"{}\" height=\"{}\" shape-rendering=\"crispEdges\"><rect width=\"{dimension}\" height=\"{dimension}\" fill=\"#ffffff\"/><path d=\"{runs}\" fill=\"#000000\"/></svg>", dimension * scale, dimension * scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn version_of(matrix: &[Vec<bool>]) -> usize { (matrix.len() - 17) / 4 }
    #[test]
    fn grows_exactly_past_every_level_m_capacity() {
        for (bytes, version) in [(0,1),(14,1),(15,2),(26,2),(27,3),(42,3),(43,4),(62,4),(63,5),(84,5),(85,6),(106,6),(107,7),(122,7),(123,8),(152,8),(153,9),(180,9),(181,10),(213,10),(214,11),(251,11),(252,12),(287,12),(288,13),(331,13),(332,14),(362,14),(363,15),(412,15)] {
            assert_eq!(version_of(&encode_qr(&"a".repeat(bytes), None).unwrap()), version);
        }
        assert!(encode_qr(&"a".repeat(413), None).unwrap_err().contains("413 bytes do not fit version 15 level M (412 bytes max)"));
        assert!(encode_qr(&"a".repeat(520), Some(QrEcc::L)).is_ok());
        assert!(encode_qr(&"a".repeat(521), Some(QrEcc::L)).unwrap_err().contains("version 15 level L (520 bytes max)"));
    }
    #[test]
    fn counts_utf8_bytes_and_covers_each_ecc_boundary() {
        assert_eq!(version_of(&encode_qr(&"é".repeat(7), None).unwrap()), 1);
        assert_eq!(version_of(&encode_qr(&"é".repeat(8), None).unwrap()), 2);
        assert_eq!(version_of(&encode_qr(&"日".repeat(4), None).unwrap()), 1);
        assert_eq!(version_of(&encode_qr(&"日".repeat(5), None).unwrap()), 2);
        for (ecc, bytes) in [(QrEcc::L,17),(QrEcc::Q,11),(QrEcc::H,7)] {
            assert_eq!(version_of(&encode_qr(&"a".repeat(bytes), Some(ecc)).unwrap()), 1);
            assert_eq!(version_of(&encode_qr(&"a".repeat(bytes + 1), Some(ecc)).unwrap()), 2);
        }
    }
    #[test]
    fn matches_published_format_and_version_bits() {
        let format = [0b101010000010010,0b101000100100101,0b101111001111100,0b101101101001011,0b100010111111001,0b100000011001110,0b100111110010111,0b100101010100000];
        for mask in 0..8 { assert_eq!(format_bits(QrEcc::M, mask), format[mask as usize]); }
        let versions = BTreeMap::from([(7,0x07c94),(8,0x085bc),(9,0x09a99),(10,0x0a4d3),(11,0x0bbf6),(12,0x0c762),(13,0x0d847),(14,0x0e60d),(15,0x0f928)]);
        for (version, bits) in versions { assert_eq!(version_bits(version), bits); }
    }
    #[test]
    fn matches_the_classic_hello_world_reed_solomon_vector() {
        let data = [32,91,11,120,209,114,220,77,67,64,236,17,236,17,236,17];
        assert_eq!(reed_solomon(&data,10), [196,35,39,119,235,215,231,226,93,23]);
        assert_eq!(reed_solomon(&[1,2,3],0), Vec::<u8>::new());
    }
    #[test]
    fn puts_finders_timing_format_and_always_dark_module_in_place() {
        let matrix = encode_qr("awui-invite:1:pair-me", None).unwrap();
        let size = matrix.len();
        for (left, top) in [(0,0),(size - 7,0),(0,size - 7)] {
            for dy in 0..7 { for dx in 0..7 {
                let expected = dx == 0 || dx == 6 || dy == 0 || dy == 6 || ((2..=4).contains(&dx) && (2..=4).contains(&dy));
                assert_eq!(matrix[top + dy][left + dx], expected);
            }}
        }
        for i in 0..8 {
            assert!(!matrix[7][i] && !matrix[i][7] && !matrix[7][size - 1 - i] && !matrix[i][size - 8] && !matrix[size - 8][i] && !matrix[size - 1 - i][7]);
        }
        for i in 8..size - 8 { assert_eq!(matrix[6][i], i % 2 == 0); assert_eq!(matrix[i][6], i % 2 == 0); }
        assert!(matrix[size - 8][8]);
    }
    #[test]
    fn is_deterministic_square_and_changes_with_the_input() {
        let first = encode_qr("awui-invite:1:determinism", None).unwrap();
        assert_eq!(first, encode_qr("awui-invite:1:determinism", None).unwrap());
        assert!(first.iter().all(|row| row.len() == first.len()));
        assert_ne!(first, encode_qr("awui-invite:1:something-else", None).unwrap());
    }
    #[test]
    fn writes_version_information_twice() {
        let matrix = encode_qr(&"a".repeat(122), None).unwrap();
        let size = matrix.len();
        let mut bits = 0;
        for i in 0..18 {
            let a = size - 11 + i % 3;
            let b = i / 3;
            assert_eq!(matrix[b][a], matrix[a][b]);
            if matrix[b][a] { bits |= 1 << i; }
        }
        assert_eq!(bits, 0x07c94);
    }
    #[test]
    fn renders_svg_and_terminal_in_a_square_with_a_quiet_zone() {
        let matrix = encode_qr("awui-invite:1:render", None).unwrap();
        let svg = qr_to_svg(&matrix, None, None);
        let dimension = matrix.len() + 8;
        assert!(svg.contains(&format!("viewBox=\"0 0 {dimension} {dimension}\"")));
        assert!(svg.contains(&format!("width=\"{}\"", dimension * 4)));
        assert!(!svg.contains("<script"));
        assert_eq!(svg.matches("<path ").count(), 1);
        let terminal = qr_to_terminal(&matrix, None);
        let lines = terminal.split('\n').collect::<Vec<_>>();
        assert_eq!(lines.len(), (matrix.len() + 4).div_ceil(2));
        assert!(lines.iter().all(|line| line.chars().count() == matrix.len() + 4 && line.chars().all(|c| "▀▄█ ".contains(c))));
        assert_eq!(lines[0], " ".repeat(matrix.len() + 4));
        assert_eq!(qr_to_terminal(&matrix, Some(0)).split('\n').count(), matrix.len().div_ceil(2));
        assert_eq!(qr_to_terminal(&matrix, Some(5)).split('\n').count(), (matrix.len() + 10).div_ceil(2));
    }
}
