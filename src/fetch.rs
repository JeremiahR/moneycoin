//! Async CoinGecko market-chart fetcher with polite rate limiting.
//! Stores full available history (`days=max`) as daily USD bars.

use crate::coins::{CoinDef, CURATED};
use crate::db::{Db, PricePoint};
use anyhow::{bail, Context, Result};
use futures::stream::{self, StreamExt};
use indicatif::{ProgressBar, ProgressStyle};
use reqwest::Client;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tracing::{info, warn};

const CG_BASE: &str = "https://api.coingecko.com/api/v3";

#[derive(Debug, Deserialize)]
struct MarketChart {
    prices: Vec<[f64; 2]>,
    market_caps: Option<Vec<[f64; 2]>>,
    total_volumes: Option<Vec<[f64; 2]>>,
}

#[derive(Debug, Deserialize)]
struct MarketCoin {
    id: String,
    symbol: String,
    name: String,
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

    /// Discover top-N coins by market cap and upsert them.
    pub async fn discover_top(&self, n: usize) -> Result<usize> {
        let mut added = 0usize;
        let pages = ((n + 249) / 250).max(1);
        for page in 1..=pages {
            let url = format!(
                "{CG_BASE}/coins/markets?vs_currency=usd&order=market_cap_desc&per_page=250&page={page}&sparkline=false"
            );
            let coins: Vec<MarketCoin> = self
                .get_json(&url)
                .await
                .with_context(|| format!("markets page {page}"))?;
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
        info!("discovered/upserted {added} market-cap coins");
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
                    match fetch_one(&client, &coin.coingecko_id, delay).await {
                        Ok(points) if points.is_empty() => {
                            warn!("{}: empty history", coin.symbol);
                        }
                        Ok(points) => {
                            let n = points.len();
                            let guard = db.lock().await;
                            if let Err(e) = guard.insert_prices(coin.id, &points) {
                                warn!("{} insert failed: {e:#}", coin.symbol);
                            } else {
                                info!("{}: stored {n} daily bars", coin.symbol);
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
                    None => {
                        // treat as coingecko id
                        db.upsert_coin(sym, sym, sym, "other")?
                    }
                }
            };
            let cg = def
                .map(|d| d.coingecko_id.to_string())
                .unwrap_or_else(|| sym.clone());
            let points = fetch_one(&self.client, &cg, self.delay_ms).await?;
            let db = self.db.lock().await;
            db.insert_prices(coin_id, &points)?;
            info!("{sym}: {} bars", points.len());
        }
        Ok(())
    }

    async fn get_json<T: for<'de> Deserialize<'de>>(&self, url: &str) -> Result<T> {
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

async fn fetch_one(client: &Client, coingecko_id: &str, delay_ms: u64) -> Result<Vec<PricePoint>> {
    let url = format!(
        "{CG_BASE}/coins/{coingecko_id}/market_chart?vs_currency=usd&days=max&interval=daily"
    );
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
            let wait = delay_ms.saturating_mul(attempt as u64).max(5_000);
            warn!("rate limited, sleeping {wait}ms");
            tokio::time::sleep(Duration::from_millis(wait)).await;
            if attempt > 8 {
                bail!("rate limited too many times for {url}");
            }
            continue;
        }
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            if attempt < 4 {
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

    // Collapse intraday duplicates to one bar per UTC day (last wins).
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
