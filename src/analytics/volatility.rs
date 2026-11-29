//! Rolling annualized log-return volatility.

#[derive(Debug, Clone)]
pub struct VolPoint {
    pub ts: i64,
    /// annualized vol (sqrt(365) * stdev of daily log returns)
    pub ann_vol: f64,
}

#[derive(Debug, Clone, Default)]
pub struct VolSummary {
    pub latest_ann_vol: f64,
    pub mean_ann_vol: f64,
    pub median_ann_vol: f64,
    pub full_sample_ann_vol: f64,
}

impl VolSummary {
    pub fn from_series(series: &[VolPoint], returns: &[(i64, f64)]) -> Self {
        let latest_ann_vol = series.last().map(|v| v.ann_vol).unwrap_or(0.0);
        let mean_ann_vol = if series.is_empty() {
            0.0
        } else {
            series.iter().map(|v| v.ann_vol).sum::<f64>() / series.len() as f64
        };
        let mut sorted: Vec<f64> = series.iter().map(|v| v.ann_vol).collect();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let median_ann_vol = if sorted.is_empty() {
            0.0
        } else {
            sorted[sorted.len() / 2]
        };
        let full_sample_ann_vol = full_sample_vol(returns);
        Self {
            latest_ann_vol,
            mean_ann_vol,
            median_ann_vol,
            full_sample_ann_vol,
        }
    }
}

fn full_sample_vol(returns: &[(i64, f64)]) -> f64 {
    if returns.len() < 2 {
        return 0.0;
    }
    let n = returns.len() as f64;
    let mean = returns.iter().map(|(_, r)| *r).sum::<f64>() / n;
    let var = returns
        .iter()
        .map(|(_, r)| {
            let d = r - mean;
            d * d
        })
        .sum::<f64>()
        / (n - 1.0);
    var.sqrt() * (365.0_f64).sqrt()
}

pub fn volatility_series(returns: &[(i64, f64)], window: usize) -> Vec<VolPoint> {
    if window < 2 || returns.len() < window {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(returns.len().saturating_sub(window - 1));
    for i in (window - 1)..returns.len() {
        let slice = &returns[i + 1 - window..=i];
        let n = slice.len() as f64;
        let mean = slice.iter().map(|(_, r)| *r).sum::<f64>() / n;
        let var = slice
            .iter()
            .map(|(_, r)| {
                let d = r - mean;
                d * d
            })
            .sum::<f64>()
            / (n - 1.0);
        let ann = var.sqrt() * (365.0_f64).sqrt();
        out.push(VolPoint {
            ts: returns[i].0,
            ann_vol: ann,
        });
    }
    out
}
