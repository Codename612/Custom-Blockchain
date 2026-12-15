use crate::block::{Block, Hash};
use crate::error::{BlockError, ReplaceError};
use crate::mempool::Mempool;
use crate::state::{self, State};
use crate::transaction::{Address, Transaction};
use serde::{Deserialize, Serialize};
use std::error::Error;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use std::sync::atomic::AtomicBool;

pub const DEFAULT_DIFFICULTY: u32 = 16;
pub const MAX_BLOCK_TRANSACTIONS: usize = 100;
pub const MAX_FUTURE_DRIFT_SECS: u64 = 2 * 60 * 60;


pub fn current_time() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[derive(Serialize, Deserialize)]
struct ChainFile{
    blocks: Vec<Block>,
}

pub struct Blockchain {
    blocks: Vec<Block>, // private: only way in is add_block
    difficulty: u32,
    state: State,
}

impl Blockchain {
    pub fn new() -> Self {
        Self::with_difficulty(DEFAULT_DIFFICULTY)
    }

    pub fn with_difficulty(difficulty: u32) -> Self{
        Self{
            blocks: vec![Block::genesis()],
            difficulty,
            state: State::default(),
        }
    }

    pub fn difficulty(&self) -> u32{
        self.difficulty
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

    pub fn balance_of(&self, address: &Address) -> u64 {
        self.state.balance_of(address)
    }

    pub fn nonce_of(&self, address: &Address) -> u64 {
        self.state.nonce_of(address)
    }

    pub fn block_template(&self,miner: Address,timestamp: u64,transactions: Vec<Transaction>,) -> Block {
        let tip = self.latest_block();
        let height = tip.header.height + 1;

        let mut all_txs = Vec::with_capacity(transactions.len() + 1);
        all_txs.push(Transaction::coinbase(miner, state::BLOCK_REWARD, height));
        all_txs.extend(transactions);

        Block::new(height, timestamp, tip.hash, all_txs, self.difficulty)
    }

    pub fn mine_block(&self,miner: Address,timestamp: u64,transactions: Vec<Transaction>,) -> Block {
        let mut block = self.block_template(miner, timestamp, transactions);
        block.mine();
        block
    }

    pub fn next_timestamp(&self) -> u64 {
        current_time().max(self.latest_block().header.timestamp.saturating_add(1))
    }

    pub fn mine_pending(&mut self,mempool: &mut Mempool,miner: Address,timestamp: u64,) -> Result<(), BlockError> {
        let txs = mempool.pending(MAX_BLOCK_TRANSACTIONS);
        let block = self.mine_block(miner, timestamp, txs);

        self.add_block(block)?;
        mempool.prune(self);

        Ok(())
    }    

    fn validate_next(previous: &Block, current: &Block, difficulty: u32, now: u64) -> Result<(), BlockError> {
        if !current.verify_hash() {
            return Err(BlockError::InvalidHash);
        }
        if !current.verify_merkle_root() {
            return Err(BlockError::InvalidMerkleRoot);
        }
        if !current.verify_signatures() {
            return Err(BlockError::InvalidSignature);
        }
        if current.header.difficulty != difficulty {
            return Err(BlockError::InvalidDifficulty);
        }
        if !current.meets_difficulty() {
            return Err(BlockError::InvalidProofOfWork);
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
        if current.header.timestamp <= previous.header.timestamp {
            return Err(BlockError::InvalidTimestamp);
        }
        if current.header.timestamp > now.saturating_add(MAX_FUTURE_DRIFT_SECS) {
            return Err(BlockError::TimestampTooFarInFuture);
        }        

        Ok(())
    }

    fn replay(blocks: &[Block], difficulty: u32, now: u64) -> Result<State, BlockError> {
        let first = blocks.first().ok_or(BlockError::InvalidGenesis)?;

        if *first != Block::genesis() {
            return Err(BlockError::InvalidGenesis);
        }

        let mut state = State::default();

        for pair in blocks.windows(2) {
            Self::validate_next(&pair[0], &pair[1], difficulty, now)?;
            state.apply_block(&pair[1])?;
        }

        Ok(state)
    }

    fn repay(blocks: &[Block], difficulty: u32,)-> Result<State, BlockError>{
        let first = blocks.first().ok_or(BlockError::InvalidGenesis)?;

        if *first != Block::genesis() {
            return Err(BlockError::InvalidGenesis);
        }

        let mut state = State::default();

        for pair in blocks.windows(2) {
            Self::validate_next(&pair[0], &pair[1], difficulty, current_time())?;
            state.apply_block(&pair[1])?;
        }

        Ok(state)
    }

    pub fn validate_chain(blocks: &[Block], difficulty: u32) -> Result<(), BlockError> {
        Self::replay(blocks, difficulty, current_time()).map(|_| ())
    }

    pub fn add_block(&mut self, block: Block) -> Result<(), BlockError> {
        self.add_block_at(block, current_time())
    }

    pub fn add_block_at(&mut self, block: Block, now: u64) -> Result<(), BlockError> {
        Self::validate_next(self.latest_block(), &block, self.difficulty, now)?;

        let mut next_state = self.state.clone();
        next_state.apply_block(&block)?;

        self.blocks.push(block);
        self.state = next_state;

        Ok(())
    }

    pub fn replace_chain(&mut self, new_blocks: Vec<Block>) -> Result<Vec<Block>, ReplaceError> {
        if new_blocks.len() <= self.blocks.len() {
            return Err(ReplaceError::NotLonger);
        }

        let new_state =
            Self::replay(&new_blocks, self.difficulty, current_time()).map_err(ReplaceError::Invalid)?;

        // Blocks up to the fork point are shared; everything after is abandoned
        let common = self
            .blocks
            .iter()
            .zip(new_blocks.iter())
            .take_while(|(ours, theirs)| ours.hash == theirs.hash)
            .count();

        let abandoned = self.blocks[common..].to_vec();

        self.blocks = new_blocks;
        self.state = new_state;

        Ok(abandoned)
    }

    pub fn is_valid(&self) -> bool {
        Self::validate_chain(&self.blocks, self.difficulty).is_ok()
    }

    pub fn save(&self, path: &Path) -> Result<(), Box<dyn Error>>{
        let file = ChainFile {blocks:self.blocks.clone()};
        let json = serde_json::to_string_pretty(&file)?;

        let tmp=path.with_extension("tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, path)?;

        Ok(())
    }

    pub fn load(path: &Path, difficulty: u32) -> Result<Self, Box<dyn Error>> {
        let json = fs::read_to_string(path)?;
        let file: ChainFile = serde_json::from_str(&json)?;

        let state = Self::replay(&file.blocks, difficulty, current_time())?;

        Ok(Self {
            blocks: file.blocks,
            difficulty,
            state,
        })
    }

    pub fn load_or_new(path: &Path, difficulty: u32) -> Result<Self, Box<dyn Error>> {
        if path.exists() {
            Self::load(path, difficulty)
        } else {
            Ok(Self::with_difficulty(difficulty))
        }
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
    use ed25519_dalek::{Signer, SigningKey};
    use state::BLOCK_REWARD;

    const TEST_DIFFICULTY: u32 = 8;

    fn test_chain() -> Blockchain {
        Blockchain::with_difficulty(TEST_DIFFICULTY)
    }

    fn key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    fn addr(seed: u8) -> Address {
        key(seed).verifying_key().to_bytes()
    }

    /// Builds a raw, properly mined block with arbitrary contents, so tests can
    /// break exactly one rule at a time (no automatic coinbase).
    fn mined(height: u64, timestamp: u64, previous_hash: Hash, txs: Vec<Transaction>) -> Block {
        let mut block = Block::new(height, timestamp, previous_hash, txs, TEST_DIFFICULTY);
        block.mine();
        block
    }

    /// Mines a block (with coinbase to `miner_seed`) and tries to add it.
    fn add(
        chain: &mut Blockchain,
        miner_seed: u8,
        timestamp: u64,
        txs: Vec<Transaction>,
    ) -> Result<(), BlockError> {
        let block = chain.mine_block(addr(miner_seed), timestamp, txs);
        chain.add_block(block)
    }

    // ---------- structure and proof of work ----------

    #[test]
    fn genesis_block_is_valid() {
        let chain = test_chain();

        assert_eq!(chain.len(), 1);
        assert_eq!(chain.blocks()[0], Block::genesis());
        assert!(chain.is_valid());
    }

    #[test]
    fn accepts_valid_blocks() {
        let mut chain = test_chain();

        assert!(add(&mut chain, 1, 1000, vec![]).is_ok());
        assert!(chain.is_valid());
    }

    #[test]
    fn rejects_wrong_previous_hash() {
        let mut chain = test_chain();
        let block = mined(1, 1000, [99u8; 32], vec![]);

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidPreviousHash));
    }

    #[test]
    fn rejects_invalid_height() {
        let mut chain = test_chain();
        let block = mined(2, 1000, chain.latest_hash(), vec![]);

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidHeight));
    }

