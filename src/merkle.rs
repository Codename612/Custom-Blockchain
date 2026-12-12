use crate::block::Hash;
use sha2::{Digest, Sha256};

fn hash_pair(left:&Hash, right: &Hash) -> Hash{
    let mut hasher = Sha256::new();

    hasher.update([0x01]);
    hasher.update(left);
    hasher.update(right);
    
    hasher.finalize().into()
}

pub fn merkle_root(leaves: &[Hash]) -> Hash {
    if leaves.is_empty() {
        return [0u8; 32];
    }

    let mut level: Vec<Hash> = leaves.to_vec();

    while level.len() > 1 {
        level = level.chunks(2).map(|pair| match pair {
            [left, right]=>hash_pair(left, right), [single] => *single,
            _ => unreachable!("chunks(2) yields 1 or 2 items")
        }).collect()
    }

    level[0]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(n: u8) -> Hash {
        [n; 32]
    }

    #[test]
    fn empty_is_zero_hash() {
        assert_eq!(merkle_root(&[]), [0u8; 32]);
    }

    #[test]
    fn single_leaf_is_its_own_root() {
        assert_eq!(merkle_root(&[leaf(1)]), leaf(1));
    }

    #[test]
    fn two_leaves_hash_together() {
        assert_eq!(merkle_root(&[leaf(1), leaf(2)]), hash_pair(&leaf(1), &leaf(2)));
    }

    #[test]
    fn order_matters() {
        assert_ne!(
            merkle_root(&[leaf(1), leaf(2)]),
            merkle_root(&[leaf(2), leaf(1)])
        );
    }

    #[test]
    fn changing_any_leaf_changes_root() {
        let original = merkle_root(&[leaf(1), leaf(2), leaf(3), leaf(4)]);
        let modified = merkle_root(&[leaf(1), leaf(2), leaf(3), leaf(5)]);
        assert_ne!(original, modified);
    }

    #[test]
    fn odd_count_differs_from_duplicated_last_leaf() {
        // Bitcoin duplicates the last leaf, so [a,b,c] and [a,b,c,c] share a root
        // (CVE-2012-2459). Promoting the odd node avoids that.
        assert_ne!(
            merkle_root(&[leaf(1), leaf(2), leaf(3)]),
            merkle_root(&[leaf(1), leaf(2), leaf(3), leaf(3)])
        );
    }
}