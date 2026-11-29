use anyhow::{bail, Context, Result};
use chrono::{TimeZone, Utc};
use clap::{Parser, Subcommand};
use moneycoin::analytics::baselines::{
    baselines, btc_buyhold_on_days, compare_to_btc_null, fmt_ts as fmt_day, parse_since,
    sov_panel, sov_primitives, NullComparison,
};
use moneycoin::analytics::fund::{
    backtest_equal_weight, build_fund, load_all_series, FundConfig,
};
use moneycoin::analytics::money::rank_money_likeness_min_years;
use moneycoin::analytics::regime::{classify, regime_series};
use moneycoin::analytics::sov_momentum::{
    backtest_sov_momentum, current_book, SovMomentumConfig,
};
use moneycoin::analytics::{compute_all, pack_metrics_rows, score_coin};
use moneycoin::chart::{
    chart_dca, chart_drawdown, chart_fund_equity, chart_money_rank, chart_regime,
    chart_volatility, default_chart_path,
};
use moneycoin::db::Db;
use moneycoin::fetch::Fetcher;
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(
    name = "moneycoin",
    about = "SOV price/volume panel + BTC/gold baselines + drawdown/vol primitives. Strategies must beat BTC buy-and-hold."
)]
struct Cli {
    #[arg(long, default_value = "data/moneycoin.db", global = true)]
    db: String,

