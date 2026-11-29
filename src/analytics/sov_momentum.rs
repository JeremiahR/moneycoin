//! SovMomentum — research-backed method for CAGR across money/SOV coins.
//!
//! Design (from momentum + vol-targeting + regime literature):
//! 1. Universe = money | privacy | commodity | pow (true SOV set), liquid enough
//! 2. Monthly rebalance
//! 3. Score = risk-adjusted momentum: 90d return / 90d realized vol
//! 4. Hold top-N with positive score AND not in SELL regime
//! 5. Inverse-volatility weights within the book
//! 6. If BTC (or median) is risk-off / no positive names → hold cash (flat equity)
//! 7. Optional portfolio vol target: scale gross exposure so trailing port vol ≈ target
//!
//! This is a walk-forward backtest primitive — no look-ahead on membership.

use crate::analytics::cagr::{cagr, years_between};
use crate::analytics::fund::BacktestPoint;
use crate::analytics::regime::{classify, Action};
use crate::coins::is_sov_category;
use crate::db::{Coin, PricePoint};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct SovMomentumConfig {
    pub lookback_days: usize,
    pub top_n: usize,
    pub min_history_days: usize,
    /// Minimum average USD volume over lookback (0 = off)
    pub min_avg_volume: f64,
    /// Target annualized portfolio vol; 0 = no scaling
    pub vol_target: f64,
    /// If true, go to cash when BTC classify() is SELL
    pub btc_risk_off_to_cash: bool,
}

