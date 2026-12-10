pub mod block;

use block::{Block, Hash};

pub struct Blockchain {
    pub blocks: Vec<Block>,
}

impl Blockchain {
    pub fn new() -> Self {
        let genesis = Block::new(
            0,
            0,
            [0u8; 32],
        );

        Self { blocks: vec![genesis], }
    }

    pub fn latest_block(&self)->&Block {
        self.blocks.last().unwrap()
    }

    pub fn add_block(&mut self, block:Block) -> Result<(), String> {
        let previous = self.latest_block();

        if !block.verify_hash() {
            return Err("Invalid block hash".to_string());
        }

        if block.header.height != previous.header.height + 1{
            return Err("Invalid block height".to_string());
        }

        if block.header.previous_hash != previous.hash {
            return  Err("Previous hash mismatch".to_string());
        }

        self.blocks.push(block);

        Ok(())
    }

    pub fn is_valid(&self) -> bool{
        if self.blocks.is_empty() {
            return  false;
        }

        let genesis = &self.blocks[0];

        if genesis.header.height != 0 || genesis.header.previous_hash != [0u8; 32] || !genesis.verify_hash(){
            return  false;
        }

        for i in 1..self.blocks.len(){
            let current = &self.blocks[i];
            let previous = &self.blocks[i-1];

            if !current.verify_hash(){
                return  false;
            }

            if current.header.previous_hash != previous.hash{
                return false;
            }

            if current.header.height != previous.header.height +1 {
                return  false;
            }
        }

        true
    }

    pub fn latest_hash(&self) -> Hash{
        self.latest_block().hash
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::Block;

    #[test]
    fn blockchain_accepts_valid_blocks() {
        let mut chain = Blockchain::new();

        let block = Block::new(
            1,
            1000,
            chain.latest_hash(),
        );

        assert!(chain.add_block(block).is_ok());
        assert!(chain.is_valid());
    }

    #[test]
    fn blockchain_rejects_invalid_hash() {
        let mut chain = Blockchain::new();

        let mut block = Block::new(
            1,
            1000,
            chain.latest_hash(),
        );

        // Simulate someone modifying the block.
        block.header.nonce += 1;

        assert!(chain.add_block(block).is_err());
    }

    #[test]
    fn blockchain_rejects_wrong_previous_hash() {
        let mut chain = Blockchain::new();

        let block = Block::new(
            1,
            1000,
            [99u8; 32],
        );

        assert!(chain.add_block(block).is_err());
    }
}
