use crate::transaction::Transaction;
use crate::Blockchain;
use std::fmt;

#[derive(Debug, PartialEq, Eq)]
pub enum MempoolError {
    Coinbase,
    InvalidSignature,
    InvalidNonce,
    InsufficientBalance,
}

impl fmt::Display for MempoolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Coinbase => write!(f, "Coinbase transactions can't be submitted"),
            Self::InvalidSignature => write!(f, "Invalid or missing signature"),
            Self::InvalidNonce => write!(f, "Nonce is not the sender's next expected nonce"),
            Self::InsufficientBalance => write!(f, "Sender can't afford this on top of pending transactions"),
        }
    }
}

impl std::error::Error for MempoolError {}

#[derive(Debug, Default)]
pub struct Mempool {
    txs: Vec<Transaction>,
}

impl Mempool {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.txs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.txs.is_empty()
    }

    pub fn transactions(&self) -> &[Transaction] {
        &self.txs
    }

    pub fn add(&mut self, tx: Transaction, chain: &Blockchain) -> Result<(), MempoolError> {
        if tx.is_coinbase() {
            return Err(MempoolError::Coinbase);
        }
        if !tx.verify_signature() {
            return Err(MempoolError::InvalidSignature);
        }

        let (pending_count, pending_spend) = self.txs.iter().filter(|t| t.from == tx.from)
        .fold((0u64, 0u64), |(count, spend), t| {
                (count + 1, spend.saturating_add(t.amount))
            });

        if tx.nonce != chain.nonce_of(&tx.from) + pending_count {
            return Err(MempoolError::InvalidNonce);
        }

        let available = chain.balance_of(&tx.from).saturating_sub(pending_spend);
        if tx.amount > available {
            return Err(MempoolError::InsufficientBalance);
        }

        self.txs.push(tx);
        Ok(())
    }

    pub fn pending(&self, max: usize) -> Vec<Transaction> {
        self.txs.iter().take(max).cloned().collect()
    }

    pub fn take_all(&mut self) -> Vec<Transaction> {
        std::mem::take(&mut self.txs)
    }

    pub fn prune(&mut self, chain: &Blockchain) {
        let old = std::mem::take(&mut self.txs);

        for tx in old {
            let _ = self.add(tx, chain);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::BLOCK_REWARD;
    use crate::transaction::Address;
    use ed25519_dalek::SigningKey;

    const TEST_DIFFICULTY: u32 = 8;

    fn key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    fn addr(seed: u8) -> Address {
        key(seed).verifying_key().to_bytes()
    }

    /// A chain where addr(1) has already earned one block reward (50).
    fn funded_chain() -> Blockchain {
        let mut chain = Blockchain::with_difficulty(TEST_DIFFICULTY);
        let block = chain.mine_block(addr(1), 1000, vec![]);
        chain.add_block(block).unwrap();
        chain
    }

    #[test]
    fn accepts_valid_transaction() {
        let chain = funded_chain();
        let mut pool = Mempool::new();

        let tx = Transaction::new_signed(&key(1), addr(2), 10, 0);

        assert!(pool.add(tx, &chain).is_ok());
        assert_eq!(pool.len(), 1);
    }

    #[test]
    fn rejects_coinbase() {
        let chain = funded_chain();
        let mut pool = Mempool::new();

        let tx = Transaction::coinbase(addr(1), BLOCK_REWARD, 2);

        assert_eq!(pool.add(tx, &chain), Err(MempoolError::Coinbase));
    }

    #[test]
    fn rejects_unsigned_transaction() {
        let chain = funded_chain();
        let mut pool = Mempool::new();

        let tx = Transaction::new(addr(1), addr(2), 10, 0);

        assert_eq!(pool.add(tx, &chain), Err(MempoolError::InvalidSignature));
    }

    #[test]
    fn rejects_wrong_nonce() {
        let chain = funded_chain();
        let mut pool = Mempool::new();

        let tx = Transaction::new_signed(&key(1), addr(2), 10, 1); // should be 0

        assert_eq!(pool.add(tx, &chain), Err(MempoolError::InvalidNonce));
    }

    #[test]
    fn accepts_sequential_nonces_and_rejects_duplicates() {
        let chain = funded_chain();
        let mut pool = Mempool::new();

        let first = Transaction::new_signed(&key(1), addr(2), 10, 0);
        let second = Transaction::new_signed(&key(1), addr(2), 10, 1);

        assert!(pool.add(first.clone(), &chain).is_ok());
        assert!(pool.add(second, &chain).is_ok());

        // Submitting the first one again: its nonce is already taken.
        assert_eq!(pool.add(first, &chain), Err(MempoolError::InvalidNonce));
        assert_eq!(pool.len(), 2);
    }

    #[test]
    fn rejects_overspend() {
        let chain = funded_chain();
        let mut pool = Mempool::new();

        let tx = Transaction::new_signed(&key(1), addr(2), BLOCK_REWARD + 1, 0);

        assert_eq!(pool.add(tx, &chain), Err(MempoolError::InsufficientBalance));
    }

    #[test]
    fn rejects_double_spend_across_pending_transactions() {
        let chain = funded_chain();
        let mut pool = Mempool::new();

        // 30 + 30 > 50, even though each is affordable on its own.
        let first = Transaction::new_signed(&key(1), addr(2), 30, 0);
        let second = Transaction::new_signed(&key(1), addr(3), 30, 1);

        assert!(pool.add(first, &chain).is_ok());
        assert_eq!(pool.add(second, &chain), Err(MempoolError::InsufficientBalance));
    }

    #[test]
    fn mine_pending_includes_transactions_and_clears_the_pool() {
        let mut chain = funded_chain();
        let mut pool = Mempool::new();

        pool.add(Transaction::new_signed(&key(1), addr(2), 10, 0), &chain).unwrap();
        pool.add(Transaction::new_signed(&key(1), addr(2), 15, 1), &chain).unwrap();

        chain.mine_pending(&mut pool, addr(3), 2000).unwrap();

        assert!(pool.is_empty());
        assert_eq!(chain.len(), 3);
        assert_eq!(chain.balance_of(&addr(2)), 25);
        assert_eq!(chain.balance_of(&addr(1)), BLOCK_REWARD - 25);
        assert_eq!(chain.balance_of(&addr(3)), BLOCK_REWARD);
        assert!(chain.is_valid());
    }

    #[test]
    fn mine_pending_with_empty_pool_mines_a_reward_only_block() {
        let mut chain = funded_chain();
        let mut pool = Mempool::new();

        chain.mine_pending(&mut pool, addr(3), 2000).unwrap();

        assert_eq!(chain.len(), 3);
        assert_eq!(chain.blocks()[2].transactions.len(), 1); // just the coinbase
    }

    #[test]
    fn prune_drops_transactions_mined_elsewhere() {
        let mut chain = funded_chain();
        let mut pool = Mempool::new();

        let tx = Transaction::new_signed(&key(1), addr(2), 10, 0);
        pool.add(tx.clone(), &chain).unwrap();

        // The same transaction gets mined by someone else's block.
        let block = chain.mine_block(addr(3), 2000, vec![tx]);
        chain.add_block(block).unwrap();

        pool.prune(&chain);

        assert!(pool.is_empty());
    }

    #[test]
    fn prune_keeps_transactions_that_are_still_valid() {
        let mut chain = funded_chain();
        let mut pool = Mempool::new();

        pool.add(Transaction::new_signed(&key(1), addr(2), 10, 0), &chain).unwrap();

        // An unrelated block arrives.
        let block = chain.mine_block(addr(3), 2000, vec![]);
        chain.add_block(block).unwrap();

        pool.prune(&chain);

        assert_eq!(pool.len(), 1);
    }
}