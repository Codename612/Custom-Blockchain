use crate::block::Hash;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use  sha2::{Digest,Sha256};

pub type Address = [u8;32];

pub const COINBASE_ADDRESS: Address = [0u8; 32];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transaction{
    pub from: Address,
    pub to: Address,
    pub amount: u64,
    pub nonce: u64,
    pub signature: Option<Signature>,
}

impl Transaction {
    pub fn new(from:Address, to:Address, amount: u64, nonce: u64) -> Self{
        Self {from, to, amount, nonce, signature: None}
    }

    pub fn new_signed(key: &SigningKey, to:Address, amount: u64, nonce: u64) -> Self{
        let from = key.verifying_key().to_bytes();
        let mut tx = Self::new(from, to, amount, nonce);
        tx.sign(key);
        tx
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

    pub fn sign(&mut self, key: &SigningKey){
        self.signature = Some(key.sign(&self.hash()));
    }

    pub fn verify_signature(&self) -> bool{
        let Some(signature) = &self.signature else {
            return false;
        };
        let Ok(public_key) = VerifyingKey::from_bytes(&self.from) else {
            return false;
        };

        public_key.verify_strict(&self.hash(), signature).is_ok()
    }

    pub fn coinbase(to: Address, amount: u64, height: u64) -> Self {
        Self {from: COINBASE_ADDRESS,to,amount,nonce: height,signature: None,}
    }

    pub fn is_coinbase(&self) -> bool {
        self.from == COINBASE_ADDRESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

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

    #[test]
    fn signature_does_not_change_the_hash() {
        let k = key(1);
        let unsigned = Transaction::new(k.verifying_key().to_bytes(), [2; 32], 10, 0);
        let mut signed = unsigned.clone();
        signed.sign(&k);

        assert_eq!(unsigned.hash(), signed.hash());
    }

    #[test]
    fn valid_signature_verifies() {
        let tx = Transaction::new_signed(&key(1), [2; 32], 10, 0);
        assert!(tx.verify_signature());
    }

    #[test]
    fn unsigned_transaction_fails() {
        let tx = Transaction::new([1; 32], [2; 32], 10, 0);
        assert!(!tx.verify_signature());
    }

    #[test]
    fn tampering_after_signing_fails() {
        let mut tx = Transaction::new_signed(&key(1), [2; 32], 10, 0);
        tx.amount = 1_000_000;
        assert!(!tx.verify_signature());

        let mut tx = Transaction::new_signed(&key(1), [2; 32], 10, 0);
        tx.to = [9; 32];
        assert!(!tx.verify_signature());
    }

    #[test]
    fn signature_from_the_wrong_key_fails() {
        // Claims to be from key(1), but is signed by key(2).
        let mut tx = Transaction::new(key(1).verifying_key().to_bytes(), [3; 32], 10, 0);
        tx.sign(&key(2));

        assert!(!tx.verify_signature());
    }
}