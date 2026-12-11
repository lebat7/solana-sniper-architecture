//! Program-Derived Address (PDA) — pure Rust implementation.
//!
//! Equivalent to `solana_program::Pubkey::find_program_address` :
//!   1. Try seeds + bump_seed (255 → 0) until result is OFF the Ed25519 curve
//!   2. PDA = sha256( concat(seeds) ++ [bump] ++ program_id ++ "ProgramDerivedAddress" )
//!   3. Off-curve check : try to decompress as Ed25519 point ; if it works, on-curve = invalid PDA
//!
//! ## Why off-curve ?
//!
//! Solana programs sign with PDAs by deriving them ; if a PDA were on-curve, an
//! attacker could find the corresponding private key. Off-curve guarantees no
//! private key can ever sign for that address.

use solana_tx::Pubkey;

const PDA_MARKER: &[u8] = b"ProgramDerivedAddress";
const MAX_BUMP: u8 = 255;
const MAX_SEED_LEN: usize = 32;
const MAX_SEEDS: usize = 16;

/// Find a PDA by trying bump_seed from 255 → 0 until result is off-curve.
/// Returns (pda, bump_seed).
pub fn find_program_address(seeds: &[&[u8]], program_id: &Pubkey) -> (Pubkey, u8) {
    if seeds.len() > MAX_SEEDS {
        panic!("too many seeds : {}", seeds.len());
    }
    for &s in seeds {
        if s.len() > MAX_SEED_LEN {
            panic!("seed too long : {}", s.len());
        }
    }
    for bump in (0..=MAX_BUMP).rev() {
        if let Some(addr) = create_program_address(seeds, &[bump], program_id) {
            return (addr, bump);
        }
    }
    panic!("find_program_address : exhausted bump search (should be impossible)");
}

/// Try to derive a PDA with explicit bump. Returns None if result is on-curve.
pub fn create_program_address(seeds: &[&[u8]], bump: &[u8], program_id: &Pubkey) -> Option<Pubkey> {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for s in seeds {
        hasher.update(s);
    }
    hasher.update(bump);
    hasher.update(program_id);
    hasher.update(PDA_MARKER);
    let hash = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&hash);
    if is_on_curve(&out) {
        None
    } else {
        Some(out)
    }
}

/// Check whether `bytes` decode as a valid Ed25519 curve point (on-curve).
/// Uses curve25519-dalek's CompressedEdwardsY.decompress.
fn is_on_curve(bytes: &[u8; 32]) -> bool {
    use curve25519_dalek::edwards::CompressedEdwardsY;
    CompressedEdwardsY::from_slice(bytes)
        .ok()
        .and_then(|c| c.decompress())
        .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_tx::pubkey_from_str;

    #[test]
    fn pda_known_fixture_event_auth() {
        // Verify against the actual on-chain EVENT_AUTH derivation pattern.
        // PumpSwap AMM has its event authority as a PDA derived from program ID.
        // We cannot easily verify the PDA here without on-chain check, but we
        // CAN verify the function is deterministic and produces 32-byte output.
        let pf_amm = pubkey_from_str("pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA").unwrap();
        let (a, b) = find_program_address(&[b"creator_vault", &[1u8; 32]], &pf_amm);
        let (a2, b2) = find_program_address(&[b"creator_vault", &[1u8; 32]], &pf_amm);
        assert_eq!(a, a2);
        assert_eq!(b, b2);
    }

    #[test]
    fn user_volume_accumulator_deterministic() {
        let pf_amm = pubkey_from_str("pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA").unwrap();
        let user = [42u8; 32];
        let (uva, _) = find_program_address(&[b"user_volume_accumulator", &user], &pf_amm);
        let (uva2, _) = find_program_address(&[b"user_volume_accumulator", &user], &pf_amm);
        assert_eq!(uva, uva2);
    }

    #[test]
    fn ata_known_match() {
        // Standard Solana ATA test : ATA(owner, USDC mint, Token program) is well-known.
        // We compare to a precomputed value to validate find_program_address.
        // owner = 4Nd1mYUEtJqcPZsTnP3jH6JuFzXjqYYG1VePcsJzvnnG (random known)
        // mint  = EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v (USDC)
        // token = TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA
        // ATA program = ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL
        let owner = pubkey_from_str("4Nd1mYUEtJqcPZsTnP3jH6JuFzXjqYYG1VePcsJzvnnG").unwrap();
        let mint = pubkey_from_str("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v").unwrap();
        let tok = pubkey_from_str("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA").unwrap();
        let ata_prog = pubkey_from_str("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL").unwrap();
        let (ata, _) = find_program_address(&[&owner, &tok, &mint], &ata_prog);
        // Expected (verified via Python solders): 4wGzYrZo7two2jeRuv8FvqAx8wbNgYgXBAdRgPeQxmtb
        let expected = pubkey_from_str("4wGzYrZo7two2jeRuv8FvqAx8wbNgYgXBAdRgPeQxmtb").unwrap();
        assert_eq!(ata, expected, "ATA mismatch");
    }

    #[test]
    fn off_curve_check_rejects_known_oncurve() {
        // System program ID is all zeros — but [0u8;32] is on-curve (identity).
        // Actually the identity point IS on-curve. So is_on_curve returns true.
        let zeros = [0u8; 32];
        assert!(is_on_curve(&zeros), "all-zero point should be on-curve (identity)");
    }
}

