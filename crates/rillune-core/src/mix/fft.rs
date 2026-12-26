//! A small Fourier transform, for the analysis: two real windows at a time.

/// The tables for one length, which is a power of two.
pub struct Fft {
    n: usize,
    cos: Vec<f32>,
    sin: Vec<f32>,
    order: Vec<u32>,
    re: Vec<f32>,
    im: Vec<f32>,
    hann: Vec<f32>,
}
impl Fft {
    pub fn new(n: usize) -> Self {
        assert!(n.is_power_of_two() && n >= 4);
        let turn = |i: usize| std::f32::consts::TAU * i as f32 / n as f32;
        let bits = n.trailing_zeros();
        Self {
            n,
            cos: (0..n / 2).map(|i| turn(i).cos()).collect(),
            sin: (0..n / 2).map(|i| -turn(i).sin()).collect(),
            order: (0..n as u32).map(|i| i.reverse_bits() >> (32 - bits)).collect(),
            re: vec![0.; n],
            im: vec![0.; n],
            hann: (0..n).map(|i| 0.5 - 0.5 * turn(i).cos()).collect(),
        }
    }
    /// The power of every bin up to half the rate, of two windows of the same length.
    pub fn power(&mut self, a: &[f32], b: &[f32], out: [&mut [f32]; 2]) {
        let n = self.n;
        for i in 0..n {
            let to = self.order[i] as usize;
            self.re[to] = a[i] * self.hann[i];
            self.im[to] = b[i] * self.hann[i];
        }
        let (re, im) = (&mut self.re[..n], &mut self.im[..n]);
        // The first step turns nothing.
        for (r, i) in re.chunks_exact_mut(2).zip(im.chunks_exact_mut(2)) {
            (r[0], r[1]) = (r[0] + r[1], r[0] - r[1]);
            (i[0], i[1]) = (i[0] + i[1], i[0] - i[1]);
        }
        let mut half = 2;
        while half < n {
            let step = n / (half * 2);
            for (r, i) in re.chunks_exact_mut(half * 2).zip(im.chunks_exact_mut(half * 2)) {
                let (r0, r1) = r.split_at_mut(half);
                let (i0, i1) = i.split_at_mut(half);
                for k in 0..half {
                    let (c, s) = (self.cos[k * step], self.sin[k * step]);
                    let (x, y) = (r1[k] * c - i1[k] * s, r1[k] * s + i1[k] * c);
                    (r1[k], i1[k]) = (r0[k] - x, i0[k] - y);
                    (r0[k], i0[k]) = (r0[k] + x, i0[k] + y);
                }
            }
            half *= 2;
        }
        // The two are told apart by what is mirrored in them.
        let [pa, pb] = out;
        let scale = 4. / (n * n) as f32;
        for k in 0..n / 2 {
            let m = (n - k) % n;
            let (ar, ai) = ((re[k] + re[m]) * 0.5, (im[k] - im[m]) * 0.5);
            let (br, bi) = ((im[k] + im[m]) * 0.5, (re[m] - re[k]) * 0.5);
            pa[k] = (ar * ar + ai * ai) * scale;
            pb[k] = (br * br + bi * bi) * scale;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_windows_are_measured_at_once_and_kept_apart() {
        let n = 512;
        let tone = |bin: f32, level: f32| -> Vec<f32> { (0..n).map(|i| (std::f32::consts::TAU * bin * i as f32 / n as f32).sin() * level).collect() };
        let mut fft = Fft::new(n);
        let (mut a, mut b) = (vec![0.; n / 2], vec![0.; n / 2]);
        fft.power(&tone(20., 1.), &tone(77., 0.5), [&mut a, &mut b]);
        let top = |p: &[f32]| (0..p.len()).max_by(|x, y| p[*x].total_cmp(&p[*y])).unwrap();
        assert_eq!((top(&a), top(&b)), (20, 77));
        // The window halves a tone: a full one reads as a quarter of its power.
        assert!((a[20] - 0.25).abs() < 0.01 && (b[77] - 0.0625).abs() < 0.003, "{} {}", a[20], b[77]);
        assert!(a[77] < 1e-8 && b[20] < 1e-8);
    }
}
