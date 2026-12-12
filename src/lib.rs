pub mod block;

use block::{Block, Hash};
use std::fmt;

#[derive(Debug, PartialEq, Eq)]
pub enum BlockError {
    InvalidHash,
    InvalidHeight,
    InvalidPreviousHash,
    InvalidTimestamp,
    InvalidGenesis,
}

impl fmt::Display for BlockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHash => write!(f, "Invalid block hash"),
            Self::InvalidHeight => write!(f, "Invalid block height"),
            Self::InvalidPreviousHash => write!(f, "Previous hash mismatch"),
            Self::InvalidTimestamp => write!(f, "Invalid block timestamp"),
            Self::InvalidGenesis => write!(f, "Invalid genesis block"),
        }
    }
}

impl std::error::Error for BlockError {}

pub struct Blockchain {
    pub blocks: Vec<Block>,
}

impl Blockchain {
    pub fn new() -> Self {
        let genesis = Block::new(0, 0, [0u8; 32]);

        Self {
            blocks: vec![genesis],
        }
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

    fn validate_next(previous: &Block, current: &Block) -> Result<(), BlockError> {
        if !current.verify_hash() {
            return Err(BlockError::InvalidHash);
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

    pub fn add_block(&mut self, block: Block) -> Result<(), BlockError> {
        let previous = self.latest_block();

        Self::validate_next(previous, &block)?;

        self.blocks.push(block);

        Ok(())
    }

    pub fn is_valid(&self) -> bool {
        if self.blocks.is_empty() {
            return false;
        }

        let expected_genesis = Block::new(0, 0, [0u8; 32]);

        if self.blocks[0] != expected_genesis {
            return false;
        }

        for i in 1..self.blocks.len() {
            if Self::validate_next(&self.blocks[i - 1], &self.blocks[i]).is_err() {
                return false;
            }
        }

        true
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
    use crate::block::Block;

    #[test]
    fn accepts_valid_blocks() {
        let mut chain = Blockchain::new();

        let block = Block::new(1, 1000, chain.latest_hash());

        assert!(chain.add_block(block).is_ok());
        assert!(chain.is_valid());
    }

    #[test]
    fn rejects_wrong_previous_hash() {
        let mut chain = Blockchain::new();

        let block = Block::new(1, 1000, [99u8; 32]);

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidPreviousHash));
    }

    #[test]
    fn rejects_invalid_height() {
        let mut chain = Blockchain::new();

        let block = Block::new(2, 1000, chain.latest_hash());

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidHeight));
    }

    #[test]
    fn rejects_non_increasing_timestamp() {
        let mut chain = Blockchain::new();

        let block = Block::new(1, 0, chain.latest_hash());

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidTimestamp));
    }

    #[test]
    fn detects_block_tampering() {
        let mut chain = Blockchain::new();

        let block = Block::new(1, 1000, chain.latest_hash());

        chain.add_block(block).unwrap();

        // Simulate internal corruption.
        chain.blocks[1].header.nonce += 1;

        assert!(!chain.is_valid());
    }

    #[test]
    fn genesis_block_is_valid() {
        let chain = Blockchain::new();

        assert_eq!(chain.len(), 1);
        assert!(chain.is_valid());
    }
}