impl Default for SovMomentumConfig {
    fn default() -> Self {
        Self {
            lookback_days: 90,
            top_n: 5,
            min_history_days: 180,
            min_avg_volume: 50_000.0,
            vol_target: 0.40,
            btc_risk_off_to_cash: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SovMember {
    pub symbol: String,
    pub weight: f64,
    pub mom_score: f64,
    pub action: Action,
}

#[derive(Debug, Clone)]
pub struct SovSnapshot {
    pub members: Vec<SovMember>,
    pub cash_weight: f64,
    pub notes: String,
}

#[derive(Debug, Clone)]
pub struct SovBacktest {
    pub equity: Vec<BacktestPoint>,
    pub cagr: f64,
    pub max_drawdown: f64,
    pub calmar: f64,
    pub final_equity: f64,
    pub time_in_cash: f64,
    pub rebalances: usize,
}

struct Series {
    coin: Coin,
    /// day_ts -> (price, volume)
    by_day: BTreeMap<i64, (f64, f64)>,
    days: Vec<i64>,
}

fn to_series(coin: Coin, px: Vec<PricePoint>) -> Option<Series> {
    if px.len() < 30 {
        return None;
    }
    let mut by_day = BTreeMap::new();
    for p in px {
        let day = p.ts / 86_400 * 86_400;
        by_day.insert(day, (p.price_usd, p.volume.unwrap_or(0.0)));
    }
    let days: Vec<i64> = by_day.keys().copied().collect();
    Some(Series { coin, by_day, days })
}

fn price_on(s: &Series, day: i64) -> Option<f64> {
    s.by_day.get(&day).map(|(p, _)| *p)
}

fn avg_volume(s: &Series, end_day: i64, lookback: usize) -> f64 {
    let mut vols = Vec::new();
    for &d in s.days.iter().rev() {
        if d > end_day {
            continue;
        }
        if let Some((_, v)) = s.by_day.get(&d) {
            vols.push(*v);
        }
        if vols.len() >= lookback {
            break;
        }
    }
    if vols.is_empty() {
        0.0
    } else {
        vols.iter().sum::<f64>() / vols.len() as f64
    }
}

fn realized_vol_and_ret(s: &Series, end_day: i64, lookback: usize) -> Option<(f64, f64)> {
    // collect lookback+1 prices ending at end_day
    let mut prices = Vec::new();
    for &d in s.days.iter().rev() {
        if d > end_day {
            continue;
        }
        if let Some((p, _)) = s.by_day.get(&d) {
            prices.push(*p);
        }
        if prices.len() >= lookback + 1 {
            break;
        }
    }
    prices.reverse();
    if prices.len() < lookback + 1 || prices[0] <= 0.0 {
        return None;
    }
    let ret = prices.last().unwrap() / prices[0] - 1.0;
    let mut log_rets = Vec::new();
    for w in prices.windows(2) {
        if w[0] > 0.0 && w[1] > 0.0 {
            log_rets.push((w[1] / w[0]).ln());
        }
    }
    if log_rets.len() < 10 {
        return None;
    }
    let n = log_rets.len() as f64;
    let mean = log_rets.iter().sum::<f64>() / n;
    let var = log_rets
        .iter()
        .map(|r| {
            let d = r - mean;
            d * d
        })
        .sum::<f64>()
        / (n - 1.0);
    let ann_vol = var.sqrt() * (365.0_f64).sqrt();
    Some((ret, ann_vol.max(1e-6)))
}

fn month_ends(all_days: &[i64]) -> Vec<i64> {
    use chrono::{Datelike, TimeZone, Utc};
    let mut out = Vec::new();
    let mut prev_ym = -1_i32;
    for &d in all_days {
        let dt = Utc.timestamp_opt(d, 0).single().unwrap();
        let ym = dt.year() * 12 + dt.month() as i32;
        if ym != prev_ym {
            if prev_ym >= 0 {
                // previous day already pushed as month end candidate; ensure last of month
            }
            prev_ym = ym;
        }
        // overwrite last entry of same month
        if out.last().map(|_| true).unwrap_or(false) {
            let last_dt = Utc.timestamp_opt(*out.last().unwrap(), 0).single().unwrap();
            let last_ym = last_dt.year() * 12 + last_dt.month() as i32;
            if last_ym == ym {
                *out.last_mut().unwrap() = d;
                continue;
            }
        }
        out.push(d);
    }
    // Keep only true month-ends: last day seen each month (already), drop first incomplete
    out
}

/// Live snapshot of what SovMomentum would hold today.
pub fn current_book(
    series: &[(Coin, Vec<PricePoint>)],
    cfg: &SovMomentumConfig,
) -> SovSnapshot {
    let prepared: Vec<Series> = series
        .iter()
        .filter(|(c, _)| is_sov_category(&c.category))
        .filter_map(|(c, px)| to_series(c.clone(), px.clone()))
        .collect();
    let Some(last_day) = prepared.iter().filter_map(|s| s.days.last().copied()).max() else {
        return SovSnapshot {
            members: vec![],
            cash_weight: 1.0,
            notes: "no data".into(),
        };
    };
    let btc_off = cfg.btc_risk_off_to_cash
        && prepared
            .iter()
            .find(|s| s.coin.symbol == "BTC")
            .and_then(|s| {
                let px: Vec<PricePoint> = s
                    .days
                    .iter()
                    .filter(|&&d| d <= last_day)
                    .filter_map(|d| {
                        s.by_day.get(d).map(|(p, v)| PricePoint {
                            ts: *d,
                            price_usd: *p,
                            market_cap: None,
                            volume: Some(*v),
                        })
                    })
                    .collect();
                classify(&px)
            })
            .map(|r| r.action == Action::Sell)
            .unwrap_or(false);

    if btc_off {
        return SovSnapshot {
            members: vec![],
            cash_weight: 1.0,
            notes: "BTC risk-off → 100% cash".into(),
        };
    }

    let picks = pick_book(&prepared, last_day, cfg);
    let cash = 1.0 - picks.iter().map(|m| m.weight).sum::<f64>();
    SovSnapshot {
        notes: format!(
            "SovMomentum top{} lookback={}d inv-vol weights; vol_target={:.0}%",
            cfg.top_n,
            cfg.lookback_days,
            cfg.vol_target * 100.0
        ),
        members: picks,
        cash_weight: cash.max(0.0),
    }
}

fn pick_book(prepared: &[Series], asof: i64, cfg: &SovMomentumConfig) -> Vec<SovMember> {
    let mut scored: Vec<(String, f64, f64, Action)> = Vec::new(); // sym, score, vol, action
    for s in prepared {
        if s.days.len() < cfg.min_history_days {
            continue;
        }
        if avg_volume(s, asof, cfg.lookback_days) < cfg.min_avg_volume {
            continue;
        }
        let Some((ret, vol)) = realized_vol_and_ret(s, asof, cfg.lookback_days) else {
            continue;
        };
        let score = ret / vol;
        if score <= 0.0 {
            continue;
        }
        // regime on truncated series
        let px: Vec<PricePoint> = s
            .days
            .iter()
            .filter(|&&d| d <= asof)
            .filter_map(|d| {
                s.by_day.get(d).map(|(p, v)| PricePoint {
                    ts: *d,
                    price_usd: *p,
                    market_cap: None,
                    volume: Some(*v),
                })
            })
            .collect();
        let action = classify(&px).map(|r| r.action).unwrap_or(Action::Hold);
        if action == Action::Sell {
            continue;
        }
        scored.push((s.coin.symbol.clone(), score, vol, action));
    }
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(cfg.top_n);
    if scored.is_empty() {
        return vec![];
    }
    // inverse-vol weights
    let inv: Vec<f64> = scored.iter().map(|(_, _, v, _)| 1.0 / v).collect();
    let sum: f64 = inv.iter().sum::<f64>().max(1e-9);
    scored
        .into_iter()
        .zip(inv)
        .map(|((symbol, mom_score, _, action), iv)| SovMember {
            symbol,
            weight: iv / sum,
            mom_score,
            action,
        })
        .collect()
}

/// Walk-forward monthly SovMomentum backtest.
pub fn backtest_sov_momentum(
    series: &[(Coin, Vec<PricePoint>)],
    cfg: &SovMomentumConfig,
) -> Option<SovBacktest> {
    let prepared: Vec<Series> = series
        .iter()
        .filter(|(c, _)| is_sov_category(&c.category))
        .filter_map(|(c, px)| to_series(c.clone(), px.clone()))
        .collect();
    if prepared.len() < 2 {
        return None;
    }

    // Union of trading days
    let mut all_days_set = BTreeMap::new();
    for s in &prepared {
        for &d in &s.days {
            all_days_set.insert(d, ());
        }
    }
    let all_days: Vec<i64> = all_days_set.keys().copied().collect();
    if all_days.len() < cfg.min_history_days + 30 {
        return None;
    }

    let rebalance_days = month_ends(&all_days);
    let mut equity = 1.0_f64;
    let mut peak = 1.0_f64;
    let mut max_dd = 0.0_f64;
    let mut points = Vec::new();
    let mut cash_days = 0usize;
    let mut total_days = 0usize;
    let mut rebalances = 0usize;

    // weights: symbol -> weight; empty = cash
    let mut weights: BTreeMap<String, f64> = BTreeMap::new();
    let mut scale = 1.0_f64; // vol targeting gross exposure
    let mut rb_idx = 0usize;

    // start after enough history
    let start_i = cfg.min_history_days.min(all_days.len() - 1);

    for i in start_i..all_days.len() {
        let day = all_days[i];
        // rebalance on month ends (and first day)
        while rb_idx < rebalance_days.len() && rebalance_days[rb_idx] < all_days[start_i] {
            rb_idx += 1;
        }
        let is_rb = i == start_i
            || (rb_idx < rebalance_days.len() && rebalance_days[rb_idx] == day);
        if is_rb {
            if rb_idx < rebalance_days.len() && rebalance_days[rb_idx] == day {
                rb_idx += 1;
            }
            // BTC risk-off?
            let btc_off = cfg.btc_risk_off_to_cash
                && prepared
                    .iter()
                    .find(|s| s.coin.symbol == "BTC")
                    .and_then(|s| {
                        let px: Vec<PricePoint> = s
                            .days
                            .iter()
                            .filter(|&&d| d <= day)
                            .filter_map(|d| {
                                s.by_day.get(d).map(|(p, v)| PricePoint {
                                    ts: *d,
                                    price_usd: *p,
                                    market_cap: None,
                                    volume: Some(*v),
                                })
                            })
                            .collect();
                        classify(&px)
                    })
                    .map(|r| r.action == Action::Sell)
                    .unwrap_or(false);

            if btc_off {
                weights.clear();
            } else {
                let book = pick_book(&prepared, day, cfg);
                weights.clear();
                for m in book {
                    weights.insert(m.symbol, m.weight);
                }
            }
            rebalances += 1;

            // vol target scale from recent equal-weight book vol proxy
            if cfg.vol_target > 0.0 && !weights.is_empty() {
                let mut port_rets = Vec::new();
                for j in (1..60).rev() {
                    if i < j {
                        continue;
                    }
                    let d0 = all_days[i - j];
                    let d1 = all_days[i - j + 1];
                    let mut r = 0.0;
                    let mut wsum = 0.0;
                    for (sym, w) in &weights {
                        let s = prepared.iter().find(|s| s.coin.symbol == *sym);
                        if let Some(s) = s {
                            if let (Some(p0), Some(p1)) = (price_on(s, d0), price_on(s, d1)) {
                                if p0 > 0.0 {
                                    r += w * (p1 / p0 - 1.0);
                                    wsum += w;
                                }
                            }
                        }
                    }
                    if wsum > 0.0 {
                        port_rets.push(r / wsum * weights.values().sum::<f64>());
                    }
                }
                if port_rets.len() > 10 {
                    let n = port_rets.len() as f64;
                    let mean = port_rets.iter().sum::<f64>() / n;
                    let var = port_rets
                        .iter()
                        .map(|r| {
                            let d = r - mean;
                            d * d
                        })
                        .sum::<f64>()
                        / (n - 1.0);
                    let ann = var.sqrt() * (365.0_f64).sqrt();
                    scale = (cfg.vol_target / ann.max(1e-6)).clamp(0.1, 1.5);
                } else {
                    scale = 1.0;
                }
            } else {
                scale = 0.0; // cash
            }
        }

        // daily return
        if i == 0 {
            continue;
        }
        let prev = all_days[i - 1];
        total_days += 1;
        let mut port_ret = 0.0;
        if weights.is_empty() || scale == 0.0 {
            cash_days += 1;
            port_ret = 0.0;
        } else {
            let mut wsum = 0.0;
            for (sym, w) in &weights {
                let s = prepared.iter().find(|s| &s.coin.symbol == sym);
                if let Some(s) = s {
                    if let (Some(p0), Some(p1)) = (price_on(s, prev), price_on(s, day)) {
                        if p0 > 0.0 {
                            port_ret += w * (p1 / p0 - 1.0);
                            wsum += w;
                        }
                    }
                }
            }
            if wsum > 0.0 {
                port_ret = port_ret / wsum * weights.values().sum::<f64>() * scale;
            } else {
                cash_days += 1;
                port_ret = 0.0;
            }
        }

        equity *= 1.0 + port_ret;
        if equity > peak {
            peak = equity;
        }
        let dd = equity / peak - 1.0;
        if dd < max_dd {
            max_dd = dd;
        }
        points.push(BacktestPoint {
            ts: day,
            equity,
            drawdown: dd,
        });
    }

    let first = points.first()?.ts;
    let last = points.last()?.ts;
    let years = years_between(first, last);
    let c = cagr(1.0, equity, years);
    Some(SovBacktest {
        equity: points,
        cagr: c,
        max_drawdown: max_dd,
        calmar: c / max_dd.abs().max(1e-6),
        final_equity: equity,
        time_in_cash: if total_days > 0 {
            cash_days as f64 / total_days as f64
        } else {
            0.0
        },
        rebalances,
    })
}
