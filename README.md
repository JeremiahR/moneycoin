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

# money / privacy / commodity / pow only (Binance + Gate + Kraken, with volume)
cargo run --release -- fetch --sov --concurrency 3
# curated + top Binance USDT by volume
cargo run --release -- fetch --top 200
# SovMomentum walk-forward fund (risk-adj momentum + inv-vol + BTC risk-off + vol target)
cargo run --release -- fund --strategy sov-momentum --backtest --chart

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

## SovMomentum (default fund strategy)

Method for **CAGR across money/SOV coins** without riding full-cycle drawdowns:

1. **Universe** — `money` / `privacy` / `commodity` / `pow` only (not meme/majors-as-growth).
2. **Monthly rebalance** — walk-forward, no look-ahead.
3. **Score** — 90d return / 90d realized vol (risk-adjusted momentum).
4. **Filter** — positive score, not `SELL` regime, min history + min USD volume.
5. **Weights** — inverse-volatility among top-N.
6. **Risk-off** — if BTC regime is `SELL`, hold **100% cash**.
7. **Vol target** — scale gross exposure toward ~40% ann. portfolio vol.

Literature anchors: adaptive momentum + cash filter + vol targeting (often cited as the way to keep crypto CAGR while cutting left-tail vs buy-and-hold).

```bash
cargo run --release -- fund --strategy sov-momentum --backtest --chart
# legacy static Calmar book:
cargo run --release -- fund --strategy calmar --backtest
```

## Design notes

- **Primitives first** — analytics never mutate price history; strategies layer on top.
- **Venues** — Binance (deepest) → Gate → Kraken → CoinGecko 365d; series are merged for gaps; volume stored when the venue provides it.
- **Pearl** is curated as `pearl-2` / `PEARL` (Gate primary).
- CoinGecko free tier is slow/capped; prefer `--sov` multi-venue ingest.

## License

MIT

