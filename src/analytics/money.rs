//! Rank coins by high CAGR with contained drawdowns (Calmar-first).

use crate::analytics::cagr::{summarize as cagr_summarize, CagrSummary};
use crate::analytics::{compute_all, DcaSummary, DrawdownSummary, VolSummary};
use crate::db::{Coin, Db, PricePoint};

#[derive(Debug, Clone)]
pub struct MoneyScore {
    pub coin: Coin,
    /// Composite: Calmar-heavy, rewards CAGR, penalizes deep DD + wild vol
    pub score: f64,
    pub cagr: CagrSummary,
    pub vol: VolSummary,
    pub drawdown: DrawdownSummary,
    pub dca: DcaSummary,
    pub bars: usize,
    pub components: ScoreParts,
}

#[derive(Debug, Clone)]
pub struct ScoreParts {
    pub calmar_score: f64,
    pub cagr_score: f64,
    pub dd_score: f64,
    pub vol_score: f64,
    pub history_score: f64,
}

pub fn score_coin(coin: &Coin, prices: &[PricePoint], dca_amount: f64) -> Option<MoneyScore> {
    score_coin_min_years(coin, prices, dca_amount, 0.0)
}

pub fn score_coin_min_years(
    coin: &Coin,
    prices: &[PricePoint],
    dca_amount: f64,
    min_years: f64,
) -> Option<MoneyScore> {
    if prices.len() < 30 {
        return None;
    }
    let m = compute_all(prices, dca_amount, 30);
    let cagr = cagr_summarize(
        prices,
        m.dca_summary.total_cost,
        m.dca_summary.final_value,
        m.dd_summary.max_drawdown,
        m.vol_summary.full_sample_ann_vol,
    );

    // Softplus-ish maps into (0,1)
    let calmar_score = (1.0 - (-cagr.calmar.max(0.0)).exp()).clamp(0.0, 1.0);
    let cagr_score = (1.0 - (-cagr.price_cagr.max(0.0) * 2.0).exp()).clamp(0.0, 1.0);
    let max_dd = m.dd_summary.max_drawdown.abs();
    let dd_score = 1.0 / (1.0 + max_dd * 2.0);
    let vol = m.vol_summary.full_sample_ann_vol.max(0.0);
    let vol_score = 1.0 / (1.0 + vol);
    let years = cagr.years;
    if years < min_years {
        return None;
    }
    let history_score = (years / (years + 2.0)).clamp(0.0, 1.0);

    // Primary interest: good CAGR + minimal drawdowns
    let score = 0.35 * calmar_score
        + 0.30 * cagr_score
        + 0.20 * dd_score
        + 0.10 * vol_score
        + 0.05 * history_score;

    Some(MoneyScore {
        coin: coin.clone(),
        score,
        cagr,
        vol: m.vol_summary,
        drawdown: m.dd_summary,
        dca: m.dca_summary,
        bars: prices.len(),
        components: ScoreParts {
            calmar_score,
            cagr_score,
            dd_score,
            vol_score,
            history_score,
        },
    })
}

pub fn rank_money_likeness(db: &Db, dca_amount: f64) -> anyhow::Result<Vec<MoneyScore>> {
    rank_money_likeness_min_years(db, dca_amount, 1.0)
}

pub fn rank_money_likeness_min_years(
    db: &Db,
    dca_amount: f64,
    min_years: f64,
) -> anyhow::Result<Vec<MoneyScore>> {
    let coins = db.list_coins()?;
    let mut scores = Vec::new();
    for coin in coins {
        // Skip obvious non-crypto wrappers (Binance tokenized equities end in B + ticker)
        if looks_like_tokenized_equity(&coin.symbol) {
            continue;
        }
        let prices = db.prices_for(coin.id)?;
        if let Some(s) = score_coin_min_years(&coin, &prices, dca_amount, min_years) {
            scores.push(s);
        }
    }
    scores.sort_by(|a, b| {
        // Calmar first, then CAGR, then composite
        b.cagr
            .calmar
            .partial_cmp(&a.cagr.calmar)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                b.cagr
                    .price_cagr
                    .partial_cmp(&a.cagr.price_cagr)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(
                b.score
                    .partial_cmp(&a.score)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    Ok(scores)
}

/// Binance lists tokenized equities as e.g. AAPLB / AMZNB / COINB.
pub fn looks_like_tokenized_equity(symbol: &str) -> bool {
    let s = symbol.to_uppercase();
    if s.starts_with("1000")
        || s.ends_with("UP")
        || s.ends_with("DOWN")
        || s.ends_with("BULL")
        || s.ends_with("BEAR")
    {
        return true;
    }
    const KEEP: &[&str] = &[
        "BNB", "BCH", "BSV", "BTT", "BNT", "BAT", "BAND", "BEL", "BLUR", "BICO", "BOME", "BONK",
        "BB", "BARD", "BANK", "BABY", "BIO", "BMT", "BFUSD", "BNSOL", "BTTC", "WBTC",
    ];
    if KEEP.iter().any(|k| *k == s) {
        return false;
    }
    // Heuristic: alphabetic ticker ending in B with short stem → equity wrapper
    s.len() >= 4
        && s.ends_with('B')
        && s.chars().all(|c| c.is_ascii_alphabetic())
}
