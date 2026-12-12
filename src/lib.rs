pub mod block;
pub mod transaction;
pub mod merkle;

use block::{Block, Hash};
use std::fmt::{self};
use crate::transaction::Transaction;

pub const DEFAULT_DIFFICULTY: u32 = 16;

#[derive(Debug, PartialEq, Eq)]
pub enum BlockError {
    InvalidHash,
    InvalidMerkleRoot,
    InvalidDifficulty,
    InvalidProofOfWork,
    InvalidHeight,
    InvalidPreviousHash,
    InvalidTimestamp,
    InvalidGenesis,
}

impl fmt::Display for BlockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHash => write!(f, "Invalid block hash"),
            Self::InvalidMerkleRoot => write!(f, "Merkle root does not match transactions"),
            Self::InvalidDifficulty => write!(f, "Block difficulty does not match chain"),
            Self::InvalidProofOfWork => write!(f, "Block hash does not meet its difficulty"),
            Self::InvalidHeight => write!(f, "Invalid block height"),
            Self::InvalidPreviousHash => write!(f, "Previous hash mismatch"),
            Self::InvalidTimestamp => write!(f, "Invalid block timestamp"),
            Self::InvalidGenesis => write!(f, "Invalid genesis block"),
        }
    }
}

impl std::error::Error for BlockError {}

pub struct Blockchain {
    blocks: Vec<Block>, // private: only way in is add_block
    difficulty: u32,
}

impl Blockchain {
    pub fn new() -> Self {
        Self::with_difficulty(DEFAULT_DIFFICULTY)
    }

    pub fn with_difficulty(difficulty: u32) -> Self{
        Self{
            blocks: vec![Block::genesis()],
            difficulty,
        }
    }

    pub fn difficulty(&self) -> u32{
        self.difficulty
    }

    pub fn latest_block(&self) -> &Block {
        self.blocks.last().expect("Genesis block must exist")
    }

    pub fn latest_hash(&self) -> Hash {
        self.latest_block().hash
    }

    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    pub fn mine_block(&self, timestamp: u64, transactions: Vec<Transaction>) -> Block{
        let tip = self.latest_block();

        let mut block = Block::new(tip.header.height + 1, timestamp, tip.hash, transactions, self.difficulty);
        block.mine();

        block
    }

    fn validate_next(previous: &Block, current: &Block, difficulty: u32) -> Result<(), BlockError> {
        if !current.verify_hash() {
            return Err(BlockError::InvalidHash);
        }
        if !current.verify_merkle_root() {
            return Err(BlockError::InvalidMerkleRoot);
        }
        if current.header.difficulty != difficulty {
            return Err(BlockError::InvalidDifficulty);
        }
        if !current.meets_difficulty() {
            return Err(BlockError::InvalidProofOfWork);
        }
        if previous.header.height.checked_add(1) != Some(current.header.height) {
            return Err(BlockError::InvalidHeight);
        }
        if current.header.previous_hash != previous.hash {
            return Err(BlockError::InvalidPreviousHash);
        }
        if current.header.timestamp <= previous.header.timestamp {
            return Err(BlockError::InvalidTimestamp);
        }

        Ok(())
    }

    pub fn validate_chain(blocks: &[Block], difficulty: u32) -> Result<(), BlockError> {
        let first = blocks.first().ok_or(BlockError::InvalidGenesis)?;

        if *first != Block::genesis() {
            return Err(BlockError::InvalidGenesis);
        }

        for pair in blocks.windows(2) {
            Self::validate_next(&pair[0], &pair[1], difficulty)?;
        }

        Ok(())
    }

    pub fn add_block(&mut self, block: Block) -> Result<(), BlockError> {
        Self::validate_next(self.latest_block(), &block, self.difficulty)?;
        self.blocks.push(block);
        Ok(())
    }

    pub fn is_valid(&self) -> bool {
        Self::validate_chain(&self.blocks, self.difficulty).is_ok()
    }
}

impl Default for Blockchain {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_DIFFICULTY: u32 = 8;

    fn test_chain() -> Blockchain {
        Blockchain::with_difficulty(TEST_DIFFICULTY)
    }

    /// Builds a properly mined block with arbitrary fields, so tests can break
    /// exactly one rule at a time.
    fn mined(height: u64, timestamp: u64, previous_hash: Hash, txs: Vec<Transaction>) -> Block {
        let mut block = Block::new(height, timestamp, previous_hash, txs, TEST_DIFFICULTY);
        block.mine();
        block
    }

    #[test]
    fn genesis_block_is_valid() {
        let chain = test_chain();

        assert_eq!(chain.len(), 1);
        assert_eq!(chain.blocks()[0], Block::genesis());
        assert!(chain.is_valid());
    }

