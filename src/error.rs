use std::fmt;

#[derive(Debug, PartialEq, Eq)]
pub enum BlockError {
    InvalidHash,
    InvalidMerkleRoot,
    InvalidSignature,
    InvalidDifficulty,
    InvalidProofOfWork,
    InvalidHeight,
    InvalidPreviousHash,
    InvalidTimestamp,
    InvalidGenesis,
    InvalidCoinbase,
    InvalidNonce,
    InsufficientBalance,
    BalanceOverflow,
    TimestampTooFarInFuture,
}

impl fmt::Display for BlockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHash => write!(f, "Invalid block hash"),
            Self::InvalidMerkleRoot => write!(f, "Merkle root does not match transactions"),
            Self::InvalidSignature => write!(f, "Block contains an invalid transaction signature"),
            Self::InvalidDifficulty => write!(f, "Block difficulty does not match the chain"),
            Self::InvalidProofOfWork => write!(f, "Block hash does not meet its difficulty"),
            Self::InvalidHeight => write!(f, "Invalid block height"),
            Self::InvalidPreviousHash => write!(f, "Previous hash mismatch"),
            Self::InvalidTimestamp => write!(f, "Invalid block timestamp"),
            Self::InvalidGenesis => write!(f, "Invalid genesis block"),
            Self::InvalidCoinbase => write!(f, "Missing, duplicate, or incorrect coinbase transaction"),
            Self::InvalidNonce => write!(f, "Transaction nonce does not match the sender's account"),
            Self::InsufficientBalance => write!(f, "Sender balance is too low"),
            Self::BalanceOverflow => write!(f, "Balance overflow"),
            Self::TimestampTooFarInFuture => write!(f, "Block timestamp is too far in the future"),
        }
    }
}

impl std::error::Error for BlockError {}

#[derive(Debug, PartialEq, Eq)]
pub enum ReplaceError {
    NotLonger,
    Invalid(BlockError),
}

impl fmt::Display for ReplaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotLonger => write!(f, "Candidate chain is not longer than ours"),
            Self::Invalid(e) => write!(f, "Candidate chain is invalid: {e}"),
        }
    }
}

impl std::error::Error for ReplaceError {}