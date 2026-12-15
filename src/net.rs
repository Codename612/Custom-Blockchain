use crate::block::{Block, Hash};
use crate::error::BlockError;
use crate::mempool::MempoolError;
use crate::message::Message;
use crate::node::{Node, Reaction};
use crate::transaction::{Address, Transaction};
use std::collections::HashMap;
use std::fmt;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::tcp::OwnedReadHalf;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use crate::chain::Blockchain;
use std::path::PathBuf;

const MAX_LINE_BYTES: u64 = 16 * 1024 * 1024;
const EVENT_QUEUE: usize = 1024;
const OUTBOX_QUEUE: usize = 256;
const RECONNECT_DELAY: Duration = Duration::from_millis(500);

#[derive(Debug, Clone)]
pub struct NodeConfig {
    pub difficulty: u32,
    pub listen: SocketAddr,
    pub peers: Vec<SocketAddr>,
    pub miner: Option<Address>,
    pub block_delay: Duration,
    pub data_path: Option<PathBuf>,
}

impl NodeConfig {
    pub fn local(difficulty: u32) -> Self {
        Self {
            difficulty,
            listen: SocketAddr::from(([127, 0, 0, 1], 0)),
            peers: Vec::new(),
            miner: None,
            block_delay: Duration::ZERO,
            data_path: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub height: u64,
    pub tip_hash: Hash,
    pub mempool_len: usize,
    pub peer_count: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum NodeError {
    Stopped,
    Mempool(MempoolError),
    Block(BlockError),
}

impl fmt::Display for NodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stopped => write!(f, "Node has stopped"),
            Self::Mempool(e) => write!(f, "Transaction rejected: {e}"),
            Self::Block(e) => write!(f, "Block rejected: {e}"),
        }
    }
}

impl std::error::Error for NodeError {}

#[derive(Clone)]
pub struct NodeHandle {
    events: mpsc::Sender<Event>,
    next_id: Arc<AtomicU64>,
    local_addr: SocketAddr,
}

pub async fn start(config: NodeConfig) -> std::io::Result<NodeHandle> {
    let listener = TcpListener::bind(config.listen).await?;
    let local_addr = listener.local_addr()?;

    let (events_tx, events_rx) = mpsc::channel(EVENT_QUEUE);
    let next_id = Arc::new(AtomicU64::new(1));

    let node = match &config.data_path {
        Some(path) => {
            let chain = Blockchain::load_or_new(path, config.difficulty)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
            Node::with_chain(chain)
        }
        None => Node::new(config.difficulty),
    };

    tokio::spawn(run_node(
        node,
        config.miner,
        config.block_delay,
        config.data_path.clone(),
        events_rx,
        events_tx.clone(),
    ));
    tokio::spawn(accept_loop(listener, events_tx.clone(), next_id.clone()));

    let handle = NodeHandle {events: events_tx, next_id, local_addr,};

    for peer in config.peers {
        handle.connect(peer);
    }

    Ok(handle)
}

impl NodeHandle {
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn connect(&self, addr: SocketAddr) {
        let events = self.events.clone();
        let ids = self.next_id.clone();

        tokio::spawn(async move {
            loop {
                if let Ok(stream) = TcpStream::connect(addr).await {
                    let id = ids.fetch_add(1, Ordering::Relaxed);
                    run_peer(stream, id, events.clone()).await;
                }

                if events.is_closed() {
                    return;
                }
                tokio::time::sleep(RECONNECT_DELAY).await;
            }
        });
    }

    pub async fn status(&self) -> Result<Status, NodeError> {
        self.request(Command::Status).await
    }

    pub async fn balance_of(&self, address: Address) -> Result<u64, NodeError> {
        self.request(|reply| Command::Balance(address, reply)).await
    }

    pub async fn submit_transaction(&self, tx: Transaction) -> Result<(), NodeError> {
        self.request(|reply| Command::Submit(tx, reply))
            .await?
            .map_err(NodeError::Mempool)
    }

    pub async fn mine_block(&self, miner: Address) -> Result<(), NodeError> {
        self.request(|reply| Command::MineOne(miner, reply)).await?.map_err(NodeError::Block)
    }

    async fn request<T>(&self, make: impl FnOnce(oneshot::Sender<T>) -> Command,) -> Result<T, NodeError> {
        let (reply_tx, reply_rx) = oneshot::channel();

        self.events.send(Event::Command(make(reply_tx))).await.map_err(|_| NodeError::Stopped)?;

        reply_rx.await.map_err(|_| NodeError::Stopped)
    }

    pub async fn next_nonce(&self, address: Address) -> Result<u64, NodeError> {
        self.request(|reply| Command::NextNonce(address, reply)).await
    }
}

type Peers = HashMap<u64, mpsc::Sender<Message>>;

enum Command {
    Status(oneshot::Sender<Status>),
    Balance(Address, oneshot::Sender<u64>),
    Submit(Transaction, oneshot::Sender<Result<(), MempoolError>>),
    MineOne(Address, oneshot::Sender<Result<(), BlockError>>),
    NextNonce(Address, oneshot::Sender<u64>),
}

enum Event {
    PeerConnected { id: u64, outbox: mpsc::Sender<Message> },
    PeerMessage { id: u64, message: Message },
    PeerDisconnected { id: u64 },
    Mined(Block),
    Command(Command),
}

struct MiningJob {
    tip: Hash,
    cancel: Arc<AtomicBool>,
}

async fn accept_loop(listener: TcpListener, events: mpsc::Sender<Event>, ids: Arc<AtomicU64>,) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let id = ids.fetch_add(1, Ordering::Relaxed);
                tokio::spawn(run_peer(stream, id, events.clone()));
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
        }

        if events.is_closed() {
            return;
        }
    }
}

