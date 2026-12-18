//! Quality metrics and harmonic spectrum analysis (DFT) for encoder
//! calibration tables and periodic angle-error sequences.
use std::f32::consts::TAU;

/// Maximum harmonic order kept in the summary table.
pub const MAX_HARMONICS: usize = 32;

/// One harmonic component of a periodic error sequence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Harmonic {
    pub order: usize,
    /// Single-sided peak amplitude in the same unit as the input values.
    pub amplitude: f32,
    /// Phase in degrees (-180..=180), relative to a cosine basis.
    pub phase_deg: f32,
    /// Share of total AC energy (percent, 0..=100).
    pub energy_percent: f32,
}

/// Summary statistics and harmonic spectrum of a calibration table or error trace.
#[derive(Clone, Debug, PartialEq)]
pub struct Quality {
    pub total: usize,
    pub valid: usize,
    pub missing: usize,
    pub mean: f32,
    pub min: f32,
    pub max: f32,
    pub peak_abs: f32,
    pub peak_to_peak: f32,
    pub rms: f32,
    pub ac_rms: f32,
    /// Total harmonic distortion relative to the fundamental (1st harmonic), in percent.
    pub thd_percent: Option<f32>,
    /// Strongest harmonic component by amplitude.
    pub dominant: Option<Harmonic>,
    /// Harmonics 1..=min(N/2, MAX_HARMONICS) in order.
    pub harmonics: Vec<Harmonic>,
}

/// Analyze a contiguous slice of periodic samples. Returns None if no finite samples exist.
pub fn analyze_slice(values: &[f32]) -> Option<Quality> {
    let sparse: Vec<Option<f32>> = values.iter().map(|&v| v.is_finite().then_some(v)).collect();
    analyze_sparse(&sparse)
}

/// Analyze a possibly sparse periodic table (such as 6012 tables with missing indices).
/// Missing entries are circularly interpolated only for the DFT while `valid` and
/// `missing` record the raw coverage.
pub fn analyze_sparse(values: &[Option<f32>]) -> Option<Quality> {
    let total = values.len();
    let present: Vec<(usize, f32)> = values
        .iter()
        .enumerate()
        .filter_map(|(i, v)| v.filter(|x| x.is_finite()).map(|x| (i, x)))
        .collect();
    let valid = present.len();
    if valid == 0 {
        return None;
    }
    let missing = total - valid;
    let sum: f64 = present.iter().map(|(_, v)| f64::from(*v)).sum();
    let mean = (sum / valid as f64) as f32;
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    let mut peak_abs = 0f32;
    let mut sq_sum = 0f64;
    let mut ac_sq_sum = 0f64;
    for &(_, v) in &present {
        min = min.min(v);
        max = max.max(v);
        peak_abs = peak_abs.max(v.abs());
        sq_sum += f64::from(v) * f64::from(v);
        let d = f64::from(v - mean);
        ac_sq_sum += d * d;
    }
    let rms = (sq_sum / valid as f64).sqrt() as f32;
    let ac_rms = (ac_sq_sum / valid as f64).sqrt() as f32;

    let dense = fill_circular(total, &present);
    let harmonics = dft_harmonics(&dense);
    let dominant = harmonics
        .iter()
        .copied()
        .max_by(|a, b| a.amplitude.total_cmp(&b.amplitude));
    let thd_percent = harmonics.first().and_then(|first| {
        if first.amplitude <= 1e-12 {
            return None;
        }
        let higher_sq: f64 = harmonics
            .iter()
            .skip(1)
            .map(|h| {
                let a = f64::from(h.amplitude);
                a * a
            })
            .sum();
        Some((higher_sq.sqrt() / f64::from(first.amplitude) * 100.) as f32)
    });

    Some(Quality {
        total,
        valid,
        missing,
        mean,
        min,
        max,
        peak_abs,
        peak_to_peak: max - min,
        rms,
        ac_rms,
        thd_percent,
        dominant,
        harmonics,
    })
}

