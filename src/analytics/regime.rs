//! Simple regime classifier → buy / hold / sell leaning.
//!
//! Rules (primitives you can swap later):
//! - Trend: price vs SMA(200) and SMA(50)
//! - Momentum: 90d return
//! - Drawdown depth: deep underwater can be accumulation if trend intact
//! - Volatility regime: elevated vol → reduce size / caution

use crate::db::PricePoint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Buy,
    Hold,
    Sell,
}

impl Action {
    pub fn as_str(self) -> &'static str {
        match self {
            Action::Buy => "BUY",
            Action::Hold => "HOLD",
            Action::Sell => "SELL",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrendRegime {
    Bull,
    Neutral,
    Bear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolRegime {
    Low,
    Normal,
    High,
}

#[derive(Debug, Clone)]
pub struct RegimeSnapshot {
    pub ts: i64,
    pub price: f64,
    pub sma_50: Option<f64>,
    pub sma_200: Option<f64>,
    pub ret_90d: Option<f64>,
    pub drawdown: f64,
    pub ann_vol_30d: Option<f64>,
    pub trend: TrendRegime,
    pub vol_regime: VolRegime,
    pub action: Action,
    pub score: f64, // -1 sell .. +1 buy
    pub reason: String,
}

fn sma(prices: &[f64], window: usize) -> Option<f64> {
    if prices.len() < window {
        return None;
    }
    let slice = &prices[prices.len() - window..];
    Some(slice.iter().sum::<f64>() / window as f64)
}

fn rolling_vol(log_rets: &[f64], window: usize) -> Option<f64> {
    if log_rets.len() < window || window < 2 {
        return None;
    }
    let slice = &log_rets[log_rets.len() - window..];
    let n = slice.len() as f64;
    let mean = slice.iter().sum::<f64>() / n;
    let var = slice
        .iter()
        .map(|r| {
            let d = r - mean;
            d * d
        })
        .sum::<f64>()
        / (n - 1.0);
    Some(var.sqrt() * (365.0_f64).sqrt())
}

/// Classify the latest regime for a price series.
pub fn classify(prices: &[PricePoint]) -> Option<RegimeSnapshot> {
    if prices.len() < 30 {
        return None;
    }
    let px: Vec<f64> = prices.iter().map(|p| p.price_usd).collect();
    let mut log_rets = Vec::new();
    for w in px.windows(2) {
        if w[0] > 0.0 && w[1] > 0.0 {
            log_rets.push((w[1] / w[0]).ln());
        }
    }

    let price = *px.last()?;
    let sma_50 = sma(&px, 50);
    let sma_200 = sma(&px, 200);
    let ret_90d = if px.len() > 90 {
        let past = px[px.len() - 91];
        if past > 0.0 {
            Some(price / past - 1.0)
        } else {
            None
        }
    } else {
        None
    };

    let mut peak = 0.0_f64;
    for &p in &px {
        if p > peak {
            peak = p;
        }
    }
    let drawdown = if peak > 0.0 { price / peak - 1.0 } else { 0.0 };
    let ann_vol_30d = rolling_vol(&log_rets, 30);

    let trend = match (sma_50, sma_200) {
        (Some(s50), Some(s200)) if price > s50 && s50 > s200 => TrendRegime::Bull,
        (Some(s50), Some(s200)) if price < s50 && s50 < s200 => TrendRegime::Bear,
        (Some(s50), None) if price > s50 => TrendRegime::Bull,
        (Some(s50), None) if price < s50 => TrendRegime::Bear,
        _ => TrendRegime::Neutral,
    };

    let vol_regime = match ann_vol_30d {
        Some(v) if v < 0.40 => VolRegime::Low,
        Some(v) if v > 0.90 => VolRegime::High,
        Some(_) => VolRegime::Normal,
        None => VolRegime::Normal,
    };

    // Score: trend + momentum + mean-reversion-in-bull + vol penalty
    let mut score = 0.0_f64;
    let mut reasons = Vec::new();

    match trend {
        TrendRegime::Bull => {
            score += 0.45;
            reasons.push("uptrend");
        }
        TrendRegime::Bear => {
            score -= 0.45;
            reasons.push("downtrend");
        }
        TrendRegime::Neutral => reasons.push("sideways"),
    }

    if let Some(r) = ret_90d {
        if r > 0.15 {
            score += 0.25;
            reasons.push("+90d mom");
        } else if r < -0.15 {
            score -= 0.25;
            reasons.push("-90d mom");
        }
    }

    // In a bull trend, moderate drawdowns are buys; in bear, they are sells/traps.
    if drawdown < -0.25 && matches!(trend, TrendRegime::Bull) {
        score += 0.20;
        reasons.push("dip-in-bull");
    } else if drawdown < -0.35 && matches!(trend, TrendRegime::Bear) {
        score -= 0.15;
        reasons.push("falling-knife");
    } else if drawdown > -0.05 && matches!(trend, TrendRegime::Bull) {
        score += 0.05;
        reasons.push("near-highs");
    }

    match vol_regime {
        VolRegime::High => {
            score -= 0.15;
            reasons.push("high-vol");
        }
        VolRegime::Low => {
            score += 0.05;
            reasons.push("low-vol");
        }
        VolRegime::Normal => {}
    }

    let action = if score >= 0.25 {
        Action::Buy
    } else if score <= -0.25 {
        Action::Sell
    } else {
        Action::Hold
    };

    Some(RegimeSnapshot {
        ts: prices.last()?.ts,
        price,
        sma_50,
        sma_200,
        ret_90d,
        drawdown,
        ann_vol_30d,
        trend,
        vol_regime,
        action,
        score: score.clamp(-1.0, 1.0),
        reason: reasons.join(", "),
    })
}

/// Rolling regime history (weekly samples) for charting.
pub fn regime_series(prices: &[PricePoint], step: usize) -> Vec<RegimeSnapshot> {
    let step = step.max(1);
    let mut out = Vec::new();
    let mut i = 60usize;
    while i <= prices.len() {
        if let Some(snap) = classify(&prices[..i]) {
            out.push(snap);
        }
        i += step;
    }
    // always include latest
    if let Some(snap) = classify(prices) {
        if out.last().map(|s| s.ts) != Some(snap.ts) {
            out.push(snap);
        }
    }
    out
}
