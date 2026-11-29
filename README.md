# moneycoin

Honest SOV research stack. No allocator cosplay by default.

1. **SOV price/volume panel** — money / privacy / commodity / pow dailies  
2. **BTC + gold baselines** — the null and the only low-DD “money-like” path  
3. **Drawdown / vol primitives** — CAGR, MaxDD, ann vol, Calmar  
4. **Any rule vs BTC buy-and-hold** — if it doesn’t beat the null, it’s noise  

## Quick start

```bash
cargo build --release

# deep multi-venue history for the SOV set
cargo run --release -- fetch --sov

# the four steps
cargo run --release -- panel
cargo run --release -- baselines --since 2020-01-01
cargo run --release -- primitives --since 2020-01-01
cargo run --release -- report --since 2020-01-01

# optional experiment (always scored vs BTC null)
cargo run --release -- experiment --strategy sov-momentum
cargo run --release -- report --since 2020-01-01 --experiment
```

## CLI

| Command | Purpose |
|--------|---------|
| `fetch --sov` | Binance + Gate + Kraken panel ingest |
| `panel` | SOV coverage + volume |
| `baselines` | BTC / PAXG / XAUT / WBTC |
| `primitives` | vol / DD / CAGR table for SOV |
| `experiment` | optional strategies; **must beat BTC null** |
| `chart` / `regime` / `rank` | secondary tools |
| `report` | panel + baselines + primitives (+ optional experiment) |

## Design

- Primitives never mutate raw prices.  
- Strategies live under `experiment` and print a BTC-null verdict.  
- SovMomentum / Calmar books are demoted experiments, not the product.

## License

MIT
