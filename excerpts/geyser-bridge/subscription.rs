//! SubscribeRequest builder : filter for pump.fun BC + PumpSwap + LetsBonk + Moonshot + Raydium V4/CPMM + Meteora DLMM (observe-only) at processed commitment.

use shared_types::{
    BC_PROGRAM_BASE58, LETSBONK_PROGRAM_BASE58, METEORA_DLMM_PROGRAM_BASE58,
    MOONSHOT_PROGRAM_BASE58, PS_PROGRAM_BASE58, Pubkey, RAYDIUM_CPMM_PROGRAM_BASE58,
    RAYDIUM_V4_PROGRAM_BASE58,
};
use yellowstone_grpc_proto::geyser::{
    CommitmentLevel as GeyserCommitmentLevel, SubscribeRequest as GeyserSubscribeRequest,
    SubscribeRequestFilterTransactions as GeyserSubscribeRequestFilterTransactions,
};
use std::collections::HashMap;

pub fn build_request() -> GeyserSubscribeRequest {
    let mut transactions = HashMap::new();

    transactions.insert(
        "pumpfun_bc".to_string(),
        GeyserSubscribeRequestFilterTransactions {
            account_include: vec![BC_PROGRAM_BASE58.to_string()],
            account_exclude: vec![],
            account_required: vec![],
            vote: Some(false),
            failed: Some(false),
            signature: None,
        },
    );
    transactions.insert(
        "pumpswap_amm".to_string(),
        GeyserSubscribeRequestFilterTransactions {
            account_include: vec![PS_PROGRAM_BASE58.to_string()],
            account_exclude: vec![],
            account_required: vec![],
            vote: Some(false),
            failed: Some(false),
            signature: None,
        },
    );

    // ── MEV expansion : multi-launchpad + cross-DEX observation ──
    for (name, program) in [
        ("letsbonk", LETSBONK_PROGRAM_BASE58),
        ("moonshot", MOONSHOT_PROGRAM_BASE58),
        ("raydium_v4", RAYDIUM_V4_PROGRAM_BASE58),
        ("raydium_cpmm", RAYDIUM_CPMM_PROGRAM_BASE58),
        ("meteora_dlmm", METEORA_DLMM_PROGRAM_BASE58),
    ] {
        transactions.insert(
            name.to_string(),
            GeyserSubscribeRequestFilterTransactions {
                account_include: vec![program.to_string()],
                account_exclude: vec![],
                account_required: vec![],
                vote: Some(false),
                failed: Some(false),
                signature: None,
            },
        );
    }


    GeyserSubscribeRequest {
        commitment: Some(GeyserCommitmentLevel::Processed as i32),
        transactions,
        accounts: HashMap::new(),
        slots: HashMap::new(),
        blocks: HashMap::new(),
        blocks_meta: HashMap::new(),
        entry: HashMap::new(),
        transactions_status: Default::default(),
        accounts_data_slice: vec![],
        from_slot: None,
        ping: None,
    }
}
