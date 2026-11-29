//! Curated money / store-of-value universe (+ Pearl).
//! Categories: money | privacy | commodity | pow | major | stable | other

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoinDef {
    pub coingecko_id: &'static str,
    pub symbol: &'static str,
    pub name: &'static str,
    /// money / privacy / commodity / pow / major / stable / other
    pub category: &'static str,
    /// Preferred Gate pair base (if different), else symbol
    pub gate_base: Option<&'static str>,
    /// Preferred Kraken OHLC pair altname, if known
    pub kraken_pair: Option<&'static str>,
}

macro_rules! c {
    ($id:expr, $sym:expr, $name:expr, $cat:expr) => {
        CoinDef {
            coingecko_id: $id,
            symbol: $sym,
            name: $name,
            category: $cat,
            gate_base: None,
            kraken_pair: None,
        }
    };
    ($id:expr, $sym:expr, $name:expr, $cat:expr, gate=$g:expr) => {
        CoinDef {
            coingecko_id: $id,
            symbol: $sym,
            name: $name,
            category: $cat,
            gate_base: Some($g),
            kraken_pair: None,
        }
    };
    ($id:expr, $sym:expr, $name:expr, $cat:expr, kraken=$k:expr) => {
        CoinDef {
            coingecko_id: $id,
            symbol: $sym,
            name: $name,
            category: $cat,
            gate_base: None,
            kraken_pair: Some($k),
        }
    };
    ($id:expr, $sym:expr, $name:expr, $cat:expr, gate=$g:expr, kraken=$k:expr) => {
        CoinDef {
            coingecko_id: $id,
            symbol: $sym,
            name: $name,
            category: $cat,
            gate_base: Some($g),
            kraken_pair: Some($k),
        }
    };
}

