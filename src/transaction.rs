use crate::block::Hash;
use serde::{Deserialize, Serialize};
use  sha2::{Digest,Sha256};

pub type Address = [u8;32];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transaction{
    pub from: Address,
    pub to: Address,
    pub amount: u64,
    pub nonce: u64
}

impl Transaction {
    pub fn new(from:Address, to:Address, amount: u64, nonce: u64) -> Self{
        Self {from, to, amount, nonce}
    }

    pub fn hash(&self) -> Hash {
        let mut hasher = Sha256::new();

        hasher.update([0x00]);
        hasher.update(self.from);
        hasher.update(self.to);
        hasher.update(self.amount.to_le_bytes());
        hasher.update(self.nonce.to_le_bytes());

        hasher.finalize().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_deterministic() {
        let tx = Transaction::new([1; 32], [2; 32], 50, 0);
        assert_eq!(tx.hash(), tx.clone().hash());
    }

    #[test]
    fn every_field_affects_the_hash() {
        let base = Transaction::new([1; 32], [2; 32], 50, 0);

        let mut t = base.clone();
        t.from = [9; 32];
        assert_ne!(base.hash(), t.hash());

        let mut t = base.clone();
        t.to = [9; 32];
        assert_ne!(base.hash(), t.hash());

        let mut t = base.clone();
        t.amount += 1;
        assert_ne!(base.hash(), t.hash());

        let mut t = base.clone();
        t.nonce += 1;
        assert_ne!(base.hash(), t.hash());
    }
}
