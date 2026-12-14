use blockchain::{mempool::Mempool, transaction::Transaction, Blockchain};
use ed25519_dalek::SigningKey;
use rand::rngs::OsRng;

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
    let mut mempool = Mempool::new();

    chain.mine_pending(&mut mempool, a, 1000).unwrap();
    println!("Block 1 mined by Alice. Alice has {} coins.", chain.balance_of(&a));

    let too_much = Transaction::new_signed(&alice, b, 1_000, 0);
    match mempool.add(too_much, &chain) {
        Ok(()) => println!("Unexpectedly accepted the overspend!"),
        Err(e) => println!("Rejected overspend: {e}"),
    }

    mempool.add(Transaction::new_signed(&alice, b, 20, 0), &chain).unwrap();
    println!("Mempool: {} pending transaction(s)", mempool.len());

    chain.mine_pending(&mut mempool, c, 2000).unwrap();
    println!("Block 2 mined by Carol. Mempool now has {}.", mempool.len());

    mempool.add(Transaction::new_signed(&bob, a, 5, 0), &chain).unwrap();
    chain.mine_pending(&mut mempool, a, 3000).unwrap();
    println!("Block 3 mined by Alice.");

    println!("\nBalances:");
    println!("  Alice: {}", chain.balance_of(&a));
    println!("  Bob:   {}", chain.balance_of(&b));
    println!("  Carol: {}", chain.balance_of(&c));

    println!("\nTotal blocks: {}", chain.len());
    println!("Blockchain valid: {}", chain.is_valid());

    let path = std::path::Path::new("chain.json");
    chain.save(path).unwrap();

    let loaded = Blockchain::load(path, chain.difficulty()).unwrap();

    println!("\nSaved to {} and reloaded", path.display());
    println!("Blocks identical: {}", loaded.blocks() == chain.blocks());
    println!("Alice's balance after reload: {}", loaded.balance_of(&a));
}