/// Hard money, privacy cash, PoW monetary metals, commodity pegs, Pearl.
pub const CURATED: &[CoinDef] = &[
    // ── Hard money / Bitcoin family ──────────────────────────────────────
    c!("bitcoin", "BTC", "Bitcoin", "money", kraken = "XBTUSD"),
    c!("litecoin", "LTC", "Litecoin", "money", kraken = "LTCUSD"),
    c!("bitcoin-cash", "BCH", "Bitcoin Cash", "money", kraken = "BCHUSD"),
    c!("bitcoin-cash-sv", "BSV", "Bitcoin SV", "money"),
    c!("bitcoin-gold", "BTG", "Bitcoin Gold", "money"),
    c!("ecash", "XEC", "eCash", "money"),
    c!("digibyte", "DGB", "DigiByte", "money"),
    c!("dogecoin", "DOGE", "Dogecoin", "money", kraken = "XDGUSD"),
    c!("syscoin", "SYS", "Syscoin", "money"),
    c!("peercoin", "PPC", "Peercoin", "money"),
    c!("namecoin", "NMC", "Namecoin", "money"),
    c!("vertcoin", "VTC", "Vertcoin", "money"),
    c!("feathercoin", "FTC", "Feathercoin", "money"),
    c!("ravencoin", "RVN", "Ravencoin", "money"),
    c!("decred", "DCR", "Decred", "money", kraken = "DCRUSD"),
    c!("ethereum-classic", "ETC", "Ethereum Classic", "money", kraken = "ETCUSD"),
    c!("kaspa", "KAS", "Kaspa", "money", kraken = "KASUSD"),
    c!("ergo", "ERG", "Ergo", "money"),
    c!("nervos-network", "CKB", "Nervos", "money"),
    c!("kadena", "KDA", "Kadena", "pow"),
    c!("flux", "FLUX", "Flux", "pow", kraken = "FLUXUSD"),
    c!("alephium", "ALPH", "Alephium", "pow", kraken = "ALPHUSD"),
    c!("siacoin", "SC", "Siacoin", "pow"),
    c!("handshake", "HNS", "Handshake", "pow"),
    c!("radiant", "RXD", "Radiant", "money"),
    c!("bellscoin", "BELLS", "Bellscoin", "money"),
    c!("quai-network", "QUAI", "Quai", "pow", kraken = "QUAIUSD"),
    c!("komodo", "KMD", "Komodo", "pow"),
    c!("nexa", "NEXA", "Nexa", "money"),
    // Pearl (user-requested)
    c!("pearl-2", "PEARL", "Pearl", "money", kraken = "PEARLUSD"),
    // ── Privacy / digital cash ───────────────────────────────────────────
    c!("zcash", "ZEC", "Zcash", "privacy", kraken = "ZECUSD"),
    c!("monero", "XMR", "Monero", "privacy", kraken = "XMRUSD"),
    c!("firo", "FIRO", "Firo", "privacy"),
    c!("dash", "DASH", "Dash", "privacy", kraken = "DASHUSD"),
    c!("pirate-chain", "ARRR", "Pirate Chain", "privacy"),
    c!("beam", "BEAM", "Beam", "privacy", kraken = "BEAMUSD"),
    c!("grin", "GRIN", "Grin", "privacy"),
    c!("horizen", "ZEN", "Horizen", "privacy"),
    c!("verge", "XVG", "Verge", "privacy"),
    c!("pivx", "PIVX", "PIVX", "privacy"),
    c!("oxen", "OXEN", "Oxen", "privacy"),
    c!("haven", "XHV", "Haven", "privacy"),
    c!("zano", "ZANO", "Zano", "privacy"),
    c!("zephyr-protocol", "ZEPH", "Zephyr", "privacy"),
    c!("epic-cash", "EPIC", "Epic Cash", "privacy"),
    c!("mimblewimblecoin", "MWC", "MimbleWimbleCoin", "privacy"),
    c!("iron-fish", "IRON", "Iron Fish", "privacy"),
    // ── Commodity / metal pegs ───────────────────────────────────────────
    c!("pax-gold", "PAXG", "PAX Gold", "commodity", kraken = "PAXGUSD"),
    c!("tether-gold", "XAUT", "Tether Gold", "commodity", kraken = "XAUTUSD"),
    // ── Majors (benchmark / liquidity, not pure SOV) ─────────────────────
    c!("ethereum", "ETH", "Ethereum", "major", kraken = "XETHZUSD"),
    c!("solana", "SOL", "Solana", "major", kraken = "SOLUSD"),
    c!("ripple", "XRP", "XRP", "major", kraken = "XXRPZUSD"),
    c!("binancecoin", "BNB", "BNB", "major", kraken = "BNBUSD"),
    c!("tron", "TRX", "TRON", "major"),
    c!("cardano", "ADA", "Cardano", "major", kraken = "ADAUSD"),
    c!("avalanche-2", "AVAX", "Avalanche", "major", kraken = "AVAXUSD"),
    c!("chainlink", "LINK", "Chainlink", "major", kraken = "LINKUSD"),
    c!("polkadot", "DOT", "Polkadot", "major", kraken = "DOTUSD"),
    c!("cosmos", "ATOM", "Cosmos", "major", kraken = "ATOMUSD"),
    c!("near", "NEAR", "NEAR Protocol", "major", kraken = "NEARUSD"),
    c!("stellar", "XLM", "Stellar", "major", kraken = "XXLMZUSD"),
    c!("hedera-hashgraph", "HBAR", "Hedera", "major", kraken = "HBARUSD"),
    c!("internet-computer", "ICP", "Internet Computer", "major", kraken = "ICPUSD"),
    c!("the-open-network", "TON", "Toncoin", "major", kraken = "TONUSD"),
    c!("sui", "SUI", "Sui", "major", kraken = "SUIUSD"),
    c!("aptos", "APT", "Aptos", "major", kraken = "APTUSD"),
    c!("stacks", "STX", "Stacks", "major", kraken = "STXUSD"),
    c!("algorand", "ALGO", "Algorand", "major", kraken = "ALGOUSD"),
    c!("wrapped-bitcoin", "WBTC", "Wrapped Bitcoin", "money", kraken = "WBTCUSD"),
    // ── Stables (baseline / cash sleeve) ─────────────────────────────────
    c!("tether", "USDT", "Tether", "stable"),
    c!("usd-coin", "USDC", "USD Coin", "stable", kraken = "USDCUSD"),
    c!("dai", "DAI", "Dai", "stable", kraken = "DAIUSD"),
];

pub fn curated_by_symbol(symbol: &str) -> Option<&'static CoinDef> {
    let s = symbol.to_uppercase();
    CURATED.iter().find(|c| c.symbol == s)
}

pub fn is_sov_category(cat: &str) -> bool {
    matches!(cat, "money" | "privacy" | "commodity" | "pow")
}

pub fn sov_symbols() -> Vec<&'static str> {
    CURATED
        .iter()
        .filter(|c| is_sov_category(c.category))
        .map(|c| c.symbol)
        .collect()
}
