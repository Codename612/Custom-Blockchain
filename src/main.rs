use blockchain::{Blockchain, block::Block};

fn main() {
    let mut blockchain = Blockchain::new();

    println!("Blockchain Initialized.");

    for height in 1..=3{
        let previous_hash = blockchain.latest_hash();

        let block = Block::new(height, height*1000, previous_hash);

        blockchain.add_block(block).unwrap()
    }

    println!("\nBlockchain:");

    for block in &blockchain.blocks{
        println!("Block {} | Hash {}", block.header.height, hex::encode(block.hash))
    };

    println!("\nBlockchain valid: {}", blockchain.is_valid());
}
