# Rust Blockchain

A proof-of-work blockchain written from scratch in Rust, with signed transactions, account balances, a mempool, and a peer-to-peer node that syncs over TCP.

I built this to understand how blockchains work under the hood, so it favors readable code and thorough tests over performance. It is a learning project, not production software.

## Features

- SHA-256 hashed blocks with a Merkle root over each block's transactions
- Proof-of-work mining with configurable difficulty
- Ed25519-signed transactions, account balances, and replay protection using per-account nonces
- Mining rewards via coinbase transactions
- A mempool that validates pending transactions before they are mined
- Peer-to-peer networking over TCP: transaction and block gossip, chain sync, and longest-valid-chain fork resolution
- Chain persistence to disk, fully re-validated on load
- A command-line node with a wallet and an interactive prompt

## Getting started

You need a recent stable Rust toolchain.

```
cargo test
cargo run --release --bin demo
```

The demo mines a few blocks locally, sends coins between three accounts, then saves the chain to `chain.json` and reloads it. The test suite includes integration tests that start real nodes on localhost.

## Running a network

Create two wallets:

```
cargo run --release --bin node -- wallet new alice.key
cargo run --release --bin node -- wallet new bob.key
cargo run --release --bin node -- wallet address bob.key
```

Start a mining node (Alice):

```
cargo run --release --bin node -- run \
  --listen 127.0.0.1:8001 --wallet alice.key --mine \
  --difficulty 20 --block-delay-ms 2000 --data alice.json
```

In a second terminal, start a node that connects to it (Bob):

```
cargo run --release --bin node -- run \
  --listen 127.0.0.1:8002 --peer 127.0.0.1:8001 \
  --wallet bob.key --difficulty 20 --data bob.json
```

Both terminals print a line each time the chain's tip changes. At either prompt you can type:

| Command | What it does |
|---|---|
| `status` | Chain height, tip, peer count, mempool size, your balance |
| `balance [address]` | Balance of an address (defaults to your wallet) |
| `send <address> <amount>` | Sign and submit a transaction from your wallet |
| `mine` | Mine one block immediately |
| `quit` | Stop the node |

For example, in Alice's terminal run `send <bob's address> 10`, then check `balance` in Bob's terminal once the next block arrives. More nodes can join with additional `--peer` flags. Two miners will occasionally find blocks at nearly the same time, and the network settles on the longer chain.

All nodes must use the same `--difficulty`. Wallet files hold the secret key as plain hex, which is fine for a demo and not for real funds.

## How it works

**Blocks and mining.** Each block header holds a height, timestamp, the previous block's hash, a Merkle root of its transactions, a difficulty, and a nonce. Mining searches for a nonce that gives the header hash enough leading zero bits. Changing any block changes its hash, which breaks the link in the next block, so tampering is detectable.

**Transactions and state.** Addresses are Ed25519 public keys, and every transaction is signed by its sender. The chain tracks a balance and a nonce for each account. A transaction is valid only if its signature checks out, its nonce is the sender's next one (which prevents replay), and the sender can afford it. Each block starts with a coinbase transaction that pays the miner a fixed reward.

**Networking.** Nodes exchange newline-delimited JSON messages over TCP: `Hello`, `NewTransaction`, `NewBlock`, `GetChain`, and `Chain`. A node that hears about a longer chain requests it, validates every block by replaying it from genesis, and switches over if it checks out. Transactions from abandoned blocks go back into the mempool.

The protocol logic lives in a plain `Node` struct that never touches a socket, so it is tested directly. A single async task owns the node and talks to the TCP connections and the background mining thread through channels:

```
 peer connections --> reader tasks --+
 CLI / commands ---------------------+--> node task (owns Node) --> per-peer writer tasks --> peers
 mining thread (cancellable) --------+
```

## Project layout

```
src/
  block.rs        block header, hashing, mining
  transaction.rs  transactions and Ed25519 signatures
  merkle.rs       Merkle root
  state.rs        balances, nonces, block rewards
  chain.rs        the chain: validation, fork replacement, persistence
  error.rs        error types
  mempool.rs      pending transaction pool
  message.rs      network message types
  node.rs         protocol logic, independent of sockets
  net.rs          TCP layer (tokio)
  bin/demo.rs     local demo
  bin/node.rs     command-line node and wallet
tests/
  network.rs      multi-node integration tests
```

## Testing

`cargo test` runs unit tests for every module plus integration tests that start several nodes on localhost and check that they gossip, sync, resolve forks, and recover from a restart.

## Limitations

- Difficulty is fixed. There is no retargeting.
- There are no transaction fees, so miners earn only the block reward.
- Syncing sends the whole chain rather than only the missing blocks.
- Peers are not authenticated or rate-limited.
- The chain file is rewritten in full on every new block.