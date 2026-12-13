use crate::block::Block;
use crate::transaction::Address;
use crate::BlockError;
use std::collections::HashMap;

pub const BLOCK_REWARD: u64 = 50;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State{
    balances: HashMap<Address, u64>,
    nonces: HashMap<Address, u64>,
}

impl State {
    pub fn balance_of(&self, address: &Address) -> u64{
        self.balances.get(address).copied().unwrap_or(0)
    }

    // The nonce of the addres'es next transcation must carry
    pub fn nonce_of(&self, address: &Address) -> u64{
        self.nonces.get(address).copied().unwrap_or(0)
    }

    fn credit(&mut self, to: &Address, amount: u64) -> Result<(), BlockError>{
        let new_balance = self.balance_of(to).checked_add(amount).ok_or(BlockError::BalanceOverflow)?;

        self.balances.insert(*to, new_balance);
        Ok(())
    }

    pub fn apply_block(&mut self, block: &Block)->Result<(), BlockError>{
        let (coinbase, rest) = block.transactions.split_first().ok_or(BlockError::InvalidCoinbase)?;

        if !coinbase.is_coinbase() || coinbase.amount != BLOCK_REWARD || coinbase.nonce != block.header.height || rest.iter().any(|tx| tx.is_coinbase())
        {
            return Err(BlockError::InvalidCoinbase);
        }

        self.credit(&coinbase.to, coinbase.amount)?;

        for tx in rest {
            if tx.nonce != self.nonce_of(&tx.from) {
                return Err(BlockError::InvalidNonce);
            }

            let remaining = self.balance_of(&tx.from).checked_sub(tx.amount).ok_or(BlockError::InsufficientBalance)?;

            self.balances.insert(tx.from, remaining);
            self.credit(&tx.to, tx.amount)?;
            self.nonces.insert(tx.from, tx.nonce + 1);
        }

        Ok(())
    }
}