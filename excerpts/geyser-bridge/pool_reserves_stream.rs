//! Continuous Geyser account subscription on pool token-accounts (TAs).
//!
//! Replaces tick-derived price tracking with on-chain reserves price.
//! For each subscribed mint, we watch its (pool_base_ta, pool_quote_ta) and
//! emit a `ReservesUpdate` on every slot where either side changes.
//!
//! Why : tick-derived prices miss intra-slot peaks and are corrupted by
//! dust trades. Reserves are sampled at every slot (~400ms) and reflect
//! the true AMM state — same source Gecko / Birdseye use internally.
//!
//! Design :
//!   - One persistent Yellowstone subscription (shared with the existing
//!     transaction filters via separate `SubscribeRequestFilterAccounts`).
//!   - Dynamic add/remove of mints via a commands channel.
//!   - SPL Token Account `amount` field parsed at offset 64..72.
//!   - Emits `ReservesUpdate` on every account update (with latest known
//!     opposite-side reserve filled in from cache).

use anyhow::{anyhow, Result};
use futures::{SinkExt, StreamExt};
use shared_types::Pubkey;
use std::{
    collections::HashMap,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::mpsc;
use tonic::transport::ClientTlsConfig;
use yellowstone_grpc_client::GeyserGrpcClient;
use yellowstone_grpc_proto::geyser::{
    subscribe_update::UpdateOneof, CommitmentLevel, SubscribeRequest,
    SubscribeRequestFilterAccounts,
};

/// SPL Token Account layout (165 bytes total):
///   offset 0   : mint     Pubkey (32)
///   offset 32  : owner    Pubkey (32)
///   offset 64  : amount   u64 LE (8)   ← what we read
///   offset 72  : delegate_option (4) + delegate (32)
///   offset 108 : state    u8
///   ...
const SPL_TOKEN_AMOUNT_OFFSET: usize = 64;
const SPL_TOKEN_ACCOUNT_MIN_SIZE: usize = 72;

fn b58(k: &Pubkey) -> String {
    bs58::encode(k).into_string()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn parse_token_amount(data: &[u8]) -> Option<u64> {
    if data.len() < SPL_TOKEN_ACCOUNT_MIN_SIZE {
        return None;
    }
    let mut buf = [0u8; 8];
    buf.copy_from_slice(&data[SPL_TOKEN_AMOUNT_OFFSET..SPL_TOKEN_AMOUNT_OFFSET + 8]);
    Some(u64::from_le_bytes(buf))
}

/// Emitted whenever a watched pool TA has been updated.
#[derive(Debug, Clone)]
pub struct ReservesUpdate {
    pub mint: Pubkey,
    pub pool: Pubkey,
    pub slot: u64,
    /// Base token (the SPL mint) amount in pool_base_ta, raw units (no decimals).
    pub base_reserves: u64,
    /// Quote (WSOL) lamports in pool_quote_ta.
    pub quote_reserves_lamports: u64,
    /// Raw ratio = quote_lamports / base_raw. Caller must apply decimals.
    /// For SOL (9 dec) / typical SPL (6 dec) : multiply by 10^-3 to get SOL/token.
    pub price_sol_per_token_raw: f64,
    pub ts_ms: i64,
}

/// Caller → reserves-stream command.
#[derive(Debug, Clone)]
pub enum ReservesCommand {
    /// Add a new (mint, pool, base_ta, quote_ta) to the subscription.
    Subscribe {
        mint: Pubkey,
        pool: Pubkey,
        pool_base_ta: Pubkey,
        pool_quote_ta: Pubkey,
    },
    /// Stop watching this mint's pool TAs.
    Unsubscribe { mint: Pubkey },
}

/// Per-mint state held by the stream task.
#[derive(Debug, Clone)]
struct MintState {
    pool: Pubkey,
    pool_base_ta: Pubkey,
    pool_quote_ta: Pubkey,
    last_base: Option<u64>,
    last_quote_lamports: Option<u64>,
}

/// Reverse map entry : which mint+side does this account_pubkey belong to ?
#[derive(Debug, Clone, Copy)]
enum TaSide {
    Base,
    Quote,
}

/// Run the reserves stream task.
///
/// The function never returns Ok — it loops forever, reconnecting on disconnect.
/// On fatal error (e.g., commands_rx closed), returns Err.
pub async fn run_reserves_stream(
    endpoint: String,
    x_token: Option<String>,
    mut commands_rx: mpsc::Receiver<ReservesCommand>,
    updates_tx: mpsc::Sender<ReservesUpdate>,
) -> Result<()> {
    log::info!("[reserves-stream] starting, endpoint={endpoint}");

    // Persistent state across reconnects
    let mut mints: HashMap<Pubkey, MintState> = HashMap::new();
    let mut ta_to_mint: HashMap<Pubkey, (Pubkey, TaSide)> = HashMap::new();

    loop {
        let res = stream_once(
            &endpoint,
            x_token.as_deref(),
            &mut commands_rx,
            &updates_tx,
            &mut mints,
            &mut ta_to_mint,
        )
        .await;
        if let Err(e) = res {
            log::warn!("[reserves-stream] stream errored : {e:#}. Reconnecting in 3s...");
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }
}

async fn stream_once(
    endpoint: &str,
    x_token: Option<&str>,
    commands_rx: &mut mpsc::Receiver<ReservesCommand>,
    updates_tx: &mpsc::Sender<ReservesUpdate>,
    mints: &mut HashMap<Pubkey, MintState>,
    ta_to_mint: &mut HashMap<Pubkey, (Pubkey, TaSide)>,
) -> Result<()> {
    let mut builder = GeyserGrpcClient::build_from_shared(endpoint.to_string())?;
    if let Some(token) = x_token {
        builder = builder.x_token(Some(token.to_string()))?;
    }
    if endpoint.starts_with("https://") {
        builder = builder.tls_config(ClientTlsConfig::new().with_native_roots())?;
    }
    let mut client = builder.connect().await?;
    let (mut sink, mut stream) = client.subscribe().await?;

    // Send the initial filter (may be empty if no mints subscribed yet).
    sink.send(build_request(ta_to_mint)).await?;
    log::info!(
        "[reserves-stream] connected, tracking {} mints ({} TAs)",
        mints.len(),
        ta_to_mint.len()
    );

    loop {
        tokio::select! {
            // ── handle subscribe/unsubscribe commands ──
            cmd = commands_rx.recv() => {
                let Some(cmd) = cmd else {
                    return Err(anyhow!("commands channel closed"));
                };
                match cmd {
                    ReservesCommand::Subscribe { mint, pool, pool_base_ta, pool_quote_ta } => {
                        if mints.contains_key(&mint) {
                            log::debug!("[reserves-stream] already tracking {}", b58(&mint));
                            continue;
                        }
                        log::info!(
                            "[reserves-stream] +SUB mint={} pool={} base_ta={} quote_ta={}",
                            &b58(&mint)[..8.min(b58(&mint).len())],
                            &b58(&pool)[..8.min(b58(&pool).len())],
                            &b58(&pool_base_ta)[..8.min(b58(&pool_base_ta).len())],
                            &b58(&pool_quote_ta)[..8.min(b58(&pool_quote_ta).len())],
                        );
                        ta_to_mint.insert(pool_base_ta, (mint, TaSide::Base));
                        ta_to_mint.insert(pool_quote_ta, (mint, TaSide::Quote));
                        mints.insert(mint, MintState {
                            pool, pool_base_ta, pool_quote_ta,
                            last_base: None, last_quote_lamports: None,
                        });
                        sink.send(build_request(ta_to_mint)).await?;
                    }
                    ReservesCommand::Unsubscribe { mint } => {
                        if let Some(state) = mints.remove(&mint) {
                            ta_to_mint.remove(&state.pool_base_ta);
                            ta_to_mint.remove(&state.pool_quote_ta);
                            log::info!("[reserves-stream] -UNSUB mint={}", &b58(&mint)[..8.min(b58(&mint).len())]);
                            sink.send(build_request(ta_to_mint)).await?;
                        }
                    }
                }
            }

            // ── handle Geyser stream message ──
            msg = stream.next() => {
                let msg = match msg {
                    Some(Ok(m)) => m,
                    Some(Err(e)) => return Err(anyhow!("geyser stream err : {e}")),
                    None => return Err(anyhow!("geyser stream ended")),
                };
                let Some(UpdateOneof::Account(acc_update)) = msg.update_oneof else {
                    continue;
                };
                let Some(info) = acc_update.account else { continue };
                let pubkey_bytes: [u8; 32] = match info.pubkey.as_slice().try_into() {
                    Ok(b) => b,
                    Err(_) => continue,
                };
                let Some(&(mint, side)) = ta_to_mint.get(&pubkey_bytes) else {
                    continue;
                };
                let Some(amount) = parse_token_amount(&info.data) else {
                    log::warn!("[reserves-stream] TA data too short ({}b) for {}",
                               info.data.len(), &b58(&pubkey_bytes)[..8]);
                    continue;
                };
                let Some(state) = mints.get_mut(&mint) else {
                    continue;
                };
                match side {
                    TaSide::Base => state.last_base = Some(amount),
                    TaSide::Quote => state.last_quote_lamports = Some(amount),
                }
                // Emit only when both sides are known
                let (Some(b), Some(q)) = (state.last_base, state.last_quote_lamports) else {
                    continue;
                };
                if b == 0 {
                    continue; // avoid div0 ; means pool empty or pre-init
                }
                let price = (q as f64) / (b as f64);
                let update = ReservesUpdate {
                    mint,
                    pool: state.pool,
                    slot: acc_update.slot,
                    base_reserves: b,
                    quote_reserves_lamports: q,
                    price_sol_per_token_raw: price,
                    ts_ms: now_ms(),
                };
                // Non-blocking send : drop oldest if receiver is slow
                if let Err(e) = updates_tx.try_send(update) {
                    log::debug!("[reserves-stream] updates_tx full or closed : {e}");
                }
            }
        }
    }
}

/// Build a `SubscribeRequest` whose accounts filter contains exactly the
/// current set of watched pool TAs.
fn build_request(ta_to_mint: &HashMap<Pubkey, (Pubkey, TaSide)>) -> SubscribeRequest {
    let mut accounts = HashMap::new();
    if !ta_to_mint.is_empty() {
        let addrs: Vec<String> = ta_to_mint.keys().map(b58).collect();
        accounts.insert(
            "pool_reserves".to_string(),
            SubscribeRequestFilterAccounts {
                account: addrs,
                owner: vec![],
                filters: vec![],
                nonempty_txn_signature: None,
            },
        );
    }
    SubscribeRequest {
        commitment: Some(CommitmentLevel::Processed as i32),
        accounts,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_token_amount_correctly() {
        let mut data = vec![0u8; 165];
        // Set amount = 1_234_567_890 at offset 64 (LE)
        let amount: u64 = 1_234_567_890;
        data[64..72].copy_from_slice(&amount.to_le_bytes());
        assert_eq!(parse_token_amount(&data), Some(1_234_567_890));
    }

    #[test]
    fn rejects_short_data() {
        let data = vec![0u8; 50];
        assert_eq!(parse_token_amount(&data), None);
    }

    #[test]
    fn build_request_empty_no_accounts() {
        let map = HashMap::new();
        let req = build_request(&map);
        assert!(req.accounts.is_empty());
    }

    #[test]
    fn build_request_with_tas() {
        let mut map: HashMap<Pubkey, (Pubkey, TaSide)> = HashMap::new();
        map.insert([1u8; 32], ([0u8; 32], TaSide::Base));
        map.insert([2u8; 32], ([0u8; 32], TaSide::Quote));
        let req = build_request(&map);
        let filter = req.accounts.get("pool_reserves").unwrap();
        assert_eq!(filter.account.len(), 2);
    }
}

