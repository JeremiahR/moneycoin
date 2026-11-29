//! Async price ingest with deep history.
//!
//! Primary: Binance daily klines (free, multi-year).
//! Pearl: Gate.io PEARL_USDT candlesticks.
//! Optional: CoinGecko discovery / 365d fallback when not rate-limited.

use crate::coins::{CoinDef, CURATED};
use crate::db::{Db, PricePoint};
use anyhow::{bail, Context, Result};
use futures::stream::{self, StreamExt};
use indicatif::{ProgressBar, ProgressStyle};
use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tracing::{info, warn};

const BINANCE: &str = "https://api.binance.com";
const GATE: &str = "https://api.gateio.ws/api/v4";
const KRAKEN: &str = "https://api.kraken.com/0/public";
const CG_BASE: &str = "https://api.coingecko.com/api/v3";

#[derive(Debug, Deserialize)]
struct BinanceSymbol {
    #[allow(dead_code)]
    symbol: String,
    status: String,
    #[serde(rename = "baseAsset")]
    base_asset: String,
    #[serde(rename = "quoteAsset")]
    quote_asset: String,
}

#[derive(Debug, Deserialize)]
struct BinanceExchangeInfo {
    symbols: Vec<BinanceSymbol>,
}

#[derive(Debug, Deserialize)]
struct MarketCoin {
    id: String,
    symbol: String, // keep for serde
    name: String,
}

#[derive(Debug, Deserialize)]
struct MarketChart {
    prices: Vec<[f64; 2]>,
    market_caps: Option<Vec<[f64; 2]>>,
    total_volumes: Option<Vec<[f64; 2]>>,
}

pub struct Fetcher {
    client: Client,
    db: Arc<Mutex<Db>>,
    delay_ms: u64,
}

impl Fetcher {
    pub fn new(db: Db, delay_ms: u64) -> Result<Self> {
        let client = Client::builder()
            .user_agent("moneycoin/0.1 (+https://github.com/JeremiahR/moneycoin)")
            .timeout(Duration::from_secs(60))
            .build()?;
        Ok(Self {
            client,
            db: Arc::new(Mutex::new(db)),
            delay_ms,
        })
    }

    pub async fn seed_curated(&self) -> Result<()> {
        let db = self.db.lock().await;
        for c in CURATED {
            db.upsert_coin(c.coingecko_id, c.symbol, c.name, c.category)?;
        }
        info!("seeded {} curated coins", CURATED.len());
        Ok(())
    }

