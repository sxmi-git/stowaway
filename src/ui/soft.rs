//! Works out soft shadows, and what is seen through frosted glass.

/// How dark each pixel is in the top left corner of a box of `n` pixels with
/// soft edges: `edge` pixels further in it begins, with corners of `round`.
/// Says how wide that corner is, which goes as far as the middle.
pub fn soft_corner(n: usize, edge: f32, round: f32, sigma: f32) -> (usize, Vec<f32>) {
    let m = n.div_ceil(2);
    let half = n as f32 / 2.0;
    let into = |v: usize| ((v as f32 + 0.5 - half).abs() - (half - edge - round)).max(0.0);
    let far = (sigma * 3.0).ceil() as usize;
    // How much of a pixel reaches another, by how far it is from it. The middle
    // of the list is the pixel itself.
    let mut reach: Vec<f32> = (0..=2 * n).map(|i| i.abs_diff(n)).map(|d| if d <= far { (-((d * d) as f32) / (2.0 * sigma * sigma)).exp() } else { 0.0 }).collect();
    let sum: f32 = (0..=2 * far).map(|i| (-(i.abs_diff(far).pow(2) as f32) / (2.0 * sigma * sigma)).exp()).sum();
    reach.iter_mut().for_each(|w| *w /= sum);
    let mut soft = vec![0.0f32; m * m];
    let mut row = vec![0.0f32; m];
    // Only the rows in the round corners differ. All between them are the same,
    // and so are those as far from the other side.
    let mut y = 0;
    while y < m {
        let down = into(y);
        let until = if down > 0.0 { y + 1 } else { n - y };
        row.fill(0.0);
        for x in 0..n {
            let cover = (round - into(x).hypot(down) + 0.5).clamp(0.0, 1.0);
            if cover > 0.0 {
                row.iter_mut().zip(&reach[n - x..]).for_each(|(soft, w)| *soft += cover * w);
            }
        }
        for (to, line) in soft.chunks_exact_mut(m).enumerate() {
            let here = |from: usize| reach[n + from - to];
            let much: f32 = if down > 0.0 && y != n - 1 - y { here(y) + here(n - 1 - y) } else { (y..until).map(here).sum() };
            if much > 0.0 {
                line.iter_mut().zip(&row).for_each(|(soft, v)| *soft += much * v);
            }
        }
        y = if down > 0.0 { until } else { m };
    }
    (m, soft)
}

/// A small and blurred copy of a picture of `w` by `h` pixels of four bytes,
/// with rows of `wide` bytes: one pixel for each `step` of them in both
/// directions, which then flow into each other so many `times`. Gives how many
/// pixels that are across and down.
#[cfg(any(test, target_os = "macos"))]
pub fn blurred(picture: &[u8], wide: usize, (w, h): (usize, usize), step: usize, times: usize) -> (usize, usize, Vec<u8>) {
    let (across, down) = (w.div_ceil(step), h.div_ceil(step));
    let mut small = vec![[0.0f32; 4]; across * down];
    // Every other pixel is enough to know how bright it is there.
    for (n, sum) in small.iter_mut().enumerate() {
        let (x, y) = (n % across * step, n / across * step);
        let (mut whole, mut many) = ([0u32; 4], 0);
        for y in (y..(y + step).min(h)).step_by(2) {
            let row = &picture[y * wide + x * 4..y * wide + (x + step).min(w) * 4];
            for pixel in row.chunks_exact(8).map(|two| &two[..4]).chain(row.chunks_exact(8).remainder().chunks_exact(4)) {
                whole.iter_mut().zip(pixel).for_each(|(sum, v)| *sum += *v as u32);
                many += 1;
            }
        }
        *sum = whole.map(|v| v as f32 / many as f32);
    }
    for _ in 0..times {
        // Sideways, then up and down.
        for (next, long) in [(1, across), (across, down)] {
            let old = small.clone();
            for (n, to) in small.iter_mut().enumerate() {
                let at = n / next % long;
                let (before, after) = (if at == 0 { n } else { n - next }, if at + 1 == long { n } else { n + next });
                for i in 0..4 {
                    to[i] = (old[before][i] + old[n][i] * 2.0 + old[after][i]) / 4.0;
                }
            }
        }
    }
    (across, down, small.iter().flatten().map(|v| (v + 0.5) as u8).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_blurred_flows_into_each_other() {
        // White on the left, see-through on the right, in rows that are too long.
        let (w, h, wide) = (64, 20, 64 * 4 + 12);
        let mut picture = vec![99u8; wide * h];
        for y in 0..h {
            for x in 0..w {
                picture[y * wide + x * 4..][..4].fill(if x < 32 { 255 } else { 0 });
            }
        }
        let (across, down, small) = blurred(&picture, wide, (w, h), 8, 0);
        assert_eq!((across, down), (8, 3));
        let row = |small: &[u8], y: usize| (0..8).map(|x| small[(y * 8 + x) * 4 + 3]).collect::<Vec<_>>();
        assert_eq!(row(&small, 2), [255, 255, 255, 255, 0, 0, 0, 0]);
        let (.., small) = blurred(&picture, wide, (w, h), 8, 1);
        assert_eq!(row(&small, 0), [255, 255, 255, 191, 64, 0, 0, 0]);
        assert_eq!((row(&small, 1), row(&small, 2)), (row(&small, 0), row(&small, 0)));
        let (.., small) = blurred(&picture, wide, (w, h), 8, 9);
        assert!(row(&small, 1).windows(2).all(|two| two[0] > two[1]), "{:?}", row(&small, 1));
    }

    #[test]
    fn a_shadow_is_as_soft_as_it_should_be() {
        for (n, edge, round, sigma) in [(41, 9.0, 6.0, 3.0), (60, 12.0, 8.0, 4.0), (30, 5.0, 0.0, 2.0), (25, 3.0, 9.5, 1.0)] {
            // The long way: every pixel from every other.
            let half = n as f32 / 2.0;
            let into = |v: usize| ((v as f32 + 0.5 - half).abs() - (half - edge - round)).max(0.0);
            let cover = |x, y| (round - into(x).hypot(into(y)) + 0.5).clamp(0.0, 1.0);
            let far = (sigma * 3.0f32).ceil() as usize;
            let w = |a: usize, b: usize| if a.abs_diff(b) <= far { (-(a.abs_diff(b).pow(2) as f32) / (2.0 * sigma * sigma)).exp() } else { 0.0 };
            let sum: f32 = (0..=2 * far).map(|i| w(i, far)).sum();
            let (m, soft) = soft_corner(n, edge, round, sigma);
            for (y, x) in (0..m).flat_map(|y| (0..m).map(move |x| (y, x))) {
                let all: f32 = (0..n).flat_map(|b| (0..n).map(move |a| (a, b))).map(|(a, b)| cover(a, b) * w(a, x) * w(b, y)).sum();
                let (is, should) = (soft[y * m + x], all / sum / sum);
                assert!((is - should).abs() < 1e-3, "{n}: {is} instead of {should} at {x}, {y}");
            }
        }
    }
}
