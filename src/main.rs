use blockchain::{transaction::Transaction, Blockchain};
use std::time::Instant;

fn main() {
    let alice = [1u8; 32];
    let bob = [2u8; 32];

    let mut blockchain = Blockchain::new();
    println!("Difficulty: {} leading zero bits\n", blockchain.difficulty());

    for height in 1..=3u64 {
        let txs = vec![Transaction::new(alice, bob, height * 10, height - 1)];

        let start = Instant::now();
        let block = blockchain.mine_block(height * 1000, txs);
        let elapsed = start.elapsed();

        println!(
            "Mined block {} in {:?} (nonce {})",
            height, elapsed, block.header.nonce
        );

        blockchain.add_block(block).unwrap();
    }

    println!("\nBlockchain:");

    for block in blockchain.blocks() {
        println!(
            "Block {} | Txs: {} | Nonce: {} | Hash: {}",
            block.header.height,
            block.transactions.len(),
            block.header.nonce,
            hex::encode(block.hash)
        );
    }

    println!("\nTotal blocks: {}", blockchain.len());
    println!("Blockchain valid: {}", blockchain.is_valid());
}