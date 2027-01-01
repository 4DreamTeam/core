//! The serialized JSON, including field order, is part of the persisted format.
use crate::Result;
use serde::Serialize;
use sha2::{Digest, Sha256};
pub(crate) fn digest(data: &impl Serialize) -> Result<String> {
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(data)?)))
}
