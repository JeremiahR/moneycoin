//! Curated coin universe — money / store-of-value focused, plus majors and Pearl.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoinDef {
    pub coingecko_id: &'static str,
    pub symbol: &'static str,
    pub name: &'static str,
    /// money / sov / privacy / major / other
    pub category: &'static str,
}

/// Hard-coded money-like and high-signal coins. Pearl is included explicitly.
pub const CURATED: &[CoinDef] = &[
    // Hard money / PoW stores of value
    CoinDef {
        coingecko_id: "bitcoin",
        symbol: "BTC",
        name: "Bitcoin",
        category: "money",
    },
    CoinDef {
        coingecko_id: "litecoin",
        symbol: "LTC",
        name: "Litecoin",
        category: "money",
    },
    CoinDef {
        coingecko_id: "bitcoin-cash",
        symbol: "BCH",
        name: "Bitcoin Cash",
        category: "money",
    },
    CoinDef {
        coingecko_id: "bitcoin-cash-sv",
        symbol: "BSV",
        name: "Bitcoin SV",
        category: "money",
    },
    CoinDef {
        coingecko_id: "digibyte",
        symbol: "DGB",
        name: "DigiByte",
        category: "money",
    },
    // Privacy / digital cash
    CoinDef {
        coingecko_id: "zcash",
        symbol: "ZEC",
        name: "Zcash",
        category: "privacy",
    },
    CoinDef {
        coingecko_id: "monero",
        symbol: "XMR",
        name: "Monero",
        category: "privacy",
    },
    CoinDef {
        coingecko_id: "firo",
        symbol: "FIRO",
        name: "Firo",
        category: "privacy",
    },
    CoinDef {
        coingecko_id: "dash",
        symbol: "DASH",
        name: "Dash",
        category: "privacy",
    },
    CoinDef {
        coingecko_id: "pirate-chain",
        symbol: "ARRR",
        name: "Pirate Chain",
        category: "privacy",
    },
    CoinDef {
        coingecko_id: "beam",
        symbol: "BEAM",
        name: "Beam",
        category: "privacy",
    },
    CoinDef {
        coingecko_id: "grin",
        symbol: "GRIN",
        name: "Grin",
        category: "privacy",
    },
    // Pearl (user-requested)
    CoinDef {
        coingecko_id: "pearl-2",
        symbol: "PEARL",
        name: "Pearl",
        category: "money",
    },
    // Gold-like / commodity pegs
    CoinDef {
        coingecko_id: "pax-gold",
        symbol: "PAXG",
        name: "PAX Gold",
        category: "commodity",
    },
    CoinDef {
        coingecko_id: "tether-gold",
        symbol: "XAUT",
        name: "Tether Gold",
        category: "commodity",
    },
    // Majors for comparison
    CoinDef {
        coingecko_id: "ethereum",
        symbol: "ETH",
        name: "Ethereum",
        category: "major",
    },
    CoinDef {
        coingecko_id: "solana",
        symbol: "SOL",
        name: "Solana",
        category: "major",
    },
    CoinDef {
        coingecko_id: "ripple",
        symbol: "XRP",
        name: "XRP",
        category: "major",
    },
    CoinDef {
        coingecko_id: "cardano",
        symbol: "ADA",
        name: "Cardano",
        category: "major",
    },
    CoinDef {
        coingecko_id: "dogecoin",
        symbol: "DOGE",
        name: "Dogecoin",
        category: "major",
    },
    CoinDef {
        coingecko_id: "tron",
        symbol: "TRX",
        name: "TRON",
        category: "major",
    },
    CoinDef {
        coingecko_id: "avalanche-2",
        symbol: "AVAX",
        name: "Avalanche",
        category: "major",
    },
    CoinDef {
        coingecko_id: "chainlink",
        symbol: "LINK",
        name: "Chainlink",
        category: "major",
    },
    CoinDef {
        coingecko_id: "polkadot",
        symbol: "DOT",
        name: "Polkadot",
        category: "major",
    },
    CoinDef {
        coingecko_id: "cosmos",
        symbol: "ATOM",
        name: "Cosmos",
        category: "major",
    },
    CoinDef {
        coingecko_id: "near",
        symbol: "NEAR",
        name: "NEAR Protocol",
        category: "major",
    },
    CoinDef {
        coingecko_id: "stellar",
        symbol: "XLM",
        name: "Stellar",
        category: "major",
    },
    CoinDef {
        coingecko_id: "hedera-hashgraph",
        symbol: "HBAR",
        name: "Hedera",
        category: "major",
    },
    CoinDef {
        coingecko_id: "internet-computer",
        symbol: "ICP",
        name: "Internet Computer",
        category: "major",
    },
    CoinDef {
        coingecko_id: "filecoin",
        symbol: "FIL",
        name: "Filecoin",
        category: "major",
    },
    CoinDef {
        coingecko_id: "uniswap",
        symbol: "UNI",
        name: "Uniswap",
        category: "major",
    },
    CoinDef {
        coingecko_id: "aave",
        symbol: "AAVE",
        name: "Aave",
        category: "major",
    },
    CoinDef {
        coingecko_id: "maker",
        symbol: "MKR",
        name: "Maker",
        category: "major",
    },
    CoinDef {
        coingecko_id: "the-open-network",
        symbol: "TON",
        name: "Toncoin",
        category: "major",
    },
    CoinDef {
        coingecko_id: "sui",
        symbol: "SUI",
        name: "Sui",
        category: "major",
    },
    CoinDef {
        coingecko_id: "aptos",
        symbol: "APT",
        name: "Aptos",
        category: "major",
    },
    CoinDef {
        coingecko_id: "kaspa",
        symbol: "KAS",
        name: "Kaspa",
        category: "money",
    },
    CoinDef {
        coingecko_id: "ethereum-classic",
        symbol: "ETC",
        name: "Ethereum Classic",
        category: "money",
    },
    CoinDef {
        coingecko_id: "ravencoin",
        symbol: "RVN",
        name: "Ravencoin",
        category: "money",
    },
    CoinDef {
        coingecko_id: "ergo",
        symbol: "ERG",
        name: "Ergo",
        category: "money",
    },
    CoinDef {
        coingecko_id: "nervos-network",
        symbol: "CKB",
        name: "Nervos",
        category: "money",
    },
    CoinDef {
        coingecko_id: "decred",
        symbol: "DCR",
        name: "Decred",
        category: "money",
    },
    // Stablecoins as baseline (should dominate "money-like" on vol/drawdown)
    CoinDef {
        coingecko_id: "tether",
        symbol: "USDT",
        name: "Tether",
        category: "stable",
    },
    CoinDef {
        coingecko_id: "usd-coin",
        symbol: "USDC",
        name: "USD Coin",
        category: "stable",
    },
    CoinDef {
        coingecko_id: "dai",
        symbol: "DAI",
        name: "Dai",
        category: "stable",
    },
];

pub fn curated_by_symbol(symbol: &str) -> Option<&'static CoinDef> {
    let s = symbol.to_uppercase();
    CURATED.iter().find(|c| c.symbol == s)
}
