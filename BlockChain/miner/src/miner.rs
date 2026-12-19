use block::Block;
use block::BlockHashSet;
use block::DanceMove;
use block::DIFFICULTY;
use clap::{Parser, Subcommand};
use network::NetworkConnector;
use rand::RngCore;
use simpletree::TreeNode;
use std::fmt;
use std::sync::mpsc;
use std::sync::mpsc::TryRecvError;
use std::thread;

const MY_NAME: &str = "changemeyoufool";

#[derive(Default, Debug)]
struct Blockchain {
    /// The blockchain is represented as a simple tree with no
    /// parent pointer.
    blocks: TreeNode<Block>,
}

impl Blockchain {
    pub fn new_from_genesis(genesis: Block) -> Self {
        Blockchain {
            blocks: TreeNode::new(genesis),
        }
    }

    /// Creates a new Blockchain from the provided genesis
    /// block and vector of valid blocks.
    pub fn new_from_genesis_and_vec(
        genesis: Block,
        blocks: Vec<Block>,
    ) -> (Self, Vec<Block>) {
        let mut chain = Blockchain::new_from_genesis(genesis);

        // Nonces already used in the tree (the server refuses duplicated nonces)
        let mut used_nonces = BlockHashSet::default();
        used_nonces.insert(chain.blocks.value().nonce);

        // Blocks that are not in the tree yet
        let mut pending = blocks;

        loop {
            let mut not_placed = Vec::new();
            let mut placed_one = false;

            for block in pending {
                match chain.blocks.look_for_parent(&block.parent_hash) {
                    None => {
                        // Parent not found (yet): keep the block for later
                        not_placed.push(block);
                    }
                    Some(parent) => {
                        if used_nonces.contains(&block.nonce) {
                            // Duplicate: we ignore this block
                        } else {
                            used_nonces.insert(block.nonce);
                            parent.insert(block);
                            placed_one = true;
                        }
                    }
                }
            }

            pending = not_placed;

            // A block placed in this round may be the parent of a block
            // we could not place, so we try again until nothing changes.
            if !placed_one {
                break;
            }
        }

        (chain, pending)
    }

    fn print_tree(
        &self,
        f: &mut fmt::Formatter<'_>,
        node: &TreeNode<Block>,
        prefixes: &mut Vec<bool>,
    ) -> fmt::Result {
        // Print the current node
        if !prefixes.is_empty() {
            // Print connecting lines from parent
            for &is_last in &prefixes[..prefixes.len() - 1] {
                write!(f, "{}", if is_last { "    " } else { "│   " })?;
            }

            // Print the appropriate connector
            let is_last = *prefixes.last().unwrap();
            write!(f, "{}", if is_last { "└── " } else { "├── " })?;
        }

        // Print the block info
        let block = node.value();
        writeln!(f, "{} (nonce: {})", block.miner, block.nonce)?;

        // Recursively print children
        let child_count = node.children().len();
        for (i, child) in node.children().iter().enumerate() {
            prefixes.push(i == child_count - 1); // true if this is the last child
            self.print_tree(f, child, prefixes)?;
            prefixes.pop();
        }

        Ok(())
    }
}

impl fmt::Display for Blockchain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.print_tree(f, &self.blocks, &mut Vec::new())
    }
}

#[derive(Parser)]
#[command(version, about)]
struct Args {
    #[command(subcommand)]
    action: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    Mine {
        #[arg(short, default_value_t = DIFFICULTY)]
        difficulty: u32,
        #[arg(short, default_value_t = String::from(MY_NAME))]
        miner_name: String,
        #[arg(long)]
        max_iter: Option<u64>,
    },
    Print {
        #[arg(short, default_value_t = DIFFICULTY)]
        difficulty: u32,
    },
}

/// Looks for the deepest block of the tree. Returns its depth and the block.
fn deepest_block(node: &TreeNode<Block>) -> (usize, &Block) {
    let mut best_depth = 1;
    let mut best_block = node.value();

    for child in node.children() {
        let (child_depth, child_block) = deepest_block(child);
        if child_depth + 1 > best_depth {
            best_depth = child_depth + 1;
            best_block = child_block;
        }
    }

    (best_depth, best_block)
}