async fn run_peer(stream: TcpStream, id: u64, events: mpsc::Sender<Event>) {
    let (read_half, mut write_half) = stream.into_split();
    let (outbox_tx, mut outbox_rx) = mpsc::channel::<Message>(OUTBOX_QUEUE);

    if events.send(Event::PeerConnected { id, outbox: outbox_tx }).await.is_err()
    {
        return;
    }

    let writer = tokio::spawn(async move {
        while let Some(message) = outbox_rx.recv().await {
            let Ok(mut line) = message.to_line() else {
                continue;
            };
            line.push('\n');

            if write_half.write_all(line.as_bytes()).await.is_err() {
                break;
            }
        }
    });

    read_loop(read_half, id, &events).await;

    writer.abort();
    let _ = events.send(Event::PeerDisconnected { id }).await;
}

async fn read_loop(read_half: OwnedReadHalf, id: u64, events: &mpsc::Sender<Event>) {
    let mut reader = BufReader::new(read_half);

    loop {
        let mut line = String::new();

        let read = (&mut reader)
            .take(MAX_LINE_BYTES)
            .read_line(&mut line)
            .await;

        match read {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }

        if !line.ends_with('\n') {
            return;
        }

        let Ok(message) = Message::from_line(line.trim_end()) else {
            return;
        };

        if events.send(Event::PeerMessage { id, message }).await.is_err() {
            return;
        }
    }
}

fn deliver(peers: &Peers, from: Option<u64>, reaction: Reaction) {
    if let Some(sender) = from.and_then(|id| peers.get(&id)) {
        for message in reaction.reply {
            let _ = sender.try_send(message);
        }
    }

    for (id, outbox) in peers {
        if Some(*id) == from {
            continue;
        }
        for message in &reaction.broadcast {
            let _ = outbox.try_send(message.clone());
        }
    }
}

fn handle_command(node: &mut Node, peers: &Peers, command: Command) {
    match command {
        Command::Status(reply) => {
            let _ = reply.send(Status {
                height: node.chain().latest_block().header.height,
                tip_hash: node.chain().latest_hash(),
                mempool_len: node.mempool().len(),
                peer_count: peers.len(),
            });
        }
        Command::Balance(address, reply) => {
            let _ = reply.send(node.chain().balance_of(&address));
        }
        Command::Submit(tx, reply) => match node.submit_transaction(tx) {
            Ok(reaction) => {
                deliver(peers, None, reaction);
                let _ = reply.send(Ok(()));
            }
            Err(e) => {
                let _ = reply.send(Err(e));
            }
        },
        Command::MineOne(miner, reply) => {
            let timestamp = node.next_timestamp();

            match node.mine_block(miner, timestamp) {
                Ok(reaction) => {
                    deliver(peers, None, reaction);
                    let _ = reply.send(Ok(()));
                }
                Err(e) => {
                    let _ = reply.send(Err(e));
                }
            }
        }
        Command::NextNonce(address, reply) => {
            let pending = node
                .mempool()
                .transactions()
                .iter()
                .filter(|tx| tx.from == address)
                .count() as u64;

            let _ = reply.send(node.chain().nonce_of(&address) + pending);
        }
    }
}

fn update_mining(node: &Node,miner: Option<Address>,delay: Duration, job: &mut Option<MiningJob>, events: &mpsc::Sender<Event>,) {
    let Some(miner) = miner else {
        return;
    };

    let tip = node.chain().latest_hash();

    if let Some(current) = job.as_ref() {
        if current.tip == tip {
            return; // still working on the right tip
        }
        current.cancel.store(true, Ordering::Relaxed);
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let events = events.clone();
    let mut block = node.block_template(miner, node.next_timestamp());

    tokio::task::spawn_blocking(move || {
        let deadline = Instant::now() + delay;
        while Instant::now() < deadline {
            if flag.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        if block.mine_cancellable(&flag) {
            let _ = events.blocking_send(Event::Mined(block));
        }
    });

    *job = Some(MiningJob { tip, cancel });
}

async fn run_node(mut node: Node, miner: Option<Address>, block_delay: Duration,data_path: Option<PathBuf>, mut events_rx: mpsc::Receiver<Event>,events_tx: mpsc::Sender<Event>,) {
    let mut peers: Peers = HashMap::new();
    let mut job: Option<MiningJob> = None;
    let mut saved_tip = node.chain().latest_hash();   // new

    update_mining(&node, miner, block_delay, &mut job, &events_tx);

    while let Some(event) = events_rx.recv().await {
        match event {
            Event::PeerConnected { id, outbox } => {
                let _ = outbox.try_send(node.hello());
                peers.insert(id, outbox);
            }
            Event::PeerDisconnected { id } => {
                peers.remove(&id);
            }
            Event::PeerMessage { id, message } => {
                let reaction = node.handle_message(message);
                deliver(&peers, Some(id), reaction);
            }
            Event::Mined(block) => {
                if job.as_ref().is_some_and(|j| j.tip == block.header.previous_hash) {
                    job = None;
                }

                if let Ok(reaction) = node.accept_mined_block(block) {
                    deliver(&peers, None, reaction);
                }
            }
            Event::Command(command) => handle_command(&mut node, &peers, command),
        }

        update_mining(&node, miner, block_delay, &mut job, &events_tx);

        let tip = node.chain().latest_hash();
        if tip != saved_tip {
            saved_tip = tip;

            if let Some(path) = &data_path {
                if let Err(e) = node.chain().save(path) {
                    eprintln!("warning: could not save chain: {e}");
                }
            }
        }
    }
}