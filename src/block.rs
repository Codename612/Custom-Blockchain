use crate::merkle::merkle_root;
use crate::transaction::Transaction;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};

pub type Hash = [u8; 32];

const CANCEL_CHECK_INTERVAL: u64 = 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockHeader {
    pub version: u32,
    pub height: u64,
    pub timestamp: u64,
    pub previous_hash: Hash,
    pub merkle_root: Hash,
    pub difficulty: u32,
    pub nonce: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub header: BlockHeader,
    pub transactions: Vec<Transaction>,
    pub hash: Hash,
}

pub fn leading_zero_bits(hash: &Hash) -> u32{
    let mut bits = 0;
     for &byte in hash{
        if byte == 0{
            bits+=8;
        } else{
            bits += byte.leading_zeros();
            break ;
        }
     }
     bits
}

impl BlockHeader {
    pub fn calculate_hash(&self) -> Hash {
        let mut hasher = Sha256::new();

        hasher.update(self.version.to_le_bytes());
        hasher.update(self.height.to_le_bytes());
        hasher.update(self.timestamp.to_le_bytes());
        hasher.update(self.previous_hash);
        hasher.update(self.merkle_root);
        hasher.update(self.difficulty.to_le_bytes());
        hasher.update(self.nonce.to_le_bytes());

        hasher.finalize().into()
    }
}

impl Block {
    pub fn new(height: u64, timestamp: u64, previous_hash: Hash, transactions: Vec<Transaction>, difficulty: u32) -> Self {
        let header = BlockHeader {
            version: 1,
            height,
            timestamp,
            previous_hash,
            merkle_root: Self::compute_merkle_root(&transactions),
            difficulty,
            nonce: 0,
        };

        let hash = header.calculate_hash();

        Self { header, transactions, hash }
    }

    pub fn genesis() -> Self {
        Self::new(0, 0, [0u8; 32], Vec::new(), 0)
    }

    pub fn compute_merkle_root(transactions: &[Transaction]) -> Hash {
        let leaves: Vec<Hash> = transactions.iter().map(Transaction::hash).collect();
        merkle_root(&leaves)
    }

    pub fn mine_cancellable(&mut self, cancel: &AtomicBool) -> bool {
        loop {
            if self.header.nonce % CANCEL_CHECK_INTERVAL == 0 && cancel.load(Ordering::Relaxed) {
                return false;
            }

            let hash = self.header.calculate_hash();

            if leading_zero_bits(&hash) >= self.header.difficulty {
                self.hash = hash;
                return true;
            }

            self.header.nonce += 1;
        }
    }

    pub fn mine(&mut self) {
        let never = AtomicBool::new(false);
        self.mine_cancellable(&never);
    }

    pub fn meets_difficulty(&self) ->bool{
        leading_zero_bits(&self.hash) >= self.header.difficulty
    }


    pub fn verify_hash(&self) -> bool {
        self.hash == self.header.calculate_hash()
    }

    pub fn verify_merkle_root(&self) -> bool{
        self.header.merkle_root == Self::compute_merkle_root(&self.transactions)
    }

    pub fn verify_signatures(&self) -> bool{
        self.transactions.iter().all(|tx| tx.is_coinbase() || tx.verify_signature())
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_leading_zero_bits() {
        assert_eq!(leading_zero_bits(&[0u8; 32]), 256);
        assert_eq!(leading_zero_bits(&[0xFF; 32]), 0);

        let mut h = [0xFFu8; 32];
        h[0] = 0x00;
        h[1] = 0x10; // 0001_0000 -> 3 leading zeros
        assert_eq!(leading_zero_bits(&h), 8 + 3);
    }

    #[test]
    fn mining_produces_a_valid_hash() {
        let mut block = Block::new(1, 1000, [0u8; 32], vec![], 12);
        block.mine();

        assert!(block.verify_hash());
        assert!(block.meets_difficulty());
        assert!(leading_zero_bits(&block.hash) >= 12);
    }

    #[test]
    fn genesis_needs_no_mining() {
        let genesis = Block::genesis();

        assert!(genesis.verify_hash());
        assert!(genesis.meets_difficulty());
    }

    #[test]
    fn cancelled_mining_gives_up() {
        let cancel = AtomicBool::new(true);
        // 255 bits is effectively impossible, so only cancellation can end this.
        let mut block = Block::new(1, 1000, [0u8; 32], vec![], 255);

        assert!(!block.mine_cancellable(&cancel));
    }

    #[test]
    fn uncancelled_mining_succeeds() {
        let cancel = AtomicBool::new(false);
        let mut block = Block::new(1, 1000, [0u8; 32], vec![], 8);

        assert!(block.mine_cancellable(&cancel));
        assert!(block.verify_hash());
        assert!(block.meets_difficulty());
    }

    #[test]
    fn mining_can_be_cancelled_from_another_thread() {
        use std::time::Duration;

        let cancel = AtomicBool::new(false);
        let mut block = Block::new(1, 1000, [0u8; 32], vec![], 255);

        let finished = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(50));
                cancel.store(true, Ordering::Relaxed);
            });

            block.mine_cancellable(&cancel)
        });

        assert!(!finished);
    }
}