/// Builds the blockchain from the blocks of the server and our own blocks.
/// Returns None if there is no genesis block.
fn build_chain(
    server_blocks: &Vec<Block>,
    mined_blocks: &Vec<Block>,
    difficulty: u32,
) -> Option<Blockchain> {
    // Keep only the valid blocks
    let mut all_blocks: Vec<Block> = Vec::new();
    for block in server_blocks {
        if block.is_block_valid(difficulty).is_ok() {
            all_blocks.push(block.clone());
        }
    }
    for block in mined_blocks {
        if block.is_block_valid(difficulty).is_ok() {
            all_blocks.push(block.clone());
        }
    }

    // Find the genesis. If there are several, we take the smallest one
    // so that all the miners choose the same.
    let mut genesis: Option<Block> = None;
    for block in &all_blocks {
        if block.is_genesis(difficulty) {
            match &genesis {
                None => genesis = Some(block.clone()),
                Some(current) => {
                    if block < current {
                        genesis = Some(block.clone());
                    }
                }
            }
        }
    }
    let genesis = genesis?;

    // All the other blocks
    let mut others: Vec<Block> = Vec::new();
    for block in all_blocks {
        if block != genesis {
            others.push(block);
        }
    }

    let (chain, _) = Blockchain::new_from_genesis_and_vec(genesis, others);
    Some(chain)
}

fn random_dancemove<R: RngCore>(rng: &mut R) -> DanceMove {
    let n = rng.next_u32() % 4;
    if n == 0 {
        DanceMove::Y
    } else if n == 1 {
        DanceMove::M
    } else if n == 2 {
        DanceMove::C
    } else {
        DanceMove::A
    }
}

fn mine(difficulty: u32, miner_name: String, max_iter: Option<u64>) {
    // use message passing to communicate between the thread querying the server
    // and sending any new block as a vector of blocks
    let (tx1, rx1) = mpsc::sync_channel(1);
    // use message passing to communicate between the thread(s) mining blocks
    // and the thread interacting with the server.
    let (tx2, rx2) = mpsc::channel();

    thread::spawn(move || {
        let mut net = NetworkConnector::new(tx1, rx2);
        net.sync().expect("Network failure");
    });

    let mut rng = rand::rng();

    // Number of hashes tried before we look at the server again
    let max_tries = max_iter.unwrap_or(200_000);

    // Blocks we mined ourselves. We keep them because the server
    // needs a moment before it sends them back to us.
    let mut mined_blocks: Vec<Block> = Vec::new();

    // Wait for the first answer of the server
    let mut server_blocks: Vec<Block> = rx1.recv().expect("Network thread stopped");

    loop {
        // Did the server send something new?
        match rx1.try_recv() {
            Ok(blocks) => server_blocks = blocks,
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => return,
        }

        // The parent is the last block of the longest branch.
        // With no genesis yet, the parent is empty and we mine the genesis.
        let mut parent_hash: Vec<u8> = Vec::new();
        if let Some(chain) = build_chain(&server_blocks, &mined_blocks, difficulty) {
            let (_, last_block) = deepest_block(&chain.blocks);
            parent_hash = last_block.hash_block().to_vec();
        }

        let nonce = rng.next_u64();
        let dancemove = random_dancemove(&mut rng);
        let mut block = Block::new(parent_hash, miner_name.clone(), nonce, dancemove);

        if block
            .solve_block(&mut rng, difficulty, Some(max_tries))
            .is_some()
        {
            println!("Mined a block with nonce {}", block.nonce);
            mined_blocks.push(block.clone());
            tx2.send(block).expect("Network thread stopped");
        }
    }
}

