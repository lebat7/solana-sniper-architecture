//! PumpSwap `buy_exact_in` instruction builder.
//!
//! Port of solana-faster-v2/src/pumpswap_direct.rs::build_buy_instruction (line 489-560).
//!
//! Returns an Instruction with the canonical 23+ accounts ordered exactly as
//! the on-chain Anchor program expects. The discriminator + amounts +
//! track_volume byte are packed into the data.
//!
//! Slippage is applied externally : caller computes `max_quote_amount_in` from
//! `base_amount_out * (1 + slippage_bps / 10_000)` and passes it.

use crate::ata::associated_token_address;
use crate::constants::*;
use crate::discriminators::buy_discriminator;
use crate::pda::find_program_address;
use crate::pool_keys::PoolKeys;
use solana_tx::{AccountMeta, Instruction, Pubkey};

/// Derive `creator_vault_authority` PDA :
///   seeds = [b"creator_vault", creator]
///   program_id = PF_AMM
pub fn derive_creator_vault_authority(creator: &Pubkey) -> Pubkey {
    let (pk, _) = find_program_address(&[b"creator_vault", creator], &pf_amm());
    pk
}

/// Derive `user_volume_accumulator` PDA :
///   seeds = [b"user_volume_accumulator", user]
///   program_id = PF_AMM
pub fn derive_user_volume_accumulator(user: &Pubkey) -> Pubkey {
    let (pk, _) = find_program_address(&[b"user_volume_accumulator", user], &pf_amm());
    pk
}

/// Derive `fee_config` PDA :
///   seeds = [b"fee_config", PF_AMM]
///   program_id = FEE_PROGRAM
pub fn derive_fee_config() -> Pubkey {
    let pf = pf_amm();
    let (pk, _) = find_program_address(&[b"fee_config", &pf], &fee_program());
    pk
}

/// Derive `pool-v2` PDA per base mint :
///   seeds = [b"pool-v2", base_mint]
///   program_id = PF_AMM
pub fn derive_pool_v2(base_mint: &Pubkey) -> Pubkey {
    let (pk, _) = find_program_address(&[b"pool-v2", base_mint], &pf_amm());
    pk
}

/// All inputs needed to build a `buy_exact_in` instruction.
/// Caller must already know the user's WSOL ATA + token ATA + creator vault ATA.
pub struct BuyParams<'a> {
    pub user: Pubkey,
    pub pool: &'a PoolKeys,
    pub user_token_account: Pubkey,         // ATA(user, base_mint, token_program)
    pub user_wsol_account: Pubkey,          // ATA(user, WSOL, TOKEN_PROGRAM)
    pub creator_vault_authority: Pubkey,    // PDA derive_creator_vault_authority(coin_creator)
    pub creator_vault_ata: Pubkey,          // ATA(creator_vault_authority, WSOL, TOKEN_PROGRAM)
    pub base_token_program: Pubkey,         // usually token_program_id() ; Token-2022 for some mints
    pub base_amount_out: u64,               // tokens we want
    pub max_quote_amount_in: u64,           // SOL ceiling (slippage applied)
    pub bf_recipient: Pubkey,               // selected from BREAKING_FEE_RECIPIENTS
    pub buy_proto_recipient: Pubkey,        // selected from PROTOCOL_FEE_RECIPIENTS
}

