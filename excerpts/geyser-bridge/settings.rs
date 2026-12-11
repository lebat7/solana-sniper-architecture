//! Settings : env-driven config for geyser-bridge.

use anyhow::Context;
use shared_types::Pubkey;
use std::env;

#[derive(Clone, Debug)]
pub struct Settings {
    pub grpc_endpoint: String,
    pub x_token: Option<String>,
}

impl Settings {
    pub fn from_env() -> anyhow::Result<Self> {
        let grpc_endpoint = env::var("GRPC_ENDPOINT").context("GRPC_ENDPOINT is missing")?;
        let x_token = env::var("X_TOKEN").ok().filter(|s| !s.is_empty());
        Ok(Self { grpc_endpoint, x_token })
    }
}
