//! Multi-coin fund strategy primitives.
//!
//! Select high-CAGR / contained-DD names, skip SELL regimes, tilt to BUY,
//! equal-weight backtest as a research baseline.

use crate::analytics::money::{looks_like_tokenized_equity, score_coin_min_years};
use crate::analytics::regime::{classify, Action};
use crate::analytics::MoneyScore;
use crate::db::{Coin, Db, PricePoint};
use anyhow::Result;
use chrono::{Datelike, TimeZone, Utc};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone)]
pub struct FundConfig {
    pub dca_amount: f64,
    pub min_cagr: f64,
    pub max_abs_drawdown: f64,
    pub top_n: usize,
    pub exclude_stables: bool,
    /// Require this much price history before eligibility
    pub min_years: f64,
}

impl Default for FundConfig {
    fn default() -> Self {
        Self {
            dca_amount: 1.0,
            min_cagr: 0.05,
            max_abs_drawdown: 0.90,
            top_n: 8,
            exclude_stables: true,
            min_years: 2.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FundMember {
    pub score: MoneyScore,
    pub regime_action: Action,
    pub weight: f64,
}

#[derive(Debug, Clone)]
pub struct FundSnapshot {
    pub members: Vec<FundMember>,
    pub expected_cagr: f64,
    pub expected_max_dd: f64,
    pub notes: String,
}

#[derive(Debug, Clone)]
pub struct BacktestPoint {
    pub ts: i64,
    pub equity: f64,
    pub drawdown: f64,
}

#[derive(Debug, Clone)]
pub struct BacktestResult {
    pub equity: Vec<BacktestPoint>,
    pub cagr: f64,
    pub max_drawdown: f64,
    pub calmar: f64,
    pub final_equity: f64,
}

pub fn build_fund(db: &Db, cfg: &FundConfig) -> Result<FundSnapshot> {
    let coins = db.list_coins()?;
    let mut eligible: Vec<(MoneyScore, Action)> = Vec::new();

    for coin in coins {
        if cfg.exclude_stables && coin.category == "stable" {
            continue;
        }
        if looks_like_tokenized_equity(&coin.symbol) {
            continue;
        }
        let prices = db.prices_for(coin.id)?;
        let Some(ms) = score_coin_min_years(&coin, &prices, cfg.dca_amount, cfg.min_years) else {
            continue;
        };
        if ms.cagr.price_cagr < cfg.min_cagr {
            continue;
        }
        if ms.drawdown.max_drawdown.abs() > cfg.max_abs_drawdown {
            continue;
        }
        let action = classify(&prices).map(|r| r.action).unwrap_or(Action::Hold);
        eligible.push((ms, action));
    }

    // Prefer non-SELL names; if the tape is risk-off and everything is SELL,
    // still surface the Calmar leaders so the book isn't empty.
    let mut active: Vec<(MoneyScore, Action)> = eligible
        .iter()
        .filter(|(_, a)| *a != Action::Sell)
        .cloned()
        .collect();
    let mut notes_extra = String::new();
    if active.is_empty() {
        active = eligible.clone();
        notes_extra = " (all candidates in SELL — showing leaders anyway; size down)".into();
    }

    active.sort_by(|a, b| {
        b.0.cagr
            .calmar
            .partial_cmp(&a.0.cagr.calmar)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                b.0.cagr
                    .price_cagr
                    .partial_cmp(&a.0.cagr.price_cagr)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    active.truncate(cfg.top_n);

    if active.is_empty() {
        return Ok(FundSnapshot {
            members: vec![],
            expected_cagr: 0.0,
            expected_max_dd: 0.0,
            notes: "no eligible names".into(),
        });
    }

    let n = active.len() as f64;
    let mut raw: Vec<f64> = active
        .iter()
        .map(|(_, act)| match act {
            Action::Buy => 1.35,
            Action::Hold => 1.0,
            Action::Sell => 0.35, // keep a stub weight if forced into risk-off book
        })
        .collect();
    let sum: f64 = raw.iter().sum::<f64>().max(1e-9);
    for w in &mut raw {
        *w /= sum;
    }
    let eligible = active;

    let members: Vec<FundMember> = eligible
        .into_iter()
        .zip(raw)
        .map(|((score, regime_action), weight)| FundMember {
            score,
            regime_action,
            weight,
        })
        .collect();

    let expected_cagr = members
        .iter()
        .map(|m| m.weight * m.score.cagr.price_cagr)
        .sum();
    let expected_max_dd = members
        .iter()
        .map(|m| m.score.drawdown.max_drawdown.abs())
        .fold(0.0_f64, f64::max);

    Ok(FundSnapshot {
        notes: format!(
            "top {} by Calmar (CAGR/|DD|); BUY tilt; prefer non-SELL; n={n}{notes_extra}",
            cfg.top_n
        ),
        members,
        expected_cagr,
        expected_max_dd,
    })
}

/// Equal-weight backtest over eligible names (research baseline, not walk-forward).
pub fn backtest_equal_weight(
    series: &[(Coin, Vec<PricePoint>)],
    cfg: &FundConfig,
) -> Option<BacktestResult> {
    let mut filtered: Vec<&(Coin, Vec<PricePoint>)> = series
        .iter()
        .filter(|(c, px)| {
            if cfg.exclude_stables && c.category == "stable" {
                return false;
            }
            if looks_like_tokenized_equity(&c.symbol) {
                return false;
            }
            let Some(ms) = score_coin_min_years(c, px, cfg.dca_amount, cfg.min_years) else {
                return false;
            };
            ms.cagr.price_cagr >= cfg.min_cagr
                && ms.drawdown.max_drawdown.abs() <= cfg.max_abs_drawdown
        })
        .collect();

    filtered.sort_by(|a, b| {
        let sa = score_coin_min_years(&a.0, &a.1, cfg.dca_amount, cfg.min_years)
            .map(|s| s.cagr.calmar);
        let sb = score_coin_min_years(&b.0, &b.1, cfg.dca_amount, cfg.min_years)
            .map(|s| s.cagr.calmar);
        sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal)
    });
    filtered.truncate(cfg.top_n);

    if filtered.is_empty() {
        return None;
    }

    let mut rets: HashMap<String, BTreeMap<i64, f64>> = HashMap::new();
    let mut all_days: BTreeMap<i64, ()> = BTreeMap::new();
    for (coin, px) in &filtered {
        let mut m = BTreeMap::new();
        for w in px.windows(2) {
            if w[0].price_usd > 0.0 {
                let r = w[1].price_usd / w[0].price_usd - 1.0;
                m.insert(w[1].ts, r);
                all_days.insert(w[1].ts, ());
            }
        }
        rets.insert(coin.symbol.clone(), m);
    }

    let days: Vec<i64> = all_days.keys().copied().collect();
    if days.len() < 60 {
        return None;
    }

    let active: Vec<String> = filtered.iter().map(|(c, _)| c.symbol.clone()).collect();
    let w = 1.0 / active.len() as f64;

    let mut equity = 1.0_f64;
    let mut peak = 1.0_f64;
    let mut max_dd = 0.0_f64;
    let mut points = Vec::new();

    for &ts in &days {
        let mut port_ret = 0.0;
        let mut n = 0.0;
        for sym in &active {
            if let Some(r) = rets.get(sym).and_then(|m| m.get(&ts)) {
                port_ret += w * *r;
                n += 1.0;
            }
        }
        if n > 0.0 {
            port_ret *= active.len() as f64 / n;
            equity *= 1.0 + port_ret;
        }
        if equity > peak {
            peak = equity;
        }
        let dd = equity / peak - 1.0;
        if dd < max_dd {
            max_dd = dd;
        }
        points.push(BacktestPoint {
            ts,
            equity,
            drawdown: dd,
        });
    }

    let years = crate::analytics::cagr::years_between(*days.first()?, *days.last()?);
    let cagr = crate::analytics::cagr::cagr(1.0, equity, years);
    let calmar = cagr / max_dd.abs().max(1e-6);

    Some(BacktestResult {
        equity: points,
        cagr,
        max_drawdown: max_dd,
        calmar,
        final_equity: equity,
    })
}

pub fn load_all_series(db: &Db) -> Result<Vec<(Coin, Vec<PricePoint>)>> {
    let coins = db.list_coins()?;
    let mut out = Vec::new();
    for c in coins {
        let px = db.prices_for(c.id)?;
        if !px.is_empty() {
            out.push((c, px));
        }
    }
    Ok(out)
}

#[allow(dead_code)]
fn month_key(ts: i64) -> i32 {
    let dt = Utc
        .timestamp_opt(ts, 0)
        .single()
        .unwrap_or_else(|| Utc.timestamp_opt(0, 0).unwrap());
    dt.year() * 12 + dt.month() as i32
}
