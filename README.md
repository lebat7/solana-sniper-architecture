# solana-sniper-architecture

Architecture and recovered source excerpts of **sniper-rs**, a low-latency Solana
trading bot written in Rust (16 crates, ~16k lines), built in 2026 to snipe
PumpSwap pools the moment a pump.fun token graduates.

> **Status: archived, read-only.** The full workspace was lost (server purge + machine
> reset). The files in `excerpts/` were recovered from development session logs and
> are published as reference code: they **do not compile on their own** (sibling
> crates such as `shared-types`, `solana-tx` and the `ata`/`constants` modules are
> missing). The part of the project that survived in full — the Kamino liquidation
> engine — lives in its own, tested repo:
> **[kamino-liquidator](https://github.com/lebat7/kamino-liquidator)**.

## Why it was built, and why it was stopped

The goal was to be first into a new PumpSwap pool, right after a pump.fun token
graduates. The bot reached a working live pipeline (detect → build → sign → send
over Jito + TPU), but measurement killed the strategy:

- we landed **around rank 22**, not rank 1, on contested graduations;
- the AMM fee (**0.25 % per side**) plus rug risk ate more than the edge.

Conclusion: pump.fun sniping was not worth pursuing. The same speed stack was
pointed at a market where speed *is* the edge — **Kamino lending liquidations** —
which became [kamino-liquidator](https://github.com/lebat7/kamino-liquidator).

## Architecture

```mermaid
flowchart LR
    SS[ShredStream gRPC<br/>raw shreds] --> SB[shredstream-bridge<br/>parse migrate IX]
    GY[Yellowstone gRPC<br/>Geyser] --> GB[geyser-bridge<br/>tx + account streams]
    SB -- ShredMigration --> APP
    GB -- Migration / AMM events --> APP
    GB -- ReservesUpdate --> APP
    APP[sniper-app<br/>main loop, per-mint state,<br/>TP / SL / trail] --> CORE[sniper-core<br/>features + XGBoost scorer]
    APP --> FLOW[pumpswap-flow<br/>build_and_send_buy / sell]
    FLOW --> TX[pumpswap-tx<br/>instruction builders]
    FLOW --> RPC[solana-rpc]
    FLOW --> JITO[jito-client]
    FLOW --> TPU[tpu-client<br/>leader fan-out + warm pool]
```

| Crate | Role | Lines |
|---|---|---|
| `sniper-app` | Main binary: wires every stream into one mpsc channel, keeps per-mint state, triggers buys and exits (TP / SL / trailing / max-hold) | 3 397 |
| `sniper-core` | Feature computation, native XGBoost inference, paper book, wallet router | 2 944 |
| `pumpswap-flow` | Orchestrator: fetch → build → sign → send on 3 channels | 1 379 |
| `daemon-rs` / `daemon-client` / `ipc-rb` | Side daemon + ring-buffer IPC | 1 903 |
| `geyser-bridge` | Yellowstone gRPC subscriptions (transactions + pool token accounts) | 1 132 |
| `pumpswap-tx` | PumpSwap `buy_exact_in` / `sell` instruction builders, PDAs, pool layout | 885 |
| `kamino-decode` / `kamino-shadow` | Kamino liquidation engine → [kamino-liquidator](https://github.com/lebat7/kamino-liquidator) | 1 513 |
| `solana-tx` / `solana-rpc` | Hand-rolled transaction + JSON-RPC layer (no `solana-sdk`) | 1 173 |
| `tpu-client` / `jito-client` | Direct-to-leader QUIC send + Jito bundles | 680 |
| `shredstream-bridge` | Parses raw shreds to see graduations before Geyser does | 322 |
| `shared-types` | Common types | 175 |

## Design choices worth reading

- **Two detection paths, one dedup.** A graduation is seen by ShredStream (raw
  shreds, before confirmation) *and* by Geyser. Both race into the same channel;
  an atomic insert into the live book guarantees exactly one buy.
- **Shred parsing without `solana-ledger`.** `solana-stream-sdk` pulls in
  `rocksdb-sys` (needs clang headers). Instead, Rust bindings are generated straight
  from the `.proto` files with `tonic-prost-build`, entries are decoded with the
  lighter `solana-entry`, and the migrate instruction accounts are parsed by hand
  → [`excerpts/shredstream-bridge/lib.rs`](excerpts/shredstream-bridge/lib.rs).
- **One network round-trip on the hot path.** Token accounts are derived
  optimistically (assume Token-2022), then pool, mint, both vaults and the latest
  blockhash are fetched in a single parallel wave; a second wave only happens if the
  assumption is wrong.
- **Prices from reserves, not ticks.** Exits are driven by a live Geyser
  subscription on the pool's two token accounts (SPL `amount` at offset 64..72),
  sampled every slot, instead of trade prints that miss intra-slot peaks and get
  polluted by dust trades → [`excerpts/geyser-bridge/pool_reserves_stream.rs`](excerpts/geyser-bridge/pool_reserves_stream.rs).
- **No `solana-sdk`.** Instructions, PDAs and account metas are built from raw
  bytes to keep the dependency graph and compile times small
  → [`excerpts/pumpswap-tx/`](excerpts/pumpswap-tx/).
- **Secrets from the environment only** (`GRPC_ENDPOINT`, `X_TOKEN`,
  `SHREDS_X_TOKEN`).

## What is in `excerpts/`

| File | Content |
|---|---|
| `geyser-bridge/pool_reserves_stream.rs` | Dynamic account subscription on pool vaults, add/remove mints at runtime |
| `geyser-bridge/subscription.rs`, `settings.rs` | Yellowstone subscribe request + env config |
| `shredstream-bridge/lib.rs` | ShredStream client and migrate-instruction parser |
| `pumpswap-tx/buy.rs`, `sell.rs` | PumpSwap instruction builders (23+ accounts in program order) |
| `pumpswap-tx/pda.rs`, `pool_keys.rs` | PDA derivation and pool account layout, with unit tests |

## License

MIT
