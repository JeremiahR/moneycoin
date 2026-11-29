use anyhow::{bail, Context, Result};
use chrono::{TimeZone, Utc};
use clap::{Parser, Subcommand};
use moneycoin::analytics::fund::{
    backtest_equal_weight, build_fund, load_all_series, FundConfig,
};
use moneycoin::analytics::sov_momentum::{
    backtest_sov_momentum, current_book, SovMomentumConfig,
};
use moneycoin::analytics::regime::{classify, regime_series};
use moneycoin::analytics::money::rank_money_likeness_min_years;
use moneycoin::analytics::{compute_all, pack_metrics_rows, score_coin};
use moneycoin::chart::{
    chart_dca, chart_drawdown, chart_fund_equity, chart_money_rank, chart_regime,
    chart_volatility, default_chart_path,
};
use moneycoin::db::Db;
use moneycoin::fetch::Fetcher;
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(name = "moneycoin", about = "Crypto CAGR / drawdown / regime research engine")]
struct Cli {
    #[arg(long, default_value = "data/moneycoin.db", global = true)]
    db: String,

    #[command(subcommand)]
    cmd: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Seed curated coins + discover Binance USDT universe, then fetch deep daily history
    Fetch {
        /// Also pull top-N Binance USDT bases (deep history)
        #[arg(long, default_value_t = 200)]
        top: usize,
        /// Skip discovery (curated only, still includes Pearl via Gate)
        #[arg(long)]
        curated_only: bool,
        /// Only money / privacy / commodity / pow curated set (multi-venue deep history)
        #[arg(long)]
        sov: bool,
        /// Use CoinGecko market-cap list instead of Binance (rate-limited, ~365d)
        #[arg(long)]
        coingecko: bool,
        /// Only these symbols / coingecko ids
        #[arg(long)]
        coin: Vec<String>,
        #[arg(long, default_value_t = 200)]
        delay_ms: u64,
        #[arg(long, default_value_t = 4)]
        concurrency: usize,
    },
    /// Show DB coverage
    Status,
    /// Persist derived daily metrics for all coins
    Analyze {
        #[arg(long, default_value_t = 1.0)]
        dca: f64,
    },
    /// Rank by Calmar / CAGR with contained drawdowns
    Rank {
        #[arg(long, default_value_t = 1.0)]
        dca: f64,
        #[arg(long, default_value_t = 30)]
        limit: usize,
        /// Minimum years of price history (filters short-lived junk)
        #[arg(long, default_value_t = 2.0)]
        min_years: f64,
        /// Write ranking PNG
        #[arg(long)]
        chart: bool,
    },
    /// Current regime (BUY/HOLD/SELL) for one or all coins
    Regime {
        #[arg(long)]
        coin: Option<String>,
        #[arg(long)]
        chart: bool,
    },
    /// Build current fund book + optional backtest
    Fund {
        /// calmar = static Calmar leaders; sov-momentum = walk-forward SOV strategy
        #[arg(long, default_value = "sov-momentum")]
        strategy: String,
        #[arg(long, default_value_t = 5)]
        top: usize,
        #[arg(long, default_value_t = 0.05)]
        min_cagr: f64,
        #[arg(long, default_value_t = 0.90)]
        max_dd: f64,
        #[arg(long, default_value_t = 90)]
        lookback: usize,
        #[arg(long, default_value_t = 0.40)]
        vol_target: f64,
        #[arg(long)]
        backtest: bool,
        #[arg(long)]
        chart: bool,
    },
    /// Export PNG charts (dca / volatility / drawdown / all)
    Chart {
        #[arg(long)]
        coin: String,
        #[arg(long, default_value = "all")]
        kind: String,
        #[arg(long, default_value_t = 1.0)]
        dca: f64,
        #[arg(long)]
        out: Option<String>,
    },
    /// One-shot: charts + rank + regimes + fund for the money set (incl. Pearl)
    Report {
        #[arg(long, default_value_t = 1.0)]
        dca: f64,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env().add_directive("moneycoin=info".parse()?))
        .init();

