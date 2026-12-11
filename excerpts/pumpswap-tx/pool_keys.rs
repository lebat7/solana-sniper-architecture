//! PoolKeys : PumpSwap AMM pool account layout + parser.
//!
//! Pool data layout (offset → field) :
//!     11   creator        Pubkey (32 bytes)
//!     43   base_mint      Pubkey
//!     75   quote_mint     Pubkey
//!     139  pool_base_ta   Pubkey  (pool's base-token account)
//!     171  pool_quote_ta  Pubkey  (pool's quote-token account)
//!     211  coin_creator   Pubkey  (creator vault target ; defaults to creator)
//!     244  cashback_flag  u8 = 1 if pool participates in cashback
//!
//! See solana-faster-v2/src/pumpswap_direct.rs::PoolKeys::parse (line 250).

use anyhow::{anyhow, Result};
use solana_tx::Pubkey;

#[derive(Debug, Clone)]
pub struct PoolKeys {
    pub amm: Pubkey,
    pub base_mint: Pubkey,
    pub quote_mint: Pubkey,
    pub pool_base_token_account: Pubkey,
    pub pool_quote_token_account: Pubkey,
    pub creator: Pubkey,
    /// `coin_creator` is the address that receives creator-vault flow.
    /// If absent in the pool data (older pools), defaults to `creator`.
    pub coin_creator: Pubkey,
    /// Whether the pool participates in the post-Sept 2025 cashback program.
    pub is_cashback: bool,
}

impl PoolKeys {
    /// Parse a raw pool account buffer (from getAccountInfo).
    pub fn parse(amm: Pubkey, data: &[u8]) -> Result<Self> {
        if data.len() < 211 {
            return Err(anyhow!("pool data too short ({} bytes, need 211)", data.len()));
        }
        let mut pk = |offset: usize| -> Result<Pubkey> {
            let mut out = [0u8; 32];
            out.copy_from_slice(&data[offset..offset + 32]);
            Ok(out)
        };
        let creator = pk(11)?;
        let base_mint = pk(43)?;
        let quote_mint = pk(75)?;
        let pool_base_token_account = pk(139)?;
        let pool_quote_token_account = pk(171)?;
        let coin_creator = if data.len() >= 243 { pk(211)? } else { creator };
        let is_cashback = data.len() >= 245 && data[244] == 1;
        Ok(Self {
            amm,
            base_mint,
            quote_mint,
            pool_base_token_account,
            pool_quote_token_account,
            creator,
            coin_creator,
            is_cashback,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_short_data() {
        let amm = [1u8; 32];
        assert!(PoolKeys::parse(amm, &[0u8; 100]).is_err());
    }

    #[test]
    fn parses_minimal_layout() {
        let amm = [1u8; 32];
        let mut data = vec![0u8; 250];
        // Fill known offsets with marker bytes
        for i in 0..32 { data[11 + i] = 0xAA; }   // creator
        for i in 0..32 { data[43 + i] = 0xBB; }   // base_mint
        for i in 0..32 { data[75 + i] = 0xCC; }   // quote_mint
        for i in 0..32 { data[139 + i] = 0xDD; }  // pool_base_ta
        for i in 0..32 { data[171 + i] = 0xEE; }  // pool_quote_ta
        for i in 0..32 { data[211 + i] = 0xFF; }  // coin_creator
        data[244] = 1;                            // cashback
        let pk = PoolKeys::parse(amm, &data).unwrap();
        assert_eq!(pk.creator, [0xAA; 32]);
        assert_eq!(pk.base_mint, [0xBB; 32]);
        assert_eq!(pk.quote_mint, [0xCC; 32]);
        assert_eq!(pk.pool_base_token_account, [0xDD; 32]);
        assert_eq!(pk.pool_quote_token_account, [0xEE; 32]);
        assert_eq!(pk.coin_creator, [0xFF; 32]);
        assert!(pk.is_cashback);
    }
}

