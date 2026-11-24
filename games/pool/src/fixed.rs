//! Arithmetic in integers only: square roots, and sine and cosine by
//! CORDIC. Every machine computes these bit for bit the same.

/// 1.0 in the fixed point of [`cos_sin`]: 2^30.
pub const ONE: i64 = 1 << 30;

/// A full turn as an angle: angles are `u32`, wrapping like a circle.
pub const TURN: u64 = 1 << 32;

/// atan(2^-i) as a part of a turn, times 2^32.
const ATAN: [i64; 31] = [
    536870912, 316933406, 167458907, 85004756, 42667331, 21354465, 10679838, 5340245, 2670163,
    1335087, 667544, 333772, 166886, 83443, 41722, 20861, 10430, 5215, 2608, 1304, 652, 326, 163,
    81, 41, 20, 10, 5, 3, 1, 1,
];

/// The CORDIC gain for 31 steps, times 2^30.
const GAIN: i64 = 652_032_874;

/// The largest integer whose square is at most `n`.
pub fn isqrt(n: u64) -> u64 {
    if n < 2 {
        return n;
    }
    let bits = 64 - n.leading_zeros();
    // At least the root: 2^ceil(bits / 2).
    let mut x = 1u64 << bits.div_ceil(2);
    loop {
        let y = (x + n / x) / 2;
        if y >= x {
            return x;
        }
        x = y;
    }
}

/// Cosine and sine of `angle` (a full turn is 2^32), each times 2^30.
pub fn cos_sin(angle: u32) -> (i64, i64) {
    // As a signed number the angle is within half a turn either way; fold
    // it into a quarter turn either way, where CORDIC converges.
    let mut z = i64::from(angle as i32);
    let mut flip = false;
    if z > 1 << 30 {
        z -= 1 << 31;
        flip = true;
    } else if z < -(1 << 30) {
        z += 1 << 31;
        flip = true;
    }
    let (mut x, mut y) = (GAIN, 0i64);
    for (i, step) in ATAN.iter().enumerate() {
        let (dx, dy) = (y >> i, x >> i);
        if z >= 0 {
            x -= dx;
            y += dy;
            z -= step;
        } else {
            x += dx;
            y -= dy;
            z += step;
        }
    }
    if flip { (-x, -y) } else { (x, y) }
}

/// The angle of the vector (`x`, `y`), a full turn being 2^32; 0 for no
/// vector at all.
pub fn angle_of(x: i64, y: i64) -> u32 {
    if x == 0 && y == 0 {
        return 0;
    }
    let (mut x, mut y) = (x.clamp(-(1 << 60), 1 << 60), y.clamp(-(1 << 60), 1 << 60));
    while x.unsigned_abs() >= 1 << 30 || y.unsigned_abs() >= 1 << 30 {
        x >>= 1;
        y >>= 1;
    }
    let mut z: i64 = 0;
    if x < 0 {
        x = -x;
        y = -y;
        z = 1 << 31;
    }
    for (i, step) in ATAN.iter().enumerate() {
        let (dx, dy) = (y >> i, x >> i);
        if y > 0 {
            x += dx;
            y -= dy;
            z += step;
        } else {
            x -= dx;
            y += dy;
            z -= step;
        }
    }
    z.rem_euclid(TURN as i64) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_roots_are_exact_floors() {
        for n in (0..100_000u64).chain([u64::MAX, u64::MAX - 1, 1 << 62, (1 << 32) - 1]) {
            let r = isqrt(n);
            assert!(u128::from(r) * u128::from(r) <= u128::from(n), "{n}");
            assert!(u128::from(r + 1) * u128::from(r + 1) > u128::from(n), "{n}");
        }
    }

    #[test]
    fn sine_and_cosine_are_close_to_the_real_ones() {
        // The test may use floats; the game does not.
        for step in 0..4096u64 {
            let angle = (step * (TURN / 4096)) as u32;
            let (c, s) = cos_sin(angle);
            let a = angle as f64 / TURN as f64 * core::f64::consts::TAU;
            assert!((c as f64 / ONE as f64 - a.cos()).abs() < 1e-7, "{step}");
            assert!((s as f64 / ONE as f64 - a.sin()).abs() < 1e-7, "{step}");
            // And back again.
            let back = angle_of(c, s);
            let diff = back.wrapping_sub(angle) as i32;
            assert!(diff.abs() < 64, "{step}: {angle} came back as {back}");
        }
    }
}