    let cli = Cli::parse();
    match cli.cmd {
        Command::Fetch {
            top,
            curated_only,
            sov,
            coingecko,
            coin,
            delay_ms,
            concurrency,
        } => {
            let db = Db::open(&cli.db)?;
            let fetcher = Fetcher::new(db, delay_ms)?;
            if !coin.is_empty() {
                fetcher.seed_curated().await?;
                fetcher.fetch_symbols(&coin).await?;
            } else if sov {
                fetcher.fetch_sov_universe(concurrency).await?;
            } else {
                fetcher.seed_curated().await?;
                if !curated_only {
                    if coingecko {
                        fetcher.discover_top(top).await?;
                    } else {
                        fetcher.discover_binance_usdt(top).await?;
                    }
                }
                fetcher.fetch_all_history(concurrency).await?;
            }
        }
        Command::Status => {
            let db = Db::open(&cli.db)?;
            let (coins, prices, min_ts, max_ts) = db.stats_summary()?;
            println!("coins:  {coins}");
            println!("bars:   {prices}");
            println!(
                "range:  {} → {}",
                fmt_ts(min_ts),
                fmt_ts(max_ts)
            );
            for c in db.list_coins()? {
                let n = db.price_count(c.id)?;
                if n > 0 {
                    println!(
                        "  {:8} {:20} {:>6} bars  [{}]",
                        c.symbol, c.coingecko_id, n, c.category
                    );
                }
            }
        }
        Command::Analyze { dca } => {
            let db = Db::open(&cli.db)?;
            for coin in db.list_coins()? {
                let prices = db.prices_for(coin.id)?;
                if prices.len() < 10 {
                    continue;
                }
                let m = compute_all(&prices, dca, 30);
                let rows = pack_metrics_rows(&prices, &m);
                db.replace_metrics(coin.id, &rows)?;
                println!("{}: {} metric rows", coin.symbol, rows.len());
            }
        }
        Command::Rank {
            dca,
            limit,
            min_years,
            chart,
        } => {
            let db = Db::open(&cli.db)?;
            let scores = rank_money_likeness_min_years(&db, dca, min_years)?;
            println!(
                "{:<4} {:<8} {:>8} {:>8} {:>8} {:>8} {:>7} {}",
                "#", "SYM", "CAGR", "MaxDD", "Calmar", "Vol", "Score", "Cat"
            );
            for (i, s) in scores.iter().take(limit).enumerate() {
                println!(
                    "{:<4} {:<8} {:>7.1}% {:>7.1}% {:>8.2} {:>7.1}% {:>7.3} {}",
                    i + 1,
                    s.coin.symbol,
                    s.cagr.price_cagr * 100.0,
                    s.drawdown.max_drawdown * 100.0,
                    s.cagr.calmar,
                    s.vol.full_sample_ann_vol * 100.0,
                    s.score,
                    s.coin.category
                );
            }
            // Always highlight Pearl if present
            if let Some((i, s)) = scores
                .iter()
                .enumerate()
                .find(|(_, s)| s.coin.symbol == "PEARL" || s.coin.coingecko_id == "pearl-2")
            {
                println!(
                    "\nPearl: rank {} | CAGR {:.1}% | MaxDD {:.1}% | Calmar {:.2} | regime next via `regime --coin PEARL`",
                    i + 1,
                    s.cagr.price_cagr * 100.0,
                    s.drawdown.max_drawdown * 100.0,
                    s.cagr.calmar
                );
            }
            if chart {
                let path = chart_money_rank(&scores, "charts/rank_calmar.png")?;
                println!("wrote {}", path.display());
            }
        }
        Command::Regime { coin, chart } => {
            let db = Db::open(&cli.db)?;
            let coins = match coin {
                Some(q) => {
                    let c = db
                        .find_coin(&q)?
                        .with_context(|| format!("coin not found: {q}"))?;
                    vec![c]
                }
                None => db.list_coins()?,
            };
            println!(
                "{:<8} {:<6} {:>10} {:>8} {:>8} {:>8} {}",
                "SYM", "ACT", "Price", "DD", "90d", "Score", "Why"
            );
            for c in coins {
                let prices = db.prices_for(c.id)?;
                let Some(r) = classify(&prices) else {
                    continue;
                };
                println!(
                    "{:<8} {:<6} {:>10.4} {:>7.1}% {:>7} {:>8.2} {}",
                    c.symbol,
                    r.action.as_str(),
                    r.price,
                    r.drawdown * 100.0,
                    r.ret_90d
                        .map(|x| format!("{:.1}%", x * 100.0))
                        .unwrap_or_else(|| "-".into()),
                    r.score,
                    r.reason
                );
                if chart {
                    let series = regime_series(&prices, 7);
                    let path = chart_regime(&c.symbol, &series, default_chart_path("regime", &c.symbol))?;
                    println!("  → {}", path.display());
                }
            }
        }
        Command::Fund {
            strategy,
            top,
            min_cagr,
            max_dd,
            lookback,
            vol_target,
            backtest,
            chart,
        } => {
            let db = Db::open(&cli.db)?;
            let series = load_all_series(&db)?;
            if strategy == "sov-momentum" || strategy == "sov" {
                let cfg = SovMomentumConfig {
                    top_n: top,
                    lookback_days: lookback,
                    vol_target,
                    ..SovMomentumConfig::default()
                };
                let snap = current_book(&series, &cfg);
                println!("{}\n", snap.notes);
                println!(
                    "{:<8} {:>7} {:>8} {:>6}  cash={:.0}%",
                    "SYM",
                    "Wgt",
                    "Mom/Vol",
                    "ACT",
                    snap.cash_weight * 100.0
                );
                for m in &snap.members {
                    println!(
                        "{:<8} {:>6.1}% {:>8.2} {:>6}",
                        m.symbol,
                        m.weight * 100.0,
                        m.mom_score,
                        m.action.as_str()
                    );
                }
                if snap.members.is_empty() {
                    println!("(flat — cash)");
                }
                if backtest || chart {
                    if let Some(bt) = backtest_sov_momentum(&series, &cfg) {
                        println!(
                            "\nWalk-forward: CAGR {:.1}% | MaxDD {:.1}% | Calmar {:.2} | final {:.2}x | cash-time {:.0}% | rebalances {}",
                            bt.cagr * 100.0,
                            bt.max_drawdown * 100.0,
                            bt.calmar,
                            bt.final_equity,
                            bt.time_in_cash * 100.0,
                            bt.rebalances
                        );
                        if chart {
                            let path =
                                chart_fund_equity(&bt.equity, "charts/sov_momentum_equity.png")?;
                            println!("wrote {}", path.display());
                        }
                    } else {
                        println!("Backtest: insufficient SOV history");
                    }
                }
            } else {
                let cfg = FundConfig {
                    top_n: top,
                    min_cagr,
                    max_abs_drawdown: max_dd,
                    ..FundConfig::default()
                };
                let snap = build_fund(&db, &cfg)?;
                println!("{}\n", snap.notes);
                println!(
                    "{:<8} {:>7} {:>8} {:>8} {:>8} {:>6} {:>7}",
                    "SYM", "Wgt", "CAGR", "MaxDD", "Calmar", "ACT", "Score"
                );
                for m in &snap.members {
                    println!(
                        "{:<8} {:>6.1}% {:>7.1}% {:>7.1}% {:>8.2} {:>6} {:>7.3}",
                        m.score.coin.symbol,
                        m.weight * 100.0,
                        m.score.cagr.price_cagr * 100.0,
                        m.score.drawdown.max_drawdown * 100.0,
                        m.score.cagr.calmar,
                        m.regime_action.as_str(),
                        m.score.score
                    );
                }
                println!(
                    "\nBlend CAGR≈{:.1}% | worst member |DD|≈{:.1}%",
                    snap.expected_cagr * 100.0,
                    snap.expected_max_dd * 100.0
                );
                if backtest || chart {
                    if let Some(bt) = backtest_equal_weight(&series, &cfg) {
                        println!(
                            "Backtest: CAGR {:.1}% | MaxDD {:.1}% | Calmar {:.2} | final {:.2}x",
                            bt.cagr * 100.0,
                            bt.max_drawdown * 100.0,
                            bt.calmar,
                            bt.final_equity
                        );
                        if chart {
                            let path = chart_fund_equity(&bt.equity, "charts/fund_equity.png")?;
                            println!("wrote {}", path.display());
                        }
                    } else {
                        println!("Backtest: insufficient overlapping history");
                    }
                }
            }
        }
        Command::Chart {
            coin,
            kind,
            dca,
            out,
        } => {
            let db = Db::open(&cli.db)?;
            let c = db
                .find_coin(&coin)?
                .with_context(|| format!("coin not found: {coin}"))?;
            let prices = db.prices_for(c.id)?;
            if prices.is_empty() {
                bail!("no prices for {}", c.symbol);
            }
            let m = compute_all(&prices, dca, 30);
            let kinds: Vec<&str> = if kind == "all" {
                vec!["dca", "volatility", "drawdown", "regime"]
            } else {
                vec![kind.as_str()]
            };
            for k in kinds {
                let path = match out.as_ref() {
                    Some(p) if kind != "all" => std::path::PathBuf::from(p),
                    _ => default_chart_path(k, &c.symbol),
                };
                let written = match k {
                    "dca" => chart_dca(&c.symbol, &m.dca, &path)?,
                    "volatility" | "vol" => chart_volatility(&c.symbol, &m.vol, &path)?,
                    "drawdown" | "dd" => chart_drawdown(&c.symbol, &m.drawdown, &path)?,
                    "regime" => {
                        let series = regime_series(&prices, 7);
                        chart_regime(&c.symbol, &series, &path)?
                    }
                    other => bail!("unknown chart kind: {other}"),
                };
                println!("wrote {}", written.display());
            }
            if let Some(s) = score_coin(&c, &prices, dca) {
                println!(
                    "{} CAGR {:.1}% | MaxDD {:.1}% | Calmar {:.2}",
                    c.symbol,
                    s.cagr.price_cagr * 100.0,
                    s.drawdown.max_drawdown * 100.0,
                    s.cagr.calmar
                );
            }
        }
        Command::Report { dca } => {
            let db = Db::open(&cli.db)?;
            // Focus set: money/privacy/commodity + Pearl + BTC
            let focus = db.list_coins()?.into_iter().filter(|c| {
                matches!(
                    c.category.as_str(),
                    "money" | "privacy" | "commodity"
                ) || c.symbol == "PEARL"
                    || c.symbol == "BTC"
                    || c.symbol == "ETH"
            });
            for c in focus {
                let prices = db.prices_for(c.id)?;
                if prices.len() < 30 {
                    continue;
                }
                let m = compute_all(&prices, dca, 30);
                chart_dca(&c.symbol, &m.dca, default_chart_path("dca", &c.symbol))?;
                chart_volatility(&c.symbol, &m.vol, default_chart_path("volatility", &c.symbol))?;
                chart_drawdown(
                    &c.symbol,
                    &m.drawdown,
                    default_chart_path("drawdown", &c.symbol),
                )?;
                let reg = regime_series(&prices, 7);
                chart_regime(&c.symbol, &reg, default_chart_path("regime", &c.symbol))?;
                println!("charts: {}", c.symbol);
            }
            let scores = rank_money_likeness_min_years(&db, dca, 2.0)?;
            chart_money_rank(&scores, "charts/rank_calmar.png")?;
            let series = load_all_series(&db)?;
            let sm = SovMomentumConfig::default();
            let snap = current_book(&series, &sm);
            println!("\nSovMomentum book (cash={:.0}%):", snap.cash_weight * 100.0);
            for m in &snap.members {
                println!(
                    "  {} w={:.0}% mom/vol={:.2} {}",
                    m.symbol,
                    m.weight * 100.0,
                    m.mom_score,
                    m.action.as_str()
                );
            }
            if let Some(bt) = backtest_sov_momentum(&series, &sm) {
                chart_fund_equity(&bt.equity, "charts/sov_momentum_equity.png")?;
                println!(
                    "SovMomentum CAGR {:.1}% MaxDD {:.1}% Calmar {:.2} cash-time {:.0}%",
                    bt.cagr * 100.0,
                    bt.max_drawdown * 100.0,
                    bt.calmar,
                    bt.time_in_cash * 100.0
                );
            }
            println!("rank chart → charts/rank_calmar.png");
        }
    }
    Ok(())
}

fn fmt_ts(ts: Option<i64>) -> String {
    match ts {
        Some(t) => Utc
            .timestamp_opt(t, 0)
            .single()
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_else(|| t.to_string()),
        None => "-".into(),
    }
}
