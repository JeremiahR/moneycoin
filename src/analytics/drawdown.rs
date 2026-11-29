//! Underwater equity / max drawdown primitives.

use crate::db::PricePoint;

#[derive(Debug, Clone)]
pub struct DrawdownPoint {
    pub ts: i64,
    /// (price / peak) - 1, usually <= 0
    pub drawdown: f64,
    /// worst drawdown observed up to this date
    pub max_dd_to_date: f64,
    pub peak_price: f64,
}

#[derive(Debug, Clone, Default)]
pub struct DrawdownSummary {
    pub max_drawdown: f64,
    pub max_dd_ts: Option<i64>,
    pub current_drawdown: f64,
}

impl DrawdownSummary {
    pub fn from_series(series: &[DrawdownPoint]) -> Self {
        let mut max_drawdown = 0.0;
        let mut max_dd_ts = None;
        for p in series {
            if p.drawdown < max_drawdown {
                max_drawdown = p.drawdown;
                max_dd_ts = Some(p.ts);
            }
        }
        let current_drawdown = series.last().map(|p| p.drawdown).unwrap_or(0.0);
        Self {
            max_drawdown,
            max_dd_ts,
            current_drawdown,
        }
    }
}

pub fn drawdown_series(prices: &[PricePoint]) -> Vec<DrawdownPoint> {
    let mut peak = 0.0_f64;
    let mut worst = 0.0_f64;
    let mut out = Vec::with_capacity(prices.len());
    for p in prices {
        if p.price_usd <= 0.0 {
            continue;
        }
        if p.price_usd > peak {
            peak = p.price_usd;
        }
        let dd = p.price_usd / peak - 1.0;
        if dd < worst {
            worst = dd;
        }
        out.push(DrawdownPoint {
            ts: p.ts,
            drawdown: dd,
            max_dd_to_date: worst,
            peak_price: peak,
        });
    }
    out
}
