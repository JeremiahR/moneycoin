//! Honest research core:
//! 1. SOV price/volume panel
//! 2. BTC + gold baselines
//! 3. Drawdown / vol primitives
//! 4. Any candidate rule scored vs BTC buy-and-hold (the null)

use crate::analytics::cagr::{cagr, years_between};
use crate::analytics::drawdown::drawdown_series;
use crate::analytics::volatility::VolSummary;
use crate::analytics::{daily_returns, volatility_series};
use crate::coins::is_sov_category;
use crate::db::{Coin, Db, PricePoint};
use anyhow::Result;
use chrono::{TimeZone, Utc};

#[derive(Debug, Clone)]
pub struct PanelRow {
    pub coin: Coin,
    pub bars: usize,
    pub start_ts: i64,
    pub end_ts: i64,
    pub last_price: f64,
    pub avg_volume: f64,
    pub median_volume: f64,
    pub volume_coverage: f64, // fraction of bars with volume > 0
}

#[derive(Debug, Clone)]
pub struct PrimitiveStats {
    pub symbol: String,
    pub category: String,
    pub cagr: f64,
    pub max_drawdown: f64,
    pub ann_vol: f64,
    pub calmar: f64,
    pub years: f64,
    pub final_multiple: f64,
    pub bars: usize,
    pub avg_volume: f64,
}

#[derive(Debug, Clone)]
pub struct NullComparison {
    pub rule_cagr: f64,
    pub rule_max_dd: f64,
    pub rule_final: f64,
    pub btc_cagr: f64,
    pub btc_max_dd: f64,
    pub btc_final: f64,
    pub excess_cagr: f64,
    pub dd_improvement: f64, // rule_dd - btc_dd (less negative = better); positive means shallower DD
    pub beats_btc_cagr: bool,
    pub beats_btc_dd: bool,
    pub beats_btc_calmar: bool,
    pub overlap_years: f64,
}

pub fn sov_panel(db: &Db) -> Result<Vec<PanelRow>> {
    let mut rows = Vec::new();
    for coin in db.list_coins()? {
        if !is_sov_category(&coin.category) {
            continue;
        }
        let px = db.prices_for(coin.id)?;
        if px.is_empty() {
            continue;
        }
        let mut vols: Vec<f64> = px.iter().filter_map(|p| p.volume).filter(|v| *v > 0.0).collect();
        let with_vol = vols.len();
        vols.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let avg = if with_vol > 0 {
            vols.iter().sum::<f64>() / with_vol as f64
        } else {
            0.0
        };
        let median = if vols.is_empty() {
            0.0
        } else {
            vols[vols.len() / 2]
        };
        rows.push(PanelRow {
            bars: px.len(),
            start_ts: px.first().unwrap().ts,
            end_ts: px.last().unwrap().ts,
            last_price: px.last().unwrap().price_usd,
            avg_volume: avg,
            median_volume: median,
            volume_coverage: with_vol as f64 / px.len() as f64,
            coin,
        });
    }
    rows.sort_by(|a, b| b.bars.cmp(&a.bars));
    Ok(rows)
}

pub fn slice_from(prices: &[PricePoint], start_ts: Option<i64>) -> Vec<PricePoint> {
    match start_ts {
        Some(t) => prices.iter().filter(|p| p.ts >= t).cloned().collect(),
        None => prices.to_vec(),
    }
}

pub fn primitive_stats(symbol: &str, category: &str, prices: &[PricePoint]) -> Option<PrimitiveStats> {
    if prices.len() < 30 {
        return None;
    }
    let first = prices.first()?;
    let last = prices.last()?;
    if first.price_usd <= 0.0 || last.price_usd <= 0.0 {
        return None;
    }
    let years = years_between(first.ts, last.ts);
    let final_multiple = last.price_usd / first.price_usd;
    let c = cagr(first.price_usd, last.price_usd, years);
    let dd = drawdown_series(prices);
    let max_dd = dd
        .iter()
        .map(|d| d.drawdown)
        .fold(0.0_f64, f64::min);
    let rets = daily_returns(prices);
    let vol = VolSummary::from_series(&volatility_series(&rets, 30), &rets).full_sample_ann_vol;
    let vols: Vec<f64> = prices.iter().filter_map(|p| p.volume).filter(|v| *v > 0.0).collect();
    let avg_volume = if vols.is_empty() {
        0.0
    } else {
        vols.iter().sum::<f64>() / vols.len() as f64
    };
    Some(PrimitiveStats {
        symbol: symbol.to_string(),
        category: category.to_string(),
        cagr: c,
        max_drawdown: max_dd,
        ann_vol: vol,
        calmar: c / max_dd.abs().max(1e-9),
        years,
        final_multiple,
        bars: prices.len(),
        avg_volume,
    })
}

/// BTC + gold (PAXG, XAUT) baselines; optional `since` unix ts.
pub fn baselines(db: &Db, since: Option<i64>) -> Result<Vec<PrimitiveStats>> {
    let mut out = Vec::new();
    for sym in ["BTC", "PAXG", "XAUT", "WBTC"] {
        let Some(coin) = db.find_coin(sym)? else {
            continue;
        };
        let px = slice_from(&db.prices_for(coin.id)?, since);
        if let Some(s) = primitive_stats(&coin.symbol, &coin.category, &px) {
            out.push(s);
        }
    }
    Ok(out)
}

