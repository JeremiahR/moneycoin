//! CAGR and risk-adjusted return primitives.

use crate::db::PricePoint;

#[derive(Debug, Clone, Default)]
pub struct CagrSummary {
    /// Price buy-and-hold CAGR
    pub price_cagr: f64,
    /// DCA portfolio CAGR (from first buy to last mark)
    pub dca_cagr: f64,
    pub years: f64,
    pub total_return: f64,
    /// CAGR / |max_drawdown| — higher is better
    pub calmar: f64,
    /// CAGR / full-sample ann vol
    pub sharpe_proxy: f64,
}

pub fn years_between(start_ts: i64, end_ts: i64) -> f64 {
    ((end_ts - start_ts) as f64 / 86_400.0 / 365.25).max(1e-9)
}

pub fn cagr(start_value: f64, end_value: f64, years: f64) -> f64 {
    if start_value <= 0.0 || end_value <= 0.0 || years <= 0.0 {
        return 0.0;
    }
    (end_value / start_value).powf(1.0 / years) - 1.0
}

pub fn price_cagr(prices: &[PricePoint]) -> Option<(f64, f64, f64)> {
    let first = prices.first()?;
    let last = prices.last()?;
    if first.price_usd <= 0.0 || last.price_usd <= 0.0 {
        return None;
    }
    let years = years_between(first.ts, last.ts);
    let total = last.price_usd / first.price_usd - 1.0;
    let c = cagr(first.price_usd, last.price_usd, years);
    Some((c, years, total))
}

/// DCA CAGR: treat cumulative cost as capital deployed; terminal portfolio value as end wealth.
/// This understates true IRR slightly vs XIRR but is a stable primitive.
pub fn dca_cagr(total_cost: f64, final_value: f64, years: f64) -> f64 {
    cagr(total_cost, final_value, years)
}

pub fn summarize(
    prices: &[PricePoint],
    dca_cost: f64,
    dca_value: f64,
    max_drawdown: f64,
    ann_vol: f64,
) -> CagrSummary {
    let (price_cagr, years, total_return) = price_cagr(prices).unwrap_or((0.0, 0.0, 0.0));
    let dca = if years > 0.0 {
        dca_cagr(dca_cost, dca_value, years)
    } else {
        0.0
    };
    let dd = max_drawdown.abs().max(1e-6);
    let calmar = price_cagr / dd;
    let sharpe_proxy = if ann_vol > 1e-9 {
        price_cagr / ann_vol
    } else {
        0.0
    };
    CagrSummary {
        price_cagr,
        dca_cagr: dca,
        years,
        total_return,
        calmar,
        sharpe_proxy,
    }
}
