//! PumpSwap `sell_exact_in` instruction builder.
//!
//! Port of solana-faster-v2/src/pumpswap_direct.rs::build_sell_instruction (line 593-657).
//! Same account list as buy minus the breaking-fee + cashback specifics —
//! consult on-chain version when porting to LIVE if discrepancies arise.

use crate::ata::associated_token_address;
use crate::buy::{derive_creator_vault_authority, derive_fee_config, derive_pool_v2, derive_user_volume_accumulator};
use crate::constants::*;
use crate::discriminators::sell_discriminator;
use crate::pool_keys::PoolKeys;
use solana_tx::{AccountMeta, Instruction, Pubkey};

pub struct SellParams<'a> {
    pub user: Pubkey,
    pub pool: &'a PoolKeys,
    pub user_token_account: Pubkey,
    pub user_wsol_account: Pubkey,
    pub creator_vault_authority: Pubkey,
    pub creator_vault_ata: Pubkey,
    pub base_token_program: Pubkey,
    pub base_amount_in: u64,            // tokens we sell
    pub min_quote_amount_out: u64,      // SOL floor (slippage)
    pub bf_recipient: Pubkey,
    pub sell_proto_recipient: Pubkey,
}

pub fn build_sell_instruction(p: &SellParams) -> Instruction {
    let user_volume_accumulator = derive_user_volume_accumulator(&p.user);
    let fee_config = derive_fee_config();
    let uva_quote_ata =
        associated_token_address(&user_volume_accumulator, &wsol(), &token_program_id());
    let pool_v2 = derive_pool_v2(&p.pool.base_mint);
    let bf_quote_ata = associated_token_address(&p.bf_recipient, &wsol(), &token_program_id());
    let sell_proto_recipient_ata =
        associated_token_address(&p.sell_proto_recipient, &wsol(), &token_program_id());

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
        AccountMeta { pubkey: p.sell_proto_recipient, is_signer: false, is_writable: false },
        AccountMeta { pubkey: sell_proto_recipient_ata, is_signer: false, is_writable: true },
        AccountMeta { pubkey: p.base_token_program, is_signer: false, is_writable: false },
        AccountMeta { pubkey: token_program_id(), is_signer: false, is_writable: false },
        AccountMeta { pubkey: SYSTEM_PROGRAM, is_signer: false, is_writable: false },
        AccountMeta { pubkey: associated_token_program(), is_signer: false, is_writable: false },
        AccountMeta { pubkey: event_auth(), is_signer: false, is_writable: false },
        AccountMeta { pubkey: pf_amm(), is_signer: false, is_writable: false },
        AccountMeta { pubkey: p.creator_vault_ata, is_signer: false, is_writable: true },
        AccountMeta { pubkey: p.creator_vault_authority, is_signer: false, is_writable: false },
        AccountMeta { pubkey: fee_config, is_signer: false, is_writable: false },
        AccountMeta { pubkey: fee_program(), is_signer: false, is_writable: false },
    ];
    // Cashback only : insert uva_quote_ata + user_volume_accumulator (in this order)
    // before pool_v2/bf_recipient. Reference impl 2026-05-03 fix : SELL omits the
    // global_vol_acc + user_volume_accumulator pair that BUY has — they are NOT
    // part of the Anchor sell IX struct and would shift fee_config out of place,
    // causing AccountOwnedByWrongProgram (3007) on fee_config validation.
    if p.pool.is_cashback {
        accounts.push(AccountMeta { pubkey: uva_quote_ata, is_signer: false, is_writable: true });
        accounts.push(AccountMeta { pubkey: user_volume_accumulator, is_signer: false, is_writable: true });
    }
    accounts.push(AccountMeta { pubkey: pool_v2, is_signer: false, is_writable: false });
    accounts.push(AccountMeta { pubkey: p.bf_recipient, is_signer: false, is_writable: false });
    accounts.push(AccountMeta { pubkey: bf_quote_ata, is_signer: false, is_writable: true });

    let mut data = Vec::with_capacity(8 + 16);
    data.extend_from_slice(&sell_discriminator());
    data.extend_from_slice(&p.base_amount_in.to_le_bytes());
    data.extend_from_slice(&p.min_quote_amount_out.to_le_bytes());

    // Suppress unused warning for derive_creator_vault_authority — exposed publicly via re-export
    let _ = derive_creator_vault_authority;
    Instruction {
        program_id: pf_amm(),
        accounts,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sell_data_layout() {
        let p = PoolKeys {
            amm: [1u8; 32],
            base_mint: [2u8; 32],
            quote_mint: [3u8; 32],
            pool_base_token_account: [4u8; 32],
            pool_quote_token_account: [5u8; 32],
            creator: [6u8; 32],
            coin_creator: [7u8; 32],
            is_cashback: false,
        };
        let params = SellParams {
            user: [9u8; 32],
            pool: &p,
            user_token_account: [10u8; 32],
            user_wsol_account: [11u8; 32],
            creator_vault_authority: [12u8; 32],
            creator_vault_ata: [13u8; 32],
            base_token_program: token_program_id(),
            base_amount_in: 5_000,
            min_quote_amount_out: 100_000,
            bf_recipient: [14u8; 32],
            sell_proto_recipient: [15u8; 32],
        };
        let ix = build_sell_instruction(&params);
        assert_eq!(ix.data.len(), 24); // 8 disc + 8 in + 8 out
        assert_eq!(&ix.data[..8], &sell_discriminator());
        assert_eq!(u64::from_le_bytes(ix.data[8..16].try_into().unwrap()), 5_000);
        assert_eq!(u64::from_le_bytes(ix.data[16..24].try_into().unwrap()), 100_000);
    }
}

