//! Works out soft shadows.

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

#[cfg(test)]
mod tests {
    use super::*;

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