fn fill_circular(total: usize, present: &[(usize, f32)]) -> Vec<f32> {
    if present.len() == total {
        return present.iter().map(|(_, v)| *v).collect();
    }
    if present.len() == 1 {
        return vec![present[0].1; total];
    }
    let mut dense = vec![0f32; total];
    let n = present.len();
    for seg in 0..n {
        let (i0, v0) = present[seg];
        let (i1, v1) = present[(seg + 1) % n];
        let span = if i1 > i0 { i1 - i0 } else { total - i0 + i1 };
        for step in 0..span {
            let idx = (i0 + step) % total;
            let t = step as f32 / span as f32;
            dense[idx] = v0 + t * (v1 - v0);
        }
    }
    dense
}

fn dft_harmonics(samples: &[f32]) -> Vec<Harmonic> {
    let n = samples.len();
    let max_order = (n / 2).min(MAX_HARMONICS);
    if max_order == 0 {
        return vec![];
    }
    let mut raw = Vec::with_capacity(max_order);
    let mut total_energy = 0f64;
    for k in 1..=max_order {
        let mut re = 0f64;
        let mut im = 0f64;
        for (i, &x) in samples.iter().enumerate() {
            let angle = f64::from(TAU) * (k * i) as f64 / n as f64;
            re += f64::from(x) * angle.cos();
            im -= f64::from(x) * angle.sin();
        }
        let scale = if k * 2 == n {
            1. / n as f64
        } else {
            2. / n as f64
        };
        let amplitude = (re * re + im * im).sqrt() * scale;
        let phase_deg = im.atan2(re).to_degrees() as f32;
        let energy = amplitude * amplitude * if k * 2 == n { 1. } else { 0.5 };
        total_energy += energy;
        raw.push((k, amplitude as f32, phase_deg, energy));
    }
    raw.into_iter()
        .map(|(order, amplitude, phase_deg, energy)| Harmonic {
            order,
            amplitude,
            phase_deg,
            energy_percent: if total_energy > 0. {
                (energy / total_energy * 100.) as f32
            } else {
                0.
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovers_known_harmonics_dc_and_thd() {
        let n = 64;
        let signal: Vec<f32> = (0..n)
            .map(|i| {
                let theta = i as f32 / n as f32 * TAU;
                0.005 + 0.01 * theta.cos() + 0.002 * (7. * theta).sin()
            })
            .collect();
        let q = analyze_slice(&signal).unwrap();
        assert_eq!((q.total, q.valid, q.missing), (64, 64, 0));
        assert!((q.mean - 0.005).abs() < 1e-5);
        assert!((q.harmonics[0].amplitude - 0.01).abs() < 1e-5);
        assert!((q.harmonics[0].phase_deg).abs() < 1e-3);
        assert!((q.harmonics[6].amplitude - 0.002).abs() < 1e-5);
        assert!((q.harmonics[6].phase_deg + 90.).abs() < 1e-3);
        assert_eq!(q.dominant.unwrap().order, 1);
        assert!((q.thd_percent.unwrap() - 20.).abs() < 1e-2);
    }

    #[test]
    fn sparse_table_reports_missing_count_and_keeps_dominant_order() {
        let n = 64;
        let mut sparse: Vec<Option<f32>> = (0..n)
            .map(|i| {
                let theta = i as f32 / n as f32 * TAU;
                Some(0.004 * (3. * theta).sin())
            })
            .collect();
        sparse[5] = None;
        sparse[17] = None;
        let q = analyze_sparse(&sparse).unwrap();
        assert_eq!((q.total, q.valid, q.missing), (64, 62, 2));
        assert_eq!(q.dominant.unwrap().order, 3);
        assert!(q.harmonics[2].amplitude > 0.0035);
    }

    #[test]
    fn empty_or_non_finite_input_returns_none() {
        assert!(analyze_slice(&[]).is_none());
        assert!(analyze_slice(&[f32::NAN, f32::INFINITY]).is_none());
    }
}