pub fn build_buy_instruction(p: &BuyParams) -> Instruction {
    let user_volume_accumulator = derive_user_volume_accumulator(&p.user);
    let fee_config = derive_fee_config();
    let uva_quote_ata =
        associated_token_address(&user_volume_accumulator, &wsol(), &token_program_id());
    let pool_v2 = derive_pool_v2(&p.pool.base_mint);
    let bf_quote_ata = associated_token_address(&p.bf_recipient, &wsol(), &token_program_id());
    let buy_proto_recipient_ata =
        associated_token_address(&p.buy_proto_recipient, &wsol(), &token_program_id());

    let mut accounts: Vec<AccountMeta> = vec![
        AccountMeta { pubkey: p.pool.amm, is_signer: false, is_writable: true },
        AccountMeta { pubkey: p.user, is_signer: true, is_writable: true },
        AccountMeta { pubkey: global_config(), is_signer: false, is_writable: false },
        AccountMeta { pubkey: p.pool.base_mint, is_signer: false, is_writable: false },
        AccountMeta { pubkey: p.pool.quote_mint, is_signer: false, is_writable: false },
        AccountMeta { pubkey: p.user_token_account, is_signer: false, is_writable: true },
        AccountMeta { pubkey: p.user_wsol_account, is_signer: false, is_writable: true },
        AccountMeta { pubkey: p.pool.pool_base_token_account, is_signer: false, is_writable: true },
        AccountMeta { pubkey: p.pool.pool_quote_token_account, is_signer: false, is_writable: true },
        AccountMeta { pubkey: p.buy_proto_recipient, is_signer: false, is_writable: false },
        AccountMeta { pubkey: buy_proto_recipient_ata, is_signer: false, is_writable: true },
        AccountMeta { pubkey: p.base_token_program, is_signer: false, is_writable: false },
        AccountMeta { pubkey: token_program_id(), is_signer: false, is_writable: false },
        AccountMeta { pubkey: SYSTEM_PROGRAM, is_signer: false, is_writable: false },
        AccountMeta { pubkey: associated_token_program(), is_signer: false, is_writable: false },
        AccountMeta { pubkey: event_auth(), is_signer: false, is_writable: false },
        AccountMeta { pubkey: pf_amm(), is_signer: false, is_writable: false },
        AccountMeta { pubkey: p.creator_vault_ata, is_signer: false, is_writable: true },
        AccountMeta { pubkey: p.creator_vault_authority, is_signer: false, is_writable: false },
        AccountMeta { pubkey: global_vol_acc(), is_signer: false, is_writable: true },
        AccountMeta { pubkey: user_volume_accumulator, is_signer: false, is_writable: true },
        AccountMeta { pubkey: fee_config, is_signer: false, is_writable: false },
        AccountMeta { pubkey: fee_program(), is_signer: false, is_writable: false },
    ];
    // Cashback : add UVA WSOL ATA (only on cashback pools)
    if p.pool.is_cashback {
        accounts.push(AccountMeta { pubkey: uva_quote_ata, is_signer: false, is_writable: true });
    }
    // Pool-v2 PDA (per-base-mint)
    accounts.push(AccountMeta { pubkey: pool_v2, is_signer: false, is_writable: false });
    // Apr 2026 breaking-fee : recipient + quote ATA
    accounts.push(AccountMeta { pubkey: p.bf_recipient, is_signer: false, is_writable: false });
    accounts.push(AccountMeta { pubkey: bf_quote_ata, is_signer: false, is_writable: true });

    let mut data = Vec::with_capacity(8 + 17);
    data.extend_from_slice(&buy_discriminator());
    data.extend_from_slice(&p.base_amount_out.to_le_bytes());
    data.extend_from_slice(&p.max_quote_amount_in.to_le_bytes());
    data.push(0x01); // track_volume = 1

    Instruction {
        program_id: pf_amm(),
        accounts,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_pool(cashback: bool) -> PoolKeys {
        PoolKeys {
            amm: [1u8; 32],
            base_mint: [2u8; 32],
            quote_mint: [3u8; 32],
            pool_base_token_account: [4u8; 32],
            pool_quote_token_account: [5u8; 32],
            creator: [6u8; 32],
            coin_creator: [7u8; 32],
            is_cashback: cashback,
        }
    }

    #[test]
    fn buy_ix_data_layout() {
        let p = dummy_pool(false);
        let params = BuyParams {
            user: [9u8; 32],
            pool: &p,
            user_token_account: [10u8; 32],
            user_wsol_account: [11u8; 32],
            creator_vault_authority: [12u8; 32],
            creator_vault_ata: [13u8; 32],
            base_token_program: token_program_id(),
            base_amount_out: 1_000,
            max_quote_amount_in: 500_000_000,
            bf_recipient: [14u8; 32],
            buy_proto_recipient: [15u8; 32],
        };
        let ix = build_buy_instruction(&params);
        // 8 byte disc + 8 amount_out + 8 max_in + 1 track = 25
        assert_eq!(ix.data.len(), 25);
        assert_eq!(&ix.data[..8], &buy_discriminator());
        assert_eq!(u64::from_le_bytes(ix.data[8..16].try_into().unwrap()), 1_000);
        assert_eq!(u64::from_le_bytes(ix.data[16..24].try_into().unwrap()), 500_000_000);
        assert_eq!(ix.data[24], 0x01);
    }

    #[test]
    fn buy_ix_account_count() {
        let p_no_cb = dummy_pool(false);
        let params = BuyParams {
            user: [9u8; 32],
            pool: &p_no_cb,
            user_token_account: [10u8; 32],
            user_wsol_account: [11u8; 32],
            creator_vault_authority: [12u8; 32],
            creator_vault_ata: [13u8; 32],
            base_token_program: token_program_id(),
            base_amount_out: 1_000,
            max_quote_amount_in: 500_000_000,
            bf_recipient: [14u8; 32],
            buy_proto_recipient: [15u8; 32],
        };
        let ix_no_cb = build_buy_instruction(&params);
        // 23 base + 1 pool-v2 + 2 breaking-fee = 26 (no cashback)
        assert_eq!(ix_no_cb.accounts.len(), 26);

        let p_cb = dummy_pool(true);
        let params2 = BuyParams { pool: &p_cb, ..params };
        let ix_cb = build_buy_instruction(&params2);
        // +1 cashback ATA = 27
        assert_eq!(ix_cb.accounts.len(), 27);
    }

    #[test]
    fn buy_ix_user_is_signer() {
        let p = dummy_pool(false);
        let user = [42u8; 32];
        let params = BuyParams {
            user,
            pool: &p,
            user_token_account: [10u8; 32],
            user_wsol_account: [11u8; 32],
            creator_vault_authority: [12u8; 32],
            creator_vault_ata: [13u8; 32],
            base_token_program: token_program_id(),
            base_amount_out: 1_000,
            max_quote_amount_in: 500_000_000,
            bf_recipient: [14u8; 32],
            buy_proto_recipient: [15u8; 32],
        };
        let ix = build_buy_instruction(&params);
        // User is account[1] and must be signer + writable
        assert_eq!(ix.accounts[1].pubkey, user);
        assert!(ix.accounts[1].is_signer);
        assert!(ix.accounts[1].is_writable);
    }
}

