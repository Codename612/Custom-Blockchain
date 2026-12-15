use blockchain::net::{start, NodeConfig, NodeHandle};
use blockchain::transaction::{Address, Transaction};
use ed25519_dalek::SigningKey;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

const DIFFICULTY: u32 = 8;

fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn addr(seed: u8) -> Address {
    key(seed).verifying_key().to_bytes()
}

async fn node() -> NodeHandle {
    start(NodeConfig::local(DIFFICULTY)).await.unwrap()
}

async fn node_dialing(other: &NodeHandle) -> NodeHandle {
    let mut config = NodeConfig::local(DIFFICULTY);
    config.peers = vec![other.local_addr()];
    start(config).await.unwrap()
}

async fn wait_for_height(node: &NodeHandle, min_height: u64) {
    for _ in 0..500 {
        if node.status().await.unwrap().height >= min_height {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting for height {min_height}");
}

async fn wait_for_peers(node: &NodeHandle, count: usize) {
    for _ in 0..500 {
        if node.status().await.unwrap().peer_count == count {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting for {count} peer(s)");
}

async fn wait_for_mempool(node: &NodeHandle, len: usize) {
    for _ in 0..500 {
        if node.status().await.unwrap().mempool_len == len {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting for mempool length {len}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mined_blocks_gossip_to_a_connected_peer() {
    let a = node().await;
    let b = node_dialing(&a).await;
    wait_for_peers(&a, 1).await;
    wait_for_peers(&b, 1).await;

    a.mine_block(addr(1)).await.unwrap();
    a.mine_block(addr(1)).await.unwrap();

    wait_for_height(&b, 2).await;

    assert_eq!(
        a.status().await.unwrap().tip_hash,
        b.status().await.unwrap().tip_hash
    );
    assert_eq!(b.balance_of(addr(1)).await.unwrap(), 100);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_joiner_downloads_the_whole_chain() {
    let a = node().await;
    for _ in 0..3 {
        a.mine_block(addr(1)).await.unwrap();
    }

    // b starts fresh, connects, sees a taller chain in a's hello, and asks for it.
    let b = node_dialing(&a).await;
    wait_for_height(&b, 3).await;

    assert_eq!(
        a.status().await.unwrap().tip_hash,
        b.status().await.unwrap().tip_hash
    );
    assert_eq!(b.balance_of(addr(1)).await.unwrap(), 150);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transaction_gossips_and_is_mined_by_a_peer() {
    let a = node().await;
    let b = node_dialing(&a).await;
    wait_for_peers(&a, 1).await;

    // Fund addr(1), and let b see the block.
    a.mine_block(addr(1)).await.unwrap();
    wait_for_height(&b, 1).await;

    // Submit at b; a should hear about it.
    let tx = Transaction::new_signed(&key(1), addr(2), 10, 0);
    b.submit_transaction(tx).await.unwrap();
    wait_for_mempool(&a, 1).await;

    // a mines it; both nodes confirm and clear their mempools.
    a.mine_block(addr(3)).await.unwrap();
    wait_for_height(&b, 2).await;
    wait_for_mempool(&b, 0).await;

    assert_eq!(a.status().await.unwrap().mempool_len, 0);
    assert_eq!(a.balance_of(addr(2)).await.unwrap(), 10);
    assert_eq!(b.balance_of(addr(2)).await.unwrap(), 10);
    assert_eq!(b.balance_of(addr(3)).await.unwrap(), 50);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn competing_forks_resolve_to_the_longest_chain() {
    let a = node().await;
    let b = node().await;

    // Two isolated nodes each build their own history.
    a.mine_block(addr(1)).await.unwrap(); // 1 block
    b.mine_block(addr(2)).await.unwrap();
    b.mine_block(addr(2)).await.unwrap(); // 2 blocks

    // Now they meet. a sees the taller chain and switches to it.
    a.connect(b.local_addr());
    wait_for_height(&a, 2).await;

    assert_eq!(
        a.status().await.unwrap().tip_hash,
        b.status().await.unwrap().tip_hash
    );
    assert_eq!(a.balance_of(addr(1)).await.unwrap(), 0); // a's block was abandoned
    assert_eq!(a.balance_of(addr(2)).await.unwrap(), 100);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_background_miner_produces_blocks_that_peers_follow() {
    let mut miner_config = NodeConfig::local(DIFFICULTY);
    miner_config.miner = Some(addr(1));
    miner_config.block_delay = Duration::from_millis(100);
    let a = start(miner_config).await.unwrap();

    let b = node_dialing(&a).await;

    wait_for_height(&b, 3).await;

    // Every block pays addr(1) the reward, so b's view of the balance matches its height.
    assert!(b.balance_of(addr(1)).await.unwrap() >= 150);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_peer_sending_garbage_is_disconnected() {
    let a = node().await;

    let mut raw = TcpStream::connect(a.local_addr()).await.unwrap();
    wait_for_peers(&a, 1).await;

    raw.write_all(b"this is not json\n").await.unwrap();

    wait_for_peers(&a, 0).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn next_nonce_counts_pending_transactions() {
    let a = node().await;
    a.mine_block(addr(1)).await.unwrap(); // fund addr(1)

    assert_eq!(a.next_nonce(addr(1)).await.unwrap(), 0);

    a.submit_transaction(Transaction::new_signed(&key(1), addr(2), 10, 0))
        .await
        .unwrap();
    assert_eq!(a.next_nonce(addr(1)).await.unwrap(), 1); // pending counts

    a.mine_block(addr(3)).await.unwrap();
    assert_eq!(a.next_nonce(addr(1)).await.unwrap(), 1); // now confirmed
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_saves_its_chain_and_a_restart_reloads_it() {
    let path = std::env::temp_dir().join(format!("node_chain_{}.json", std::process::id()));
    let _ = std::fs::remove_file(&path);

    let mut config = NodeConfig::local(DIFFICULTY);
    config.data_path = Some(path.clone());

    let first = start(config.clone()).await.unwrap();
    first.mine_block(addr(1)).await.unwrap();
    first.mine_block(addr(1)).await.unwrap();
    // Events are handled in order, so once this returns the chain has been saved.
    first.status().await.unwrap();

    let second = start(config).await.unwrap();

    assert_eq!(second.status().await.unwrap().height, 2);
    assert_eq!(second.balance_of(addr(1)).await.unwrap(), 100);

    let _ = std::fs::remove_file(&path);
}