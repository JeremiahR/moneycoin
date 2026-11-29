# moneycoin

Research engine for **which cryptos behave like money**: high CAGR, contained drawdowns, and a readable regime (buy / hold / sell). Built as layered primitives — raw prices → returns / vol / DD / DCA → Calmar ranking → fund book.

## What it does

1. **Ingest** — async deep daily history into SQLite via **Binance klines** (multi-year), **Gate.io** for **Pearl**, curated money/privacy set + top USDT universe.
2. **Primitives** — daily USD bars, log returns, rolling vol, underwater equity, DCA paths, cached `metrics_daily`.
3. **Score** — Calmar-first ranking (`CAGR / |max drawdown|`), with CAGR, DD, and vol components.
4. **Regime** — SMA trend + 90d momentum + DD context + vol → `BUY` / `HOLD` / `SELL`.
5. **Fund** — pick top Calmar names that aren’t in SELL, tilt weight to BUY, equal-weight backtest baseline.
6. **Charts** — PNG export via plotters (`charts/*.png`).

## Quick start

```bash
cargo build --release

# curated money/sov set + top 200 Binance USDT bases (deep history)
cargo run --release -- fetch --top 200
# curated only (BTC, ZEC, Pearl, …)
cargo run --release -- fetch --curated-only

# Calmar / CAGR table (Pearl called out if present)
cargo run --release -- rank --chart

# Buy/sell regimes
cargo run --release -- regime
cargo run --release -- regime --coin PEARL --chart

# Fund book + backtest + equity PNG
cargo run --release -- fund --backtest --chart

# Per-coin PNGs: dca, volatility, drawdown, regime
cargo run --release -- chart --coin ZEC --kind all
cargo run --release -- report
```

DB default: `data/moneycoin.db`. Override with `--db path`.

## CLI map

| Command | Purpose |
|--------|---------|
| `fetch` | Seed + download max history |
| `status` | Coverage summary |
| `analyze` | Write `metrics_daily` |
| `rank` | CAGR / MaxDD / Calmar table |
| `regime` | Current action + optional score chart |
| `fund` | Live book + optional backtest |
| `chart` | PNG for one coin |
| `report` | Batch charts for money set + fund |

## Design notes

- **Primitives first** — analytics never mutate price history; fund logic is a thin layer on scores + regimes.
- **Pearl** is curated as `pearl-2` / `PEARL`.
- CoinGecko free tier is slow; `--delay-ms` / `--concurrency` control politeness.
- Fund backtest is a **research baseline** (static eligibility), not walk-forward production code.

## License

MIT
