//! Derived primitives on top of raw price series.

pub mod baselines;
pub mod cagr;
mod dca;
mod drawdown;
pub mod fund;
pub mod money;
pub mod regime;
pub mod sov_momentum;
mod volatility;

pub use dca::{dca_series, DcaPoint, DcaSummary};
pub use drawdown::{drawdown_series, DrawdownPoint, DrawdownSummary};
pub use money::{
    looks_like_tokenized_equity, rank_money_likeness, rank_money_likeness_min_years, score_coin,
    score_coin_min_years, MoneyScore,
};
pub use volatility::{volatility_series, VolPoint, VolSummary};

use crate::db::PricePoint;

#[derive(Debug, Clone)]
pub struct SeriesMetrics {
    pub returns: Vec<(i64, f64)>,
    pub vol: Vec<VolPoint>,
    pub drawdown: Vec<DrawdownPoint>,
    pub dca: Vec<DcaPoint>,
    pub vol_summary: VolSummary,
    pub dd_summary: DrawdownSummary,
    pub dca_summary: DcaSummary,
}

pub fn compute_all(prices: &[PricePoint], dca_amount: f64, vol_window: usize) -> SeriesMetrics {
    let returns = daily_returns(prices);
    let vol = volatility_series(&returns, vol_window);
    let drawdown = drawdown_series(prices);
    let dca = dca_series(prices, dca_amount);
    let vol_summary = VolSummary::from_series(&vol, &returns);
    let dd_summary = DrawdownSummary::from_series(&drawdown);
    let dca_summary = DcaSummary::from_series(&dca);
    SeriesMetrics {
        returns,
        vol,
        drawdown,
        dca,
        vol_summary,
        dd_summary,
        dca_summary,
    }
}

pub fn daily_returns(prices: &[PricePoint]) -> Vec<(i64, f64)> {
    let mut out = Vec::new();
    for w in prices.windows(2) {
        let a = w[0].price_usd;
        let b = w[1].price_usd;
        if a > 0.0 && b > 0.0 {
            out.push((w[1].ts, (b / a).ln()));
        }
    }
    out
}

/// Pack metrics into the DB-shaped tuple used by `Db::replace_metrics`.
pub fn pack_metrics_rows(
    prices: &[PricePoint],
    m: &SeriesMetrics,
) -> Vec<(
    i64,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
)> {
    use std::collections::HashMap;
    let rets: HashMap<i64, f64> = m.returns.iter().copied().collect();
    let vol30: HashMap<i64, f64> = m.vol.iter().map(|v| (v.ts, v.ann_vol)).collect();
    let dd: HashMap<i64, f64> = m.drawdown.iter().map(|d| (d.ts, d.drawdown)).collect();
    let mdd: HashMap<i64, f64> = m
        .drawdown
        .iter()
        .map(|d| (d.ts, d.max_dd_to_date))
        .collect();
    let dca_v: HashMap<i64, f64> = m.dca.iter().map(|d| (d.ts, d.value)).collect();
    let dca_c: HashMap<i64, f64> = m.dca.iter().map(|d| (d.ts, d.cost)).collect();

    let rets_only: Vec<(i64, f64)> = m.returns.clone();
    let vol90 = volatility_series(&rets_only, 90);
    let vol90_map: HashMap<i64, f64> = vol90.iter().map(|v| (v.ts, v.ann_vol)).collect();

    prices
        .iter()
        .map(|p| {
            (
                p.ts,
                rets.get(&p.ts).copied(),
                vol30.get(&p.ts).copied(),
                vol90_map.get(&p.ts).copied(),
                dd.get(&p.ts).copied(),
                mdd.get(&p.ts).copied(),
                dca_v.get(&p.ts).copied(),
                dca_c.get(&p.ts).copied(),
            )
        })
        .collect()
}