fn main() {
    let args = Args::parse();

    match &args.action {
        Some(Commands::Mine {
            difficulty,
            miner_name,
            max_iter,
        }) => {
            mine(*difficulty, miner_name.clone(), *max_iter);
        }

        Some(Commands::Print { difficulty }) => {
            let blocks = network::get_blocks().expect("Cannot get the blocks from the server");
            match build_chain(&blocks, &Vec::new(), *difficulty) {
                Some(chain) => print!("{}", chain),
                None => println!("No genesis block found."),
            }
        }

        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_test_block(parent_hash: &[u8], nonce_init: u64, miner: &str) -> Block {
        Block::new(
            parent_hash.to_vec(),
            miner.to_string(),
            nonce_init,
            DanceMove::Y,
        )
    }

    #[test]
    fn test_empty_blocks() {
        let genesis = create_test_block(&[], 0, "Genesis");
        let (blockchain, _) =
            Blockchain::new_from_genesis_and_vec(genesis, vec![]);

        assert_eq!(blockchain.blocks.children().len(), 0);
    }

    #[test]
    fn test_single_valid_block() {
        let genesis = create_test_block(&[], 0, "Genesis");
        let genesis_hash = genesis.hash_block().to_vec();

        let block1 = create_test_block(&genesis_hash, 42, "miner1");
        let (blockchain, _) =
            Blockchain::new_from_genesis_and_vec(genesis, vec![block1]);

        let root = &blockchain.blocks;
        assert_eq!(root.children().len(), 1);
        assert_eq!(root.children()[0].value().miner, "miner1");
    }

    #[test]
    fn test_multiple_levels() {
        let genesis = create_test_block(&[], 0, "Genesis");
        let genesis_hash = genesis.hash_block().to_vec();

        let block1 = create_test_block(&genesis_hash, 42, "miner1");
        let block1_hash = block1.hash_block().to_vec();

        let block2 = create_test_block(&genesis_hash, 43, "miner2");
        let block3 = create_test_block(&block1_hash, 44, "miner3");
        let (blockchain, remaining) = Blockchain::new_from_genesis_and_vec(
            genesis,
            vec![block1, block2, block3],
        );

        let root = &blockchain.blocks;
        assert_eq!(root.children().len(), 2); // block1 and block2

        // Find block1 in children
        let block1_node = root
            .children()
            .iter()
            .find(|n| n.value().miner == "miner1")
            .unwrap();

        assert_eq!(block1_node.children().len(), 1); // block3
        assert_eq!(block1_node.children()[0].value().miner, "miner3");
        assert!(remaining.is_empty());
    }

    #[test]
    fn test_orphaned_blocks() {
        let genesis = create_test_block(&[], 0, "Genesis");
        let fake_hash = vec![0xFF; 32]; // Invalid parent hash

        let valid_block = create_test_block(&genesis.hash_block().to_vec(), 42, "miner1");
        let orphan_block = create_test_block(&fake_hash, 10, "miner2");

        let (blockchain, _) = Blockchain::new_from_genesis_and_vec(
            genesis,
            vec![valid_block, orphan_block],
        );

        // Only valid_block should be added
        assert_eq!(blockchain.blocks.children().len(), 1);
        assert_eq!(blockchain.blocks.children()[0].value().miner, "miner1");
    }

    #[test]
    fn test_duplicate_valid_blocks() {
        let genesis = create_test_block(&[], 0, "Genesis");
        let genesis_hash = genesis.hash_block().to_vec();

        let block1 = create_test_block(&genesis_hash, 42, "miner1");
        let block1_hash = block1.hash_block().to_vec();

        let block2 = create_test_block(&genesis_hash, 43, "miner2");
        let block3 = create_test_block(&block1_hash, 43, "miner3");

        let (blockchain, _) = Blockchain::new_from_genesis_and_vec(
            genesis,
            vec![block1, block2, block3],
        );

        let root = &blockchain.blocks;
        assert_eq!(root.children().len(), 2); // block1 and block2

        // Find block1 in children
        let block1_node = root
            .children()
            .iter()
            .find(|n| n.value().miner == "miner1")
            .unwrap();

        assert_eq!(block1_node.children().len(), 0); // block3 not added
    }

    #[test]
    fn test_complex_structure() {
        let genesis = create_test_block(&[], 0, "Genesis");
        let genesis_hash = genesis.hash_block().to_vec();

        // Create blocks
        let block1 = create_test_block(&genesis_hash, 42, "miner1");
        let block1_hash = block1.hash_block().to_vec();

        let block2 = create_test_block(&genesis_hash, 43, "miner2");
        let block2_hash = block2.hash_block().to_vec();

        let block3 = create_test_block(&block1_hash, 44, "miner3");
        let block4 = create_test_block(&block2_hash, 45, "miner4");
        let block5 = create_test_block(&block2_hash, 46, "miner5");

        let (blockchain, _) = Blockchain::new_from_genesis_and_vec(
            genesis,
            vec![block1, block2, block3, block4, block5],
        );

        // Verify structure
        let root = &blockchain.blocks;
        assert_eq!(root.children().len(), 2);

        let block1_node = root
            .children()
            .iter()
            .find(|n| n.value().miner == "miner1")
            .unwrap();
        assert_eq!(block1_node.children().len(), 1);
        assert_eq!(block1_node.children()[0].value().miner, "miner3");

        let block2_node = root
            .children()
            .iter()
            .find(|n| n.value().miner == "miner2")
            .unwrap();
        assert_eq!(block2_node.children().len(), 2);
        assert!(block2_node
            .children()
            .iter()
            .any(|n| n.value().miner == "miner4"));
        assert!(block2_node
            .children()
            .iter()
            .any(|n| n.value().miner == "miner5"));
    }

    #[test]
    fn test_multiple_genesis() {
        let genesis = create_test_block(&[], 0, "Genesis");
        let genesis2 = create_test_block(&[], 42, "Genesis");

        let genesis_hash = genesis.hash_block().to_vec();
        let genesis2_hash = genesis2.hash_block().to_vec();

        let block1 = create_test_block(&genesis_hash, 42, "miner1");
        let block1_hash = block1.hash_block().to_vec();

        let block2 = create_test_block(&genesis_hash, 43, "miner2");
        let block3 = create_test_block(&block1_hash, 44, "miner3");

        let block4 = create_test_block(&genesis2_hash, 42, "miner1");

        let (_, remaining) = Blockchain::new_from_genesis_and_vec(
            genesis,
            vec![block1, block2, block3, block4],
        );

        assert_eq!(remaining.len(), 1);
    }
}

mod block;
mod network;
mod simpletree;
