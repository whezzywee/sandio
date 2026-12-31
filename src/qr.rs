//! Shows a short text as a QR code, so a phone can sign in with its camera.
//! One size is enough: version 5 with medium correction, for up to 122 capital letters,
//! digits and colons.
use anyhow::{Context, Result, ensure};

pub const SIZE: usize = 37;
const DATA: usize = 86;
const CHECK: usize = 24;
const LETTERS: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
type Grid = [[bool; SIZE]; SIZE];

fn times(mut a: u8, mut b: u8) -> u8 {
    let mut out = 0;
    while b > 0 {
        if b & 1 == 1 {
            out ^= a;
        }
        a = (a << 1) ^ if a & 128 == 0 { 0 } else { 0x1d };
        b >>= 1;
    }
    out
}
/// Reed-Solomon check bytes.
fn check(data: &[u8]) -> [u8; CHECK] {
    let mut poly = [0; CHECK];
    poly[CHECK - 1] = 1;
    let mut root = 1;
    for _ in 0..CHECK {
        for i in 0..CHECK {
            poly[i] = times(poly[i], root) ^ poly.get(i + 1).copied().unwrap_or(0);
        }
        root = times(root, 2);
    }
    let mut out = [0; CHECK];
    for byte in data {
        let lead = byte ^ out[0];
        out.rotate_left(1);
        out[CHECK - 1] = 0;
        for i in 0..CHECK {
            out[i] ^= times(poly[i], lead);
        }
    }
    out
}
fn codewords(text: &str) -> Result<Vec<u8>> {
    let mut bits = vec![];
    let mut push = |value: usize, n: usize| bits.extend((0..n).rev().map(|i| value >> i & 1 == 1));
    ensure!(text.len() <= 122, "Too long for a QR code");
    let values = text
        .bytes()
        .map(|b| LETTERS.iter().position(|l| *l == b))
        .collect::<Option<Vec<_>>>()
        .context("Unsupported letter")?;
    push(0b0010, 4);
    push(values.len(), 9);
    for pair in values.chunks(2) {
        match pair {
            [a, b] => push(a * 45 + b, 11),
            [a] => push(*a, 6),
            _ => {}
        }
    }
    bits.resize((bits.len() + 4).min(DATA * 8), false);
    bits.resize(bits.len().next_multiple_of(8), false);
    let mut data: Vec<u8> = bits
        .chunks(8)
        .map(|b| b.iter().fold(0, |n, bit| n << 1 | u8::from(*bit)))
        .collect();
    let filled = data.len();
    data.extend((filled..DATA).map(|i| {
        if (i - filled).is_multiple_of(2) {
            0xec
        } else {
            0x11
        }
    }));
    let (a, b) = data.split_at(DATA / 2);
    let (x, y) = (check(a), check(b));
    let mix =
        |a: &[u8], b: &[u8]| -> Vec<u8> { a.iter().zip(b).flat_map(|(a, b)| [*a, *b]).collect() };
    Ok([mix(a, b), mix(&x, &y)].concat())
}
/// The fixed parts, and which squares they take.
fn frame() -> (Grid, Grid) {
    let (mut dark, mut fixed) = ([[false; SIZE]; SIZE], [[false; SIZE]; SIZE]);
    let mut set = |y: usize, x: usize, on: bool| {
        dark[y][x] = on;
        fixed[y][x] = true;
    };
    for i in 0..SIZE {
        set(6, i, i % 2 == 0);
        set(i, 6, i % 2 == 0);
    }
    for (top, left) in [(0, 0), (0, SIZE - 8), (SIZE - 8, 0)] {
        for y in 0..8usize {
            for x in 0..8usize {
                // The light border lies on the inner side of each corner.
                let (cy, cx) = (
                    if top == 0 { y } else { 7 - y },
                    if left == 0 { x } else { 7 - x },
                );
                let ring = cy.abs_diff(3).max(cx.abs_diff(3));
                set(top + y, left + x, ring != 2 && ring < 4);
            }
        }
    }
    for y in 0..5usize {
        for x in 0..5usize {
            set(28 + y, 28 + x, y.abs_diff(2).max(x.abs_diff(2)) != 1);
        }
    }
    for i in 0..9 {
        if i != 6 {
            set(8, i, false);
            set(i, 8, false);
        }
        if i < 8 {
            set(8, SIZE - 1 - i, false);
            set(SIZE - 1 - i, 8, false);
        }
    }
    set(SIZE - 8, 8, true);
    (dark, fixed)
}
fn flips(mask: usize, y: usize, x: usize) -> bool {
    0 == match mask {
        0 => (y + x) % 2,
        1 => y % 2,
        2 => x % 3,
        3 => (y + x) % 3,
        4 => (y / 2 + x / 3) % 2,
        5 => y * x % 2 + y * x % 3,
        6 => (y * x % 2 + y * x % 3) % 2,
        _ => ((y + x) % 2 + y * x % 3) % 2,
    }
}
fn label(grid: &mut Grid, mask: usize) {
    let mut rest = mask << 10;
    for i in (10..13).rev() {
        if rest >> i & 1 == 1 {
            rest ^= 0x537 << (i - 10);
        }
    }
    let bits = (mask << 10 | rest) ^ 0x5412;
    for i in 0..15 {
        let on = bits >> i & 1 == 1;
        match i {
            0..6 => grid[i][8] = on,
            6 | 7 => grid[i + 1][8] = on,
            8 => grid[8][7] = on,
            _ => grid[8][14 - i] = on,
        }
        if i < 8 {
            grid[8][SIZE - 1 - i] = on;
        } else {
            grid[SIZE - 15 + i][8] = on;
        }
    }
}
/// How hard a camera would find it. Lower is better.
fn penalty(grid: &Grid) -> usize {
    let mut score = 0;
    for turned in [false, true] {
        for a in 0..SIZE {
            let line: Vec<bool> = (0..SIZE)
                .map(|b| if turned { grid[b][a] } else { grid[a][b] })
                .collect();
            for run in line.chunk_by(|a, b| a == b) {
                if run.len() >= 5 {
                    score += run.len() - 2;
                }
            }
            for part in line.windows(11) {
                let like = |s: &[u8]| part.iter().zip(s).all(|(a, b)| *a == (*b == b'1'));
                if like(b"10111010000") || like(b"00001011101") {
                    score += 40;
                }
            }
        }
    }
    for y in 1..SIZE {
        for x in 1..SIZE {
            let on = grid[y][x];
            if [grid[y - 1][x], grid[y][x - 1], grid[y - 1][x - 1]] == [on; 3] {
                score += 3;
            }
        }
    }
    let dark = grid.iter().flatten().filter(|on| **on).count();
    score + (dark * 100 / (SIZE * SIZE)).abs_diff(50) / 5 * 10
}
pub fn encode(text: &str) -> Result<Grid> {
    let words = codewords(text)?;
    let (mut grid, fixed) = frame();
    let mut bits = words
        .iter()
        .flat_map(|w| (0..8).rev().map(move |i| w >> i & 1 == 1));
    // Two columns at a time from the right, up and down, around the timing line.
    let columns = (0..SIZE).rev().filter(|x| *x != 6).collect::<Vec<_>>();
    for (i, pair) in columns.chunks(2).enumerate() {
        for step in 0..SIZE {
            let y = if i % 2 == 0 { SIZE - 1 - step } else { step };
            for &x in pair {
                if !fixed[y][x] {
                    grid[y][x] = bits.next().unwrap_or(false);
                }
            }
        }
    }
    let masked = |mask| {
        let mut out = grid;
        for y in 0..SIZE {
            for x in 0..SIZE {
                out[y][x] ^= !fixed[y][x] && flips(mask, y, x);
            }
        }
        label(&mut out, mask);
        out
    };
    (0..8).map(masked).min_by_key(penalty).context("No QR code")
}
/// Dark on white with the quiet border that cameras need.
pub fn svg(text: &str) -> Result<String> {
    let mut path = String::new();
    for (y, line) in encode(text)?.iter().enumerate() {
        for (x, _) in line.iter().enumerate().filter(|(_, on)| **on) {
            path += &format!("M{} {}h1v1h-1z", x + 3, y + 3);
        }
    }
    let n = SIZE + 6;
    Ok(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{0}" height="{0}" viewBox="0 0 {n} {n}" shape-rendering="crispEdges"><rect width="{n}" height="{n}" rx="2.5" fill="#fff"/><path fill="#0c0c11" d="{path}"/></svg>"##,
        n * 12
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn check_bytes_divide_evenly() {
        // Every root of the generator gives zero for the whole block.
        let data: Vec<u8> = (0..43).map(|i| i * 5 + 3).collect();
        let block = [data.as_slice(), &check(&data)].concat();
        let mut root = 1;
        for _ in 0..CHECK {
            assert_eq!(block.iter().fold(0, |sum, b| times(sum, root) ^ b), 0);
            root = times(root, 2);
        }
    }
    #[test]
    fn draws_a_whole_code() {
        let text = format!("SANDIO:1:{}:{}:J", "0F".repeat(10), "A7".repeat(32));
        assert_eq!(text.len(), 96);
        let grid = encode(&text).unwrap();
        // Finders in three corners only, and the timing line between them.
        assert!(grid[0][0] && grid[3][3] && !grid[1][1] && grid[0][SIZE - 1] && grid[SIZE - 1][0]);
        assert!((8..SIZE - 8).all(|i| grid[6][i] == (i % 2 == 0)));
        assert!(encode("lower case").is_err() && encode(&"A".repeat(123)).is_err());
        // Read again by a real decoder in the phone app's tests.
        if let Ok(out) = std::env::var("SANDIO_QR_OUT") {
            let art: String = grid
                .iter()
                .map(|l| {
                    l.iter()
                        .map(|on| if *on { '#' } else { '.' })
                        .collect::<String>()
                        + "\n"
                })
                .collect();
            std::fs::write(out, format!("{text}\n{art}")).unwrap();
        }
    }
}