    #[command(subcommand)]
    cmd: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Fetch deep daily history (prefer --sov)
    Fetch {
        #[arg(long, default_value_t = 200)]
        top: usize,
        #[arg(long)]
        curated_only: bool,
        /// Money / privacy / commodity / pow panel only (default path)
        #[arg(long)]
        sov: bool,
        #[arg(long)]
        coingecko: bool,
        #[arg(long)]
        coin: Vec<String>,
        #[arg(long, default_value_t = 200)]
        delay_ms: u64,
        #[arg(long, default_value_t = 4)]
        concurrency: usize,
    },
    /// Raw DB coverage
    Status,
    /// (1) SOV price + volume panel coverage
    Panel,
    /// (2) BTC + gold baselines
    Baselines {
        /// e.g. 2020-01-01
        #[arg(long)]
        since: Option<String>,
    },
    /// (3) Drawdown / vol / CAGR primitives for the SOV panel
    Primitives {
        #[arg(long)]
        since: Option<String>,
        #[arg(long, default_value_t = 30)]
        limit: usize,
        #[arg(long, default_value_t = 180)]
        min_bars: usize,
    },
    /// Persist derived daily metrics
    Analyze {
        #[arg(long, default_value_t = 1.0)]
        dca: f64,
    },
    /// Calmar table (still compared conceptually to BTC; use primitives for the sober view)
    Rank {
        #[arg(long, default_value_t = 1.0)]
        dca: f64,
        #[arg(long, default_value_t = 30)]
        limit: usize,
        #[arg(long, default_value_t = 2.0)]
        min_years: f64,
        #[arg(long)]
        chart: bool,
    },
    Regime {
        #[arg(long)]
        coin: Option<String>,
        #[arg(long)]
        chart: bool,
    },
    /// Optional experiments — always scored vs BTC buy-and-hold null
    Experiment {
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
        chart: bool,
    },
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
    /// Panel + baselines + primitives (+ optional experiment vs BTC)
    Report {
        #[arg(long)]
        since: Option<String>,
        #[arg(long, default_value_t = 1.0)]
        dca: f64,
        /// Also run SovMomentum experiment vs BTC null
        #[arg(long)]
        experiment: bool,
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
            println!("range:  {} → {}", fmt_ts(min_ts), fmt_ts(max_ts));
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
        Command::Panel => {
            let db = Db::open(&cli.db)?;
            let rows = sov_panel(&db)?;
            println!(
                "{:<8} {:<10} {:>6} {:>12} {:>12} {:>10} {:>10} {:>7}",
                "SYM", "CAT", "BARS", "FROM", "TO", "AVG_VOL", "MED_VOL", "VOL%"
            );
            for r in &rows {
                println!(
                    "{:<8} {:<10} {:>6} {:>12} {:>12} {:>10.0} {:>10.0} {:>6.0}%",
                    r.coin.symbol,
                    r.coin.category,
                    r.bars,
                    fmt_day(r.start_ts),
                    fmt_day(r.end_ts),
                    r.avg_volume,
                    r.median_volume,
                    r.volume_coverage * 100.0
                );
            }
            println!("\n{} SOV names with price history", rows.len());
        }
        Command::Baselines { since } => {
            let db = Db::open(&cli.db)?;
            let since_ts = since.as_deref().and_then(parse_since);
            if let Some(ref s) = since {
                if since_ts.is_none() {
                    bail!("bad --since {s}; use YYYY-MM-DD");
                }
            }
            println!("=== Baselines (null = BTC buy-and-hold) ===");
            if let Some(t) = since_ts {
                println!("window from {}\n", fmt_day(t));
            }
            print_primitives(&baselines(&db, since_ts)?);
        }
        Command::Primitives {
            since,
            limit,
            min_bars,
        } => {
            let db = Db::open(&cli.db)?;
            let since_ts = since.as_deref().and_then(parse_since);
            if let Some(ref s) = since {
                if since_ts.is_none() {
                    bail!("bad --since {s}; use YYYY-MM-DD");
                }
            }
            let rows = sov_primitives(&db, since_ts, min_bars)?;
            println!("=== SOV primitives (sorted by Calmar) ===");
            if let Some(t) = since_ts {
                println!("window from {}\n", fmt_day(t));
            }
            print_primitives(&rows.into_iter().take(limit).collect::<Vec<_>>());
            // Always print BTC null line if present in baselines
            if let Some(btc) = baselines(&db, since_ts)?
                .into_iter()
                .find(|b| b.symbol == "BTC")
            {
                println!(
                    "\nBTC null: CAGR {:.1}% | MaxDD {:.1}% | Vol {:.1}% | Calmar {:.2}",
                    btc.cagr * 100.0,
                    btc.max_drawdown * 100.0,
                    btc.ann_vol * 100.0,
                    btc.calmar
                );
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
            if let Some(btc) = scores.iter().find(|s| s.coin.symbol == "BTC") {
                println!(
                    "\nBTC null @ rank: CAGR {:.1}% MaxDD {:.1}% Calmar {:.2}",
                    btc.cagr.price_cagr * 100.0,
                    btc.drawdown.max_drawdown * 100.0,
                    btc.cagr.calmar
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
                None => db
                    .list_coins()?
                    .into_iter()
                    .filter(|c| moneycoin::coins::is_sov_category(&c.category))
                    .collect(),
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
                    let path =
                        chart_regime(&c.symbol, &series, default_chart_path("regime", &c.symbol))?;
                    println!("  → {}", path.display());
                }
            }
        }
        Command::Experiment {
            strategy,
            top,
            min_cagr,
            max_dd,
            lookback,
            vol_target,
            chart,
        } => {
            let db = Db::open(&cli.db)?;
            let series = load_all_series(&db)?;
            println!("=== EXPERIMENT (must beat BTC null to matter) ===\n");
            if strategy == "sov-momentum" || strategy == "sov" {
                let cfg = SovMomentumConfig {
                    top_n: top,
                    lookback_days: lookback,
                    vol_target,
                    ..SovMomentumConfig::default()
                };
                let snap = current_book(&series, &cfg);
                println!("{}\ncash={:.0}%\n", snap.notes, snap.cash_weight * 100.0);
                for m in &snap.members {
                    println!(
                        "  {} w={:.1}% mom/vol={:.2} {}",
                        m.symbol,
                        m.weight * 100.0,
                        m.mom_score,
                        m.action.as_str()
                    );
                }
                let Some(bt) = backtest_sov_momentum(&series, &cfg) else {
                    bail!("insufficient history for sov-momentum");
                };
                println!(
                    "\nRule: CAGR {:.1}% | MaxDD {:.1}% | Calmar {:.2} | final {:.2}x | cash-time {:.0}%",
                    bt.cagr * 100.0,
                    bt.max_drawdown * 100.0,
                    bt.calmar,
                    bt.final_equity,
                    bt.time_in_cash * 100.0
                );
                let days: Vec<i64> = bt.equity.iter().map(|p| p.ts).collect();
                let rule_eq: Vec<(i64, f64)> = bt.equity.iter().map(|p| (p.ts, p.equity)).collect();
                print_null(&db, &days, &rule_eq)?;
                if chart {
                    let path = chart_fund_equity(&bt.equity, "charts/sov_momentum_equity.png")?;
                    println!("wrote {}", path.display());
                }
            } else if strategy == "calmar" {
                let cfg = FundConfig {
                    top_n: top,
                    min_cagr,
                    max_abs_drawdown: max_dd,
                    ..FundConfig::default()
                };
                let snap = build_fund(&db, &cfg)?;
                println!("{}\n", snap.notes);
                for m in &snap.members {
                    println!(
                        "  {} w={:.1}% CAGR={:.1}% DD={:.1}% {}",
                        m.score.coin.symbol,
                        m.weight * 100.0,
                        m.score.cagr.price_cagr * 100.0,
                        m.score.drawdown.max_drawdown * 100.0,
                        m.regime_action.as_str()
                    );
                }
                let Some(bt) = backtest_equal_weight(&series, &cfg) else {
                    bail!("insufficient history for calmar book");
                };
                println!(
                    "\nRule: CAGR {:.1}% | MaxDD {:.1}% | Calmar {:.2} | final {:.2}x",
                    bt.cagr * 100.0,
                    bt.max_drawdown * 100.0,
                    bt.calmar,
                    bt.final_equity
                );
                let days: Vec<i64> = bt.equity.iter().map(|p| p.ts).collect();
                let rule_eq: Vec<(i64, f64)> = bt.equity.iter().map(|p| (p.ts, p.equity)).collect();
                print_null(&db, &days, &rule_eq)?;
                if chart {
                    let path = chart_fund_equity(&bt.equity, "charts/fund_equity.png")?;
                    println!("wrote {}", path.display());
                }
            } else {
                bail!("unknown strategy {strategy}; try sov-momentum or calmar");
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
        Command::Report { since, dca, experiment } => {
            let db = Db::open(&cli.db)?;
            let since_ts = since.as_deref().and_then(parse_since);
            if let Some(ref s) = since {
                if since_ts.is_none() {
                    bail!("bad --since {s}");
                }
            }

            println!("======== 1) SOV PANEL ========");
            let panel = sov_panel(&db)?;
            println!("{} names\n", panel.len());
            for r in panel.iter().take(20) {
                println!(
                    "  {:8} {:>5} bars  vol_cov {:>3.0}%  {} → {}",
                    r.coin.symbol,
                    r.bars,
                    r.volume_coverage * 100.0,
                    fmt_day(r.start_ts),
                    fmt_day(r.end_ts)
                );
            }
            if panel.len() > 20 {
                println!("  …");
            }

            println!("\n======== 2) BTC + GOLD BASELINES ========");
            print_primitives(&baselines(&db, since_ts)?);

            println!("\n======== 3) SOV PRIMITIVES (vol / DD / CAGR) ========");
            let prim = sov_primitives(&db, since_ts, 180)?;
            print_primitives(&prim.iter().take(15).cloned().collect::<Vec<_>>());

            // charts for BTC + gold + pearl
            for sym in ["BTC", "PAXG", "XAUT", "ZEC", "XMR", "PEARL"] {
                let Ok(Some(c)) = db.find_coin(sym) else {
                    continue;
                };
                let prices = db.prices_for(c.id)?;
                if prices.len() < 30 {
                    continue;
                }
                let m = compute_all(&prices, dca, 30);
                chart_drawdown(&c.symbol, &m.drawdown, default_chart_path("drawdown", &c.symbol))?;
                chart_volatility(
                    &c.symbol,
                    &m.vol,
                    default_chart_path("volatility", &c.symbol),
                )?;
            }
            println!("\nwrote drawdown/vol charts for BTC, gold, ZEC, XMR, PEARL");

            if experiment {
                println!("\n======== 4) EXPERIMENT vs BTC NULL ========");
                let series = load_all_series(&db)?;
                let cfg = SovMomentumConfig::default();
                if let Some(bt) = backtest_sov_momentum(&series, &cfg) {
                    let days: Vec<i64> = bt.equity.iter().map(|p| p.ts).collect();
                    let rule_eq: Vec<(i64, f64)> =
                        bt.equity.iter().map(|p| (p.ts, p.equity)).collect();
                    println!(
                        "SovMomentum: CAGR {:.1}% MaxDD {:.1}%",
                        bt.cagr * 100.0,
                        bt.max_drawdown * 100.0
                    );
                    print_null(&db, &days, &rule_eq)?;
                    chart_fund_equity(&bt.equity, "charts/sov_momentum_equity.png")?;
                }
            } else {
                println!(
                    "\n(4) skipped — pass --experiment to run SovMomentum vs BTC null"
                );
            }
        }
    }
    Ok(())
}

fn print_primitives(rows: &[moneycoin::analytics::baselines::PrimitiveStats]) {
    println!(
        "{:<8} {:<10} {:>8} {:>8} {:>8} {:>8} {:>7} {:>6}",
        "SYM", "CAT", "CAGR", "MaxDD", "Vol", "Calmar", "Years", "Final"
    );
    for s in rows {
        println!(
            "{:<8} {:<10} {:>7.1}% {:>7.1}% {:>7.1}% {:>8.2} {:>7.1} {:>5.2}x",
            s.symbol,
            s.category,
            s.cagr * 100.0,
            s.max_drawdown * 100.0,
            s.ann_vol * 100.0,
            s.calmar,
            s.years,
            s.final_multiple
        );
    }
}

fn print_null(db: &Db, days: &[i64], rule_eq: &[(i64, f64)]) -> Result<()> {
    let Some(btc_eq) = btc_buyhold_on_days(db, days)? else {
        println!("BTC null: unavailable");
        return Ok(());
    };
    let Some(n) = compare_to_btc_null(rule_eq, &btc_eq) else {
        println!("BTC null: could not align");
        return Ok(());
    };
    print_null_comparison(&n);
    Ok(())
}

fn print_null_comparison(n: &NullComparison) {
    println!("\n--- vs BTC buy-and-hold null ({:.1}y overlap) ---", n.overlap_years);
    println!(
        "  Rule  CAGR {:>6.1}%  MaxDD {:>6.1}%  final {:.2}x",
        n.rule_cagr * 100.0,
        n.rule_max_dd * 100.0,
        n.rule_final
    );
    println!(
        "  BTC   CAGR {:>6.1}%  MaxDD {:>6.1}%  final {:.2}x",
        n.btc_cagr * 100.0,
        n.btc_max_dd * 100.0,
        n.btc_final
    );
    println!(
        "  Excess CAGR {:+.1}% | DD delta {:+.1}pp | beats CAGR? {} | beats DD? {} | beats Calmar? {}",
        n.excess_cagr * 100.0,
        n.dd_improvement * 100.0,
        n.beats_btc_cagr,
        n.beats_btc_dd,
        n.beats_btc_calmar
    );
    let material = n.excess_cagr >= 0.05; // ≥5pp CAGR edge
    if !n.beats_btc_cagr && !n.beats_btc_calmar {
        println!("  VERDICT: fails null — treat as noise.");
    } else if n.beats_btc_cagr && n.beats_btc_dd && material {
        println!("  VERDICT: material beat of BTC on return + DD — still verify OOS / costs.");
    } else if n.beats_btc_cagr && n.beats_btc_dd {
        println!("  VERDICT: marginal beat — likely noise / regime artifact, not an edge.");
    } else {
        println!("  VERDICT: mixed — not a clean win over BTC.");
    }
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