    #[test]
    fn rejects_non_increasing_timestamp() {
        let mut chain = test_chain();
        let block = mined(1, 0, chain.latest_hash(), vec![]);

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidTimestamp));
    }

    #[test]
    fn rejects_tampered_hash_on_add() {
        let mut chain = test_chain();
        let mut block = chain.mine_block(addr(1), 1000, vec![]);
        block.header.nonce += 1; // hash no longer matches header

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidHash));
    }

    #[test]
    fn rejects_insufficient_proof_of_work() {
        let mut chain = test_chain();
        let mut block = Block::new(1, 1000, chain.latest_hash(), vec![], TEST_DIFFICULTY);

        // Self-consistent hash, but deliberately NOT meeting the difficulty.
        while block.meets_difficulty() {
            block.header.nonce += 1;
            block.hash = block.header.calculate_hash();
        }

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidProofOfWork));
    }

    #[test]
    fn rejects_wrong_declared_difficulty() {
        let mut chain = test_chain();

        // Properly mined, but at difficulty 0 instead of the chain's difficulty.
        let mut block = Block::new(1, 1000, chain.latest_hash(), vec![], 0);
        block.mine();

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidDifficulty));
    }

    #[test]
    fn rejects_bad_genesis() {
        let bad_genesis = Block::new(0, 5, [0u8; 32], vec![], 0);

        assert_eq!(
            Blockchain::validate_chain(&[bad_genesis], TEST_DIFFICULTY),
            Err(BlockError::InvalidGenesis)
        );
    }

    #[test]
    fn rejects_empty_chain() {
        assert_eq!(
            Blockchain::validate_chain(&[], TEST_DIFFICULTY),
            Err(BlockError::InvalidGenesis)
        );
    }

    // ---------- tampering ----------

    #[test]
    fn rejects_block_whose_transactions_dont_match_merkle_root() {
        let mut chain = test_chain();
        let mut block = chain.mine_block(addr(1), 1000, vec![]);

        // Smuggle in a transaction without updating the header.
        block.transactions.push(Transaction::new(addr(1), addr(2), 999, 0));

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidMerkleRoot));
    }

    #[test]
    fn validate_chain_reports_tampering() {
        let mut chain = test_chain();
        add(&mut chain, 1, 1000, vec![]).unwrap();

        chain.blocks[1].header.nonce += 1;

        assert_eq!(
            Blockchain::validate_chain(chain.blocks(), chain.difficulty()),
            Err(BlockError::InvalidHash)
        );
        assert!(!chain.is_valid());
    }

    #[test]
    fn detects_tampered_transaction_in_existing_chain() {
        let mut chain = test_chain();
        add(&mut chain, 1, 1000, vec![]).unwrap();

        // Inflate the reward after the fact.
        chain.blocks[1].transactions[0].amount = 1_000_000;

        assert_eq!(
            Blockchain::validate_chain(chain.blocks(), chain.difficulty()),
            Err(BlockError::InvalidMerkleRoot)
        );
    }

    #[test]
    fn re_mining_a_tampered_block_still_breaks_the_next_link() {
        let mut chain = test_chain();
        add(&mut chain, 1, 1000, vec![]).unwrap();
        add(&mut chain, 1, 2000, vec![]).unwrap();

        // Attacker edits block 1 and redoes the proof of work, so block 1
        // is fully valid on its own...
        chain.blocks[1].header.timestamp = 500;
        chain.blocks[1].mine();

        // ...but block 2 still points at block 1's old hash.
        assert_eq!(
            Blockchain::validate_chain(chain.blocks(), chain.difficulty()),
            Err(BlockError::InvalidPreviousHash)
        );
    }

    // ---------- signatures ----------

    #[test]
    fn rejects_unsigned_transaction() {
        let mut chain = test_chain();
        let txs = vec![Transaction::new(addr(1), addr(2), 10, 0)]; // never signed

        assert_eq!(add(&mut chain, 1, 1000, txs), Err(BlockError::InvalidSignature));
    }

    #[test]
    fn rejects_transaction_signed_by_wrong_key() {
        let mut chain = test_chain();

        // Claims to be from key(1) but is signed by key(2).
        let mut tx = Transaction::new(addr(1), addr(3), 10, 0);
        tx.signature = Some(key(2).sign(&tx.hash()));

        assert_eq!(add(&mut chain, 1, 1000, vec![tx]), Err(BlockError::InvalidSignature));
    }

    #[test]
    fn rejects_forged_transaction_even_with_fixed_merkle_root_and_pow() {
        let mut chain = test_chain();
        let mut tx = Transaction::new_signed(&key(1), addr(2), 10, 0);

        // Amount changed after signing; Merkle root and PoW are redone by
        // mine_block, so everything EXCEPT the signature is consistent.
        tx.amount = 1_000_000;

        assert_eq!(add(&mut chain, 1, 1000, vec![tx]), Err(BlockError::InvalidSignature));
    }

    // ---------- balances, nonces, coinbase ----------

    #[test]
    fn mining_pays_the_reward() {
        let mut chain = test_chain();
        add(&mut chain, 1, 1000, vec![]).unwrap();
        add(&mut chain, 1, 2000, vec![]).unwrap();

        assert_eq!(chain.balance_of(&addr(1)), 2 * BLOCK_REWARD);
        assert_eq!(chain.balance_of(&addr(2)), 0);
    }

    #[test]
    fn spending_updates_balances_and_nonces() {
        let mut chain = test_chain();
        add(&mut chain, 1, 1000, vec![]).unwrap(); // alice earns 50

        let tx = Transaction::new_signed(&key(1), addr(2), 20, 0);
        add(&mut chain, 3, 2000, vec![tx]).unwrap(); // carol mines it

        assert_eq!(chain.balance_of(&addr(1)), BLOCK_REWARD - 20);
        assert_eq!(chain.balance_of(&addr(2)), 20);
        assert_eq!(chain.balance_of(&addr(3)), BLOCK_REWARD);
        assert_eq!(chain.nonce_of(&addr(1)), 1);
        assert!(chain.is_valid());
    }

    #[test]
    fn rejects_overspend() {
        let mut chain = test_chain();
        add(&mut chain, 1, 1000, vec![]).unwrap();

        let tx = Transaction::new_signed(&key(1), addr(2), BLOCK_REWARD + 1, 0);

        assert_eq!(add(&mut chain, 3, 2000, vec![tx]), Err(BlockError::InsufficientBalance));
    }

    #[test]
    fn rejects_replayed_transaction() {
        let mut chain = test_chain();
        add(&mut chain, 1, 1000, vec![]).unwrap();

        let tx = Transaction::new_signed(&key(1), addr(2), 10, 0);
        add(&mut chain, 3, 2000, vec![tx.clone()]).unwrap();

        // Same signed transaction submitted again in a later block.
        assert_eq!(add(&mut chain, 3, 3000, vec![tx]), Err(BlockError::InvalidNonce));
    }

    #[test]
    fn rejects_future_nonce() {
        let mut chain = test_chain();
        add(&mut chain, 1, 1000, vec![]).unwrap();

        let tx = Transaction::new_signed(&key(1), addr(2), 10, 5); // should be 0

        assert_eq!(add(&mut chain, 3, 2000, vec![tx]), Err(BlockError::InvalidNonce));
    }

    #[test]
    fn same_sender_can_send_twice_in_one_block_with_sequential_nonces() {
        let mut chain = test_chain();
        add(&mut chain, 1, 1000, vec![]).unwrap();

        let txs = vec![
            Transaction::new_signed(&key(1), addr(2), 10, 0),
            Transaction::new_signed(&key(1), addr(2), 10, 1),
        ];

        assert!(add(&mut chain, 3, 2000, txs).is_ok());
        assert_eq!(chain.balance_of(&addr(2)), 20);
        assert_eq!(chain.nonce_of(&addr(1)), 2);
    }

    #[test]
    fn rejects_block_without_coinbase() {
        let mut chain = test_chain();
        let block = mined(1, 1000, chain.latest_hash(), vec![]);

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidCoinbase));
    }

    #[test]
    fn rejects_wrong_reward_amount() {
        let mut chain = test_chain();
        let coinbase = Transaction::coinbase(addr(1), BLOCK_REWARD + 1, 1);
        let block = mined(1, 1000, chain.latest_hash(), vec![coinbase]);

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidCoinbase));
    }

    #[test]
    fn rejects_second_coinbase() {
        let mut chain = test_chain();
        let txs = vec![
            Transaction::coinbase(addr(1), BLOCK_REWARD, 1),
            Transaction::coinbase(addr(1), BLOCK_REWARD, 1),
        ];
        let block = mined(1, 1000, chain.latest_hash(), txs);

        assert_eq!(chain.add_block(block), Err(BlockError::InvalidCoinbase));
    }

    #[test]
    fn rejected_block_leaves_state_unchanged() {
        let mut chain = test_chain();
        add(&mut chain, 1, 1000, vec![]).unwrap();

        // Valid transfer followed by an overspend in the same block.
        let txs = vec![
            Transaction::new_signed(&key(1), addr(2), 10, 0),
            Transaction::new_signed(&key(1), addr(2), 1_000, 1),
        ];

        assert_eq!(add(&mut chain, 3, 2000, txs), Err(BlockError::InsufficientBalance));

        assert_eq!(chain.len(), 2);
        assert_eq!(chain.balance_of(&addr(1)), BLOCK_REWARD);
        assert_eq!(chain.balance_of(&addr(2)), 0);
        assert_eq!(chain.nonce_of(&addr(1)), 0);
    }

    #[test]
    fn validate_chain_replays_state_and_catches_overspend() {
        let mut chain = test_chain();
        add(&mut chain, 1, 1000, vec![]).unwrap();

        // Sneak an overspending block in around add_block's checks.
        let tx = Transaction::new_signed(&key(1), addr(2), 1_000, 0);
        let bad = chain.mine_block(addr(3), 2000, vec![tx]);
        chain.blocks.push(bad);

        assert_eq!(
            Blockchain::validate_chain(chain.blocks(), chain.difficulty()),
            Err(BlockError::InsufficientBalance)
        );
        assert!(!chain.is_valid());
    }

    fn temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("blockchain_test_{}_{}.json", std::process::id(), name))
}

    #[test]
    fn save_and_load_round_trip() {
        let path = temp_path("round_trip");

        let mut chain = test_chain();
        add(&mut chain, 1, 1000, vec![]).unwrap();
        let tx = Transaction::new_signed(&key(1), addr(2), 20, 0);
        add(&mut chain, 3, 2000, vec![tx]).unwrap();

        chain.save(&path).unwrap();
        let loaded = Blockchain::load(&path, TEST_DIFFICULTY).unwrap();

        assert_eq!(loaded.blocks(), chain.blocks());
        assert_eq!(loaded.balance_of(&addr(1)), chain.balance_of(&addr(1)));
        assert_eq!(loaded.balance_of(&addr(2)), 20);
        assert_eq!(loaded.nonce_of(&addr(1)), 1);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn load_rejects_a_tampered_file() {
        let path = temp_path("tampered");

        let mut chain = test_chain();
        add(&mut chain, 1, 1000, vec![]).unwrap();

        // Inflate the reward, then save the doctored chain.
        chain.blocks[1].transactions[0].amount = 1_000_000;
        chain.save(&path).unwrap();

        assert!(Blockchain::load(&path, TEST_DIFFICULTY).is_err());

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn load_rejects_a_chain_below_the_required_difficulty() {
        let path = temp_path("difficulty");

        let mut chain = test_chain(); // mined at difficulty 8
        add(&mut chain, 1, 1000, vec![]).unwrap();
        chain.save(&path).unwrap();

        // Loader requires 9 bits; the stored blocks only claim 8.
        assert!(Blockchain::load(&path, TEST_DIFFICULTY + 1).is_err());

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn load_or_new_starts_fresh_when_no_file_exists() {
        let path = temp_path("missing");
        let _ = fs::remove_file(&path);

        let chain = Blockchain::load_or_new(&path, TEST_DIFFICULTY).unwrap();

        assert_eq!(chain.len(), 1);
        assert!(chain.is_valid());
    }
    #[test]
    fn accepts_a_timestamp_exactly_at_the_drift_limit() {
        let mut chain = test_chain();
        let now = 10_000;
        let block = chain.mine_block(addr(1), now + MAX_FUTURE_DRIFT_SECS, vec![]);

        assert!(chain.add_block_at(block, now).is_ok());
    }

    #[test]
    fn rejects_a_timestamp_beyond_the_drift_limit() {
        let mut chain = test_chain();
        let now = 10_000;
        let block = chain.mine_block(addr(1), now + MAX_FUTURE_DRIFT_SECS + 1, vec![]);

        assert_eq!(
            chain.add_block_at(block, now),
            Err(BlockError::TimestampTooFarInFuture)
        );
    }

    #[test]
    fn rejects_a_block_dated_in_the_far_future() {
        let mut chain = test_chain();
        let block = chain.mine_block(addr(1), u64::MAX, vec![]);

        assert_eq!(chain.add_block(block), Err(BlockError::TimestampTooFarInFuture));
    }

    #[test]
    fn next_timestamp_is_always_after_the_tip() {
        let mut chain = test_chain();

        // A block a little ahead of the clock (but within the allowed drift).
        let ahead = current_time() + 100;
        add(&mut chain, 1, ahead, vec![]).unwrap();

        assert_eq!(chain.next_timestamp(), ahead + 1);
    }

    #[test]
    fn a_template_mined_elsewhere_can_be_added() {
        let mut chain = test_chain();

        let mut template = chain.block_template(addr(1), 1000, vec![]);
        assert!(template.mine_cancellable(&AtomicBool::new(false)));

        assert!(chain.add_block(template).is_ok());
        assert_eq!(chain.balance_of(&addr(1)), BLOCK_REWARD);
    }
}