use blockchain::net::{start, NodeConfig, NodeHandle};
use blockchain::transaction::{Address, Transaction};
use clap::{Args, Parser, Subcommand};
use ed25519_dalek::SigningKey;
use rand::rngs::OsRng;
use std::error::Error;
use std::fs;
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};

#[derive(Parser)]
#[command(name = "node", about = "A small proof-of-work blockchain node")]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    Wallet {
        #[command(subcommand)]
        action: WalletCmd,
    },
    Run(RunArgs),
}

#[derive(Subcommand)]
enum WalletCmd {
    New { file: PathBuf },
    Address { file: PathBuf },
}

#[derive(Args)]
struct RunArgs {
    #[arg(long, default_value = "127.0.0.1:8000")]
    listen: SocketAddr,

    #[arg(long = "peer")]
    peers: Vec<SocketAddr>,

    #[arg(long)]
    wallet: Option<PathBuf>,

    #[arg(long, requires = "wallet")]
    mine: bool,

    #[arg(long, default_value_t = 16)]
    difficulty: u32,

    #[arg(long)]
    data: Option<PathBuf>,

    #[arg(long, default_value_t = 0)]
    block_delay_ms: u64,
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();

    let result = match cli.command {
        Cmd::Wallet { action } => wallet_command(action),
        Cmd::Run(args) => run(args).await,
    };

    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

// ---------- wallets ----------

fn address_of(key: &SigningKey) -> Address {
    key.verifying_key().to_bytes()
}

fn short(bytes: &[u8; 32]) -> String {
    hex::encode(&bytes[..4])
}

fn parse_address(text: &str) -> Result<Address, String> {
    let bytes = hex::decode(text).map_err(|e| format!("bad address: {e}"))?;

    bytes
        .try_into()
        .map_err(|_| "address must be 32 bytes (64 hex characters)".to_string())
}

fn create_wallet(path: &Path) -> Result<Address, Box<dyn Error>> {
    let key = SigningKey::generate(&mut OsRng);

    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600); // owner-only
    }

    let mut file = options.open(path)?;
    writeln!(file, "{}", hex::encode(key.to_bytes()))?;

    Ok(address_of(&key))
}

fn load_wallet(path: &Path) -> Result<SigningKey, Box<dyn Error>> {
    let text = fs::read_to_string(path)?;
    let bytes: [u8; 32] = hex::decode(text.trim())?
        .try_into()
        .map_err(|_| "wallet file must contain 32 bytes of hex")?;

    Ok(SigningKey::from_bytes(&bytes))
}

fn wallet_command(action: WalletCmd) -> Result<(), Box<dyn Error>> {
    match action {
        WalletCmd::New { file } => {
            let address = create_wallet(&file)?;
            println!("Created {}", file.display());
            println!("Address: {}", hex::encode(address));
        }
        WalletCmd::Address { file } => {
            let key = load_wallet(&file)?;
            println!("{}", hex::encode(address_of(&key)));
        }
    }

    Ok(())
}

// ---------- running a node ----------

async fn run(args: RunArgs) -> Result<(), Box<dyn Error>> {
    let wallet = args.wallet.as_deref().map(load_wallet).transpose()?;

    let mut config = NodeConfig::local(args.difficulty);
    config.listen = args.listen;
    config.peers = args.peers;
    config.block_delay = Duration::from_millis(args.block_delay_ms);
    config.data_path = args.data;

    if args.mine {
        config.miner = wallet.as_ref().map(address_of);
    }

    let node = start(config).await?;

    println!("Listening on {}", node.local_addr());
    if let Some(key) = &wallet {
        println!("Wallet address: {}", hex::encode(address_of(key)));
    }
    if args.mine {
        println!("Mining enabled");
    }

    tokio::spawn(announce_changes(node.clone()));

    repl(node, wallet).await;

    Ok(())
}

async fn announce_changes(node: NodeHandle) {
    let mut last_tip = None;

    loop {
        match node.status().await {
            Ok(status) => {
                if last_tip != Some(status.tip_hash) {
                    println!(
                        "[chain] height {} | tip {} | peers {} | mempool {}",
                        status.height,
                        short(&status.tip_hash),
                        status.peer_count,
                        status.mempool_len
                    );
                    last_tip = Some(status.tip_hash);
                }
            }
            Err(_) => return,
        }

        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

enum Flow {
    Continue,
    Quit,
}

fn print_help() {
    println!("Commands:");
    println!("  status                     chain height, tip, peers, mempool, your balance");
    println!("  balance [address]          balance of an address (default: your wallet)");
    println!("  send <address> <amount>    send coins from your wallet");
    println!("  mine                       mine one block now, paying your wallet");
    println!("  help                       show this list");
    println!("  quit                       stop the node");
}

async fn repl(node: NodeHandle, wallet: Option<SigningKey>) {
    println!("Type `help` for commands.");

    let mut lines = BufReader::new(tokio::io::stdin()).lines();

    while let Ok(Some(line)) = lines.next_line().await {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }

        match execute(&node, wallet.as_ref(), &parts).await {
            Ok(Flow::Continue) => {}
            Ok(Flow::Quit) => return,
            Err(message) => println!("error: {message}"),
        }
    }

    println!("Input closed; node keeps running. Press Ctrl-C to stop.");
    let _ = tokio::signal::ctrl_c().await;
}

async fn execute(node: &NodeHandle,wallet: Option<&SigningKey>,parts: &[&str],) -> Result<Flow, String> {
    match parts[0] {
        "help" => print_help(),

        "status" => {
            let status = node.status().await.map_err(|e| e.to_string())?;

            println!(
                "height {} | tip {} | mempool {} | peers {}",
                status.height,
                short(&status.tip_hash),
                status.mempool_len,
                status.peer_count
            );

            if let Some(key) = wallet {
                let balance = node
                    .balance_of(address_of(key))
                    .await
                    .map_err(|e| e.to_string())?;
                println!("your balance: {balance}");
            }
        }

        "balance" => {
            let address = match parts.get(1) {
                Some(text) => parse_address(text)?,
                None => address_of(wallet.ok_or("no wallet loaded; give an address")?),
            };

            let balance = node.balance_of(address).await.map_err(|e| e.to_string())?;
            println!("{balance}");
        }

        "send" => {
            let key = wallet.ok_or("no wallet loaded (start with --wallet)")?;
            let to = parse_address(parts.get(1).ok_or("usage: send <address> <amount>")?)?;
            let amount: u64 = parts
                .get(2)
                .ok_or("usage: send <address> <amount>")?
                .parse()
                .map_err(|_| "amount must be a whole number")?;

            let nonce = node
                .next_nonce(address_of(key))
                .await
                .map_err(|e| e.to_string())?;

            let tx = Transaction::new_signed(key, to, amount, nonce);
            node.submit_transaction(tx).await.map_err(|e| e.to_string())?;

            println!("sent {amount} to {} (nonce {nonce}); waiting to be mined", short(&to));
        }

        "mine" => {
            let key = wallet.ok_or("no wallet loaded (start with --wallet)")?;

            node.mine_block(address_of(key))
                .await
                .map_err(|e| e.to_string())?;
            println!("mined a block");
        }

        "quit" | "exit" => return Ok(Flow::Quit),

        other => return Err(format!("unknown command `{other}` (try `help`)")),
    }

    Ok(Flow::Continue)
}