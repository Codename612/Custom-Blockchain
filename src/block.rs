use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub type Hash = [u8; 32];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockHeader {
    pub version: u32,
    pub height: u64,
    pub timestamp: u64,
    pub previous_hash: Hash,
    pub merkle_root: Hash,
    pub nonce: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub header: BlockHeader,
    pub hash: Hash,
}

impl BlockHeader {
    pub fn calculate_hash(&self) -> Hash {
        let mut hasher = Sha256::new();

        hasher.update(self.version.to_le_bytes());
        hasher.update(self.height.to_le_bytes());
        hasher.update(self.timestamp.to_le_bytes());
        hasher.update(self.previous_hash);
        hasher.update(self.merkle_root);
        hasher.update(self.nonce.to_le_bytes());

        hasher.finalize().into()
    }
}

impl Block {
    pub fn new(height: u64, timestamp: u64, previous_hash: Hash) -> Self {
        let header = BlockHeader {
            version: 1,
            height,
            timestamp,
            previous_hash,
            merkle_root: [0u8; 32],
            nonce: 0,
        };

        let hash = header.calculate_hash();

        Self { header, hash }
    }

    pub fn verify_hash(&self) -> bool {
        self.hash == self.header.calculate_hash()
    }
}
