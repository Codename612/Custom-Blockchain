use crate::block::Block;
use crate::mempool::{Mempool, MempoolError};
use crate::message::Message;
use crate::transaction::{Address, Transaction};
use crate::{BlockError, Blockchain};
use crate::chain::MAX_BLOCK_TRANSACTIONS;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reaction {
    pub reply: Vec<Message>,
    pub broadcast: Vec<Message>,
}

pub struct Node {
    chain: Blockchain,
    mempool: Mempool,
}

impl Node {
    pub fn new(difficulty: u32) -> Self {
        Self {
            chain: Blockchain::with_difficulty(difficulty),
            mempool: Mempool::new(),
        }
    }
    
    pub fn with_chain(chain: Blockchain) -> Self {
        Self {
            chain,
            mempool: Mempool::new(),
        }
    }

    pub fn chain(&self) -> &Blockchain {
        &self.chain
    }

    pub fn mempool(&self) -> &Mempool {
        &self.mempool
    }

    fn height(&self) -> u64 {
        self.chain.latest_block().header.height
    }

    pub fn hello(&self) -> Message {
        Message::Hello {
            height: self.height(),
            tip_hash: self.chain.latest_hash(),
        }
    }

    pub fn submit_transaction(&mut self, tx: Transaction) -> Result<Reaction, MempoolError> {
        self.mempool.add(tx.clone(), &self.chain)?;

        Ok(Reaction {
            reply: vec![],
            broadcast: vec![Message::NewTransaction(tx)],
        })
    }

    pub fn mine_block(&mut self, miner: Address, timestamp: u64) -> Result<Reaction, BlockError> {
        self.chain.mine_pending(&mut self.mempool, miner, timestamp)?;

        let tip = self.chain.latest_block().clone();

        Ok(Reaction {
            reply: vec![],
            broadcast: vec![Message::NewBlock(tip)],
        })
    }

    pub fn next_timestamp(&self) -> u64 {
        self.chain.next_timestamp()
    }

    pub fn block_template(&self, miner: Address, timestamp: u64) -> Block {
        self.chain
            .block_template(miner, timestamp, self.mempool.pending(MAX_BLOCK_TRANSACTIONS))
    }

    pub fn accept_mined_block(&mut self, block: Block) -> Result<Reaction, BlockError> {
        self.chain.add_block(block.clone())?;
        self.mempool.prune(&self.chain);

        Ok(Reaction {
            reply: vec![],
            broadcast: vec![Message::NewBlock(block)],
        })
    }

    pub fn handle_message(&mut self, message: Message) -> Reaction {
        let mut reaction = Reaction::default();

        match message {
            Message::Hello { height, .. } => {
                if height > self.height() {
                    reaction.reply.push(Message::GetChain);
                }
            }
            Message::NewTransaction(tx) => {
                if self.mempool.add(tx.clone(), &self.chain).is_ok() {
                    reaction.broadcast.push(Message::NewTransaction(tx));
                }
            }
            Message::NewBlock(block) => self.handle_new_block(block, &mut reaction),
            Message::GetChain => { reaction.reply.push(Message::Chain(self.chain.blocks().to_vec())); }
            Message::Chain(blocks) => self.handle_chain(blocks, &mut reaction),
        }

        reaction
    }

    fn already_have(&self, block: &Block) -> bool {
        usize::try_from(block.header.height)
            .ok()
            .and_then(|i| self.chain.blocks().get(i))
            .map(|ours| ours.hash == block.hash)
            .unwrap_or(false)
    }

    fn handle_new_block(&mut self, block: Block, reaction: &mut Reaction) {
        if self.already_have(&block) {
            return;
        }

        if self.chain.add_block(block.clone()).is_ok() {
            self.mempool.prune(&self.chain);
            reaction.broadcast.push(Message::NewBlock(block));
            return;
        }

        let plausible = block.verify_hash() && block.header.difficulty == self.chain.difficulty() && block.meets_difficulty();

        if plausible && block.header.height > self.height() {
            reaction.reply.push(Message::GetChain);
        }
    }

    fn handle_chain(&mut self, blocks: Vec<Block>, reaction: &mut Reaction) {
        let Ok(abandoned) = self.chain.replace_chain(blocks) else {
            return;
        };

        self.requeue_after_reorg(abandoned);

        let tip = self.chain.latest_block().clone();
        reaction.broadcast.push(Message::NewBlock(tip));
    }

