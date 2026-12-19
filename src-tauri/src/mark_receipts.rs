//! Process-local capabilities for completed text writes; no user data or token survives restart.
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Clone)]
pub(super) struct Receipt {
    pub root: PathBuf,
    pub vcs: String,
    pub file: String,
    pub token: String,
    // Git: exact unmerged stage records, preventing reuse for a different merge.
    pub unmerged: String,
    digest: [u8; 32],
}

impl Receipt {
    pub fn new(root: PathBuf, vcs: &str, file: &str, unmerged: String, after: &str) -> Self {
        Self {
            root,
            vcs: vcs.into(),
            file: file.into(),
            token: uuid::Uuid::new_v4().to_string(),
            unmerged,
            digest: Sha256::digest(after.as_bytes()).into(),
        }
    }

    pub fn matches_bytes(&self, file: &mut File) -> std::io::Result<bool> {
        let mut hash = Sha256::new();
        let mut buf = [0; 32768];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        Ok(hash.finalize()[..] == self.digest)
    }
}

const MAX_RECEIPTS: usize = 128;
static PENDING: Mutex<VecDeque<Receipt>> = Mutex::new(VecDeque::new());

pub(super) fn lookup(root: &Path, vcs: &str, file: &str) -> Option<Receipt> {
    PENDING
        .lock()
        .unwrap()
        .iter()
        .find(|r| r.root == root && r.vcs == vcs && r.file == file)
        .cloned()
}

pub(super) fn remember(r: &Receipt) {
    let mut pending = PENDING.lock().unwrap();
    pending.retain(|p| !(p.root == r.root && p.vcs == r.vcs && p.file == r.file));
    if pending.len() >= MAX_RECEIPTS {
        pending.pop_front();
    }
    pending.push_back(r.clone());
}

pub(super) fn forget(token: &str) {
    PENDING.lock().unwrap().retain(|r| r.token != token);
}

pub(super) fn is_empty() -> bool { PENDING.lock().unwrap().is_empty() }

// Only delete receipts observed BEFORE this status scan; a slow scan cannot purge a new write.
pub(super) fn for_status(root: &Path, vcs: &str) -> Vec<(String, String)> {
    PENDING
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.root == root && r.vcs == vcs)
        .map(|r| (r.file.clone(), r.token.clone()))
        .collect()
}