    #[test]
    fn accepts_valid_blocks() {
        let mut chain = test_chain();
        let block = chain.mine_block(1000, vec![]);

        assert!(chain.add_block(block).is_ok());
        assert!(chain.is_valid());
    }

    #[test]
    fn accepts_block_with_transactions() {
        let mut chain = test_chain();
        let txs = vec![
            Transaction::new([1; 32], [2; 32], 10, 0),
            Transaction::new([2; 32], [3; 32], 5, 0),
        ];
        let block = chain.mine_block(1000, txs);

        assert!(chain.add_block(block).is_ok());
        assert!(chain.is_valid());
    }

    #[test]
    fn rejects_wrong_previous_hash() {
        let mut chain = test_chain();
        let block = mined(1, 1000, [99u8; 32], vec![]);

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidPreviousHash));
    }

    #[test]
    fn rejects_invalid_height() {
        let mut chain = test_chain();
        let block = mined(2, 1000, chain.latest_hash(), vec![]);

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidHeight));
    }

    #[test]
    fn rejects_non_increasing_timestamp() {
        let mut chain = test_chain();
        let block = mined(1, 0, chain.latest_hash(), vec![]);

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidTimestamp));
    }

    #[test]
    fn rejects_tampered_hash_on_add() {
        let mut chain = test_chain();
        let mut block = chain.mine_block(1000, vec![]);
        block.header.nonce += 1; // hash no longer matches header

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidHash));
    }

    #[test]
    fn rejects_insufficient_proof_of_work() {
        let mut chain = test_chain();
        let mut block = Block::new(1, 1000, chain.latest_hash(), vec![], TEST_DIFFICULTY);

        // Self-consistent hash, but deliberately NOT meeting the difficulty.
        while block.meets_difficulty() {
            block.header.nonce += 1;
            block.hash = block.header.calculate_hash();
        }

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidProofOfWork));
    }

    #[test]
    fn rejects_wrong_declared_difficulty() {
        let mut chain = test_chain();

        // Properly mined, but at difficulty 0 instead of the chain's difficulty.
        let mut block = Block::new(1, 1000, chain.latest_hash(), vec![], 0);
        block.mine();

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidDifficulty));
    }

    #[test]
    fn rejects_block_whose_transactions_dont_match_merkle_root() {
        let mut chain = test_chain();
        let mut block = chain.mine_block(1000, vec![]);

        // Smuggle in a transaction without updating the header.
        block.transactions.push(Transaction::new([1; 32], [2; 32], 999, 0));

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidMerkleRoot));
    }

    #[test]
    fn validate_chain_reports_tampering() {
        let mut chain = test_chain();
        let block = chain.mine_block(1000, vec![]);
        chain.add_block(block).unwrap();

        chain.blocks[1].header.nonce += 1;

        assert_eq!(
            Blockchain::validate_chain(chain.blocks(), chain.difficulty()),
            Err(BlockError::InvalidHash)
        );
        assert!(!chain.is_valid());
    }

    #[test]
    fn detects_tampered_transaction_in_existing_chain() {
        let mut chain = test_chain();
        let txs = vec![Transaction::new([1; 32], [2; 32], 10, 0)];
        let block = chain.mine_block(1000, txs);
        chain.add_block(block).unwrap();

        chain.blocks[1].transactions[0].amount = 1_000_000;

        assert_eq!(
            Blockchain::validate_chain(chain.blocks(), chain.difficulty()),
            Err(BlockError::InvalidMerkleRoot)
        );
    }

    #[test]
    fn re_mining_a_tampered_block_still_breaks_the_next_link() {
        let mut chain = test_chain();
        for height in 1..=2u64 {
            let block = chain.mine_block(height * 1000, vec![]);
            chain.add_block(block).unwrap();
        }

        // Attacker edits block 1 and redoes the proof of work, so block 1
        // is fully valid on its own...
        chain.blocks[1].header.timestamp = 500;
        chain.blocks[1].mine();

        // ...but block 2 still points at block 1's old hash.
        assert_eq!(
            Blockchain::validate_chain(chain.blocks(), chain.difficulty()),
            Err(BlockError::InvalidPreviousHash)
        );
    }

    #[test]
    fn rejects_bad_genesis() {
        let bad_genesis = Block::new(0, 5, [0u8; 32], vec![], 0);

        assert_eq!(
            Blockchain::validate_chain(&[bad_genesis], TEST_DIFFICULTY),
            Err(BlockError::InvalidGenesis)
        );
    }

    #[test]
    fn rejects_empty_chain() {
        assert_eq!(
            Blockchain::validate_chain(&[], TEST_DIFFICULTY),
            Err(BlockError::InvalidGenesis)
        );
    }
}