/// SOV universe primitives (optionally since `since`).
pub fn sov_primitives(db: &Db, since: Option<i64>, min_bars: usize) -> Result<Vec<PrimitiveStats>> {
    let mut out = Vec::new();
    for coin in db.list_coins()? {
        if !is_sov_category(&coin.category) {
            continue;
        }
        let px = slice_from(&db.prices_for(coin.id)?, since);
        if px.len() < min_bars {
            continue;
        }
        if let Some(s) = primitive_stats(&coin.symbol, &coin.category, &px) {
            out.push(s);
        }
    }
    out.sort_by(|a, b| {
        b.calmar
            .partial_cmp(&a.calmar)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(out)
}

/// Buy-and-hold equity path for a symbol over the same timestamps as `rule_equity`.
pub fn btc_buyhold_on_days(db: &Db, days: &[i64]) -> Result<Option<Vec<(i64, f64)>>> {
    let Some(btc) = db.find_coin("BTC")? else {
        return Ok(None);
    };
    let px = db.prices_for(btc.id)?;
    let map: std::collections::BTreeMap<i64, f64> = px
        .into_iter()
        .map(|p| (p.ts / 86_400 * 86_400, p.price_usd))
        .collect();
    if days.is_empty() {
        return Ok(None);
    }
    // find first day with BTC price
    let mut start_px = None;
    let mut out = Vec::new();
    for &d in days {
        let day = d / 86_400 * 86_400;
        if let Some(&p) = map.get(&day) {
            if start_px.is_none() {
                start_px = Some(p);
                out.push((day, 1.0));
            } else {
                out.push((day, p / start_px.unwrap()));
            }
        }
    }
    if out.len() < 2 {
        return Ok(None);
    }
    Ok(Some(out))
}

pub fn compare_to_btc_null(rule_equity: &[(i64, f64)], btc_equity: &[(i64, f64)]) -> Option<NullComparison> {
    if rule_equity.len() < 2 || btc_equity.len() < 2 {
        return None;
    }
    // align on overlapping day set
    let bmap: std::collections::BTreeMap<i64, f64> = btc_equity.iter().copied().collect();
    let mut paired_r = Vec::new();
    let mut paired_b = Vec::new();
    for &(t, e) in rule_equity {
        if let Some(&be) = bmap.get(&t) {
            paired_r.push((t, e));
            paired_b.push((t, be));
        }
    }
    if paired_r.len() < 30 {
        return None;
    }
    // rebase both to 1 at start
    let r0 = paired_r[0].1;
    let b0 = paired_b[0].1;
    if r0 <= 0.0 || b0 <= 0.0 {
        return None;
    }
    let r: Vec<(i64, f64)> = paired_r.iter().map(|(t, e)| (*t, e / r0)).collect();
    let b: Vec<(i64, f64)> = paired_b.iter().map(|(t, e)| (*t, e / b0)).collect();

    let years = years_between(r.first()?.0, r.last()?.0);
    let rule_final = r.last()?.1;
    let btc_final = b.last()?.1;
    let rule_cagr = cagr(1.0, rule_final, years);
    let btc_cagr = cagr(1.0, btc_final, years);
    let rule_max_dd = path_max_dd(&r);
    let btc_max_dd = path_max_dd(&b);
    let rule_calmar = rule_cagr / rule_max_dd.abs().max(1e-9);
    let btc_calmar = btc_cagr / btc_max_dd.abs().max(1e-9);

    Some(NullComparison {
        rule_cagr,
        rule_max_dd,
        rule_final,
        btc_cagr,
        btc_max_dd,
        btc_final,
        excess_cagr: rule_cagr - btc_cagr,
        dd_improvement: rule_max_dd - btc_max_dd, // e.g. -0.64 - (-0.77) = +0.13 better
        beats_btc_cagr: rule_cagr > btc_cagr,
        beats_btc_dd: rule_max_dd > btc_max_dd, // less negative
        beats_btc_calmar: rule_calmar > btc_calmar,
        overlap_years: years,
    })
}

fn path_max_dd(eq: &[(i64, f64)]) -> f64 {
    let mut peak = 0.0_f64;
    let mut worst = 0.0_f64;
    for &(_, e) in eq {
        if e > peak {
            peak = e;
        }
        if peak > 0.0 {
            let dd = e / peak - 1.0;
            if dd < worst {
                worst = dd;
            }
        }
    }
    worst
}

pub fn fmt_ts(ts: i64) -> String {
    Utc.timestamp_opt(ts, 0)
        .single()
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| ts.to_string())
}

pub fn parse_since(s: &str) -> Option<i64> {
    // YYYY-MM-DD or unix
    if let Ok(n) = s.parse::<i64>() {
        return Some(n);
    }
    let dt = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()?;
    Some(
        dt.and_hms_opt(0, 0, 0)?
            .and_utc()
            .timestamp(),
    )
}
