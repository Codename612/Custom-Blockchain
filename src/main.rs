use blockchain::{transaction::Transaction, Blockchain};
use ed25519_dalek::SigningKey;
use rand::rngs::OsRng;
use std::time::Instant;

fn short(address: &[u8; 32]) -> String {
    hex::encode(&address[..4])
}

fn main() {
    let alice = SigningKey::generate(&mut OsRng);
    let bob = SigningKey::generate(&mut OsRng);
    let carol = SigningKey::generate(&mut OsRng);

    let a = alice.verifying_key().to_bytes();
    let b = bob.verifying_key().to_bytes();
    let c = carol.verifying_key().to_bytes();

    println!("Alice: {}  Bob: {}  Carol: {}\n", short(&a), short(&b), short(&c));

    let mut chain = Blockchain::new();
    println!("Difficulty: {} leading zero bits\n", chain.difficulty());

    // Block 1: Alice mines (earns the reward), no other transactions.
    // Block 2: Alice pays Bob 20, mined by Carol.
    // Block 3: Bob pays Alice 5, mined by Alice.
    let plan: Vec<([u8; 32], Vec<Transaction>)> = vec![
        (a, vec![]),
        (c, vec![Transaction::new_signed(&alice, b, 20, 0)]),
        (a, vec![Transaction::new_signed(&bob, a, 5, 0)]),
    ];

    for (i, (miner, txs)) in plan.into_iter().enumerate() {
        let height = i as u64 + 1;

        let start = Instant::now();
        let block = chain.mine_block(miner, height * 1000, txs);
        let elapsed = start.elapsed();

        println!(
            "Mined block {} by {} in {:?} ({} txs, nonce {})",
            height,
            short(&miner),
            elapsed,
            block.transactions.len(),
            block.header.nonce
        );

        chain.add_block(block).unwrap();
    }

    let path = std::path::Path::new("chain.json");
    chain.save(path).unwrap();

    let loaded = Blockchain::load(path, chain.difficulty()).unwrap();

    println!("\nSaved to {} and reloaded", path.display());
    println!("Blocks identical: {}", loaded.blocks() == chain.blocks());
    println!("Alice's balance after reload: {}", loaded.balance_of(&a));

    println!("\nBalances:");
    println!("  Alice: {}", chain.balance_of(&a));
    println!("  Bob:   {}", chain.balance_of(&b));
    println!("  Carol: {}", chain.balance_of(&c));

    println!("\nTotal blocks: {}", chain.len());
    println!("Blockchain valid: {}", chain.is_valid());
}