    fn requeue_after_reorg(&mut self, abandoned: Vec<Block>) {
        let mut candidates: Vec<Transaction> = abandoned
            .iter()
            .flat_map(|block| block.transactions.iter())
            .filter(|tx| !tx.is_coinbase())
            .cloned()
            .collect();

        candidates.extend(self.mempool.take_all());

        for tx in candidates {
            let _ = self.mempool.add(tx, &self.chain);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;

    const TEST_DIFFICULTY: u32 = 8;

    fn node() -> Node {
        Node::new(TEST_DIFFICULTY)
    }

    fn key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    fn addr(seed: u8) -> Address {
        key(seed).verifying_key().to_bytes()
    }

    // ---------- messages ----------

    #[test]
    fn messages_round_trip_as_single_json_lines() {
        let tx = Transaction::new_signed(&key(1), addr(2), 10, 0);

        let messages = vec![
            Message::Hello { height: 3, tip_hash: [7u8; 32] },
            Message::NewTransaction(tx),
            Message::NewBlock(Block::genesis()),
            Message::GetChain,
            Message::Chain(vec![Block::genesis()]),
        ];

        for message in messages {
            let line = message.to_line().unwrap();

            assert!(!line.contains('\n'));
            assert_eq!(Message::from_line(&line).unwrap(), message);
        }
    }

    #[test]
    fn garbage_is_not_a_message() {
        assert!(Message::from_line("not json").is_err());
        assert!(Message::from_line(r#"{"Nope":1}"#).is_err());
    }

    // ---------- hello / chain requests ----------

    #[test]
    fn hello_from_a_taller_peer_requests_its_chain() {
        let mut a = node();
        let mut b = node();
        a.mine_block(addr(1), 1000).unwrap();

        let reaction = b.handle_message(a.hello());

        assert_eq!(reaction.reply, vec![Message::GetChain]);
    }

    #[test]
    fn hello_from_an_equal_or_shorter_peer_is_ignored() {
        let mut a = node();
        let b = node();
        a.mine_block(addr(1), 1000).unwrap();

        assert_eq!(a.handle_message(b.hello()), Reaction::default());
        assert_eq!(a.handle_message(a.hello()), Reaction::default());
    }

    #[test]
    fn get_chain_returns_the_whole_chain() {
        let mut a = node();
        a.mine_block(addr(1), 1000).unwrap();

        let reaction = a.handle_message(Message::GetChain);

        assert_eq!(reaction.reply, vec![Message::Chain(a.chain().blocks().to_vec())]);
    }

    // ---------- transactions ----------

    #[test]
    fn valid_transaction_is_queued_and_relayed_once() {
        let mut a = node();
        a.mine_block(addr(1), 1000).unwrap(); // addr(1) earns 50

        let tx = Transaction::new_signed(&key(1), addr(2), 10, 0);

        let first = a.handle_message(Message::NewTransaction(tx.clone()));
        assert_eq!(first.broadcast, vec![Message::NewTransaction(tx.clone())]);
        assert_eq!(a.mempool().len(), 1);

        // Hearing it again must not re-broadcast, or gossip would never stop.
        let second = a.handle_message(Message::NewTransaction(tx));
        assert!(second.broadcast.is_empty());
        assert_eq!(a.mempool().len(), 1);
    }

    #[test]
    fn invalid_transaction_is_dropped_and_not_relayed() {
        let mut a = node();
        a.mine_block(addr(1), 1000).unwrap();

        let unsigned = Transaction::new(addr(1), addr(2), 10, 0);
        let reaction = a.handle_message(Message::NewTransaction(unsigned));

        assert_eq!(reaction, Reaction::default());
        assert!(a.mempool().is_empty());
    }

    // ---------- blocks ----------

    #[test]
    fn local_mining_broadcasts_the_new_block() {
        let mut a = node();

        let reaction = a.mine_block(addr(1), 1000).unwrap();

        let tip = a.chain().latest_block().clone();
        assert_eq!(reaction.broadcast, vec![Message::NewBlock(tip)]);
    }

    #[test]
    fn block_extending_our_tip_is_accepted_and_relayed_once() {
        let mut a = node();
        let mut b = node();
        a.mine_block(addr(1), 1000).unwrap();
        let block = a.chain().latest_block().clone();

        let first = b.handle_message(Message::NewBlock(block.clone()));
        assert_eq!(b.chain().len(), 2);
        assert_eq!(first.broadcast, vec![Message::NewBlock(block.clone())]);
        assert!(first.reply.is_empty());

        // Already have it: nothing happens, so blocks don't echo around forever.
        let second = b.handle_message(Message::NewBlock(block));
        assert_eq!(second, Reaction::default());
        assert_eq!(b.chain().len(), 2);
    }

    #[test]
    fn block_far_ahead_triggers_a_chain_request() {
        let mut a = node();
        let mut b = node();
        a.mine_block(addr(1), 1000).unwrap();
        a.mine_block(addr(1), 2000).unwrap();
        let block_two = a.chain().latest_block().clone();

        // b never saw block 1, so block 2 doesn't fit.
        let reaction = b.handle_message(Message::NewBlock(block_two));

        assert_eq!(reaction.reply, vec![Message::GetChain]);
        assert_eq!(b.chain().len(), 1);
    }

    #[test]
    fn junk_block_does_not_trigger_a_chain_request() {
        let mut a = node();
        let mut b = node();
        a.mine_block(addr(1), 1000).unwrap();
        a.mine_block(addr(1), 2000).unwrap();

        let mut junk = a.chain().latest_block().clone();
        junk.header.nonce += 1; // hash no longer matches

        assert_eq!(b.handle_message(Message::NewBlock(junk)), Reaction::default());
    }

    // ---------- chain replacement and reorgs ----------

    #[test]
    fn longer_valid_chain_replaces_ours() {
        let mut a = node();
        let mut b = node();
        a.mine_block(addr(1), 1000).unwrap(); // a: 1 block
        b.mine_block(addr(2), 1000).unwrap();
        b.mine_block(addr(2), 2000).unwrap(); // b: 2 blocks, a competing fork

        let reaction = a.handle_message(Message::Chain(b.chain().blocks().to_vec()));

        assert_eq!(a.chain().len(), 3);
        assert_eq!(a.chain().balance_of(&addr(2)), 100);
        assert_eq!(a.chain().balance_of(&addr(1)), 0); // a's own block was abandoned
        assert_eq!(
            reaction.broadcast,
            vec![Message::NewBlock(a.chain().latest_block().clone())]
        );
    }

    #[test]
    fn equal_length_chain_is_ignored() {
        let mut a = node();
        let mut b = node();
        a.mine_block(addr(1), 1000).unwrap();
        b.mine_block(addr(2), 1000).unwrap();
        let tip_before = a.chain().latest_hash();

        let reaction = a.handle_message(Message::Chain(b.chain().blocks().to_vec()));

        assert_eq!(reaction, Reaction::default());
        assert_eq!(a.chain().latest_hash(), tip_before);
    }

    #[test]
    fn invalid_longer_chain_is_rejected() {
        let mut a = node();
        let mut b = node();
        b.mine_block(addr(2), 1000).unwrap();
        b.mine_block(addr(2), 2000).unwrap();

        let mut blocks = b.chain().blocks().to_vec();
        blocks[1].header.nonce += 1; // corrupt a middle block

        let reaction = a.handle_message(Message::Chain(blocks));

        assert_eq!(reaction, Reaction::default());
        assert_eq!(a.chain().len(), 1);
    }

    #[test]
    fn reorg_returns_orphaned_transactions_to_the_mempool() {
        let mut a = node();
        let mut b = node();

        // Shared history: block 1 gives addr(1) 50 coins on both nodes.
        a.mine_block(addr(1), 1000).unwrap();
        let block_one = a.chain().latest_block().clone();
        b.handle_message(Message::NewBlock(block_one));

        // a includes a payment in its block 2...
        let tx = Transaction::new_signed(&key(1), addr(2), 10, 0);
        a.submit_transaction(tx.clone()).unwrap();
        a.mine_block(addr(3), 2000).unwrap();
        assert_eq!(a.chain().balance_of(&addr(2)), 10);
        assert!(a.mempool().is_empty());

        // ...while b secretly builds a longer competing branch without it.
        b.mine_block(addr(4), 2000).unwrap();
        b.mine_block(addr(4), 3000).unwrap();

        a.handle_message(Message::Chain(b.chain().blocks().to_vec()));

        // a switched to b's branch: the payment and a's reward are gone...
        assert_eq!(a.chain().len(), 4);
        assert_eq!(a.chain().balance_of(&addr(2)), 0);
        assert_eq!(a.chain().balance_of(&addr(3)), 0);
        // ...but the payment is back in the mempool, ready for the next block.
        assert_eq!(a.mempool().len(), 1);
        assert_eq!(a.mempool().transactions()[0], tx);
    }
    use std::sync::atomic::AtomicBool;
    #[test]
    fn block_mined_from_a_template_is_accepted_and_broadcast() {
        let mut a = node();

        let mut template = a.block_template(addr(1), a.next_timestamp());
        assert!(template.mine_cancellable(&AtomicBool::new(false)));

        let reaction = a.accept_mined_block(template.clone()).unwrap();

        assert_eq!(a.chain().len(), 2);
        assert_eq!(reaction.broadcast, vec![Message::NewBlock(template)]);
    }

    #[test]
    fn stale_template_is_rejected_after_the_tip_moves() {
        let mut a = node();
        let mut b = node();

        // a starts mining on top of genesis...
        let mut template = a.block_template(addr(1), 1000);

        // ...but b's block arrives first.
        b.mine_block(addr(2), 1000).unwrap();
        let theirs = b.chain().latest_block().clone();
        a.handle_message(Message::NewBlock(theirs));

        // a's finished block no longer fits, and nothing is corrupted.
        assert!(template.mine_cancellable(&AtomicBool::new(false)));
        assert!(a.accept_mined_block(template).is_err());
        assert_eq!(a.chain().len(), 2);
        assert_eq!(a.chain().balance_of(&addr(2)), 50);
        assert_eq!(a.chain().balance_of(&addr(1)), 0);
    }
}