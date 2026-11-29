//! Dollar-cost averaging simulation — fixed USD buy every day.

use crate::db::PricePoint;

#[derive(Debug, Clone)]
pub struct DcaPoint {
    pub ts: i64,
    pub cost: f64,
    pub units: f64,
    pub value: f64,
    /// value / cost
    pub multiple: f64,
}

#[derive(Debug, Clone, Default)]
pub struct DcaSummary {
    pub total_cost: f64,
    pub final_value: f64,
    pub multiple: f64,
    pub units: f64,
    pub days: usize,
}

impl DcaSummary {
    pub fn from_series(series: &[DcaPoint]) -> Self {
        match series.last() {
            Some(p) => Self {
                total_cost: p.cost,
                final_value: p.value,
                multiple: p.multiple,
                units: p.units,
                days: series.len(),
            },
            None => Self::default(),
        }
    }
}

/// Buy `amount_usd` of the asset on every available price day.
pub fn dca_series(prices: &[PricePoint], amount_usd: f64) -> Vec<DcaPoint> {
    let mut cost = 0.0;
    let mut units = 0.0;
    let mut out = Vec::with_capacity(prices.len());
    for p in prices {
        if p.price_usd <= 0.0 || !p.price_usd.is_finite() {
            continue;
        }
        cost += amount_usd;
        units += amount_usd / p.price_usd;
        let value = units * p.price_usd;
        out.push(DcaPoint {
            ts: p.ts,
            cost,
            units,
            value,
            multiple: if cost > 0.0 { value / cost } else { 0.0 },
        });
    }
    out
}