    /// Discover tradable Binance USDT spot pairs by 24h quote volume (deep history).
    pub async fn discover_binance_usdt(&self, limit: usize) -> Result<usize> {
        let info: BinanceExchangeInfo = self
            .client
            .get(format!("{BINANCE}/api/v3/exchangeInfo"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        let tickers: Vec<Value> = self
            .client
            .get(format!("{BINANCE}/api/v3/ticker/24hr"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let mut vol: HashMap<String, f64> = HashMap::new();
        for t in tickers {
            let sym = t.get("symbol").and_then(|v| v.as_str()).unwrap_or("");
            if let Ok(q) = t
                .get("quoteVolume")
                .and_then(|v| v.as_str())
                .unwrap_or("0")
                .parse::<f64>()
            {
                vol.insert(sym.to_string(), q);
            }
        }

        let curated_sym: HashSet<String> = CURATED.iter().map(|c| c.symbol.to_string()).collect();
        let mut pairs: Vec<_> = info
            .symbols
            .into_iter()
            .filter(|s| {
                s.quote_asset == "USDT"
                    && s.status == "TRADING"
                    && !s.base_asset.contains("UP")
                    && !s.base_asset.contains("DOWN")
                    && !crate::analytics::money::looks_like_tokenized_equity(&s.base_asset)
            })
            .collect();
        pairs.sort_by(|a, b| {
            let ca = curated_sym.contains(&a.base_asset);
            let cb = curated_sym.contains(&b.base_asset);
            cb.cmp(&ca).then_with(|| {
                let va = vol.get(&a.symbol).copied().unwrap_or(0.0);
                let vb = vol.get(&b.symbol).copied().unwrap_or(0.0);
                vb.partial_cmp(&va).unwrap_or(std::cmp::Ordering::Equal)
            })
        });

        let mut added = 0usize;
        let db = self.db.lock().await;
        for s in pairs {
            if added >= limit {
                break;
            }
            let base = s.base_asset;
            if base == "USDT" {
                continue;
            }
            let category = CURATED
                .iter()
                .find(|c| c.symbol == base)
                .map(|c| c.category)
                .unwrap_or("discovered");
            let cg = CURATED
                .iter()
                .find(|c| c.symbol == base)
                .map(|c| c.coingecko_id.to_string())
                .unwrap_or_else(|| format!("binance-{}", base.to_lowercase()));
            db.upsert_coin(&cg, &base, &base, category)?;
            added += 1;
        }
        info!("discovered/upserted {added} Binance USDT bases (volume-ranked)");
        Ok(added)
    }

    /// Legacy CoinGecko top-N discovery (optional; often rate-limited).
    pub async fn discover_top(&self, n: usize) -> Result<usize> {
        match self.discover_top_inner(n).await {
            Ok(v) => Ok(v),
            Err(e) => {
                warn!("CoinGecko discover failed ({e:#}); using Binance universe");
                self.discover_binance_usdt(n).await
            }
        }
    }

    async fn discover_top_inner(&self, n: usize) -> Result<usize> {
        let mut added = 0usize;
        let pages = ((n + 249) / 250).max(1);
        for page in 1..=pages {
            let url = format!(
                "{CG_BASE}/coins/markets?vs_currency=usd&order=market_cap_desc&per_page=250&page={page}&sparkline=false"
            );
            let coins: Vec<MarketCoin> = self.get_json_cg(&url).await?;
            if coins.is_empty() {
                break;
            }
            let db = self.db.lock().await;
            for c in coins {
                if added >= n {
                    break;
                }
                let category = CURATED
                    .iter()
                    .find(|x| x.coingecko_id == c.id)
                    .map(|x| x.category)
                    .unwrap_or("discovered");
                db.upsert_coin(&c.id, &c.symbol, &c.name, category)?;
                added += 1;
            }
            drop(db);
            self.throttle().await;
            if added >= n {
                break;
            }
        }
        Ok(added)
    }

    pub async fn fetch_all_history(&self, concurrency: usize) -> Result<()> {
        let coins = {
            let db = self.db.lock().await;
            db.list_coins()?
        };
        let pb = ProgressBar::new(coins.len() as u64);
        pb.set_style(
            ProgressStyle::with_template(
                "{spinner:.green} [{elapsed_precise}] [{bar:40.cyan/blue}] {pos}/{len} {msg}",
            )?
            .progress_chars("=>-"),
        );

        let client = self.client.clone();
        let db = self.db.clone();
        let delay = self.delay_ms;

        stream::iter(coins)
            .for_each_concurrent(concurrency, |coin| {
                let client = client.clone();
                let db = db.clone();
                let pb = pb.clone();
                async move {
                    pb.set_message(coin.symbol.clone());
                    let def = resolve_coin(&coin.symbol);
                    match fetch_coin_history(
                        &client,
                        &coin.symbol,
                        &coin.coingecko_id,
                        def,
                        delay,
                    )
                    .await
                    {
                        Ok(points) if points.is_empty() => {
                            warn!("{}: empty history", coin.symbol);
                        }
                        Ok(points) => {
                            let n = points.len();
                            let first = points.first().map(|p| p.ts);
                            let guard = db.lock().await;
                            if let Err(e) = guard.insert_prices(coin.id, &points) {
                                warn!("{} insert failed: {e:#}", coin.symbol);
                            } else {
                                info!(
                                    "{}: stored {n} daily bars (from {})",
                                    coin.symbol,
                                    first
                                        .map(|t| {
                                            chrono::DateTime::from_timestamp(t, 0)
                                                .map(|d| d.format("%Y-%m-%d").to_string())
                                                .unwrap_or_default()
                                        })
                                        .unwrap_or_default()
                                );
                            }
                        }
                        Err(e) => warn!("{} fetch failed: {e:#}", coin.symbol),
                    }
                    pb.inc(1);
                }
            })
            .await;

        pb.finish_with_message("done");
        Ok(())
    }

    pub async fn fetch_symbols(&self, symbols: &[String]) -> Result<()> {
        for sym in symbols {
            let def = resolve_coin(sym);
            let coin_id = {
                let db = self.db.lock().await;
                match def {
                    Some(d) => db.upsert_coin(d.coingecko_id, d.symbol, d.name, d.category)?,
                    None => db.upsert_coin(sym, sym, sym, "other")?,
                }
            };
            let symbol = def.map(|d| d.symbol.to_string()).unwrap_or_else(|| sym.to_uppercase());
            let cg = def
                .map(|d| d.coingecko_id.to_string())
                .unwrap_or_else(|| sym.clone());
            let points =
                fetch_coin_history(&self.client, &symbol, &cg, def, self.delay_ms).await?;
            let db = self.db.lock().await;
            db.insert_prices(coin_id, &points)?;
            info!("{symbol}: {} bars", points.len());
        }
        Ok(())
    }

    /// Seed + fetch only money / privacy / commodity / pow curated names.
    pub async fn fetch_sov_universe(&self, concurrency: usize) -> Result<()> {
        self.seed_curated().await?;
        let sov_syms: HashSet<String> = CURATED
            .iter()
            .filter(|c| crate::coins::is_sov_category(c.category))
            .map(|c| c.symbol.to_string())
            .collect();
        // Drop non-SOV from consideration by fetching only matching DB rows
        let coins = {
            let db = self.db.lock().await;
            db.list_coins()?
                .into_iter()
                .filter(|c| sov_syms.contains(&c.symbol))
                .collect::<Vec<_>>()
        };
        info!("fetching {} SOV/money names (multi-venue)", coins.len());
        let pb = ProgressBar::new(coins.len() as u64);
        pb.set_style(
            ProgressStyle::with_template(
                "{spinner:.green} [{elapsed_precise}] [{bar:40.cyan/blue}] {pos}/{len} {msg}",
            )?
            .progress_chars("=>-"),
        );
        let client = self.client.clone();
        let db = self.db.clone();
        let delay = self.delay_ms;
        stream::iter(coins)
            .for_each_concurrent(concurrency, |coin| {
                let client = client.clone();
                let db = db.clone();
                let pb = pb.clone();
                async move {
                    pb.set_message(coin.symbol.clone());
                    let def = resolve_coin(&coin.symbol);
                    match fetch_coin_history(
                        &client,
                        &coin.symbol,
                        &coin.coingecko_id,
                        def,
                        delay,
                    )
                    .await
                    {
                        Ok(points) if points.is_empty() => {
                            warn!("{}: empty history", coin.symbol);
                        }
                        Ok(points) => {
                            let n = points.len();
                            let guard = db.lock().await;
                            if let Err(e) = guard.insert_prices(coin.id, &points) {
                                warn!("{} insert failed: {e:#}", coin.symbol);
                            } else {
                                info!("{}: stored {n} bars", coin.symbol);
                            }
                        }
                        Err(e) => warn!("{}: {e:#}", coin.symbol),
                    }
                    pb.inc(1);
                }
            })
            .await;
        pb.finish_with_message("sov done");
        Ok(())
    }

    async fn get_json_cg<T: for<'de> Deserialize<'de>>(&self, url: &str) -> Result<T> {
        get_json_retry(&self.client, url, self.delay_ms).await
    }

    async fn throttle(&self) {
        tokio::time::sleep(Duration::from_millis(self.delay_ms)).await;
    }
}

fn resolve_coin(q: &str) -> Option<&'static CoinDef> {
    let upper = q.to_uppercase();
    CURATED
        .iter()
        .find(|c| c.symbol == upper || c.coingecko_id.eq_ignore_ascii_case(q))
}

async fn fetch_coin_history(
    client: &Client,
    symbol: &str,
    coingecko_id: &str,
    def: Option<&CoinDef>,
    delay_ms: u64,
) -> Result<Vec<PricePoint>> {
    let sym = symbol.to_uppercase();
    let mut candidates: Vec<( &'static str, Vec<PricePoint>)> = Vec::new();

    // Binance USDT (deepest for liquid names)
    for quote in ["USDT", "FDUSD", "USD"] {
        let pair = format!("{sym}{quote}");
        if let Ok(points) = binance_daily(client, &pair, delay_ms).await {
            if points.len() > 10 {
                candidates.push(("binance", points));
                break;
            }
        }
    }

    // Gate
    let gate_pair = match def.and_then(|d| d.gate_base) {
        Some(g) => format!("{g}_USDT"),
        None => format!("{sym}_USDT"),
    };
    if let Ok(points) = gate_daily(client, &gate_pair, delay_ms).await {
        if points.len() > 10 {
            candidates.push(("gate", points));
        }
    }

    // Kraken
    let kraken_pair = def.and_then(|d| d.kraken_pair).map(|s| s.to_string());
    let kraken_try = kraken_pair
        .into_iter()
        .chain([format!("{sym}USD"), format!("{sym}USDT"), format!("X{sym}ZUSD")])
        .collect::<Vec<_>>();
    for pair in kraken_try {
        if let Ok(points) = kraken_daily(client, &pair, delay_ms).await {
            if points.len() > 10 {
                candidates.push(("kraken", points));
                break;
            }
        }
    }

    // CoinGecko 365d last resort
    if candidates.is_empty() {
        match coingecko_daily(client, coingecko_id, delay_ms).await {
            Ok(points) if !points.is_empty() => candidates.push(("coingecko", points)),
            Ok(_) => {}
            Err(e) => warn!("{sym}: cg fallback failed: {e:#}"),
        }
    }

    if candidates.is_empty() {
        return Ok(vec![]);
    }

    // Prefer longest history; fill gaps from secondary sources (keeps volume when present).
    candidates.sort_by_key(|(_, p)| std::cmp::Reverse(p.len()));
    let mut merged = candidates[0].1.clone();
    let primary = candidates[0].0;
    for (src, other) in candidates.iter().skip(1) {
        merged = fill_gaps(merged, other);
        let _ = src;
    }
    info!(
        "{sym}: primary={primary} bars={} (merged {} venues)",
        merged.len(),
        candidates.len()
    );
    Ok(dedupe_days(merged))
}

/// Insert days from `other` that are missing in `base`.
fn fill_gaps(mut base: Vec<PricePoint>, other: &[PricePoint]) -> Vec<PricePoint> {
    let have: HashSet<i64> = base.iter().map(|p| p.ts / 86_400 * 86_400).collect();
    for p in other {
        let day = p.ts / 86_400 * 86_400;
        if !have.contains(&day) {
            base.push(PricePoint {
                ts: day,
                price_usd: p.price_usd,
                market_cap: p.market_cap,
                volume: p.volume,
            });
        }
    }
    base.sort_by_key(|p| p.ts);
    base
}

async fn kraken_daily(client: &Client, pair: &str, delay_ms: u64) -> Result<Vec<PricePoint>> {
    let mut out = Vec::new();
    let mut since: Option<i64> = Some(1_200_000_000); // ~2008
    for _ in 0..40 {
        let mut url = format!("{KRAKEN}/OHLC?pair={pair}&interval=1440");
        if let Some(s) = since {
            url.push_str(&format!("&since={s}"));
        }
        let resp = client.get(&url).send().await?;
        if !resp.status().is_success() {
            bail!("kraken http {}", resp.status());
        }
        let v: Value = resp.json().await?;
        if let Some(errs) = v.get("error").and_then(|e| e.as_array()) {
            if !errs.is_empty() {
                bail!("kraken {pair}: {errs:?}");
            }
        }
        let result = v.get("result").context("kraken result")?;
        let last = result
            .get("last")
            .and_then(|x| x.as_i64())
            .unwrap_or(0);
        let key = result
            .as_object()
            .context("kraken obj")?
            .keys()
            .find(|k| *k != "last")
            .cloned()
            .context("kraken pair key")?;
        let rows = result.get(&key).and_then(|r| r.as_array()).context("rows")?;
        if rows.is_empty() {
            break;
        }
        let mut newest = 0_i64;
        for row in rows {
            let arr = row.as_array().context("row")?;
            let ts = arr[0].as_i64().unwrap_or(0);
            let close: f64 = match &arr[4] {
                Value::String(s) => s.parse().unwrap_or(0.0),
                Value::Number(n) => n.as_f64().unwrap_or(0.0),
                _ => 0.0,
            };
            let vol: f64 = match arr.get(6) {
                Some(Value::String(s)) => s.parse().unwrap_or(0.0),
                Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
                _ => 0.0,
            };
            // approx quote volume = vol * close
            if ts > 0 && close > 0.0 {
                out.push(PricePoint {
                    ts,
                    price_usd: close,
                    market_cap: None,
                    volume: Some(vol * close),
                });
                newest = newest.max(ts);
            }
        }
        if last <= since.unwrap_or(0) || rows.len() < 100 {
            // advance past newest
            if newest > 0 {
                since = Some(newest + 1);
            }
            if rows.len() < 100 {
                break;
            }
        } else {
            since = Some(last);
        }
        // safety: stop near now
        if newest > chrono::Utc::now().timestamp() - 86_400 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(delay_ms.max(200))).await;
    }
    Ok(dedupe_days(out))
}

async fn binance_daily(client: &Client, pair: &str, delay_ms: u64) -> Result<Vec<PricePoint>> {
    let mut out: Vec<PricePoint> = Vec::new();
    // Start far enough back that first listed bar is included (BTC ~2017).
    let mut start: i64 = 1_500_000_000_000; // 2017-07-14
    loop {
        let url = format!(
            "{BINANCE}/api/v3/klines?symbol={pair}&interval=1d&limit=1000&startTime={start}"
        );
        let resp = client.get(&url).send().await?;
        if resp.status().as_u16() == 400 {
            bail!("binance invalid symbol {pair}");
        }
        if resp.status().as_u16() == 429 {
            tokio::time::sleep(Duration::from_millis(delay_ms.max(5_000))).await;
            continue;
        }
        let rows: Vec<Value> = resp.error_for_status()?.json().await?;
        if rows.is_empty() {
            break;
        }
        let mut last_open = 0_i64;
        for row in &rows {
            let arr = row.as_array().context("kline row")?;
            let open_ms = arr[0].as_i64().context("open time")?;
            let close: f64 = arr[4]
                .as_str()
                .context("close")?
                .parse()
                .context("close parse")?;
            let vol: f64 = arr[5].as_str().unwrap_or("0").parse().unwrap_or(0.0);
            let quote: f64 = arr[7].as_str().unwrap_or("0").parse().unwrap_or(0.0);
            let ts = open_ms / 1000;
            if close > 0.0 {
                out.push(PricePoint {
                    ts,
                    price_usd: close,
                    market_cap: None,
                    volume: Some(quote.max(vol)),
                });
            }
            last_open = open_ms;
        }
        let next = last_open + 86_400_000;
        if rows.len() < 1000 || next <= start {
            break;
        }
        start = next;
        tokio::time::sleep(Duration::from_millis(delay_ms.min(250))).await;
    }
    Ok(dedupe_days(out))
}

async fn gate_daily(client: &Client, pair: &str, delay_ms: u64) -> Result<Vec<PricePoint>> {
    // Walk forward from an early `from` so we capture full listing history.
    let mut out = Vec::new();
    let mut from: i64 = 1_720_000_000; // ~2024-07; Pearl listed later on Gate
    let now = chrono::Utc::now().timestamp();
    for _ in 0..100 {
        if from >= now {
            break;
        }
        let url = format!(
            "{GATE}/spot/candlesticks?currency_pair={pair}&interval=1d&limit=1000&from={from}"
        );
        let resp = client.get(&url).send().await?;
        if !resp.status().is_success() {
            let body = resp.text().await.unwrap_or_default();
            bail!("gate {pair}: {body}");
        }
        let rows: Vec<Value> = resp.json().await?;
        if rows.is_empty() {
            // jump ahead a month and retry a few times
            from += 30 * 86_400;
            continue;
        }
        let mut newest = 0_i64;
        for row in &rows {
            let arr = row.as_array().context("gate row")?;
            // [t, quote_vol, close, high, low, open, base_vol, ...]
            let ts: i64 = match &arr[0] {
                Value::String(s) => s.parse()?,
                Value::Number(n) => n.as_i64().unwrap_or(0),
                _ => 0,
            };
            let close: f64 = match &arr[2] {
                Value::String(s) => s.parse()?,
                Value::Number(n) => n.as_f64().unwrap_or(0.0),
                _ => 0.0,
            };
            let vol: f64 = match arr.get(1) {
                Some(Value::String(s)) => s.parse().unwrap_or(0.0),
                Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
                _ => 0.0,
            };
            if ts > 0 && close > 0.0 {
                out.push(PricePoint {
                    ts,
                    price_usd: close,
                    market_cap: None,
                    volume: Some(vol),
                });
                newest = newest.max(ts);
            }
        }
        let next = newest + 86_400;
        if rows.len() < 1000 || next <= from {
            break;
        }
        from = next;
        tokio::time::sleep(Duration::from_millis(delay_ms.min(250))).await;
    }
    Ok(dedupe_days(out))
}

async fn coingecko_daily(client: &Client, id: &str, delay_ms: u64) -> Result<Vec<PricePoint>> {
    // Public CG is capped ~365d now.
    let url = format!("{CG_BASE}/coins/{id}/market_chart?vs_currency=usd&days=365");
    let chart: MarketChart = get_json_retry(client, &url, delay_ms).await?;
    Ok(chart_to_points(chart))
}

async fn get_json_retry<T: for<'de> Deserialize<'de>>(
    client: &Client,
    url: &str,
    delay_ms: u64,
) -> Result<T> {
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        let resp = client.get(url).send().await.context("http send")?;
        let status = resp.status();
        if status.as_u16() == 429 {
            let wait = delay_ms.saturating_mul(attempt as u64).max(10_000);
            warn!("rate limited, sleeping {wait}ms");
            tokio::time::sleep(Duration::from_millis(wait)).await;
            if attempt > 6 {
                bail!("rate limited too many times for {url}");
            }
            continue;
        }
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            if attempt < 3 {
                tokio::time::sleep(Duration::from_millis(delay_ms * attempt as u64)).await;
                continue;
            }
            bail!("HTTP {status} for {url}: {body}");
        }
        let v = resp.json::<T>().await.context("decode json")?;
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        return Ok(v);
    }
}

fn chart_to_points(chart: MarketChart) -> Vec<PricePoint> {
    let mut caps: HashMap<i64, f64> = HashMap::new();
    let mut vols: HashMap<i64, f64> = HashMap::new();
    if let Some(mc) = chart.market_caps {
        for row in mc {
            let day = (row[0] as i64) / 1000 / 86_400 * 86_400;
            caps.insert(day, row[1]);
        }
    }
    if let Some(tv) = chart.total_volumes {
        for row in tv {
            let day = (row[0] as i64) / 1000 / 86_400 * 86_400;
            vols.insert(day, row[1]);
        }
    }
    let mut by_day: HashMap<i64, f64> = HashMap::new();
    for row in chart.prices {
        let day = (row[0] as i64) / 1000 / 86_400 * 86_400;
        if row[1].is_finite() && row[1] > 0.0 {
            by_day.insert(day, row[1]);
        }
    }
    let mut days: Vec<i64> = by_day.keys().copied().collect();
    days.sort_unstable();
    days.into_iter()
        .map(|ts| PricePoint {
            ts,
            price_usd: by_day[&ts],
            market_cap: caps.get(&ts).copied(),
            volume: vols.get(&ts).copied(),
        })
        .collect()
}

fn dedupe_days(mut points: Vec<PricePoint>) -> Vec<PricePoint> {
    points.sort_by_key(|p| p.ts);
    let mut map: HashMap<i64, PricePoint> = HashMap::new();
    for p in points {
        let day = p.ts / 86_400 * 86_400;
        map.insert(
            day,
            PricePoint {
                ts: day,
                ..p
            },
        );
    }
    let mut days: Vec<i64> = map.keys().copied().collect();
    days.sort_unstable();
    days.into_iter().map(|d| map[&d].clone()).collect()
}
